use chrono::{Local, Utc};
use futures_util::StreamExt;
use keyring::Entry;
use md5;
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use std::{
    env, fmt, fs,
    path::PathBuf,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use uuid::Uuid;

const BASE_URL: &str = "https://chatglm.cn/chatglm/backend-api";
const DEFAULT_ASSISTANT_ID: &str = "65940acff94777010aa6b796";
const WEB_REFERER: &str = "https://chatglm.cn/main/alltoolsdetail";
const SIGN_SECRET_ENV: &str = "QINGLONG_ZHIPU_WEB_SIGN_SECRET";
const SIGN_SECRET_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const SIGN_PERSISTED_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const SIGN_SCRIPT_MAX_BYTES: usize = 12 * 1024 * 1024;
const SIGN_SCRIPT_FETCH_TIMEOUT: Duration = Duration::from_secs(20);
const SIGN_CREDENTIAL_SERVICE: &str = "com.qinglong.storyassistant";
const SIGN_CREDENTIAL_USER: &str = "zhipu-web-sign-v1";
const RESPONSE_LOG_ENV: &str = "QINGLONG_WEB_RESPONSE_DEBUG";

#[derive(Default)]
struct SignSecretCache {
    script_url: Option<String>,
    secret: Option<String>,
    fetched_at: Option<Instant>,
}

static SIGN_SECRET_CACHE: OnceLock<Mutex<SignSecretCache>> = OnceLock::new();

fn sign_secret_cache() -> &'static Mutex<SignSecretCache> {
    SIGN_SECRET_CACHE.get_or_init(|| Mutex::new(SignSecretCache::default()))
}

/// Remember the current public ChatGLM main bundle URL in process memory.
///
/// The URL is supplied by the isolated login browser's network monitor. It is
/// canonicalized before use so short-lived WAF query parameters are not cached.
pub fn set_sign_script_url(url: &str) {
    let Some(url) = canonical_sign_script_url(url) else {
        return;
    };
    let Ok(mut cache) = sign_secret_cache().lock() else {
        return;
    };
    if cache.script_url.as_deref() != Some(url.as_str()) {
        cache.script_url = Some(url);
        cache.secret = None;
        cache.fetched_at = None;
        delete_persisted_sign_secret();
    }
}

/// Prepare the signing secret while the login flow still has fresh browser context.
///
/// A valid environment override is deliberately left under the caller's control and
/// is not copied into Windows Credential Manager. Otherwise this uses the canonical
/// main-bundle URL captured by the login browser, downloads and strictly parses that
/// bundle, then persists the result before publishing it to the in-memory cache.
pub async fn prepare_sign_secret() -> Result<(), ZhipuWebError> {
    if configured_sign_secret()?.is_some() {
        return Ok(());
    }

    let script_url = cached_sign_script_url().ok_or_else(|| {
        ZhipuWebError::Unavailable("未捕获智谱网页签名资源，请保持登录窗口打开并重试".into())
    })?;
    let client = Client::builder()
        .timeout(SIGN_SCRIPT_FETCH_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/132 Safari/537.36",
        )
        .build()
        .map_err(|error| ZhipuWebError::Unavailable(error.to_string()))?;
    download_and_store_sign_secret(&client, &script_url)
        .await
        .map(|_| ())
}

fn initialize_sign_script_url(url: &str) -> Option<String> {
    let url = canonical_sign_script_url(url)?;
    let mut cache = sign_secret_cache().lock().ok()?;
    if let Some(current) = cache.script_url.as_ref() {
        return Some(current.clone());
    }
    cache.script_url = Some(url.clone());
    cache.secret = None;
    cache.fetched_at = None;
    delete_persisted_sign_secret();
    Some(url)
}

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
        .redirect(reqwest::redirect::Policy::none())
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

fn valid_sign_secret(value: &str) -> bool {
    (16..=128).contains(&value.len())
        && value.is_ascii()
        && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn configured_sign_secret() -> Result<Option<String>, ZhipuWebError> {
    let Some(value) = env::var_os(SIGN_SECRET_ENV) else {
        return Ok(None);
    };
    let value = value.to_string_lossy();
    let value = value.trim();
    if !valid_sign_secret(value) {
        return Err(ZhipuWebError::Unavailable(
            "智谱网页签名参数环境变量格式无效".into(),
        ));
    }
    Ok(Some(value.to_string()))
}

fn sign_script_path(url: &str) -> Option<&str> {
    let Some(rest) = url.strip_prefix("https://chatglm.cn/") else {
        return None;
    };
    if rest.contains('#') {
        return None;
    }
    let path = rest.split_once('?').map(|(path, _)| path).unwrap_or(rest);
    if path.contains('/') || !path.starts_with("main.") || !path.ends_with(".js") {
        return None;
    }
    let hash = &path["main.".len()..path.len() - ".js".len()];
    ( !hash.is_empty()
        && hash.len() <= 128
        && hash
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')) )
        .then_some(path)
}

fn allowed_sign_script_url(url: &str) -> bool {
    sign_script_path(url).is_some()
}

fn canonical_sign_script_url(url: &str) -> Option<String> {
    if !allowed_sign_script_url(url) {
        return None;
    }
    sign_script_path(url).map(|path| format!("https://chatglm.cn/{path}"))
}

fn extract_main_script_url(html: &str) -> Option<String> {
    for quote in ['"', '\''] {
        let marker = format!("src={quote}");
        let mut remaining = html;
        while let Some(start) = remaining.find(&marker) {
            let value_start = start + marker.len();
            let candidate_and_rest = &remaining[value_start..];
            let Some(value_end) = candidate_and_rest.find(quote) else {
                break;
            };
            let candidate = &candidate_and_rest[..value_end];
            let absolute = if candidate.starts_with('/') {
                format!("https://chatglm.cn{candidate}")
            } else {
                candidate.to_string()
            };
            if let Some(canonical) = canonical_sign_script_url(&absolute) {
                return Some(canonical);
            }
            remaining = &candidate_and_rest[value_end + quote.len_utf8()..];
        }
    }
    None
}

fn extract_sign_secret(script: &str) -> Option<String> {
    if !script.contains("X-Sign") || !script.contains("X-Nonce") {
        return None;
    }
    let bytes = script.as_bytes();
    let mut cursor = 0;
    while cursor + 4 < bytes.len() {
        let Some(relative_start) = script[cursor..].find("${") else {
            break;
        };
        let first_start = cursor + relative_start;
        let Some(first_end_offset) = script[first_start + 2..].find('}') else {
            break;
        };
        let first_end = first_start + 2 + first_end_offset;
        let second_marker = first_end + 1;
        if !script[second_marker..].starts_with("-${") {
            cursor = first_start + 2;
            continue;
        }
        let second_start = second_marker + 3;
        let Some(second_end_offset) = script[second_start..].find('}') else {
            break;
        };
        let second_end = second_start + second_end_offset;
        let secret_start = second_end + 1;
        if !script[secret_start..].starts_with('-') {
            cursor = first_start + 2;
            continue;
        }
        let secret_start = secret_start + 1;
        let secret_end = script[secret_start..]
            .find(|character: char| !character.is_ascii_hexdigit())
            .map(|offset| secret_start + offset)
            .unwrap_or(script.len());
        let candidate = &script[secret_start..secret_end];
        // This parser only accepts a complete template-literal component, not a
        // valid-looking hexadecimal prefix of a longer malformed value.
        if script.as_bytes().get(secret_end) != Some(&b'`') {
            cursor = first_start + 2;
            continue;
        }
        let mut context_start = first_start.saturating_sub(256);
        while !script.is_char_boundary(context_start) {
            context_start -= 1;
        }
        let context = script[context_start..first_start].to_ascii_lowercase();
        if valid_sign_secret(candidate)
            && (context.contains("sign:")
                || context.contains("sign(")
                || context.contains("sign="))
        {
            return Some(candidate.to_string());
        }
        cursor = first_start + 2;
    }
    None
}

fn cached_sign_secret() -> Option<String> {
    let cache = sign_secret_cache().lock().ok()?;
    let fetched_at = cache.fetched_at?;
    if fetched_at.elapsed() > SIGN_SECRET_TTL {
        return None;
    }
    cache.secret.clone()
}

fn cached_sign_script_url() -> Option<String> {
    sign_secret_cache()
        .lock()
        .ok()
        .and_then(|cache| cache.script_url.clone())
}

fn delete_persisted_sign_secret() {
    if let Ok(entry) = Entry::new(SIGN_CREDENTIAL_SERVICE, SIGN_CREDENTIAL_USER) {
        let _ = entry.delete_credential();
    }
}

fn persisted_sign_secret() -> Option<(String, String)> {
    let entry = Entry::new(SIGN_CREDENTIAL_SERVICE, SIGN_CREDENTIAL_USER).ok()?;
    let raw = match entry.get_password() {
        Ok(value) => value,
        Err(_) => return None,
    };
    let value = match serde_json::from_str::<Value>(&raw) {
        Ok(value) => value,
        Err(_) => {
            let _ = entry.delete_credential();
            return None;
        }
    };
    if value.get("version").and_then(Value::as_i64) != Some(1) {
        let _ = entry.delete_credential();
        return None;
    }
    let stored_at = match value.get("stored_at_unix").and_then(Value::as_i64) {
        Some(value) => value,
        None => {
            let _ = entry.delete_credential();
            return None;
        }
    };
    let now = Utc::now().timestamp();
    if stored_at < 0
        || stored_at > now.saturating_add(300)
        || now.saturating_sub(stored_at) > SIGN_PERSISTED_TTL.as_secs() as i64
    {
        let _ = entry.delete_credential();
        return None;
    }
    let script_url = match value
        .get("script_url")
        .and_then(Value::as_str)
        .and_then(canonical_sign_script_url)
    {
        Some(value) => value,
        None => {
            let _ = entry.delete_credential();
            return None;
        }
    };
    let secret = match value.get("secret").and_then(Value::as_str) {
        Some(value) => value.trim().to_string(),
        None => {
            let _ = entry.delete_credential();
            return None;
        }
    };
    if !valid_sign_secret(&secret) {
        let _ = entry.delete_credential();
        return None;
    }
    Some((script_url, secret))
}

fn restore_persisted_sign_secret() -> Option<String> {
    let (script_url, secret) = persisted_sign_secret()?;
    let mut cache = sign_secret_cache().lock().ok()?;
    if cache
        .script_url
        .as_deref()
        .is_some_and(|current| current != script_url)
    {
        delete_persisted_sign_secret();
        return None;
    }
    cache.script_url = Some(script_url);
    cache.secret = Some(secret.clone());
    cache.fetched_at = Some(Instant::now());
    Some(secret)
}

fn sign_secret_credential_payload(
    script_url: &str,
    secret: &str,
    stored_at_unix: i64,
) -> Result<String, ZhipuWebError> {
    let canonical_url = canonical_sign_script_url(script_url)
        .ok_or_else(|| ZhipuWebError::Unavailable("智谱网页签名资源地址未通过安全校验".into()))?;
    if canonical_url != script_url {
        return Err(ZhipuWebError::Unavailable(
            "智谱网页签名资源地址不是 canonical URL".into(),
        ));
    }
    if !valid_sign_secret(secret) {
        return Err(ZhipuWebError::Unavailable(
            "智谱网页签名参数格式无效".into(),
        ));
    }

    Ok(json!({
        "version": 1,
        "script_url": canonical_url,
        "secret": secret,
        "stored_at_unix": stored_at_unix
    })
    .to_string())
}

fn persist_and_cache_sign_secret<F>(
    cache: &mut SignSecretCache,
    script_url: &str,
    secret: String,
    persist: F,
) -> Result<(), ZhipuWebError>
where
    F: FnOnce(&str) -> Result<(), ZhipuWebError>,
{
    if cache.script_url.as_deref() != Some(script_url) {
        return Err(ZhipuWebError::Unavailable(
            "智谱网页签名资源已刷新，请重试当前请求".into(),
        ));
    }
    let payload = sign_secret_credential_payload(script_url, &secret, Utc::now().timestamp())?;

    // Do not expose a secret from memory unless its durable write succeeded.
    persist(&payload)?;
    cache.secret = Some(secret);
    cache.fetched_at = Some(Instant::now());
    Ok(())
}

fn store_sign_secret(script_url: &str, secret: String) -> Result<(), ZhipuWebError> {
    let mut cache = sign_secret_cache()
        .lock()
        .map_err(|_| ZhipuWebError::Unavailable("智谱网页签名缓存暂时不可用，请重试".into()))?;
    persist_and_cache_sign_secret(&mut cache, script_url, secret, |payload| {
        let entry = Entry::new(SIGN_CREDENTIAL_SERVICE, SIGN_CREDENTIAL_USER).map_err(|error| {
            ZhipuWebError::Unavailable(format!("无法初始化 Windows 凭据库中的智谱签名项：{error}"))
        })?;
        entry.set_password(payload).map_err(|error| {
            ZhipuWebError::Unavailable(format!(
                "无法将智谱网页签名参数写入 Windows 凭据库：{error}"
            ))
        })
    })
}

async fn bounded_response_body(
    response: reqwest::Response,
    maximum_bytes: usize,
) -> Result<Vec<u8>, ZhipuWebError> {
    if response
        .content_length()
        .is_some_and(|length| length > maximum_bytes as u64)
    {
        return Err(ZhipuWebError::Unavailable(
            "智谱网页签名资源超过安全大小限制".into(),
        ));
    }
    let mut output = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(map_request_error)?;
        if output.len().saturating_add(chunk.len()) > maximum_bytes {
            return Err(ZhipuWebError::Unavailable(
                "智谱网页签名资源超过安全大小限制".into(),
            ));
        }
        output.extend_from_slice(&chunk);
    }
    Ok(output)
}

async fn discover_sign_script_url(client: &Client) -> Result<String, ZhipuWebError> {
    let response = client
        .get(format!("{WEB_REFERER}?lang=zh"))
        .header("Accept", "text/html,application/xhtml+xml")
        .header("Referer", "https://chatglm.cn/")
        .timeout(SIGN_SCRIPT_FETCH_TIMEOUT)
        .send()
        .await
        .map_err(map_request_error)?;
    if !response.status().is_success() {
        return Err(ZhipuWebError::Unavailable(
            "无法获取智谱网页公开入口资源".into(),
        ));
    }
    let body = bounded_response_body(response, 2 * 1024 * 1024).await?;
    let html = std::str::from_utf8(&body).map_err(|_| {
        ZhipuWebError::Unavailable("智谱网页公开入口资源编码无效".into())
    })?;
    extract_main_script_url(html).ok_or_else(|| {
        ZhipuWebError::Unavailable(
            "未发现智谱网页签名资源，请先在模型档案中重新开始一次智谱网页登录".into(),
        )
    })
}

async fn download_and_store_sign_secret(
    client: &Client,
    script_url: &str,
) -> Result<String, ZhipuWebError> {
    let Some(script_url) = canonical_sign_script_url(&script_url) else {
        return Err(ZhipuWebError::Unavailable(
            "智谱网页签名资源地址未通过安全校验".into(),
        ));
    };
    let response = client
        .get(&script_url)
        .header("Accept", "application/javascript,text/javascript,*/*;q=0.1")
        .header("Referer", WEB_REFERER)
        .timeout(SIGN_SCRIPT_FETCH_TIMEOUT)
        .send()
        .await
        .map_err(map_request_error)?;
    if !response.status().is_success() {
        return Err(ZhipuWebError::Unavailable(
            "无法获取智谱网页签名资源".into(),
        ));
    }
    let body = bounded_response_body(response, SIGN_SCRIPT_MAX_BYTES).await?;
    let script = std::str::from_utf8(&body)
        .map_err(|_| ZhipuWebError::Unavailable("智谱网页签名资源编码无效".into()))?;
    let secret = extract_sign_secret(script).ok_or_else(|| {
        ZhipuWebError::Unavailable(
            "智谱网页协议已变化，无法安全解析签名参数，请重新登录或等待应用更新".into(),
        )
    })?;
    store_sign_secret(&script_url, secret.clone())?;
    Ok(secret)
}

async fn fetch_sign_secret(client: &Client) -> Result<String, ZhipuWebError> {
    if let Some(secret) = cached_sign_secret() {
        return Ok(secret);
    }
    if let Some(secret) = restore_persisted_sign_secret() {
        return Ok(secret);
    }
    let script_url = match cached_sign_script_url() {
        Some(url) => url,
        None => {
            let discovered = discover_sign_script_url(client).await?;
            initialize_sign_script_url(&discovered).ok_or_else(|| {
                ZhipuWebError::Unavailable("智谱网页签名缓存暂时不可用，请重试".into())
            })?
        }
    };
    download_and_store_sign_secret(client, &script_url).await
}

async fn web_request_headers(client: &Client) -> Result<WebRequestHeaders, ZhipuWebError> {
    let sign_secret = match configured_sign_secret()? {
        Some(secret) => secret,
        None => fetch_sign_secret(client).await?,
    };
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
    let headers = web_request_headers(client).await?;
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

fn response_logging_enabled() -> bool {
    env::var(RESPONSE_LOG_ENV).ok().is_some_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes"
        )
    })
}

fn write_response_log(status: StatusCode, request_shape: &str, body: &str, extracted_content: Option<&str>) -> Option<String> {
    if !response_logging_enabled() {
        return None;
    }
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
    use super::{
        allowed_sign_script_url, assistant_id, canonical_sign_script_url, extract_main_script_url,
        extract_sign_secret, parse_completion_body, persist_and_cache_sign_secret,
        sign_secret_credential_payload, web_payload, SignSecretCache, ZhipuWebError,
    };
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

    #[test]
    fn sign_script_url_allowlist_accepts_only_chatglm_main_bundle() {
        assert!(allowed_sign_script_url(
            "https://chatglm.cn/main.0123456789abcdef.js"
        ));
        assert!(allowed_sign_script_url(
            "https://chatglm.cn/main.release-2026_07.js?cache=1"
        ));
        assert_eq!(
            canonical_sign_script_url(
                "https://chatglm.cn/main.release-2026_07.js?refer__991=rotating-token"
            )
            .as_deref(),
            Some("https://chatglm.cn/main.release-2026_07.js")
        );
        assert!(!allowed_sign_script_url(
            "http://chatglm.cn/main.0123456789abcdef.js"
        ));
        assert!(!allowed_sign_script_url(
            "https://chatglm.cn.evil.example/main.0123456789abcdef.js"
        ));
        assert!(!allowed_sign_script_url(
            "https://chatglm.cn/assets/main.0123456789abcdef.js"
        ));
        assert!(!allowed_sign_script_url(
            "https://chatglm.cn/main.0123456789abcdef.js#fragment"
        ));
    }

    #[test]
    fn discovers_allowed_main_bundle_in_html() {
        let html = r#"<script src="/runtime.1234.js"></script>
<script src="/main.0123456789abcdef.js"></script>"#;
        assert_eq!(
            extract_main_script_url(html).as_deref(),
            Some("https://chatglm.cn/main.0123456789abcdef.js")
        );
    }

    #[test]
    fn extracts_only_valid_hex_secret_from_sign_template() {
        let candidate = "a".repeat(32);
        let script = format!(
            "const h=['X-Sign','X-Nonce']; function signer(){{return{{timestamp:t,xNonce:n,sign:md5(`${{t}}-${{n}}-{candidate}`)}}}}"
        );
        let extracted = extract_sign_secret(&script).expect("valid sign template");
        assert_eq!(extracted.len(), 32);
        assert!(extracted.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }

    #[test]
    fn rejects_unrelated_or_malformed_secret_candidates() {
        let candidate = "a".repeat(32);
        let unrelated =
            format!("const h=['X-Sign','X-Nonce']; const value=`${{t}}-${{n}}-{candidate}`;");
        assert!(extract_sign_secret(&unrelated).is_none());

        let malformed =
            "const h=['X-Sign','X-Nonce']; function sign(){return `${t}-${n}-not-a-validated-signing-parameter`;}";
        assert!(extract_sign_secret(malformed).is_none());

        let hexadecimal_prefix = format!(
            "const h=['X-Sign','X-Nonce']; function sign(){{return `${{t}}-${{n}}-{candidate}xyz`;}}"
        );
        assert!(extract_sign_secret(&hexadecimal_prefix).is_none());
    }

    #[test]
    fn sign_secret_parser_handles_utf8_near_context_boundary() {
        let candidate = "a".repeat(32);
        let script = format!(
            "签{} X-Sign X-Nonce sign=md5(`${{timestamp}}-${{nonce}}-{candidate}`)",
            "x".repeat(229)
        );
        assert_eq!(
            extract_sign_secret(&script).as_deref(),
            Some(candidate.as_str())
        );
    }

    #[test]
    fn credential_payload_requires_canonical_url_and_valid_secret() {
        let script_url = "https://chatglm.cn/main.0123456789abcdef.js";
        let secret = "a".repeat(32);
        let payload = sign_secret_credential_payload(script_url, &secret, 1_700_000_000)
            .expect("valid credential payload");
        let payload: serde_json::Value =
            serde_json::from_str(&payload).expect("credential payload JSON");
        assert_eq!(payload.get("version"), Some(&json!(1)));
        assert_eq!(payload.get("script_url"), Some(&json!(script_url)));
        assert_eq!(payload.get("secret"), Some(&json!(secret)));
        assert_eq!(
            payload.get("stored_at_unix"),
            Some(&json!(1_700_000_000_i64))
        );

        assert!(sign_secret_credential_payload(
            "https://chatglm.cn/main.0123456789abcdef.js?temporary=1",
            &secret,
            1_700_000_000,
        )
        .is_err());
        assert!(sign_secret_credential_payload(script_url, "not-hex", 1_700_000_000).is_err());
    }

    #[test]
    fn failed_persistence_does_not_publish_secret_to_memory() {
        let script_url = "https://chatglm.cn/main.0123456789abcdef.js";
        let previous_secret = "b".repeat(32);
        let mut cache = SignSecretCache {
            script_url: Some(script_url.into()),
            secret: Some(previous_secret.clone()),
            fetched_at: None,
        };

        let result = persist_and_cache_sign_secret(&mut cache, script_url, "a".repeat(32), |_| {
            Err(ZhipuWebError::Unavailable("simulated write failure".into()))
        });

        assert!(result.is_err());
        assert_eq!(cache.secret.as_deref(), Some(previous_secret.as_str()));
        assert!(cache.fetched_at.is_none());
    }
}
