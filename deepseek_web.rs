use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{env, fmt, fs, path::PathBuf, time::Duration};
use wasmi::{Engine, Linker, Module, Store, Value as WasmiValue};
use chrono::Local;

const BASE_URL: &str = "https://chat.deepseek.com/api/v0";
const POW_WASM_URL: &str = "https://fe-static.deepseek.com/chat/static/sha3_wasm_bg.7b9ca65ddd.wasm";

#[derive(Debug)]
pub enum DeepSeekWebError {
    Authentication(String),
    RateLimit(String),
    Timeout,
    Unavailable(String),
    InvalidResponse(String),
}

impl fmt::Display for DeepSeekWebError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Authentication(detail) => write!(formatter, "{}", detail),
            Self::RateLimit(detail) => write!(formatter, "{}", detail),
            Self::Timeout => write!(formatter, "DeepSeek 网页请求超时"),
            Self::Unavailable(detail) => write!(formatter, "{}", detail),
            Self::InvalidResponse(detail) => write!(formatter, "{}", detail),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Completion {
    pub content: String,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub response_log_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct PowChallenge {
    algorithm: String,
    challenge: String,
    salt: String,
    expire_at: i64,
    difficulty: i64,
    signature: String,
    target_path: String,
}

pub async fn complete(token: &str, model: &str, prompt: &str) -> Result<Completion, DeepSeekWebError> {
    let token = token
        .trim()
        .strip_prefix("Bearer ")
        .or_else(|| token.trim().strip_prefix("bearer "))
        .unwrap_or(token.trim())
        .trim();
    if token.is_empty() {
        return Err(DeepSeekWebError::Authentication("DeepSeek 网页 Bearer 令牌为空".into()));
    }
    if prompt.trim().is_empty() {
        return Err(DeepSeekWebError::InvalidResponse("DeepSeek 网页请求内容为空".into()));
    }

    let client = Client::builder()
        .timeout(Duration::from_secs(180))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/132 Safari/537.36")
        .build()
        .map_err(|error| DeepSeekWebError::Unavailable(error.to_string()))?;

    let session = create_session(&client, token).await?;
    let challenge = create_pow_challenge(&client, token).await?;
    let wasm = fetch_pow_wasm(&client).await?;
    let pow_challenge = challenge.clone();
    let pow = tauri::async_runtime::spawn_blocking(move || solve_pow_with_wasm(&pow_challenge, &wasm))
        .await
        .map_err(|error| DeepSeekWebError::Unavailable(format!("DeepSeek PoW 任务失败：{error}")))?
        .map_err(DeepSeekWebError::Unavailable)?;
    let thinking_enabled = is_thinking_model(model);
    let payload = json!({
        "chat_session_id": session,
        "model_type": if thinking_enabled { "expert" } else { "default" },
        "parent_message_id": Value::Null,
        "prompt": prompt,
        "ref_file_ids": [],
        "thinking_enabled": thinking_enabled,
        "search_enabled": false,
    });

    let response = client
        .post(format!("{BASE_URL}/chat/completion"))
        .headers(web_headers(token, Some(&pow)))
        .json(&payload)
        .send()
        .await
        .map_err(map_request_error)?;
    let status = response.status();
    let body = response.text().await.map_err(map_request_error)?;
    if !status.is_success() {
        return Err(status_error(status, &body));
    }
    let parsed_content = parse_completion_body(&body);
    let response_log_path = write_response_log(status, &body, parsed_content.as_ref().ok().map(String::as_str));
    let content = parsed_content.map_err(|error| {
        match response_log_path.as_deref() {
            Some(path) => DeepSeekWebError::InvalidResponse(format!("{error}；原始响应日志：{path}")),
            None => error,
        }
    })?;
    let prompt_tokens = prompt.chars().count() as i64;
    let completion_tokens = content.chars().count() as i64;
    Ok(Completion { content, prompt_tokens, completion_tokens, response_log_path })
}

fn response_log_dir() -> PathBuf {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
        .join("QinglongStoryStudio")
        .join("logs")
}

fn write_response_log(status: StatusCode, raw_body: &str, extracted_content: Option<&str>) -> Option<String> {
    let directory = response_log_dir();
    fs::create_dir_all(&directory).ok()?;
    let filename = format!("deepseek_response_{}.log", Local::now().format("%Y%m%d_%H%M%S%.3f"));
    let path = directory.join(filename);
    let mut log = format!("status: {status}\nendpoint: {BASE_URL}/chat/completion\n\n--- raw SSE body ---\n{raw_body}\n");
    if let Some(content) = extracted_content {
        log.push_str("\n--- extracted content ---\n");
        log.push_str(content);
        log.push('\n');
    }
    fs::write(&path, log).ok()?;
    Some(path.to_string_lossy().into_owned())
}

async fn create_session(client: &Client, token: &str) -> Result<String, DeepSeekWebError> {
    let response = client
        .post(format!("{BASE_URL}/chat_session/create"))
        .headers(web_headers(token, None))
        .json(&json!({"agent": "chat"}))
        .send()
        .await
        .map_err(map_request_error)?;
    let status = response.status();
    let body = response.text().await.map_err(map_request_error)?;
    if !status.is_success() {
        return Err(status_error(status, &body));
    }
    let value: Value = serde_json::from_str(&body)
        .map_err(|error| DeepSeekWebError::InvalidResponse(format!("DeepSeek 会话响应不是 JSON：{error}")))?;
    let session = value.pointer("/data/biz_data/id")
        .and_then(Value::as_str)
        .or_else(|| value.pointer("/data/biz_data/chat_session/id").and_then(Value::as_str))
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| DeepSeekWebError::InvalidResponse("DeepSeek 会话响应缺少会话 ID".into()))?;
    Ok(session.to_string())
}

async fn create_pow_challenge(client: &Client, token: &str) -> Result<PowChallenge, DeepSeekWebError> {
    let response = client
        .post(format!("{BASE_URL}/chat/create_pow_challenge"))
        .headers(web_headers(token, None))
        .json(&json!({"target_path": "/api/v0/chat/completion"}))
        .send()
        .await
        .map_err(map_request_error)?;
    let status = response.status();
    let body = response.text().await.map_err(map_request_error)?;
    if !status.is_success() {
        return Err(status_error(status, &body));
    }
    let value: Value = serde_json::from_str(&body)
        .map_err(|error| DeepSeekWebError::InvalidResponse(format!("DeepSeek PoW 响应不是 JSON：{error}")))?;
    serde_json::from_value(value.pointer("/data/biz_data/challenge").cloned().unwrap_or(Value::Null))
        .map_err(|error| DeepSeekWebError::InvalidResponse(format!("DeepSeek PoW 挑战格式无效：{error}")))
}

async fn fetch_pow_wasm(client: &Client) -> Result<Vec<u8>, DeepSeekWebError> {
    let response = client
        .get(POW_WASM_URL)
        .header(reqwest::header::ACCEPT, "application/wasm")
        .send()
        .await
        .map_err(map_request_error)?;
    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.map_err(map_request_error)?;
        return Err(DeepSeekWebError::Unavailable(format!(
            "DeepSeek PoW 组件下载失败 HTTP {}：{}",
            status.as_u16(),
            response_detail(&body)
        )));
    }
    response
        .bytes()
        .await
        .map(|bytes| bytes.to_vec())
        .map_err(map_request_error)
}

fn web_headers(token: &str, pow: Option<&str>) -> reqwest::header::HeaderMap {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(reqwest::header::ACCEPT, "application/json".parse().unwrap());
    headers.insert(reqwest::header::CONTENT_TYPE, "application/json".parse().unwrap());
    headers.insert(reqwest::header::ORIGIN, "https://chat.deepseek.com".parse().unwrap());
    headers.insert(reqwest::header::REFERER, "https://chat.deepseek.com/".parse().unwrap());
    headers.insert("x-client-platform", "web".parse().unwrap());
    headers.insert("x-client-version", "1.0.0-always".parse().unwrap());
    headers.insert("x-app-version", "20241129.1".parse().unwrap());
    if let Ok(value) = format!("Bearer {token}").parse() {
        headers.insert(reqwest::header::AUTHORIZATION, value);
    }
    if let Some(pow) = pow {
        if let Ok(value) = pow.parse() {
            headers.insert("x-ds-pow-response", value);
        }
        headers.insert(reqwest::header::ACCEPT, "text/event-stream".parse().unwrap());
    }
    headers
}

fn map_request_error(error: reqwest::Error) -> DeepSeekWebError {
    if error.is_timeout() {
        DeepSeekWebError::Timeout
    } else {
        DeepSeekWebError::Unavailable(format!("DeepSeek 网页网络请求失败：{error}"))
    }
}

fn status_error(status: StatusCode, body: &str) -> DeepSeekWebError {
    let detail = response_detail(body);
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
            DeepSeekWebError::Authentication(format!("DeepSeek 网页令牌无效或已过期：{detail}"))
        }
        StatusCode::TOO_MANY_REQUESTS => DeepSeekWebError::RateLimit(format!("DeepSeek 网页请求过于频繁：{detail}")),
        _ => DeepSeekWebError::Unavailable(format!("DeepSeek 网页返回 HTTP {}：{detail}", status.as_u16())),
    }
}

fn response_detail(body: &str) -> String {
    let compact = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.contains("<!DOCTYPE html>") || compact.contains("Just a moment") {
        return "上游返回了网页安全校验，当前适配器不会绕过验证码或风控，请稍后重试或改用官方 API".into();
    }
    if let Ok(value) = serde_json::from_str::<Value>(&compact) {
        if let Some(message) = value.pointer("/data/biz_msg").and_then(Value::as_str)
            .or_else(|| value.pointer("/data/biz_data/msg").and_then(Value::as_str))
            .or_else(|| value.pointer("/error/message").and_then(Value::as_str))
            .or_else(|| value.get("msg").and_then(Value::as_str))
        {
            return message.chars().take(240).collect();
        }
    }
    if compact.is_empty() { "上游未返回错误详情".into() } else { compact.chars().take(240).collect() }
}

fn is_thinking_model(model: &str) -> bool {
    let model = model.to_ascii_lowercase();
    model.contains("reason") || model.contains("r1") || model.contains("think")
}

fn parse_completion_body(body: &str) -> Result<String, DeepSeekWebError> {
    let mut response_output = String::new();
    let mut fallback_output = String::new();
    let mut last_fragment_kind = String::new();
    let mut content_mode = false;
    for line in body.lines() {
        let Some(raw) = line.trim_start().strip_prefix("data:") else { continue };
        let raw = raw.trim();
        if raw.is_empty() { continue; }
        if raw == "[DONE]" { break; }
        let value: Value = match serde_json::from_str(raw) {
            Ok(value) => value,
            Err(_) => continue,
        };
        if let Some(piece) = value.pointer("/choices/0/delta/content").and_then(Value::as_str) {
            merge_piece(&mut response_output, piece);
            continue;
        }
        let path = value.get("p").and_then(Value::as_str).unwrap_or_default();
        if path.is_empty() {
            if content_mode {
                merge_piece(&mut response_output, value.get("v").map(value_text).unwrap_or_default().as_str());
            }
            continue;
        }
        if path.starts_with("response/fragments") {
            if path == "response/fragments" {
                if let Some(items) = value.get("v").and_then(Value::as_array) {
                    for item in items {
                        let kind = item.get("type").and_then(Value::as_str).unwrap_or_default();
                        last_fragment_kind = kind.to_string();
                        merge_piece(&mut fallback_output, fragment_text(item));
                        if kind.eq_ignore_ascii_case("response") {
                            merge_piece(&mut response_output, fragment_text(item));
                        }
                    }
                }
            } else if path.ends_with("/content") {
                let piece = value.get("v").map(value_text).unwrap_or_default();
                merge_piece(&mut fallback_output, &piece);
                if last_fragment_kind.eq_ignore_ascii_case("response") {
                    merge_piece(&mut response_output, &piece);
                }
            }
            continue;
        }
        if path.contains("thinking") { continue; }
        if path == "response/content" {
            content_mode = true;
            merge_piece(&mut response_output, value.get("v").map(value_text).unwrap_or_default().as_str());
        } else if path.ends_with("/content") {
            merge_piece(&mut response_output, value.get("v").map(value_text).unwrap_or_default().as_str());
        } else if let Some(piece) = value.pointer("/response/content").map(value_text) {
            merge_piece(&mut response_output, &piece);
        }
    }
    let output = if response_output.trim().is_empty() { fallback_output } else { response_output };
    let output = output.trim().to_string();
    if output.is_empty() {
        Err(DeepSeekWebError::InvalidResponse("DeepSeek 网页没有返回可见文本；可能触发了安全校验或网页协议已变更".into()))
    } else {
        Ok(output)
    }
}

fn fragment_text(value: &Value) -> &str {
    value.get("content").and_then(Value::as_str)
        .or_else(|| value.get("text").and_then(Value::as_str))
        .unwrap_or_default()
}

fn value_text(value: &Value) -> String {
    value.as_str().map(str::to_string)
        .or_else(|| value.get("text").and_then(Value::as_str).map(str::to_string))
        .or_else(|| value.get("content").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default()
}

fn merge_piece(output: &mut String, piece: &str) {
    if piece.is_empty() { return; }
    if output.is_empty() || piece.starts_with(output.as_str()) {
        *output = piece.to_string();
        return;
    }
    if output.ends_with(piece) {
        return;
    }
    for boundary in piece.char_indices()
        .map(|(index, _)| index)
        .filter(|boundary| *boundary > 0)
        .rev()
    {
        if output.ends_with(&piece[..boundary]) {
            output.push_str(&piece[boundary..]);
            return;
        }
    }
    output.push_str(piece);
}

fn solve_pow_with_wasm(challenge: &PowChallenge, wasm: &[u8]) -> Result<String, String> {
    if challenge.algorithm != "DeepSeekHashV1" {
        return Err(format!("不支持的 DeepSeek PoW 算法：{}", challenge.algorithm));
    }
    if challenge.difficulty <= 0 {
        return Err("DeepSeek PoW 难度无效".into());
    }

    let prefix = format!("{}_{}_", challenge.salt, challenge.expire_at);
    let engine = Engine::default();
    let module = Module::new(&engine, &mut &wasm[..])
        .map_err(|error| format!("DeepSeek PoW WASM 模块无效：{error}"))?;
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate(&mut store, &module)
        .map_err(|error| format!("DeepSeek PoW WASM 初始化失败：{error}"))?
        .start(&mut store)
        .map_err(|error| format!("DeepSeek PoW WASM 启动失败：{error}"))?;
    let memory = instance
        .get_memory(&store, "memory")
        .ok_or_else(|| "DeepSeek PoW WASM 缺少内存导出".to_string())?;
    let allocate = instance
        .get_typed_func::<(i32, i32), i32>(&store, "__wbindgen_export_0")
        .map_err(|error| format!("DeepSeek PoW WASM 缺少内存分配器：{error}"))?;
    let stack_pointer = instance
        .get_typed_func::<i32, i32>(&store, "__wbindgen_add_to_stack_pointer")
        .map_err(|error| format!("DeepSeek PoW WASM 缺少栈指针：{error}"))?;
    let solve = instance
        .get_func(&store, "wasm_solve")
        .ok_or_else(|| "DeepSeek PoW WASM 缺少求解器".to_string())?;

    let challenge_bytes = challenge.challenge.as_bytes();
    let challenge_ptr = allocate
        .call(&mut store, (challenge_bytes.len() as i32, 1))
        .map_err(|error| format!("DeepSeek PoW challenge 内存分配失败：{error}"))?;
    memory
        .write(&mut store, challenge_ptr as usize, challenge_bytes)
        .map_err(|error| format!("DeepSeek PoW challenge 写入失败：{error}"))?;

    let prefix_bytes = prefix.as_bytes();
    let prefix_ptr = allocate
        .call(&mut store, (prefix_bytes.len() as i32, 1))
        .map_err(|error| format!("DeepSeek PoW 前缀内存分配失败：{error}"))?;
    memory
        .write(&mut store, prefix_ptr as usize, prefix_bytes)
        .map_err(|error| format!("DeepSeek PoW 前缀写入失败：{error}"))?;

    let result_ptr = stack_pointer
        .call(&mut store, -16)
        .map_err(|error| format!("DeepSeek PoW 结果内存分配失败：{error}"))?;
    let inputs = [
        WasmiValue::I32(result_ptr),
        WasmiValue::I32(challenge_ptr),
        WasmiValue::I32(challenge_bytes.len() as i32),
        WasmiValue::I32(prefix_ptr),
        WasmiValue::I32(prefix_bytes.len() as i32),
        WasmiValue::F64((challenge.difficulty as f64).into()),
    ];
    solve
        .call(&mut store, &inputs, &mut [])
        .map_err(|error| format!("DeepSeek PoW WASM 求解失败：{error}"))?;

    let mut result = [0_u8; 16];
    memory
        .read(&store, result_ptr as usize, &mut result)
        .map_err(|error| format!("DeepSeek PoW 结果读取失败：{error}"))?;
    let status = i32::from_le_bytes(result[0..4].try_into().unwrap());
    let answer = f64::from_le_bytes(result[8..16].try_into().unwrap());
    stack_pointer
        .call(&mut store, 16)
        .map_err(|error| format!("DeepSeek PoW 栈释放失败：{error}"))?;
    if status == 0 || !answer.is_finite() || answer < 0.0 || answer.fract() != 0.0 {
        return Err("DeepSeek PoW 在当前挑战有效期内没有找到解".into());
    }

    let payload = json!({
        "algorithm": challenge.algorithm,
        "challenge": challenge.challenge,
        "salt": challenge.salt,
        "answer": answer as i64,
        "signature": challenge.signature,
        "target_path": challenge.target_path,
    });
    serde_json::to_vec(&payload)
        .map(|bytes| BASE64.encode(bytes))
        .map_err(|error| error.to_string())
}

#[allow(dead_code)]
fn solve_nonce(target: &[u8; 32], prefix: &[u8], difficulty: i64) -> Result<i64, String> {
    const RATE: usize = 136;
    let mut target_words = [0_u64; 4];
    for index in 0..4 {
        target_words[index] = u64::from_le_bytes(target[index * 8..index * 8 + 8].try_into().unwrap());
    }
    let mut base = [0_u64; 25];
    let mut offset = 0;
    while offset + RATE <= prefix.len() {
        for index in 0..RATE / 8 {
            base[index] ^= u64::from_le_bytes(prefix[offset + index * 8..offset + index * 8 + 8].try_into().unwrap());
        }
        keccak_f23(&mut base);
        offset += RATE;
    }
    let tail = &prefix[offset..];
    for nonce in 0..difficulty {
        let digits = nonce.to_string();
        let mut state = base;
        let total = tail.len() + digits.len();
        if total < RATE {
            let mut block = [0_u8; RATE];
            block[..tail.len()].copy_from_slice(tail);
            block[tail.len()..total].copy_from_slice(digits.as_bytes());
            block[total] = 0x06;
            block[RATE - 1] |= 0x80;
            absorb_block(&mut state, &block);
        } else {
            let mut block = [0_u8; RATE];
            let first = RATE - tail.len();
            block[..tail.len()].copy_from_slice(tail);
            block[tail.len()..].copy_from_slice(&digits.as_bytes()[..first]);
            absorb_block(&mut state, &block);
            let mut last = [0_u8; RATE];
            let remaining = digits.len() - first;
            last[..remaining].copy_from_slice(&digits.as_bytes()[first..]);
            last[remaining] = 0x06;
            last[RATE - 1] |= 0x80;
            absorb_block(&mut state, &last);
        }
        if state[..4] == target_words { return Ok(nonce); }
    }
    Err("DeepSeek PoW 在当前难度范围内没有找到解".into())
}

#[allow(dead_code)]
fn absorb_block(state: &mut [u64; 25], block: &[u8; 136]) {
    for index in 0..17 {
        state[index] ^= u64::from_le_bytes(block[index * 8..index * 8 + 8].try_into().unwrap());
    }
    keccak_f23(state);
}

#[allow(dead_code)]
fn keccak_f23(a: &mut [u64; 25]) {
    const RC: [u64; 24] = [
        0x0000000000000001, 0x0000000000008082, 0x800000000000808A, 0x8000000080008000,
        0x000000000000808B, 0x0000000080000001, 0x8000000080008081, 0x8000000000008009,
        0x000000000000008A, 0x0000000000000088, 0x0000000080008009, 0x000000008000000A,
        0x000000008000808B, 0x800000000000008B, 0x8000000000008089, 0x8000000000008003,
        0x8000000000008002, 0x0000000000000080, 0x000000000000800A, 0x800000008000000A,
        0x8000000080008081, 0x8000000000008080, 0x0000000080000001, 0x8000000080008008,
    ];
    const ROT: [[u32; 5]; 5] = [
        [0, 36, 3, 41, 18],
        [1, 44, 10, 45, 2],
        [62, 6, 43, 15, 61],
        [28, 55, 25, 21, 56],
        [27, 20, 39, 8, 14],
    ];
    for round in 1..24 {
        let mut c = [0_u64; 5];
        for x in 0..5 { for y in 0..5 { c[x] ^= a[x + 5 * y]; } }
        let mut d = [0_u64; 5];
        for x in 0..5 { d[x] = c[(x + 4) % 5] ^ c[(x + 1) % 5].rotate_left(1); }
        for x in 0..5 { for y in 0..5 { a[x + 5 * y] ^= d[x]; } }
        let mut b = [0_u64; 25];
        for x in 0..5 { for y in 0..5 { b[y + 5 * ((2 * x + 3 * y) % 5)] = a[x + 5 * y].rotate_left(ROT[x][y]); } }
        for x in 0..5 { for y in 0..5 { a[x + 5 * y] = b[x + 5 * y] ^ ((!b[(x + 1) % 5 + 5 * y]) & b[(x + 2) % 5 + 5 * y]); } }
        a[0] ^= RC[round];
    }
}

#[cfg(test)]
mod tests {
    use super::{merge_piece, parse_completion_body};

    #[test]
    fn parses_incremental_response_content() {
        let body = "data: {\"p\":\"response/content\",\"v\":\"{\\\"ok\\\":\"}\n\
data: {\"p\":\"response/content\",\"v\":\"true}\"}\n\
data: [DONE]\n";
        assert_eq!(parse_completion_body(body).unwrap(), "{\"ok\":true}");
    }

    #[test]
    fn parses_untagged_content_frames_after_response_content() {
        let body = "data: {\"p\":\"response/content\",\"o\":\"APPEND\",\"v\":\"{\\\"ok\\\":\"}\n\
data: {\"v\":\"true\"}\n\
data: {\"v\":\"}\"}\n\
data: [DONE]\n";
        assert_eq!(parse_completion_body(body).unwrap(), "{\"ok\":true}");
    }

    #[test]
    fn parses_fragment_response_content() {
        let body = "data: {\"p\":\"response/fragments\",\"v\":[{\"type\":\"RESPONSE\",\"content\":\"hello\"}]}\n\
data: {\"p\":\"response/fragments/-1/content\",\"v\":\" world\"}\n\
data: [DONE]\n";
        assert_eq!(parse_completion_body(body).unwrap(), "hello world");
    }

    #[test]
    fn parses_response_when_thinking_and_content_fragments_are_interleaved() {
        let body = "data: {\"p\":\"response/fragments\",\"v\":[{\"type\":\"THINK\",\"content\":\"先思考\"},{\"type\":\"RESPONSE\",\"content\":\"{\\\"content\\\":\"}]}\n\
data: {\"p\":\"response/fragments/-1/content\",\"v\":\"\\\"正文\\\"}\"}\n\
data: {\"p\":\"response/thinking_content\",\"v\":\"忽略\"}\n\
data: [DONE]\n";
        assert_eq!(parse_completion_body(body).unwrap(), "{\"content\":\"正文\"}");
    }

    #[test]
    fn merge_replaces_cumulative_piece() {
        let mut value = String::from("hello");
        merge_piece(&mut value, "hello world");
        assert_eq!(value, "hello world");
    }

    #[test]
    fn merge_removes_overlapping_stream_prefix() {
        let mut value = String::from("你好，世界");
        merge_piece(&mut value, "世界！");
        assert_eq!(value, "你好，世界！");
    }

}
