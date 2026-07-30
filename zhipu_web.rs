use chrono::Local;
use md5;
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use std::{env, fmt, fs, path::PathBuf, time::Duration};
use uuid::Uuid;

const BASE_URL: &str = "https://chatglm.cn/chatglm/backend-api";
const DEFAULT_ASSISTANT_ID: &str = "65940acff94777010aa6b796";
const WEB_REFERER: &str = "https://chatglm.cn/main/alltoolsdetail";

#[derive(Debug)]
pub enum ZhipuWebError {
    Authentication(String),
    RateLimit(String),
    Timeout,
    Unavailable(String),
    InvalidResponse(String),
}

impl fmt::Display for ZhipuWebError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Authentication(detail)
            | Self::RateLimit(detail)
            | Self::Unavailable(detail)
            | Self::InvalidResponse(detail) => write!(formatter, "{detail}"),
            Self::Timeout => write!(formatter, "智谱清言网页请求超时"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Completion {
    pub content: String,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
}

pub async fn complete(token: &str, model: &str, prompt: &str) -> Result<Completion, ZhipuWebError> {
    let token = token
        .trim()
        .strip_prefix("Bearer ")
        .or_else(|| token.trim().strip_prefix("bearer "))
        .unwrap_or(token.trim())
        .trim()
        .trim_matches(|character| character == '"' || character == '\'');
    if token.is_empty() {
        return Err(ZhipuWebError::Authentication("智谱清言网页 Bearer 令牌为空".into()));
    }
    if prompt.trim().is_empty() {
        return Err(ZhipuWebError::InvalidResponse("智谱清言网页请求内容为空".into()));
    }

    let client = Client::builder()
        .timeout(Duration::from_secs(180))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/132 Safari/537.36")
        .build()
        .map_err(|error| ZhipuWebError::Unavailable(error.to_string()))?;
    let assistant_id = assistant_id(model);
    let payload = web_payload(&assistant_id, prompt);

    let (mut status, mut body) = send_request(&client, token, &payload).await?;
    let mut request_shape = "web_typed";
    if !status.is_success() && is_schema_error(status, &body) {
        // Keep one compatibility retry for deployments that still expose the
        // pre-current message shape. The first request above mirrors the
        // current /main/alltoolsdetail page and remains the only normal path.
        let fallback_payload = json!({
            "assistant_id": assistant_id,
            "conversation_id": "",
            "project_id": "",
            "chat_type": "user_chat",
            "meta_data": {
                "is_test": false,
                "input_question_type": "xxxx",
                "channel": "",
                "agent_id": "",
                "draft_id": "",
                "quote": "",
                "quote_log_id": "",
                "chat_mode": "",
                "is_networking": false,
                "platform": "pc"
            },
            "messages": [{
                "role": "user",
                "content": prompt
            }]
        });
        let fallback = send_request(&client, token, &fallback_payload).await?;
        status = fallback.0;
        body = fallback.1;
        request_shape = "web_compat_string";
    }
    if !status.is_success() {
        if is_schema_error(status, &body) {
            match complete_legacy(&client, token, prompt).await {
                Ok(content) => {
                    return Ok(Completion {
                        prompt_tokens: prompt.chars().count() as i64,
                        completion_tokens: content.chars().count() as i64,
                        content,
                    });
                }
                Err(error) => return Err(error),
            }
        }
        let log_path = write_response_log(status, request_shape, &body, None);
        return Err(status_error(status, &body, log_path.as_deref()));
    }
    let content = parse_completion_body(&body).map_err(|error| {
        let log_path = write_response_log(status, request_shape, &body, None);
        match log_path {
            Some(path) => attach_response_log(error, &path),
            None => error,
        }
    })?;
    write_response_log(status, request_shape, &body, Some(&content));
    Ok(Completion {
        prompt_tokens: prompt.chars().count() as i64,
        completion_tokens: content.chars().count() as i64,
        content,
    })
}

async fn complete_legacy(client: &Client, token: &str, prompt: &str) -> Result<String, ZhipuWebError> {
    let (status, body) = post_json(
        client,
        token,
        format!("{BASE_URL}/v1/conversation"),
        &json!({ "prompt": prompt }),
        "https://chatglm.cn/detail",
        "application/json, text/plain, */*",
    ).await?;
    if !status.is_success() {
        return Err(logged_status_error(status, "legacy_conversation", &body));
    }
    let task_id = serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|value| value.pointer("/result/task_id").and_then(Value::as_str).map(str::to_string))
        .ok_or_else(|| {
            let log_path = write_response_log(status, "legacy_conversation", &body, None);
            match log_path {
                Some(path) => ZhipuWebError::InvalidResponse(format!("智谱清言旧版会话响应缺少 task_id；原始响应日志：{path}")),
                None => ZhipuWebError::InvalidResponse("智谱清言旧版会话响应缺少 task_id".into()),
            }
        })?;

    let (status, body) = post_json(
        client,
        token,
        format!("{BASE_URL}/v1/stream_context"),
        &json!({
            "prompt": prompt,
            "seed": 69809,
            "max_tokens": 2048,
            "conversation_task_id": task_id,
            "retry": false,
            "retry_history_task_id": Value::Null
        }),
        "https://chatglm.cn/detail",
        "application/json, text/plain, */*",
    ).await?;
    if !status.is_success() {
        return Err(logged_status_error(status, "legacy_stream_context", &body));
    }
    let context_id = serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|value| value.pointer("/result/context_id").and_then(Value::as_str).map(str::to_string))
        .ok_or_else(|| {
            let log_path = write_response_log(status, "legacy_stream_context", &body, None);
            match log_path {
                Some(path) => ZhipuWebError::InvalidResponse(format!("智谱清言旧版上下文响应缺少 context_id；原始响应日志：{path}")),
                None => ZhipuWebError::InvalidResponse("智谱清言旧版上下文响应缺少 context_id".into()),
            }
        })?;

    let response = client
        .get(format!("{BASE_URL}/v1/stream?context_id={}", urlencoding::encode(&context_id)))
        .bearer_auth(token)
        .header("Accept", "text/event-stream")
        .header("Origin", "https://chatglm.cn")
        .header("Referer", "https://chatglm.cn/detail")
        .send()
        .await
        .map_err(map_request_error)?;
    let status = response.status();
    let body = response.text().await.map_err(map_request_error)?;
    if !status.is_success() {
        return Err(logged_status_error(status, "legacy_stream", &body));
    }
    let content = parse_completion_body(&body).map_err(|error| {
        let log_path = write_response_log(status, "legacy_stream", &body, None);
        match log_path {
            Some(path) => attach_response_log(error, &path),
            None => error,
        }
    })?;
    write_response_log(status, "legacy_stream", &body, Some(&content));
    Ok(content)
}

async fn send_request(
    client: &Client,
    token: &str,
    payload: &Value,
) -> Result<(StatusCode, String), ZhipuWebError> {
    post_json(
        client,
        token,
        format!("{BASE_URL}/assistant/stream"),
        payload,
        WEB_REFERER,
        "text/event-stream",
    ).await
}

fn web_payload(assistant_id: &str, prompt: &str) -> Value {
    json!({
        "assistant_id": assistant_id,
        "conversation_id": "",
        "project_id": "",
        "chat_type": "user_chat",
        "meta_data": {
            "is_test": false,
            "input_question_type": "xxxx",
            "channel": "",
            "agent_id": "",
            "draft_id": "",
            "quote": "",
            "quote_log_id": "",
            "chat_mode": "",
            "is_networking": false,
            "platform": "pc"
        },
        "messages": [{
            "role": "user",
            "content": [{
                "type": "text",
                "text": prompt
            }]
        }]
    })
}

fn web_timestamp() -> String {
    let raw = Local::now().timestamp_millis().to_string();
    let digits = raw
        .bytes()
        .filter(|byte| byte.is_ascii_digit())
        .map(|byte| (byte - b'0') as i64)
        .collect::<Vec<_>>();
    if digits.len() < 2 {
        return raw;
    }
    let checksum = (digits.iter().sum::<i64>() - digits[digits.len() - 2]).rem_euclid(10);
    format!(
        "{}{}{}",
        &raw[..raw.len() - 2],
        checksum,
        &raw[raw.len() - 1..]
    )
}

fn web_request_headers() -> Result<WebRequestHeaders, ZhipuWebError> {
    let sign_secret = env::var("QINGLONG_ZHIPU_WEB_SIGN_SECRET")
        .map_err(|_| ZhipuWebError::Unavailable(
            "智谱网页签名参数未配置，请设置 QINGLONG_ZHIPU_WEB_SIGN_SECRET 环境变量".into(),
        ))?;
    if sign_secret.trim().is_empty() {
        return Err(ZhipuWebError::Unavailable(
            "智谱网页签名参数为空，请设置 QINGLONG_ZHIPU_WEB_SIGN_SECRET 环境变量".into(),
        ));
    }
    let timestamp = web_timestamp();
    let nonce = Uuid::new_v4().simple().to_string();
    let request_id = Uuid::new_v4().simple().to_string();
    let sign_input = format!("{timestamp}-{nonce}-{sign_secret}");
    Ok(WebRequestHeaders {
        device_id: Uuid::new_v4().simple().to_string(),
        request_id,
        timestamp,
        nonce: nonce.clone(),
        sign: format!("{:x}", md5::compute(sign_input)),
    })
}

struct WebRequestHeaders {
    device_id: String,
    request_id: String,
    timestamp: String,
    nonce: String,
    sign: String,
}

async fn post_json(
    client: &Client,
    token: &str,
    endpoint: String,
    payload: &Value,
    referer: &str,
    accept: &str,
) -> Result<(StatusCode, String), ZhipuWebError> {
    let headers = web_request_headers()?;
    let response = client
        .post(endpoint)
        .bearer_auth(token)
        .header("Accept", accept)
        .header("Content-Type", "application/json")
        .header("Origin", "https://chatglm.cn")
        .header("Referer", referer)
        .header("App-Name", "chatglm")
        .header("X-Lang", "zh")
        .header("X-Device-Id", headers.device_id)
        .header("X-App-Platform", "pc")
        .header("X-App-Version", "0.0.1")
        .header("X-App-fr", "default")
        .header("X-Request-Id", headers.request_id)
        .header("X-Exp-Groups", "")
        .header("X-Device-Model", "")
        .header("X-Device-Brand", "")
        .header("X-Timestamp", headers.timestamp)
        .header("X-Nonce", headers.nonce)
        .header("X-Sign", headers.sign)
        .json(payload)
        .send()
        .await
        .map_err(map_request_error)?;
    let status = response.status();
    let body = response.text().await.map_err(map_request_error)?;
    Ok((status, body))
}

fn logged_status_error(status: StatusCode, request_shape: &str, body: &str) -> ZhipuWebError {
    let log_path = write_response_log(status, request_shape, body, None);
    status_error(status, body, log_path.as_deref())
}

fn attach_response_log(error: ZhipuWebError, path: &str) -> ZhipuWebError {
    match error {
        ZhipuWebError::Authentication(detail) => ZhipuWebError::Authentication(format!("{detail}；原始响应日志：{path}")),
        ZhipuWebError::RateLimit(detail) => ZhipuWebError::RateLimit(format!("{detail}；原始响应日志：{path}")),
        ZhipuWebError::Unavailable(detail) => ZhipuWebError::Unavailable(format!("{detail}；原始响应日志：{path}")),
        ZhipuWebError::InvalidResponse(detail) => ZhipuWebError::InvalidResponse(format!("{detail}；原始响应日志：{path}")),
        ZhipuWebError::Timeout => ZhipuWebError::Timeout,
    }
}

fn is_schema_error(status: StatusCode, body: &str) -> bool {
    status == StatusCode::BAD_REQUEST
        && (body.contains("40001") || body.to_ascii_lowercase().contains("bad request"))
}

fn assistant_id(model: &str) -> String {
    let candidate = model.trim();
    if candidate.len() == 24 && candidate.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        candidate.to_string()
    } else {
        DEFAULT_ASSISTANT_ID.to_string()
    }
}

fn map_request_error(error: reqwest::Error) -> ZhipuWebError {
    if error.is_timeout() {
        ZhipuWebError::Timeout
    } else {
        ZhipuWebError::Unavailable(format!("智谱清言网页网络请求失败：{error}"))
    }
}

fn status_error(status: StatusCode, body: &str, log_path: Option<&str>) -> ZhipuWebError {
    let detail = response_detail(body);
    let detail = match log_path {
        Some(path) => format!("{detail}；原始响应日志：{path}"),
        None => detail,
    };
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
            ZhipuWebError::Authentication(format!("智谱清言网页令牌无效或已过期：{detail}"))
        }
        StatusCode::TOO_MANY_REQUESTS => {
            ZhipuWebError::RateLimit(format!("智谱清言网页请求过于频繁：{detail}"))
        }
        _ => ZhipuWebError::Unavailable(format!("智谱清言网页返回 HTTP {}：{detail}", status.as_u16())),
    }
}

fn response_log_dir() -> PathBuf {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
        .join("QinglongStoryStudio")
        .join("logs")
}

fn write_response_log(status: StatusCode, request_shape: &str, body: &str, extracted_content: Option<&str>) -> Option<String> {
    let directory = response_log_dir();
    fs::create_dir_all(&directory).ok()?;
    let filename = format!("zhipu_response_{}.log", Local::now().format("%Y%m%d_%H%M%S%.3f"));
    let path = directory.join(filename);
    let endpoint = match request_shape {
        "legacy_conversation" => format!("{BASE_URL}/v1/conversation"),
        "legacy_stream_context" => format!("{BASE_URL}/v1/stream_context"),
        "legacy_stream" => format!("{BASE_URL}/v1/stream"),
        _ => format!("{BASE_URL}/assistant/stream"),
    };
    let mut content = format!(
        "status: {status}\nendpoint: {endpoint}\nrequest_shape: {request_shape}\n\n--- raw response body ---\n{body}\n"
    );
    if let Some(extracted) = extracted_content {
        content.push_str(&format!("\n--- extracted content ---\n{extracted}\n"));
    }
    fs::write(&path, content).ok()?;
    Some(path.to_string_lossy().into_owned())
}

fn response_detail(body: &str) -> String {
    let compact = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Ok(value) = serde_json::from_str::<Value>(&compact) {
        if let Some(message) = value.pointer("/error/message").and_then(Value::as_str)
            .or_else(|| value.get("message").and_then(Value::as_str))
            .or_else(|| value.get("msg").and_then(Value::as_str))
        {
            return message.chars().take(240).collect();
        }
    }
    if compact.is_empty() {
        "网页未返回错误详情".into()
    } else {
        compact.chars().take(240).collect()
    }
}

fn parse_completion_body(body: &str) -> Result<String, ZhipuWebError> {
    let mut output = String::new();
    let mut saw_data_frame = false;
    let mut current_event = String::new();
    let mut violation = None;
    let mut stream_error = None;
    for line in body.lines() {
        if let Some(event) = line.trim().strip_prefix("event:") {
            current_event = event.trim().to_ascii_lowercase();
            continue;
        }
        let Some(raw) = line.trim_start().strip_prefix("data:") else { continue };
        saw_data_frame = true;
        let raw = raw.trim();
        if raw.is_empty() || raw == "[DONE]" {
            continue;
        }
        if current_event == "id" {
            continue;
        }
        if current_event == "input_violation" {
            let detail = serde_json::from_str::<Value>(raw)
                .ok()
                .and_then(|value| extract_text(&value))
                .unwrap_or_else(|| raw.to_string());
            if !detail.trim().is_empty() {
                violation = Some(detail);
            }
            continue;
        }
        let piece = match serde_json::from_str::<Value>(raw) {
            Ok(value) => {
                if let Some(detail) = stream_violation(&value) {
                    violation = Some(detail);
                    None
                } else if value.get("status").and_then(Value::as_str) == Some("error") {
                    stream_error = Some(stream_error_detail(&value));
                    None
                } else {
                    extract_stream_text(&value).or_else(|| extract_text(&value))
                }
            }
            Err(_) => Some(raw.to_string()),
        };
        if let Some(piece) = piece {
            merge_piece(&mut output, &piece);
        }
    }
    if !saw_data_frame {
        if let Ok(value) = serde_json::from_str::<Value>(body.trim()) {
            if let Some(piece) = extract_text(&value) {
                merge_piece(&mut output, &piece);
            }
        }
    }
    if let Some(detail) = violation {
        return Err(ZhipuWebError::Unavailable(format!("智谱清言网页拒绝处理当前请求：{detail}")));
    }
    if let Some(detail) = stream_error {
        return Err(ZhipuWebError::Unavailable(format!("智谱清言网页流式接口返回错误：{detail}")));
    }
    let output = output.trim().to_string();
    if output.is_empty() {
        Err(ZhipuWebError::InvalidResponse(
            "智谱清言网页没有返回可见文本；可能触发了安全校验或网页协议已变更".into(),
        ))
    } else {
        Ok(output)
    }
}

fn stream_violation(value: &Value) -> Option<String> {
    let status = value.get("status").and_then(Value::as_str).unwrap_or_default();
    let last_error = value.get("last_error").or_else(|| value.get("error"));
    let intervene_type = last_error
        .and_then(|error| error.get("intervene_type"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    if status == "intervene"
        || matches!(
            intervene_type,
            "input_sensitive" | "output_sensitive" | "input_violation" | "output_violation"
        )
    {
        return Some(
            last_error
                .and_then(|error| {
                    error
                        .get("intervene_text")
                        .or_else(|| error.get("message"))
                        .and_then(Value::as_str)
                })
                .or_else(|| value.get("message").and_then(Value::as_str))
                .unwrap_or("网页端拒绝了本次输入或输出")
                .to_string(),
        );
    }
    None
}

fn stream_error_detail(value: &Value) -> String {
    value
        .get("last_error")
        .or_else(|| value.get("error"))
        .and_then(extract_text)
        .or_else(|| value.get("message").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| "未提供错误详情".into())
}

fn extract_stream_text(value: &Value) -> Option<String> {
    let parts = value.get("parts").and_then(Value::as_array)?;
    let mut output = String::new();
    for part in parts {
        let Some(content) = part.get("content").and_then(Value::as_array) else {
            continue;
        };
        for item in content {
            let item_type = item.get("type").and_then(Value::as_str).unwrap_or_default();
            if matches!(
                item_type,
                "think"
                    | "tool_calls"
                    | "tool_result"
                    | "search_card"
                    | "search_picture"
                    | "browser_result"
                    | "quote_result"
                    | "function_result"
                    | "execution_output"
                    | "system_error"
            ) {
                continue;
            }
            let Some(text) = item
                .get("text")
                .and_then(Value::as_str)
                .or_else(|| item.as_str())
            else {
                continue;
            };
            merge_piece(&mut output, text);
        }
    }
    (!output.is_empty()).then_some(output)
}

fn extract_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Object(map) => {
            for key in ["content", "text", "answer", "output_text", "delta", "message", "data", "output", "choices", "parts"] {
                if let Some(candidate) = map.get(key).and_then(extract_text) {
                    return Some(candidate);
                }
            }
            None
        }
        Value::Array(items) => items.iter().find_map(extract_text),
        _ => None,
    }
}

fn merge_piece(output: &mut String, piece: &str) {
    if piece.is_empty() {
        return;
    }
    if output.is_empty() || piece.starts_with(output.as_str()) {
        *output = piece.to_string();
        return;
    }
    if output.ends_with(piece) {
        return;
    }
    for boundary in piece.char_indices().map(|(index, _)| index).filter(|boundary| *boundary > 0) {
        if output.ends_with(&piece[..boundary]) {
            output.push_str(&piece[boundary..]);
            return;
        }
    }
    output.push_str(piece);
}

#[cfg(test)]
mod tests {
    use super::{assistant_id, parse_completion_body, web_payload};
    use serde_json::json;

    #[test]
    fn uses_default_assistant_for_model_alias() {
        assert_eq!(assistant_id("glm-4-plus"), "65940acff94777010aa6b796");
    }

    #[test]
    fn accepts_explicit_assistant_id() {
        assert_eq!(assistant_id("65940acff94777010aa6b796"), "65940acff94777010aa6b796");
    }

    #[test]
    fn parses_json_data_sse() {
        let body = "data: {\"data\":\"{\\\"ok\\\": \"}\n\ndata: {\"data\":\"true}\"}\n\ndata: [DONE]\n";
        assert_eq!(parse_completion_body(body).unwrap(), "{\"ok\": true}");
    }

    #[test]
    fn parses_openai_like_sse() {
        let body = "data: {\"choices\":[{\"delta\":{\"content\":\"hello\"}}]}\n\
data: {\"choices\":[{\"delta\":{\"content\":\" world\"}}]}\n\
data: [DONE]\n";
        assert_eq!(parse_completion_body(body).unwrap(), "hello world");
    }

    #[test]
    fn parses_plain_json_response() {
        let body = r#"{"choices":[{"message":{"content":"{\"ok\":true}"}}]}"#;
        assert_eq!(parse_completion_body(body).unwrap(), "{\"ok\":true}");
    }

    #[test]
    fn parses_chatglm_parts_response() {
        let body = "event:message\ndata:{\"parts\":[{\"status\":\"finish\",\"content\":[{\"type\":\"text\",\"text\":\"hello\"}]}]}\n";
        assert_eq!(parse_completion_body(body).unwrap(), "hello");
    }

    #[test]
    fn parses_current_web_parts_stream() {
        let body = concat!(
            "data: {\"status\":\"init\",\"parts\":[{\"content\":[{\"type\":\"text\",\"text\":\"{\\\"ok\\\":\"}]}]}\n\n",
            "data: {\"status\":\"finish\",\"parts\":[{\"content\":[{\"type\":\"text\",\"text\":\"true}\"}]}]}\n\n",
            "data: [DONE]\n"
        );
        assert_eq!(parse_completion_body(body).unwrap(), "{\"ok\":true}");
    }

    #[test]
    fn ignores_event_ids_and_reports_input_violation() {
        let body = "event:id\ndata:conversation-id\n\nevent:input_violation\ndata:请求被拒绝\n";
        let error = parse_completion_body(body).expect_err("input violation should be reported");
        assert!(error.to_string().contains("拒绝处理当前请求"));
        assert!(error.to_string().contains("请求被拒绝"));
    }

    #[test]
    fn parses_current_web_intervention() {
        let body = "data: {\"status\":\"intervene\",\"last_error\":{\"intervene_type\":\"input_sensitive\",\"intervene_text\":\"当前输入被拒绝\"}}\n";
        let error = parse_completion_body(body).expect_err("intervention should be reported");
        assert!(error.to_string().contains("当前输入被拒绝"));
    }

    #[test]
    fn current_web_payload_matches_page_shape() {
        let payload = web_payload("assistant-id", "你好");
        assert_eq!(payload.get("chat_type"), Some(&json!("user_chat")));
        assert_eq!(payload.get("project_id"), Some(&json!("")));
        assert_eq!(
            payload.pointer("/messages/0/content/0"),
            Some(&json!({"type": "text", "text": "你好"}))
        );
        assert_eq!(payload.pointer("/meta_data/platform"), Some(&json!("pc")));
    }
}
