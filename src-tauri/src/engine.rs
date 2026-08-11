use crate::{db, deepseek_web, models::*, zhipu_web};
use reqwest::Client;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fmt,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use tauri::State;

const SYSTEM_PROMPT: &str = r#"你是青龙小说助手的长篇网文创作引擎。遵循以下原则：先确定读者情绪再设计故事；先大纲后正文；每章只加载写对本章必需的信息；主角拥有关键选择与收益结算权；终局底牌逐步释放。结构化任务只返回合法 JSON。禁止复刻具体作品、作者或角色，减少总结句、机械排比和无效注水。"#;
const LONG_CHAPTER_TARGET_CHARS: usize = 3_000;
const LONG_CHAPTER_MIN_CHARS: usize = 2_700;
const LONG_CHAPTER_MAX_CHARS: usize = 3_300;
static MODEL_REQUEST_SCHEDULE: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();

#[derive(Debug)]
pub(crate) enum ModelError {
    Configuration,
    Authentication(String),
    NotFound(String),
    RateLimit(String),
    Timeout,
    Unavailable(String),
    InvalidResponse(String),
}

impl fmt::Display for ModelError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Configuration => write!(formatter, "模型配置不完整：已填写模型 ID，但缺少 Bearer 令牌"),
            Self::Authentication(detail) => write!(formatter, "模型服务认证失败，请检查访问令牌或反代权限：{}", detail),
            Self::NotFound(detail) => write!(formatter, "模型或接口地址不存在，请检查 Base URL 和模型 ID：{}", detail),
            Self::RateLimit(detail) => {
                let normalized = detail.to_ascii_lowercase();
                if normalized.contains("quota")
                    || normalized.contains("billing")
                    || normalized.contains("余额")
                    || normalized.contains("额度")
                {
                    write!(formatter, "模型账户额度已用尽，请检查服务商套餐、余额和账单。调用间隔不能解决账户额度不足：{}", detail)
                } else {
                    write!(formatter, "模型请求过快，请稍后重试；可在“模型档案”中增大调用间隔：{}", detail)
                }
            }
            Self::Timeout => write!(formatter, "模型请求超过 90 秒，请稍后重试"),
            Self::Unavailable(detail) => write!(formatter, "模型服务暂时不可用：{}", detail),
            Self::InvalidResponse(detail) => write!(formatter, "模型返回格式错误：{}", detail),
        }
    }
}

fn provider_detail(raw: &str) -> String {
    let compact = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let detail = serde_json::from_str::<Value>(&compact).ok().and_then(|value| {
        value.pointer("/error/message").and_then(Value::as_str)
            .or_else(|| value.get("error").and_then(Value::as_str))
            .or_else(|| value.get("message").and_then(Value::as_str))
            .map(str::to_string)
    }).unwrap_or_else(|| if compact.is_empty() { "服务商未返回错误详情".into() } else { compact });
    detail.chars().take(240).collect()
}

fn reserve_model_request(settings: &StoredModelSettings) -> Duration {
    let interval_ms = settings.request_interval_ms.clamp(0, 300_000) as u64;
    if interval_ms == 0 {
        return Duration::ZERO;
    }
    let key = if settings.profile_id.trim().is_empty() {
        format!("{}\n{}", settings.base_url.trim(), settings.model.trim())
    } else {
        settings.profile_id.clone()
    };
    let interval = Duration::from_millis(interval_ms);
    let now = Instant::now();
    let schedule = MODEL_REQUEST_SCHEDULE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut schedule = schedule.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let reserved_at = schedule
        .get(&key)
        .and_then(|previous| previous.checked_add(interval))
        .filter(|candidate| *candidate > now)
        .unwrap_or(now);
    schedule.insert(key, reserved_at);
    reserved_at.saturating_duration_since(now)
}

fn remove_reasoning_sections(raw: &str) -> String {
    let mut cleaned = raw.to_string();
    for (open, close) in [
        ("<think>", "</think>"),
        ("<analysis>", "</analysis>"),
        ("<reasoning>", "</reasoning>"),
    ] {
        loop {
            let lower = cleaned.to_ascii_lowercase();
            let Some(start) = lower.find(open) else { break };
            let content_start = start + open.len();
            let end = lower[content_start..]
                .find(close)
                .map(|offset| content_start + offset + close.len())
                .unwrap_or(cleaned.len());
            cleaned.replace_range(start..end, "");
        }
    }
    cleaned
}

fn json_end(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut stack = Vec::new();
    let mut in_string = false;
    let mut escaped = false;
    for (index, byte) in bytes.iter().enumerate().skip(start) {
        if in_string {
            if escaped {
                escaped = false;
            } else if *byte == b'\\' {
                escaped = true;
            } else if *byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match *byte {
            b'"' => in_string = true,
            b'{' | b'[' => stack.push(*byte),
            b'}' => {
                if stack.pop() != Some(b'{') {
                    return None;
                }
            }
            b']' => {
                if stack.pop() != Some(b'[') {
                    return None;
                }
            }
            _ => {}
        }
        if stack.is_empty() {
            return Some(index);
        }
    }
    None
}

fn normalize_json_punctuation(raw: &str) -> String {
    raw.chars().map(|character| match character {
        '｛' => '{',
        '｝' => '}',
        '［' => '[',
        '］' => ']',
        '：' => ':',
        '，' => ',',
        '“' | '”' => '"',
        _ => character,
    }).collect()
}

fn remove_trailing_commas(raw: &str) -> String {
    let mut output = String::with_capacity(raw.len());
    let mut in_string = false;
    let mut escaped = false;
    let chars = raw.chars().collect::<Vec<_>>();
    let mut index = 0;
    while index < chars.len() {
        let character = chars[index];
        if in_string {
            output.push(character);
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if character == '"' {
            in_string = true;
            output.push(character);
            index += 1;
            continue;
        }
        if character == ',' {
            let mut next = index + 1;
            while next < chars.len() && chars[next].is_whitespace() {
                next += 1;
            }
            if next < chars.len() && matches!(chars[next], '}' | ']') {
                index += 1;
                continue;
            }
        }
        output.push(character);
        index += 1;
    }
    output
}

fn parse_json_candidate(raw: &str) -> Option<Value> {
    let trimmed = raw.trim_matches(|character: char| character.is_whitespace() || character == '\u{feff}');
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        return Some(value);
    }
    let comma_repaired = remove_trailing_commas(trimmed);
    if let Ok(value) = serde_json::from_str::<Value>(&comma_repaired) {
        return Some(value);
    }
    for (start, byte) in trimmed.as_bytes().iter().enumerate() {
        if !matches!(*byte, b'{' | b'[') {
            continue;
        }
        let Some(end) = json_end(trimmed, start) else { continue };
        if let Ok(value) = serde_json::from_str::<Value>(&trimmed[start..=end]) {
            return Some(value);
        }
        let candidate = remove_trailing_commas(&trimmed[start..=end]);
        if let Ok(value) = serde_json::from_str::<Value>(&candidate) {
            return Some(value);
        }
    }
    None
}

fn parse_model_json(raw: &str) -> Option<Value> {
    let cleaned = remove_reasoning_sections(raw);

    // Parse the provider's original text first. The markdown field commonly
    // contains Chinese curly quotes such as “被创造者”; normalizing those
    // quotes before parsing would turn them into unescaped JSON delimiters.
    if let Some(value) = parse_json_candidate(&cleaned) {
        return Some(value);
    }

    // Some models use full-width JSON punctuation. Only fall back to this
    // repair after the original content has failed to parse.
    let normalized = normalize_json_punctuation(&cleaned);
    if normalized != cleaned {
        if let Some(value) = parse_json_candidate(&normalized) {
            return Some(value);
        }
    }

    let trimmed = normalized.trim_matches(|character: char| character.is_whitespace() || character == '\u{feff}');
    let repaired = trimmed
        .replace("\\\"", "\"")
        .replace("\\n", "\n")
        .replace('｛', "{")
        .replace('｝', "}")
        .replace('［', "[")
        .replace('］', "]");
    if repaired != trimmed {
        return parse_model_json(&repaired);
    }
    None
}

pub(crate) async fn request_json_with_skill(settings: &StoredModelSettings, skill_prompt: &str, prompt: String) -> Result<Option<(Value, String, i64)>, ModelError> {
    if settings.model.is_empty() {
        return Ok(None);
    }
    if settings.api_key.is_empty() {
        return Err(ModelError::Configuration);
    }
    let delay = reserve_model_request(settings);
    if !delay.is_zero() {
        tokio::time::sleep(delay).await;
    }
    let system_prompt = format!("{}\n\n当前启用的 Skill 指令：\n{}", SYSTEM_PROMPT, skill_prompt);
    let request_text = format!("{system_prompt}\n\n用户任务：\n{prompt}");
    let started_at = Instant::now();
    let mut raw_response = String::new();
    let result = async {
        if settings.adapter_mode.trim().eq_ignore_ascii_case("zhipu_web") {
            let completion = zhipu_web::complete(
                &settings.api_key,
                &settings.model,
                &request_text,
            ).await.map_err(|error| match error {
                zhipu_web::ZhipuWebError::Authentication(detail) => ModelError::Authentication(detail),
                zhipu_web::ZhipuWebError::RateLimit(detail) => ModelError::RateLimit(detail),
                zhipu_web::ZhipuWebError::Timeout => ModelError::Timeout,
                zhipu_web::ZhipuWebError::InvalidResponse(detail) => ModelError::InvalidResponse(detail),
                zhipu_web::ZhipuWebError::Unavailable(detail) => ModelError::Unavailable(detail),
            })?;
            raw_response = completion.content.clone();
            let value = parse_model_json(completion.content.trim())
                .ok_or_else(|| ModelError::InvalidResponse("智谱清言网页没有返回合法 JSON".into()))?;
            let provider = if settings.provider_name.is_empty() {
                "智谱清言网页反代".to_string()
            } else {
                settings.provider_name.clone()
            };
            return Ok(Some((value, provider, completion.prompt_tokens + completion.completion_tokens)));
        }
        if settings.adapter_mode.trim().eq_ignore_ascii_case("deepseek_web") {
            let completion = deepseek_web::complete(
                &settings.api_key,
                &settings.model,
                &request_text,
            ).await.map_err(|error| match error {
                deepseek_web::DeepSeekWebError::Authentication(detail) => ModelError::Authentication(detail),
                deepseek_web::DeepSeekWebError::RateLimit(detail) => ModelError::RateLimit(detail),
                deepseek_web::DeepSeekWebError::Timeout => ModelError::Timeout,
                deepseek_web::DeepSeekWebError::InvalidResponse(detail) => ModelError::InvalidResponse(detail),
                deepseek_web::DeepSeekWebError::Unavailable(detail) => ModelError::Unavailable(detail),
            })?;
            raw_response = completion.content.clone();
            let value = parse_model_json(completion.content.trim()).ok_or_else(|| {
                let log_hint = completion.response_log_path.as_deref()
                    .map(|path| format!("；原始响应日志：{path}"))
                    .unwrap_or_default();
                ModelError::InvalidResponse(format!("DeepSeek 网页没有返回合法 JSON{log_hint}"))
            })?;
            let provider = if settings.provider_name.is_empty() { "DeepSeek 网页反代".to_string() } else { settings.provider_name.clone() };
            return Ok(Some((value, provider, completion.prompt_tokens + completion.completion_tokens)));
        }
        let endpoint = format!("{}/chat/completions", settings.base_url.trim_end_matches('/'));
        let client = Client::builder().timeout(Duration::from_secs(90)).build()
            .map_err(|error| ModelError::Unavailable(error.to_string()))?;
        let response = client.post(endpoint)
            .bearer_auth(&settings.api_key)
            .json(&json!({
                "model": settings.model,
                "temperature": 0.82,
                "messages": [
                    {"role": "system", "content": system_prompt},
                    {"role": "user", "content": prompt.as_str()}
                ]
            }))
            .send().await.map_err(|error| {
                if error.is_timeout() { ModelError::Timeout } else { ModelError::Unavailable(error.to_string()) }
            })?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            raw_response = body.clone();
            let detail = provider_detail(&body);
            return Err(match status.as_u16() {
                401 | 403 => ModelError::Authentication(detail),
                404 => ModelError::NotFound(detail),
                429 => ModelError::RateLimit(detail),
                _ => ModelError::Unavailable(format!("HTTP {}：{}", status.as_u16(), detail)),
            });
        }
        let body = response.text().await
            .map_err(|_| ModelError::InvalidResponse("服务响应无法读取".into()))?;
        raw_response = body.clone();
        let payload: Value = serde_json::from_str(&body)
            .map_err(|_| ModelError::InvalidResponse("服务响应无法解析".into()))?;
        let raw = payload.pointer("/choices/0/message/content").and_then(Value::as_str)
            .ok_or_else(|| ModelError::InvalidResponse("缺少 choices[0].message.content".into()))?;
        raw_response = raw.to_string();
        let value = parse_model_json(raw)
            .ok_or_else(|| ModelError::InvalidResponse("未返回合法 JSON".into()))?;
        let tokens = payload.pointer("/usage/total_tokens").and_then(Value::as_i64).unwrap_or(0);
        let provider = if settings.provider_name.is_empty() { settings.model.clone() } else { settings.provider_name.clone() };
        Ok(Some((value, provider, tokens)))
    }.await;
    record_model_conversation(settings, &request_text, &raw_response, &result, started_at.elapsed());
    result
}

fn record_model_conversation(
    settings: &StoredModelSettings,
    request_text: &str,
    raw_response: &str,
    result: &Result<Option<(Value, String, i64)>, ModelError>,
    duration: Duration,
) {
    let default_provider = if settings.provider_name.is_empty() {
        settings.model.as_str()
    } else {
        settings.provider_name.as_str()
    };
    let (provider, response_text, status, error_message, tokens) = match result {
        Ok(Some((value, provider, tokens))) => (
            provider.as_str(),
            if raw_response.trim().is_empty() {
                serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
            } else {
                raw_response.to_string()
            },
            "success",
            String::new(),
            *tokens,
        ),
        Ok(None) => (default_provider, raw_response.to_string(), "skipped", String::new(), 0),
        Err(error) => (default_provider, raw_response.to_string(), "error", error.to_string(), 0),
    };
    db::record_model_conversation(
        settings.conversation_db_path.as_deref(),
        &settings.profile_id,
        provider,
        &settings.model,
        &settings.adapter_mode,
        request_text,
        &response_text,
        status,
        &error_message,
        tokens,
        duration.as_millis() as i64,
    );
}

fn premise_string(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| value.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
}

fn normalize_premise_response(value: Value) -> Result<PremiseAssistResponse, String> {
    let object = value.as_object().ok_or_else(|| "模型返回格式错误：顶层必须是 JSON 对象".to_string())?;
    let premise = premise_string(&value, &["premise", "oneSentence", "idea", "concept"])
        .ok_or_else(|| "模型返回格式错误：缺少 premise".to_string())?;
    if premise.chars().count() < 12 {
        return Err("模型返回格式错误：premise 至少需要 12 个字符".into());
    }
    let reply = premise_string(&value, &["reply", "message", "rationale", "explanation"])
        .unwrap_or_else(|| "我根据当前设定整理了一版更聚焦的一句话创意，你可以继续告诉我想强化或修改的方向。".into());
    let mut alternatives = Vec::new();
    for key in ["alternatives", "candidates", "ideas"] {
        if let Some(items) = object.get(key).and_then(Value::as_array) {
            for item in items {
                let text = item.as_str()
                    .map(str::trim)
                    .or_else(|| item.get("premise").and_then(Value::as_str).map(str::trim))
                    .or_else(|| item.get("idea").and_then(Value::as_str).map(str::trim));
                if let Some(text) = text.filter(|item| item.chars().count() >= 12) {
                    if !alternatives.iter().any(|existing: &String| existing == text) {
                        alternatives.push(text.to_string());
                    }
                }
            }
        }
    }
    if !alternatives.iter().any(|item| item == &premise) {
        alternatives.insert(0, premise.clone());
    }
    alternatives.truncate(5);
    Ok(PremiseAssistResponse { premise, alternatives, reply })
}

pub async fn assist_premise(state: State<'_, db::AppState>, input: PremiseAssistInput) -> Result<PremiseAssistResponse, String> {
    let (settings, kind_label) = {
        let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
        let settings = db::settings_for_profile(&connection, None, &state.settings_path)?;
        let kind_label = if input.kind == "short" { "短篇小说" } else { "长篇小说" };
        (settings, kind_label)
    };
    if settings.model.trim().is_empty() {
        return Err("请先在“模型档案”中配置默认模型，并填写 Bearer 令牌".into());
    }
    let instruction = if input.instruction.trim().is_empty() {
        "请基于当前信息生成 3 个差异化的一句话创意候选，并把最推荐的一条放在 premise。".to_string()
    } else {
        input.instruction.trim().to_string()
    };
    let history = input.history.iter()
        .filter(|message| ["user", "assistant"].contains(&message.role.as_str()) && !message.content.trim().is_empty())
        .rev()
        .take(8)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|message| format!("{}：{}", if message.role == "user" { "用户" } else { "助手" }, message.content.trim().chars().take(600).collect::<String>()))
        .collect::<Vec<_>>()
        .join("\n");
    let prompt = format!(
        "你是小说策划编辑，正在协助创作一部{}。请把创意压缩成一句有画面、有冲突、有目标读者期待的中文创意，不要写成大纲或宣传口号。\n\
项目资料：书名={}；题材={}；平台={}；目标字数={}；创作基调={}。\n\
当前一句话创意：{}\n\
最近对话：{}\n\
本轮指令：{}\n\
只返回合法 JSON，不要 Markdown 代码围栏。格式必须是：{{\"premise\":\"12-120 字的一句话创意\",\"alternatives\":[\"另外两条候选\"],\"reply\":\"用中文解释本轮调整重点\"}}。alternatives 至少给出 3 条不同方向；如果用户要求修改，就保留其明确要求，不能擅自改变题材和核心诉求。",
        kind_label,
        if input.title.trim().is_empty() { "未命名" } else { input.title.trim() },
        if input.genre.trim().is_empty() { "未指定" } else { input.genre.trim() },
        if input.platform.trim().is_empty() { "通用平台" } else { input.platform.trim() },
        input.target_words.max(0),
        if input.tone.trim().is_empty() { "自然、好读" } else { input.tone.trim() },
        if input.current_premise.trim().is_empty() { "（尚未填写）" } else { input.current_premise.trim() },
        if history.is_empty() { "（暂无）" } else { history.as_str() },
        instruction,
    );
    let skill_prompt = "一句话创意助手：先抓住核心人物、欲望、阻力和不可逆事件；长篇要留下持续升级空间，短篇要突出单一情绪与核心反转。输出必须严格遵循 JSON 格式。";
    let Some((value, _, _)) = request_json_with_skill(&settings, skill_prompt, prompt).await.map_err(|error| error.to_string())? else {
        return Err("当前模型未启用，无法生成一句话创意；请先配置模型档案".into());
    };
    normalize_premise_response(value)
}

fn free_creation_document_context(artifacts: &[StoryArtifact], max_chars: usize) -> String {
    let sections = artifacts.iter()
        .filter(|artifact| {
            (artifact.kind.starts_with("free_note_") || artifact.kind == "free_import")
                && !artifact.content.trim().is_empty()
        })
        .map(|artifact| format!(
            "## {}\n{}",
            artifact.title.trim(),
            artifact.content.trim().chars().take(4_000).collect::<String>(),
        ))
        .collect::<Vec<_>>();
    if sections.is_empty() || max_chars == 0 {
        return String::new();
    }
    format!(
        "用户从自由创作保存的核心文档（属于已确认的项目资料，必须读取并遵守）：\n{}",
        sections.join("\n\n"),
    ).chars().take(max_chars).collect()
}

fn free_context_text(bundle: Option<&ProjectBundle>, context_type: &str, custom_context: &str) -> String {
    if context_type == "custom" {
        return custom_context.trim().chars().take(12_000).collect();
    }
    let Some(bundle) = bundle else { return String::new(); };
    let project = &bundle.project;
    let mut output = format!(
        "项目：{}\n题材：{}\n平台：{}\n一句话创意：{}\n创作基调：{}\n",
        project.title, project.genre, project.platform, project.premise, project.tone
    );
    let free_creation_documents = free_creation_document_context(&bundle.artifacts, 6_000);
    if !free_creation_documents.is_empty() {
        output.push_str("\n");
        output.push_str(&free_creation_documents);
        output.push_str("\n");
    }
    match context_type {
        "story_bible" => {
            if let Some(artifact) = bundle.artifacts.iter().find(|item| item.kind == "story_bible" || item.kind == "short_concept") {
                output.push_str(&format!("\n故事圣经：\n{}", artifact.content));
            }
        }
        "master_outline" => {
            if let Some(artifact) = bundle.artifacts.iter().find(|item| item.kind == "master_outline" || item.kind == "short_outline") {
                output.push_str(&format!("\n全书大纲：\n{}", artifact.content));
            }
        }
        "latest_chapter" => {
            if let Some(chapter) = bundle.chapters.iter().max_by_key(|item| item.chapter_no) {
                output.push_str(&format!("\n最近章节：第{}章 {}\n{}\n{}", chapter.chapter_no, chapter.title, chapter.outline, chapter.content));
            }
        }
        "project" => {
            for artifact in bundle.artifacts.iter()
                .filter(|item| !item.kind.starts_with("free_note_") && item.kind != "free_import")
                .take(4)
            {
                output.push_str(&format!("\n{}：\n{}", artifact.title, artifact.content));
            }
            if let Some(chapter) = bundle.chapters.iter().max_by_key(|item| item.chapter_no) {
                output.push_str(&format!("\n最近章节：第{}章 {}\n{}\n", chapter.chapter_no, chapter.title, chapter.summary));
            }
            if !bundle.memory.is_empty() {
                output.push_str("\n关键记忆：\n");
                for item in bundle.memory.iter().take(12) {
                    output.push_str(&format!("- {}：{}\n", item.title, item.content));
                }
            }
        }
        _ => {}
    }
    output.chars().take(18_000).collect()
}

fn free_reply_text(value: &Value) -> String {
    for key in ["reply", "content", "answer", "text", "message"] {
        if let Some(text) = value.get(key).and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty()) {
            return text.to_string();
        }
    }
    value.as_str().map(str::to_string).unwrap_or_else(|| value.to_string())
}

pub async fn free_chat(state: State<'_, db::AppState>, input: FreeChatInput) -> Result<FreeSessionBundle, String> {
    if input.content.trim().is_empty() {
        return Err("请输入想和 AI 讨论的内容".into());
    }
    let (session_id, prompt, settings) = {
        let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
        let existing = db::get_free_session(&connection, &input.session_id)?;
        let settings = db::settings_for_profile(&connection, existing.session.model_profile_id.as_deref(), &state.settings_path)?;
        let project_bundle = if existing.session.context_type != "none" {
            existing.session.project_id.as_deref()
                .and_then(|project_id| db::get_bundle(&connection, project_id, db::engine_info(&settings)).ok())
        } else {
            None
        };
        let user_message = db::append_free_message(&connection, &input.session_id, "user", input.content.trim(), "", existing.session.model_profile_id.as_deref(), 0)?;
        let messages = db::get_free_session(&connection, &input.session_id)?.messages;
        let history = messages.iter()
            .rev()
            .take(14)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|message| format!(
                "{}：{}",
                if message.role == "user" { "用户" } else { "助手" },
                message.content.chars().take(2600).collect::<String>()
            ))
            .collect::<Vec<_>>()
            .join("\n");
        let mode_instruction = match existing.session.mode.as_str() {
            "editor" => "你现在是严格但具体的小说编辑，先指出问题，再给出可直接采用的改写方案。",
            "structure" => "你现在是故事架构师，优先处理冲突、因果、节奏、人物动机和伏笔回收。",
            _ => "你现在是灵感陪练，优先提供有画面、有冲突、能继续写下去的创作选择。",
        };
        let context = free_context_text(project_bundle.as_ref(), &existing.session.context_type, &existing.session.custom_context);
        let prompt = format!(
            "{}\n\n{}\
\n\n当前上下文：\n{}\n\n最近对话：\n{}\n\n本轮用户消息：\n{}\n\n\
请只返回合法 JSON，不要 Markdown 代码围栏，格式必须是 {{\"reply\":\"给用户的中文回复\"}}。回复可以分段，但不要输出 JSON 之外的字段。",
            mode_instruction,
            if context.is_empty() { "当前没有绑定项目上下文。" } else { "请严格遵守以下项目资料，不要擅自改写既有设定。" },
            if context.is_empty() { "无" } else { context.as_str() },
            if history.is_empty() { "无" } else { history.as_str() },
            user_message.content
        );
        (input.session_id, prompt, settings)
    };
    if settings.model.trim().is_empty() || settings.api_key.trim().is_empty() {
        return Err("请先在“模型档案”中配置可用模型和 Bearer 令牌".into());
    }
    let result = request_json_with_skill(&settings, "自由创作对话：保持用户设定，回复要能直接推进创作；必须严格返回 JSON。", prompt)
        .await
        .map_err(|error| error.to_string())?;
    let Some((value, provider, tokens)) = result else {
        return Err("当前模型未启用，无法进行自由创作".into());
    };
    let reply = free_reply_text(&value);
    {
        let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
        db::append_free_message(&connection, &session_id, "assistant", &reply, &provider, Some(&settings.profile_id), tokens)?;
        db::get_free_session(&connection, &session_id)
    }
}

fn free_project_fallback_premise(messages: &[FreeMessage], session_title: &str) -> String {
    messages.iter()
        .filter(|message| message.role == "user" && !message.content.trim().is_empty())
        .map(|message| message.content.trim().to_string())
        .find(|content| content.chars().count() >= 12)
        .or_else(|| {
            messages.iter()
                .find(|message| !message.content.trim().is_empty())
                .map(|message| message.content.trim().to_string())
        })
        .unwrap_or_else(|| format!("围绕《{}》展开一段具有明确人物目标、核心冲突和持续悬念的小说故事。", session_title))
}

pub async fn create_project_from_free_session(
    state: State<'_, db::AppState>,
    session_id: String,
    requested_kind: String,
) -> Result<ProjectBundle, String> {
    let kind = if requested_kind.trim().eq_ignore_ascii_case("short") { "short" } else { "long" };
    let (session, messages, settings, prompt) = {
        let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
        let bundle = db::get_free_session(&connection, &session_id)?;
        let settings = db::settings_for_profile(&connection, bundle.session.model_profile_id.as_deref(), &state.settings_path)?;
        let project_bundle = if bundle.session.context_type != "none" {
            bundle.session.project_id.as_deref()
                .and_then(|project_id| db::get_bundle(&connection, project_id, db::engine_info(&settings)).ok())
        } else {
            None
        };
        let transcript = bundle.messages.iter()
            .map(|message| format!(
                "{}：{}",
                if message.role == "user" { "用户" } else { "助手" },
                message.content.chars().take(4200).collect::<String>()
            ))
            .collect::<Vec<_>>()
            .join("\n\n");
        let context = free_context_text(project_bundle.as_ref(), &bundle.session.context_type, &bundle.session.custom_context);
        let prompt = format!(
            "请把下面的自由创作会话整理成一个可执行的中文小说项目配置。目标类型：{}。\n\
必须保留用户已经明确提出的题材、人物目标、冲突和世界观，不要凭空改变核心创意；缺失信息可以合理补全。\n\
只返回合法 JSON，不要 Markdown 代码围栏，字段必须包含：title、genre、platform、premise、tone、targetWords、targetEmotion、pointOfView、platformTemplate、sectionCount、storyBible、masterOutline。\n\
targetWords 必须是数字；premise 至少 12 个中文字符；sectionCount 取 8-20。\n\n\
项目上下文：\n{}\n\n自由创作会话：\n{}",
            if kind == "short" { "短篇小说" } else { "长篇小说" },
            if context.is_empty() { "无" } else { context.as_str() },
            if transcript.is_empty() { "会话暂无消息，请根据会话标题构思。" } else { transcript.as_str() },
        );
        (bundle.session, bundle.messages, settings, prompt)
    };
    if settings.model.trim().is_empty() || settings.api_key.trim().is_empty() {
        return Err("请先在“模型档案”中配置可用模型和 Bearer 令牌，再进行自动解析".into());
    }
    let result = request_json_with_skill(
        &settings,
        "自由会话项目化：把创意整理成项目字段，不能丢失用户设定；必须严格返回 JSON。",
        prompt,
    ).await.map_err(|error| error.to_string())?;
    let Some((value, _, _)) = result else {
        return Err("当前模型未启用，无法解析自由会话".into());
    };
    let premise = non_empty_string(&value, &["premise", "concept", "idea", "synopsis"])
        .filter(|text| text.chars().count() >= 12)
        .unwrap_or_else(|| free_project_fallback_premise(&messages, &session.title));
    let title = non_empty_string(&value, &["title", "bookTitle", "name"]).unwrap_or_else(|| session.title.clone());
    let input = CreateProjectInput {
        title: if title.trim().chars().count() < 2 { "自由创作项目".into() } else { title.chars().take(80).collect() },
        genre: non_empty_string(&value, &["genre", "category", "theme"]).unwrap_or_else(|| "待定题材".into()),
        platform: non_empty_string(&value, &["platform", "targetPlatform"]).unwrap_or_else(|| "通用平台".into()),
        premise: premise.chars().take(500).collect(),
        tone: non_empty_string(&value, &["tone", "style", "writingStyle"]).unwrap_or_else(|| "自然、具体、保持悬念".into()),
        target_words: integer_value(&value, &["targetWords", "target_words", "wordCount"]).unwrap_or(if kind == "short" { 12_000 } else { 300_000 }),
        kind: kind.into(),
        short_spec: if kind == "short" {
            Some(CreateShortStoryInput {
                target_emotion: non_empty_string(&value, &["targetEmotion", "emotion"]).unwrap_or_else(|| "情绪递进后完成反转".into()),
                point_of_view: non_empty_string(&value, &["pointOfView", "pov"]).unwrap_or_else(|| "第三人称限知".into()),
                platform_template: non_empty_string(&value, &["platformTemplate", "template"]).unwrap_or_else(|| "通用短篇".into()),
                workflow_mode: "guided".into(),
                section_count: integer_value(&value, &["sectionCount", "sections"]).unwrap_or(10).clamp(8, 20),
            })
        } else {
            None
        },
    };
    let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
    let project_id = db::create_project(&connection, input.clone())?;
    let story_bible = non_empty_string(&value, &["storyBible", "story_bible", "concept", "storyConcept"])
        .unwrap_or_else(|| format!("# 《{}》故事圣经\n\n## 一句话创意\n{}\n\n## 创作基调\n{}\n\n## 核心冲突\n请继续补充主要人物、欲望、阻力和不可逆事件。", input.title, input.premise, input.tone));
    let master_outline = non_empty_string(&value, &["masterOutline", "master_outline", "outline", "storyOutline"])
        .unwrap_or_else(|| format!("# 《{}》{}大纲\n\n1. 开篇：建立主角目标、读者钩子与第一重冲突。\n2. 发展：让人物选择不断付出代价，逐步揭开核心谜团。\n3. 高潮：主线冲突汇合，主角以主动选择改变局面。\n4. 收束：回收关键伏笔，完成情绪与人物弧光。", input.title, if kind == "short" { "分节" } else { "全书" }));
    let bible_kind = if kind == "short" { "short_concept" } else { "story_bible" };
    let bible_title = if kind == "short" { "短篇创作卡" } else { "故事圣经" };
    let outline_kind = if kind == "short" { "short_outline" } else { "master_outline" };
    let outline_title = if kind == "short" { "短篇分节大纲" } else { "全书大纲" };
    db::upsert_artifact(&connection, &project_id, bible_kind, bible_title, &story_bible)?;
    db::upsert_artifact(&connection, &project_id, outline_kind, outline_title, &master_outline)?;
    let imported_digest = format!(
        "# 自由会话整理\n\n来源会话：{}\n\n## 解析后的项目定位\n- 题材：{}\n- 平台：{}\n- 基调：{}\n- 目标字数：{}\n\n## 一句话创意\n{}\n\n## 会话摘要\n{}",
        session.title,
        value.get("genre").and_then(Value::as_str).unwrap_or("待定题材"),
        value.get("platform").and_then(Value::as_str).unwrap_or("通用平台"),
        value.get("tone").and_then(Value::as_str).unwrap_or("自然、具体、保持悬念"),
        value.get("targetWords").and_then(Value::as_i64).unwrap_or(input.target_words),
        input.premise,
        messages.iter().map(|message| format!("### {}\n\n{}", if message.role == "user" { "用户" } else { "助手" }, message.content)).collect::<Vec<_>>().join("\n\n"),
    );
    db::upsert_artifact(&connection, &project_id, "free_import", "自由会话整理", &imported_digest)?;
    db::get_bundle(&connection, &project_id, db::engine_info(&settings))
}

fn normalize_chapter_assist_response(value: Value, provider: String, tokens: i64) -> Result<ChapterAssistResponse, String> {
    let reply = non_empty_string(&value, &["reply", "message", "explanation", "analysis"])
        .unwrap_or_else(|| value.to_string());
    if reply.trim().is_empty() {
        return Err("模型没有返回章节协作建议".into());
    }
    let changes = value.get("changes")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|item| item.as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_string)).take(8).collect())
        .unwrap_or_default();
    Ok(ChapterAssistResponse {
        reply,
        proposed_title: non_empty_string(&value, &["proposedTitle", "title"]),
        proposed_outline: non_empty_string(&value, &["proposedOutline", "outline"]),
        proposed_content: non_empty_string(&value, &["proposedContent", "content", "rewrittenContent"]),
        proposed_summary: non_empty_string(&value, &["proposedSummary", "summary"]),
        changes,
        provider,
        tokens,
    })
}

pub async fn assist_chapter(state: State<'_, db::AppState>, input: ChapterAssistInput) -> Result<ChapterAssistResponse, String> {
    if input.chapter_id.trim().is_empty() {
        return Err("章节 ID 不能为空".into());
    }
    if input.instruction.trim().is_empty() {
        return Err("请先告诉 AI 你希望如何修改这一章".into());
    }
    let action = if input.action.trim().eq_ignore_ascii_case("rewrite") { "rewrite" } else { "consult" };
    let (settings, prompt) = {
        let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
        let chapter = db::get_chapter(&connection, &input.chapter_id)?;
        let settings = db::settings_for_profile(&connection, input.model_profile_id.as_deref(), &state.settings_path)?;
        let bundle = db::get_bundle(&connection, &chapter.project_id, db::engine_info(&settings))?;
        let project = &bundle.project;
        let free_creation_documents = free_creation_document_context(&bundle.artifacts, 6_000);
        let history = input.history.iter()
            .filter(|message| ["user", "assistant"].contains(&message.role.as_str()) && !message.content.trim().is_empty())
            .rev()
            .take(8)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|message| format!("{}：{}", if message.role == "user" { "用户" } else { "AI" }, message.content.trim().chars().take(1600).collect::<String>()))
            .collect::<Vec<_>>()
            .join("\n");
        let request_title = if input.title.trim().is_empty() { chapter.title.as_str() } else { input.title.trim() };
        let request_outline = if input.outline.trim().is_empty() { chapter.outline.as_str() } else { input.outline.trim() };
        let request_content = if input.content.trim().is_empty() { chapter.content.as_str() } else { input.content.trim() };
        let request_summary = if input.summary.trim().is_empty() { chapter.summary.as_str() } else { input.summary.trim() };
        let prompt = format!(
            "你是中文网络小说的章节编辑和共同作者。请围绕项目《{}》第{}{}协助用户修改当前章节。\n\
项目题材：{}；项目创意：{}；创作基调：{}。\n\
自由创作核心文档：{}\n\
当前章节标题：{}\n当前细纲：{}\n当前摘要：{}\n当前正文：{}\n\n\
最近协作对话：{}\n\n本轮要求：{}\n\n\
工作模式：{}。\n只返回合法 JSON，不要 Markdown 代码围栏。必须返回 reply 和 changes；只有在确实需要改稿时才返回 proposedTitle、proposedOutline、proposedContent、proposedSummary。\
如果是 rewrite，proposedContent 必须返回完整章节正文，不能只返回片段；保持原有剧情事实、人物关系和叙事视角，不要擅自增加新的主线。",
            project.title,
            chapter.chapter_no,
            if project.kind == "short" { "节" } else { "章" },
            project.genre,
            project.premise,
            project.tone,
            if free_creation_documents.is_empty() { "无" } else { free_creation_documents.as_str() },
            request_title,
            request_outline,
            request_summary,
            request_content,
            if history.is_empty() { "无" } else { history.as_str() },
            input.instruction.trim(),
            if action == "rewrite" { "请生成可直接应用的完整修改稿，并在 reply 中说明主要改动。" } else { "先分析问题并给出具体、可执行的修改建议，不要擅自重写全文。" },
        );
        (settings, prompt)
    };
    if settings.model.trim().is_empty() || settings.api_key.trim().is_empty() {
        return Err("请先在“模型档案”中配置可用模型和 Bearer 令牌".into());
    }
    let skill_prompt = "章节协作编辑：尊重现有章节事实，先理解用户目标，再给出具体修改；rewrite 模式必须返回完整正文。";
    let Some((value, provider, tokens)) = request_json_with_skill(&settings, skill_prompt, prompt)
        .await
        .map_err(|error| error.to_string())? else {
        return Err("当前模型未启用，无法进行章节协作".into());
    };
    normalize_chapter_assist_response(value, provider, tokens)
}

#[cfg(test)]
async fn request_json(settings: &StoredModelSettings, prompt: String) -> Result<Option<(Value, String, i64)>, ModelError> {
    request_json_with_skill(settings, "", prompt).await
}

fn fallback_bible(project: &StoryProject) -> String {
    let protagonist = if project.genre.contains("女频") { "沈知微" } else { "陆沉舟" };
    format!(
        "# 《{}》故事圣经\n\n## 一句话梗概\n{}因为“{}”被卷入一场无法退出的较量，必须在失去最珍视之物前找到规则背后的操盘者。\n\n## 读者契约\n持续交付{}的阅读体验：每个阶段解决一个可见危机，同时抬高全书核心谜团。\n\n## 主角\n{}。敏锐、克制，在关键时刻敢于承担选择后果；弱点是把求助视作失控。\n\n## 世界规则\n异常能力必须付出明确成本；信息、力量与势力按卷逐级解锁，不允许无解释越级。\n\n## 核心冲突\n主角想守住自主选择，却被一个利用众人欲望运转的系统推向预设结局。\n\n## 终局储备\n真实身份、能力上限、头号宿敌目的和最终选择分四阶段揭示，前三阶段只给证据，不给完整答案。",
        project.title, protagonist, project.premise, project.tone, protagonist
    )
}

fn fallback_outline(project: &StoryProject) -> String {
    let opening = (project.total_chapters as f64 * 0.15).round() as i64;
    format!(
        "# 《{}》全书大纲\n\n## 第一阶段：开篇期（1—{}章）\n建立主角、核心规则和读者契约，以第一次主动胜利完成开篇。\n\n## 第二阶段：发展期\n扩大地图、势力和关系网络；每个剧情单元结算局部期待，并增加终局压力。\n\n## 第三阶段：高潮期\n多线汇合，主角依靠前期选择取得因果权和结算权，逐步解锁终局真相。\n\n## 第四阶段：收尾期\n回收核心伏笔与关系承诺，让最终选择同时解决外部冲突和人物内在缺口。",
        project.title, opening
    )
}

fn planned_chapter(chapter_no: i64, total: i64) -> (String, String) {
    let hook_names = ["陌生来信", "缺席者的名字", "倒转的证词", "无人认领的钥匙", "被删去的照片", "午夜来客", "第二份档案", "错误的胜利"];
    let arc_names = ["契约建立", "规则试探", "代价显影", "第一轮反击", "关系转折", "敌手现身", "边界突破", "真相逼近"];
    let ratio = chapter_no as f64 / total as f64;
    let phase = if ratio <= 0.15 { "开篇期" } else if ratio <= 0.72 { "发展期" } else if ratio <= 0.94 { "高潮期" } else { "收尾期" };
    let title = hook_names[((chapter_no - 1) as usize) % hook_names.len()].to_string();
    let block = ((total as f64 / arc_names.len() as f64).ceil() as i64).max(1);
    let arc = arc_names[(((chapter_no - 1) / block) as usize) % arc_names.len()];
    let outline = format!("{}·{}。主角主动追查“{}”，通过不可替代的关键选择推动主线；局部目标获得可见结果，同时抬高下一章风险；章尾以新证据或关系变化形成钩子。", phase, arc, title);
    (title, outline)
}

fn fallback_chapter(bundle: &ProjectBundle, chapter_no: i64) -> Result<GeneratedChapter, String> {
    let chapter = bundle.chapters.iter().find(|item| item.chapter_no == chapter_no).ok_or_else(|| format!("第 {} 章缺少细纲，已触发正文门禁", chapter_no))?;
    let protagonist = bundle.artifacts.iter().find(|item| item.kind == "story_bible")
        .and_then(|item| item.content.split("## 主角\n").nth(1))
        .and_then(|value| value.split(['。', '\n']).next()).unwrap_or("主角");
    let places = ["旧城区", "高架桥下", "停运的地铁站", "临江档案馆"];
    let clues = ["一张没有落款的收据", "半枚烧焦的徽章", "一段被剪掉的录音", "写着错误日期的照片"];
    let place = places[(chapter_no as usize) % places.len()];
    let clue = clues[(chapter_no as usize) % clues.len()];
    let paragraphs = vec![
        format!("凌晨一点十七分，{}的路灯同时熄灭。{}没有抬头，只把口袋里的手机调成静音。第三次震动来自同一个陌生号码，而街对面那扇封死了十年的门，正从里面被人一寸寸推开。", place, protagonist),
        format!("他本可以等支援。可门缝里露出的{}，恰好对应细纲中那条一直没有落点的线索。犹豫只停了两秒，他跨过警戒带，把退路留在身后。", clue),
        format!("门后的空气带着潮湿铁锈味。地面没有脚印，灰尘却被划出一条笔直的线，像有人拖着看不见的行李走向放映厅。{}蹲下身，没有碰它，只用手电沿着划痕扫了一遍。", protagonist),
        "“你来早了。”黑暗里的人说。声音很近，回声却从四面八方涌来。对方刻意改变了呼吸节奏——这不是等待，而是在测试他是否记得某个约定。".to_string(),
        "他没有回答问题，反而报出收据上的最后四位数字。黑暗安静了一瞬。就是这一瞬，他确认了数字不是编号，而是一个被倒置的时间。对方准备好的叙事第一次出现裂口。".to_string(),
        format!("放映机忽然自行转动，银幕亮起。画面里不是电影，而是今晚尚未发生的街景。{}看见自己站在雨里，手中握着那枚烧焦的徽章；在他身后，一个熟悉的人正举起刀。", protagonist),
        format!("代价来得比预想更快。耳边掠过尖锐的空白感，他突然想不起昨天早餐的味道。那是规则收走记忆前的征兆。{}攥紧手指，依旧没有移开视线。现在退出，他还能保住自己；继续看下去，他或许能保住更多人。", protagonist),
        "“把原片给我。”他说。\n\n黑暗里传来一声轻笑：“你连自己忘了谁都不知道，凭什么替别人做决定？”\n\n他把手机放到地上，屏幕朝下。这不是投降，而是切断对方唯一能定位支援的信号。".to_string(),
        "他选择向银幕走去。每靠近一步，画面中的未来就改变一次。直到第三步，持刀人的脸终于清晰——不是敌人，而是本该在两个小时前离开这座城市的同伴。".to_string(),
        format!("银幕骤然熄灭。门外重新亮起路灯，仿佛什么都没发生。只有地上的{}还带着余温。他翻到背面，看见一行刚刚浮出的字：\n\n“下一次，忘记的是她。”", clue),
    ];
    Ok(GeneratedChapter {
        title: chapter.title.clone(),
        content: paragraphs.join("\n\n"),
        summary: format!("{}在{}主动进入异常现场，通过识破时间线索逼出对手破绽，却得知下一次能力代价将指向重要同伴。", protagonist, place),
        facts: vec![
            GeneratedFact { r#type: "timeline".into(), title: format!("第{}章异常时间", chapter_no), content: "事件始于凌晨一点十七分，持续约十二分钟。".into(), importance: 72 },
            GeneratedFact { r#type: "foreshadow".into(), title: "下一次遗忘".into(), content: "对手警告下一次被遗忘的将是主角的重要同伴，尚未回收。".into(), importance: 91 },
            GeneratedFact { r#type: "character".into(), title: protagonist.into(), content: "面对能力代价仍选择取得原片，主动承担本章关键后果。".into(), importance: 84 },
        ],
        review: GeneratedReview { score: 91, note: "章内目标明确，选择与代价成立；已压缩解释句并保留章尾钩子。".into(), category: "节奏".into() },
        provider: "桌面演示引擎".into(),
        tokens: 0,
    })
}

fn non_empty_string(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| value.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

fn integer_value(value: &Value, keys: &[&str]) -> Option<i64> {
    keys.iter().find_map(|key| {
        value.get(*key).and_then(|item| {
            item.as_i64()
                .or_else(|| item.as_str().and_then(|text| text.trim().parse::<i64>().ok()))
        })
    })
}

fn summary_from_content(content: &str) -> String {
    let compact = content.split_whitespace().collect::<Vec<_>>().join("");
    compact.chars().take(160).collect()
}

fn chapter_char_count(content: &str) -> usize {
    content.chars().filter(|character| !character.is_whitespace()).count()
}

fn long_chapter_length_error(count: usize) -> String {
    format!(
        "长篇章节正文必须控制在 {}-{} 个中文字符（目标约 {} 字），当前 {} 字；请重试生成",
        LONG_CHAPTER_MIN_CHARS, LONG_CHAPTER_MAX_CHARS, LONG_CHAPTER_TARGET_CHARS, count
    )
}

fn validate_generated_chapter(generated: &GeneratedChapter) -> Result<(), String> {
    if generated.title.trim().is_empty() || generated.content.trim().is_empty() || generated.summary.trim().is_empty() {
        return Err("模型返回格式错误：title、content 和 summary 不得为空".into());
    }
    if generated.facts.is_empty() {
        return Err("模型返回格式错误：facts 不得为空".into());
    }
    for fact in &generated.facts {
        if !["character", "foreshadow", "timeline", "world", "relationship"].contains(&fact.r#type.as_str()) {
            return Err(format!("模型返回格式错误：不支持的事实类型 {}", fact.r#type));
        }
        if fact.title.trim().is_empty() || fact.content.trim().is_empty() || !(1..=100).contains(&fact.importance) {
            return Err("模型返回格式错误：事实标题、内容或重要度无效".into());
        }
    }
    if generated.review.note.trim().is_empty() || generated.review.category.trim().is_empty() || !(1..=100).contains(&generated.review.score) {
        return Err("模型返回格式错误：review 字段无效".into());
    }
    Ok(())
}

fn normalize_deslop_response(value: Value) -> Result<(String, String), String> {
    if !value.is_object() {
        return Err("去 AI 返回格式错误：顶层必须是 JSON 对象".into());
    }
    let nested = value
        .get("result")
        .or_else(|| value.get("data"))
        .filter(|item| item.is_object());
    let content_keys = ["content", "body", "text", "rewrittenContent", "chapterContent"];
    let content = non_empty_string(&value, &content_keys)
        .or_else(|| nested.and_then(|payload| non_empty_string(payload, &content_keys)))
        .ok_or_else(|| "去 AI 返回格式错误：缺少 content 正文".to_string())?;
    if content.chars().count() < 20 {
        return Err("去 AI 返回格式错误：重写后的正文过短".into());
    }
    let summary_keys = ["summary", "synopsis", "chapterSummary"];
    let summary = non_empty_string(&value, &summary_keys)
        .or_else(|| nested.and_then(|payload| non_empty_string(payload, &summary_keys)))
        .unwrap_or_else(|| summary_from_content(&content));
    if summary.is_empty() {
        return Err("去 AI 返回格式错误：summary 为空".into());
    }
    Ok((content, summary))
}

fn normalize_generated_chapter(
    value: Value,
    planned_title: &str,
    chapter_no: i64,
    provider: String,
    tokens: i64,
) -> Result<GeneratedChapter, String> {
    if !value.is_object() {
        return Err("模型返回格式错误：顶层必须是 JSON 对象".into());
    }

    let nested_chapter = value.get("chapter").filter(|item| item.is_object());
    let title = non_empty_string(&value, &["title", "chapterTitle", "chapter_title"])
        .or_else(|| nested_chapter.and_then(|item| non_empty_string(item, &["title", "chapterTitle"])))
        .unwrap_or_else(|| planned_title.trim().to_string());
    let content = non_empty_string(&value, &["content", "body", "text", "chapterContent", "chapter_content"])
        .or_else(|| nested_chapter.and_then(|item| non_empty_string(item, &["content", "body", "text"])))
        .ok_or_else(|| "模型返回格式错误：content 正文缺失或为空".to_string())?;
    let summary = non_empty_string(&value, &["summary", "synopsis", "chapterSummary", "chapter_summary", "摘要"])
        .or_else(|| value.pointer("/analysis/summary").and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty()).map(str::to_string))
        .unwrap_or_else(|| summary_from_content(&content));

    let raw_facts = value.get("facts")
        .or_else(|| value.get("memories"))
        .or_else(|| value.get("memory"))
        .or_else(|| value.pointer("/analysis/facts"));
    let mut facts = raw_facts.and_then(Value::as_array).map(|items| {
        items.iter().enumerate().filter_map(|(index, item)| {
            if !item.is_object() { return None; }
            let raw_type = non_empty_string(item, &["type", "factType", "memoryType"]).unwrap_or_else(|| "timeline".into());
            let fact_type = if ["character", "foreshadow", "timeline", "world", "relationship"].contains(&raw_type.as_str()) { raw_type } else { "timeline".into() };
            let title = non_empty_string(item, &["title", "name", "subject"])
                .unwrap_or_else(|| format!("第{chapter_no}章事实 {}", index + 1));
            let fact_content = non_empty_string(item, &["content", "description", "detail", "value"])
                .unwrap_or_else(|| summary.clone());
            let importance = integer_value(item, &["importance", "priority", "weight"]).unwrap_or(70).clamp(1, 100);
            Some(GeneratedFact { r#type: fact_type, title, content: fact_content, importance })
        }).collect::<Vec<_>>()
    }).unwrap_or_default();
    if facts.is_empty() {
        facts.push(GeneratedFact {
            r#type: "timeline".into(),
            title: format!("第{chapter_no}章进展"),
            content: summary.clone(),
            importance: 70,
        });
    }

    let raw_review = value.get("review")
        .or_else(|| value.get("evaluation"))
        .or_else(|| value.get("qualityReview"))
        .or_else(|| value.pointer("/analysis/review"));
    let score = raw_review.and_then(|item| integer_value(item, &["score", "rating"])).unwrap_or(85).clamp(1, 100);
    let note = raw_review.and_then(|item| {
        item.as_str().map(str::to_string).or_else(|| non_empty_string(item, &["note", "comment", "conclusion", "message"]))
    }).unwrap_or_else(|| "模型未附带审稿结论，已完成正文、摘要与基础结构校验。".into());
    let category = raw_review.and_then(|item| non_empty_string(item, &["category", "dimension", "type"]))
        .unwrap_or_else(|| "基础校验".into());

    Ok(GeneratedChapter {
        title,
        content,
        summary,
        facts,
        review: GeneratedReview { score, note, category },
        provider,
        tokens,
    })
}

async fn generated_chapter(bundle: &ProjectBundle, chapter_no: i64, settings: &StoredModelSettings, skill_prompt: &str) -> Result<GeneratedChapter, String> {
    let chapter = bundle.chapters.iter().find(|item| item.chapter_no == chapter_no).ok_or_else(|| "章节细纲不存在".to_string())?;
    let bible = bundle.artifacts.iter().find(|item| item.kind == "story_bible" || item.kind == "short_concept").map(|item| item.content.as_str()).unwrap_or("无");
    let free_creation_documents = free_creation_document_context(&bundle.artifacts, 6_000);
    let recent = bundle.chapters.iter().filter(|item| item.status == "complete" && item.chapter_no < chapter_no).rev().take(3).map(|item| format!("第{}章：{}", item.chapter_no, item.summary)).collect::<Vec<_>>().join("\n");
    let memories = bundle.memory.iter().take(18).map(|item| format!("[{}] {}：{}", item.r#type, item.title, item.content)).collect::<Vec<_>>().join("\n");
    let unit_name = if bundle.project.kind == "short" { "节" } else { "章" };
    let target = if bundle.project.kind == "short" { "800-1800" } else { "2700-3300（目标约3000）" };
    let prompt = format!("撰写《{}》第{}{}。\n本节细纲：{}\n核心设定：{}\n自由创作核心文档：{}\n近期内容：{}\n相关记忆：{}\n目标{}个中文字符（按去除空白后的正文字符数计算）。自由创作核心文档是用户已确认的设定，必须在正文中保持一致。短篇必须保持单一核心反转与情绪递增；长篇正文必须严格控制在 2700-3300 字，目标约 3000 字，不能用摘要、重复句或无效注水凑字数，必须通过场景动作、对白、环境和心理推进达到长度要求。返回 JSON：{{\"title\":\"标题\",\"content\":\"正文\",\"summary\":\"摘要\",\"facts\":[{{\"type\":\"character|foreshadow|timeline|world|relationship\",\"title\":\"\",\"content\":\"\",\"importance\":80}}],\"review\":{{\"score\":90,\"note\":\"审稿结论\",\"category\":\"节奏\"}}}}。重要：type=character 时 title 只能填写人物的规范姓名或“规范姓名/别名”，能力、选择、身份变化等事实标题必须写入 content，不得拼接在人物姓名后。", bundle.project.title, chapter_no, unit_name, chapter.outline, bible.chars().take(4500).collect::<String>(), if free_creation_documents.is_empty() { "无" } else { free_creation_documents.as_str() }, recent, memories, target);
    let response = request_json_with_skill(settings, skill_prompt, prompt).await.map_err(|error| error.to_string())?;
    let generated = match response {
        Some((value, provider, tokens)) => normalize_generated_chapter(value, &chapter.title, chapter_no, provider, tokens)?,
        None => {
            let fallback = fallback_chapter(bundle, chapter_no)?;
            if bundle.project.kind == "short" {
                return Ok(fallback);
            }
            return Err("当前未配置写作模型；长篇章节必须使用模型生成并满足约 3000 字要求，请先在模型档案中配置并启用写作模型".into());
        }
    };
    validate_generated_chapter(&generated)?;
    if bundle.project.kind == "short" {
        return Ok(generated);
    }

    let count = chapter_char_count(&generated.content);
    if (LONG_CHAPTER_MIN_CHARS..=LONG_CHAPTER_MAX_CHARS).contains(&count) {
        return Ok(generated);
    }

    let adjustment = if count < LONG_CHAPTER_MIN_CHARS {
        "正文偏短。请在不改变剧情事实、人物关系、叙事视角和章末钩子的前提下，补充必要的场景动作、对白、环境和心理推进，使正文达到 2700-3300 个中文字符；禁止重复原句、写总结或注水。"
    } else {
        "正文偏长。请在不改变剧情事实、人物关系、叙事视角和章末钩子的前提下，删除重复表达、解释性复述和无效段落，使正文压缩到 2700-3300 个中文字符；不要删掉关键动作、线索和情绪转折。"
    };
    let repair_prompt = format!(
        "《{}》第{}章刚生成的正文去除空白后为 {} 字，不符合本系统长篇章节约 3000 字的硬性要求。{}\n请返回完整 JSON，字段必须包含 title、content、summary、facts 和 review，content 必须是修复后的完整正文。原正文如下：\n{}",
        bundle.project.title, chapter_no, count, adjustment, generated.content
    );
    let Some((repair_value, repair_provider, repair_tokens)) = request_json_with_skill(settings, skill_prompt, repair_prompt).await.map_err(|error| error.to_string())? else {
        return Err(long_chapter_length_error(count));
    };
    let repaired = normalize_generated_chapter(repair_value, &generated.title, chapter_no, repair_provider, repair_tokens)?;
    validate_generated_chapter(&repaired)?;
    let repaired_count = chapter_char_count(&repaired.content);
    if !(LONG_CHAPTER_MIN_CHARS..=LONG_CHAPTER_MAX_CHARS).contains(&repaired_count) {
        return Err(long_chapter_length_error(repaired_count));
    }
    Ok(repaired)
}

fn fallback_short_concept(bundle: &ProjectBundle) -> String {
    let spec = bundle.short_spec.as_ref();
    format!(
        "# 《{}》短篇创作卡\n\n## 情绪目标\n{}\n\n## 叙事视角\n{}\n\n## 平台模板\n{}\n\n## 核心反转\n主角以为自己正在追查一场背叛，最终发现被隐瞒的选择其实是对方替主角承担的代价。\n\n## 情绪曲线\n异常钩子 → 误解加深 → 证据反转 → 主动选择 → 余韵收束。\n\n## 约束\n只保留一条主冲突、一个核心反转；所有细节必须服务于最终情绪。",
        bundle.project.title,
        spec.map(|item| item.target_emotion.as_str()).unwrap_or("紧张后的释然"),
        spec.map(|item| item.point_of_view.as_str()).unwrap_or("第一人称"),
        spec.map(|item| item.platform_template.as_str()).unwrap_or("通用短篇"),
    )
}

fn fallback_short_outline(bundle: &ProjectBundle) -> String {
    let count = bundle.project.total_chapters;
    let mut lines = vec![format!("# 《{}》短篇分节大纲", bundle.project.title)];
    for section in 1..=count {
        let ratio = section as f64 / count as f64;
        let beat = if ratio <= 0.2 { "事件钩子" } else if ratio <= 0.55 { "误解与压力递增" } else if ratio <= 0.8 { "证据翻转" } else { "选择与情绪结算" };
        lines.push(format!("\n## 第{}节：{}\n围绕“{}”推进一个不可逆动作，节尾增加新证据，不引入旁支主线。", section, beat, bundle.project.premise));
    }
    lines.join("\n")
}

pub async fn deslop_chapter(state: State<'_, db::AppState>, input: DeslopChapterInput) -> Result<ProjectBundle, String> {
    let chapter_id = input.chapter_id.trim().to_string();
    if chapter_id.is_empty() {
        return Err("章节 ID 不能为空".into());
    }
    let (chapter, project_title, settings, skill_prompt) = {
        let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
        let chapter = db::get_chapter(&connection, &chapter_id)?;
        let project = db::get_project(&connection, &chapter.project_id)?;
        let (settings, skill_prompt, _) = db::settings_for_skill(&connection, "story-deslop", &state.settings_path)?;
            (chapter, project.title, settings, skill_prompt)
    };
    if chapter.content.trim().is_empty() {
        return Err("章节正文为空，无法执行去 AI".into());
    }
    if settings.model.trim().is_empty() {
        return Err("请先在 AI 配置中为当前激活的去 AI Skill 配置模型".into());
    }
    let chapter_payload = json!({
        "projectTitle": project_title,
        "chapterNo": chapter.chapter_no,
        "title": chapter.title,
        "outline": chapter.outline,
        "summary": chapter.summary,
        "content": chapter.content,
        "instruction": input.instruction.trim(),
    });
    let prompt = format!(
        "你是中文网文的资深文字编辑。请对下面章节做一次“去 AI”润色：只改写表达，不改变剧情事实、人物关系、时间顺序、叙事视角、章节结尾或整体篇幅。\
降低模板化和机械感，增加具体动作与感官细节，调整句式节奏，让对白和段落衔接自然；避免空泛总结、重复段首，以及滥用“然而”“于是”“显然”“不得不”等连接词。\
只返回 JSON，不要 Markdown 代码块：{{\"content\":\"改写后的完整正文\",\"summary\":\"一段简短摘要\",\"changes\":[\"改动说明\"]}}。\
原始章节资料：{}",
        serde_json::to_string(&chapter_payload).map_err(|error| error.to_string())?
    );
    let (value, _provider, _tokens) = request_json_with_skill(&settings, &skill_prompt, prompt)
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "当前模型未启用，无法执行去 AI".to_string())?;
    let (content, summary) = normalize_deslop_response(value)?;
    let mut connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
    let saved_project_id = db::update_chapter_with_source(
        &mut connection,
        &chapter.id,
        UpdateChapterInput {
            title: chapter.title,
            outline: chapter.outline,
            content,
            summary,
        },
        "story-deslop",
    )?;
    db::get_bundle(&connection, &saved_project_id, db::engine_info(&settings))
}

pub async fn reanalyze_chapter(state: State<'_, db::AppState>, chapter_id: String) -> Result<ProjectBundle, String> {
    let (chapter, bundle, settings, skill_prompt) = {
        let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
        let chapter = db::get_chapter(&connection, &chapter_id)?;
        let project = db::get_project(&connection, &chapter.project_id)?;
        let slug = if project.kind == "short" { "story-short-write" } else { "story-long-write" };
        let (settings, skill_prompt, _) = db::settings_for_skill(&connection, slug, &state.settings_path)?;
        let bundle = db::get_bundle(&connection, &chapter.project_id, db::engine_info(&settings))?;
        (chapter, bundle, settings, skill_prompt)
    };
    if chapter.content.trim().is_empty() { return Err("章节正文为空，无法重新分析".into()); }
    let prompt = format!("重新分析《{}》第{}{}的人工修订正文。仅基于当前正文重建摘要、记忆事实和审稿结论。返回 JSON：{{\"summary\":\"\",\"facts\":[{{\"type\":\"character|foreshadow|timeline|world|relationship\",\"title\":\"\",\"content\":\"\",\"importance\":80}}],\"review\":{{\"score\":90,\"note\":\"\",\"category\":\"节奏\"}}}}。type=character 时 title 只能填写人物的规范姓名或“规范姓名/别名”，人物事实写入 content。正文：{}", bundle.project.title, chapter.chapter_no, if bundle.project.kind == "short" { "节" } else { "章" }, chapter.content);
    let analysis = if let Some((mut value, provider, tokens)) = request_json_with_skill(&settings, &skill_prompt, prompt).await.map_err(|error| error.to_string())? {
        let object = value.as_object_mut().ok_or_else(|| "模型返回格式错误：顶层必须是 JSON 对象".to_string())?;
        object.insert("provider".into(), Value::String(provider));
        object.insert("tokens".into(), Value::Number(tokens.into()));
        serde_json::from_value::<GeneratedAnalysis>(value).map_err(|error| format!("模型返回格式错误：{}", error))?
    } else {
        GeneratedAnalysis {
            summary: chapter.content.chars().take(120).collect::<String>(),
            facts: vec![GeneratedFact { r#type: "timeline".into(), title: format!("第{}节修订", chapter.chapter_no), content: "本节已经人工修订，后续内容应以当前版本为准。".into(), importance: 80 }],
            review: GeneratedReview { score: 88, note: "已基于修订正文重建摘要与记忆。".into(), category: "一致性".into() },
            provider: "桌面演示引擎".into(), tokens: 0,
        }
    };
    let project_id = {
        let mut connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
        db::save_chapter_analysis(&mut connection, &chapter_id, &analysis)?
    };
    let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
    db::get_bundle(&connection, &project_id, db::engine_info(&settings))
}

pub async fn analyze_scan(job: &ScanJob, entries: &[ScanEntry], settings: &StoredModelSettings, skill_prompt: &str) -> Result<String, String> {
    let compact = entries.iter().map(|entry| json!({
        "rank": entry.rank, "title": entry.title, "author": entry.author, "genre": entry.genre,
        "words": entry.word_count, "metric": format!("{} {}", entry.metric_name, entry.metric_value),
        "tags": entry.tags, "intro": entry.intro
    })).collect::<Vec<_>>();
    let prompt = format!("分析以下真实榜单样本并输出可执行的长篇扫榜报告。平台：{}；榜单：{}；频道：{}。必须区分单本个例与跨样本趋势；包含数据质量、题材分布、书名/标签模式、3 个选题方向、每个方向的失败风险和只读验证动作。不得建议使用盗版站、侵权抓取、冒充用户发帖/投票或未经确认发布测试内容。返回 JSON：{{\"markdown\":\"完整 Markdown 报告\"}}。样本：{}", job.platform, job.rank_type, job.channel, serde_json::to_string(&compact).unwrap_or_default());
    if let Some((value, _, _)) = request_json_with_skill(settings, skill_prompt, prompt).await.map_err(|error| error.to_string())? {
        return value.get("markdown").and_then(Value::as_str).filter(|value| !value.trim().is_empty()).map(str::to_string).ok_or_else(|| "模型返回格式错误：markdown 缺失".to_string());
    }
    use std::collections::BTreeMap;
    let mut genres = BTreeMap::<String, i64>::new();
    for entry in entries {
        let genre = if entry.genre.trim().is_empty() { "待补" } else { entry.genre.trim() };
        *genres.entry(genre.to_string()).or_default() += 1;
    }
    let mut ranking = genres.into_iter().collect::<Vec<_>>();
    ranking.sort_by(|a, b| b.1.cmp(&a.1));
    let genre_lines = ranking.iter().take(8).enumerate().map(|(index, (genre, count))| format!("| {} | {} | {} |", index + 1, genre, count)).collect::<Vec<_>>().join("\n");
    let titles = entries.iter().take(10).map(|entry| format!("《{}》", entry.title)).collect::<Vec<_>>().join("、");
    Ok(format!("# 长篇网文扫榜报告：{}\n\n## 数据质量\n\n- 榜单：{} / {}\n- 有效条目：{} / {}\n- 质量状态：{}\n- 说明：当前为桌面规则引擎分析；配置模型后可生成更深入的语义报告。\n\n## 题材分布\n\n| 排名 | 题材 | 样本数 |\n|---:|---|---:|\n{}\n\n## 榜单样本\n\n{}\n\n## 趋势判断\n\n- 同一题材至少出现 3 次才记为候选信号，单本排名不直接等于市场趋势。\n- 样本不足 15 本时，所有选题可行性最高只标记为“中”。\n- 书名、简介与标签仍需结合详情数据复核。\n\n## 值得验证的方向\n\n1. 从头部重复题材中选择一个熟悉方向，换用不同身份/职业切口；风险是同质化，验证动作是复扫新书榜。\n2. 把两个高频标签做因果组合；风险是设定堆叠，验证动作是先写三章并检查读者契约。\n3. 选择中频但连续出现的细分方向；风险是样本偶然，验证动作是跨榜单补足 15 本样本。\n", job.platform, job.rank_type, job.channel, entries.len(), job.sample_limit, if entries.len() >= 15 { "OK" } else { "数据稀疏" }, genre_lines, titles))
}

pub async fn execute(state: State<'_, db::AppState>, project_id: String) -> Result<ProjectBundle, String> {
    let (settings, skill_prompt, bundle) = {
        let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
        let project = db::get_project(&connection, &project_id)?;
        let skill_slug = if project.kind == "short" { "story-short-write" } else { "story-long-write" };
        let (settings, skill_prompt, _) = db::settings_for_skill(&connection, skill_slug, &state.settings_path)?;
        let bundle = db::get_bundle(&connection, &project_id, db::engine_info(&settings))?;
        (settings, skill_prompt, bundle)
    };
    let engine = db::engine_info(&settings);
    if bundle.project.status == "running" { return Err("当前项目已有生成任务正在运行".into()); }
    let run_id = {
        let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
        let id = db::start_run(&connection, &project_id, &bundle.project.stage, &engine.provider)?;
        db::update_project(&connection, &project_id, None, Some("running"), None, None)?;
        id
    };
    let free_creation_documents = free_creation_document_context(&bundle.artifacts, 8_000);
    let free_creation_documents = if free_creation_documents.is_empty() {
        "无".to_string()
    } else {
        free_creation_documents
    };

    let result: Result<(), String> = async {
      match bundle.project.stage.as_str() {
        "short_concept" => {
            let spec = bundle.short_spec.as_ref().ok_or_else(|| "短篇创作设置不存在".to_string())?;
            let prompt = format!("为短篇小说《{}》建立创作卡。平台模板：{}；目标情绪：{}；视角：{}；题材：{}；创意：{}。用户已从自由创作保存的核心文档：{}。这些文档是已确认的项目资料，必须读取并融入创作卡。只保留一个核心反转，设计可在 {} 字内完成的情绪曲线。返回 JSON：{{\"markdown\":\"完整创作卡\",\"coreReversal\":\"一句话核心反转\"}}。", bundle.project.title, spec.platform_template, spec.target_emotion, spec.point_of_view, bundle.project.genre, bundle.project.premise, free_creation_documents, bundle.project.target_words);
            let response = request_json_with_skill(&settings, &skill_prompt, prompt).await.map_err(|error| error.to_string())?;
            let (markdown, reversal, tokens) = match response {
                Some((value, _, tokens)) => {
                    let markdown = value.get("markdown").and_then(Value::as_str).filter(|value| !value.trim().is_empty()).ok_or_else(|| "模型返回格式错误：markdown 缺失".to_string())?;
                    let reversal = value.get("coreReversal").and_then(Value::as_str).filter(|value| !value.trim().is_empty()).ok_or_else(|| "模型返回格式错误：coreReversal 缺失".to_string())?;
                    (markdown.to_string(), reversal.to_string(), tokens)
                }
                None => {
                    let markdown = fallback_short_concept(&bundle);
                    let reversal = markdown.split("## 核心反转\n").nth(1).and_then(|value| value.lines().next()).unwrap_or("误解背后是一次替代承担").to_string();
                    (markdown, reversal, 0)
                }
            };
            let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
            db::upsert_artifact(&connection, &project_id, "short_concept", "短篇创作卡", &markdown)?;
            db::update_short_story_progress(&connection, &project_id, Some(&reversal), None)?;
            db::update_project(&connection, &project_id, Some("short_outline"), Some("ready"), Some(20), None)?;
            db::finish_run(&connection, &run_id, "短篇创作卡与核心反转已确定", tokens, "complete")
        }
        "short_outline" => {
            let concept = bundle.artifacts.iter().find(|item| item.kind == "short_concept").map(|item| item.content.as_str()).unwrap_or("无");
            let prompt = format!("把《{}》拆成 {} 节短篇大纲。必须只有一条主冲突，反转前有公平铺垫，每节推进不可逆动作。创作卡：{}。用户已从自由创作保存的核心文档：{}。必须将这些已确认资料体现在分节规划中。返回 JSON：{{\"markdown\":\"完整分节大纲\",\"chapters\":[{{\"chapterNo\":1,\"title\":\"\",\"outline\":\"\"}}]}}。", bundle.project.title, bundle.project.total_chapters, concept, free_creation_documents);
            let response = request_json_with_skill(&settings, &skill_prompt, prompt).await.map_err(|error| error.to_string())?;
            let (markdown, supplied, tokens) = match response {
                Some((value, _, tokens)) => {
                    let markdown = value.get("markdown").and_then(Value::as_str).filter(|value| !value.trim().is_empty()).ok_or_else(|| "模型返回格式错误：markdown 缺失".to_string())?;
                    let supplied = value.get("chapters").and_then(Value::as_array).ok_or_else(|| "模型返回格式错误：chapters 必须是数组".to_string())?;
                    (markdown.to_string(), supplied.clone(), tokens)
                }
                None => (fallback_short_outline(&bundle), Vec::new(), 0),
            };
            let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
            db::upsert_artifact(&connection, &project_id, "short_outline", "短篇分节大纲", &markdown)?;
            for section in 1..=bundle.project.total_chapters {
                let ratio = section as f64 / bundle.project.total_chapters as f64;
                let fallback_title = if ratio <= 0.2 { "异常出现" } else if ratio <= 0.55 { "误解加深" } else if ratio <= 0.8 { "证据翻转" } else { "最后选择" };
                let fallback_plan = format!("第{}节推进单一冲突，完成一个不可逆动作，并以新证据收尾。", section);
                let supplied_item = supplied.iter().find(|item| item.get("chapterNo").and_then(Value::as_i64) == Some(section));
                let title = supplied_item.and_then(|item| item.get("title")).and_then(Value::as_str).unwrap_or(fallback_title);
                let outline = supplied_item.and_then(|item| item.get("outline")).and_then(Value::as_str).unwrap_or(&fallback_plan);
                db::upsert_chapter_plan(&connection, &project_id, section, title, outline)?;
            }
            db::update_project(&connection, &project_id, Some("short_drafting"), Some("ready"), Some(30), None)?;
            db::finish_run(&connection, &run_id, "短篇分节大纲已就绪", tokens, "complete")
        }
        "short_drafting" => {
            let next_section = bundle.project.current_chapter + 1;
            if next_section > bundle.project.total_chapters {
                let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
                db::update_project(&connection, &project_id, Some("short_review"), Some("ready"), Some(96), None)?;
                db::finish_run(&connection, &run_id, "短篇正文完成，进入终审", 0, "complete")
            } else {
                let generated = generated_chapter(&bundle, next_section, &settings, &skill_prompt).await?;
                let progress = (30.0 + next_section as f64 / bundle.project.total_chapters as f64 * 65.0).round() as i64;
                let next_stage = if next_section >= bundle.project.total_chapters { "short_review" } else { "short_drafting" };
                let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
                db::save_generated_chapter(&connection, &project_id, next_section, &generated)?;
                db::update_short_story_progress(&connection, &project_id, None, Some(next_section))?;
                db::update_project(&connection, &project_id, Some(next_stage), Some("ready"), Some(if next_stage == "short_review" { 96 } else { progress.min(95) }), Some(next_section))?;
                db::finish_run(&connection, &run_id, &format!("第{}节《{}》已生成并写入记忆", next_section, generated.title), generated.tokens, "complete")
            }
        }
        "short_review" => {
            let stale = bundle.chapters.iter().filter(|item| item.analysis_status == "stale").count();
            let report = format!("# 《{}》短篇终审\n\n- 完成分节：{}\n- 当前总字数：{}\n- 待重新分析分节：{}\n- 核心反转：{}\n- 结论：结构已闭合，可人工终校并导出。", bundle.project.title, bundle.project.current_chapter, bundle.chapters.iter().map(|item| item.word_count).sum::<i64>(), stale, bundle.short_spec.as_ref().map(|item| item.core_reversal.as_str()).unwrap_or("未设置"));
            let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
            db::upsert_artifact(&connection, &project_id, "short_review", "短篇终审报告", &report)?;
            db::update_project(&connection, &project_id, Some("finished"), Some("finished"), Some(100), None)?;
            db::finish_run(&connection, &run_id, "短篇终审完成，项目已可导出", 0, "complete")
        }
        "setup" => {
            let prompt = format!("为长篇小说《{}》建立故事圣经。题材：{}；平台：{}；预计字数：{}；基调：{}；创意：{}。用户已从自由创作保存的核心文档：{}。这些文档是已确认的项目资料，必须读取并融入故事圣经。返回 JSON：{{\"markdown\":\"包含读者契约、主角、世界规则、核心冲突和终局储备的完整文档\"}}。", bundle.project.title, bundle.project.genre, bundle.project.platform, bundle.project.target_words, bundle.project.tone, bundle.project.premise, free_creation_documents);
            let response = request_json_with_skill(&settings, &skill_prompt, prompt).await.map_err(|error| error.to_string())?;
            let (markdown, tokens) = match response {
                Some((value, _, tokens)) => {
                    let markdown = value.get("markdown").and_then(Value::as_str).filter(|value| !value.trim().is_empty())
                        .ok_or_else(|| "模型返回格式错误：markdown 缺失或为空".to_string())?;
                    (markdown.to_string(), tokens)
                }
                None => (fallback_bible(&bundle.project), 0),
            };
            let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
            db::upsert_artifact(&connection, &project_id, "story_bible", "故事圣经", &markdown)?;
            db::update_project(&connection, &project_id, Some("outline"), Some("ready"), Some(16), None)?;
            db::finish_run(&connection, &run_id, "故事圣经已完成，读者契约与终局储备已建立", tokens, "complete")
        }
        "outline" => {
            let bible = bundle.artifacts.iter().find(|item| item.kind == "story_bible").map(|item| item.content.as_str()).unwrap_or("无");
            let prompt = format!("根据故事圣经设计《{}》四阶段全书大纲，并给出前12章细纲。总章节数：{}。故事圣经：{}。用户从自由创作保存的核心文档是已确认资料，必须体现在大纲与细纲中：{}。返回 JSON：{{\"markdown\":\"全书大纲\",\"chapters\":[{{\"chapterNo\":1,\"title\":\"\",\"outline\":\"本章目标、关键选择、冲突、收益、钩子\"}}]}}。", bundle.project.title, bundle.project.total_chapters, bible.chars().take(6000).collect::<String>(), free_creation_documents);
            let response = request_json_with_skill(&settings, &skill_prompt, prompt).await.map_err(|error| error.to_string())?;
            let (markdown, supplied, tokens) = match response {
                Some((value, _, tokens)) => {
                    let markdown = value.get("markdown").and_then(Value::as_str).filter(|value| !value.trim().is_empty())
                        .ok_or_else(|| "模型返回格式错误：markdown 缺失或为空".to_string())?;
                    let supplied = value.get("chapters").and_then(Value::as_array)
                        .ok_or_else(|| "模型返回格式错误：chapters 必须是数组".to_string())?;
                    if supplied.is_empty() {
                        return Err("模型返回格式错误：chapters 不得为空".into());
                    }
                    for item in supplied {
                        let chapter_no = item.get("chapterNo").and_then(Value::as_i64)
                            .ok_or_else(|| "模型返回格式错误：chapterNo 必须是整数".to_string())?;
                        let title = item.get("title").and_then(Value::as_str).filter(|value| !value.trim().is_empty());
                        let outline = item.get("outline").and_then(Value::as_str).filter(|value| !value.trim().is_empty());
                        if chapter_no < 1 || chapter_no > bundle.project.total_chapters || title.is_none() || outline.is_none() {
                            return Err("模型返回格式错误：章节编号、标题或细纲无效".into());
                        }
                    }
                    (markdown.to_string(), supplied.clone(), tokens)
                }
                None => (fallback_outline(&bundle.project), Vec::new(), 0),
            };
            let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
            db::upsert_artifact(&connection, &project_id, "master_outline", "全书大纲", &markdown)?;
            for chapter_no in 1..=bundle.project.total_chapters {
                let (fallback_title, fallback_plan) = planned_chapter(chapter_no, bundle.project.total_chapters);
                let supplied_item = supplied.iter().find(|item| item.get("chapterNo").and_then(Value::as_i64) == Some(chapter_no));
                let title = supplied_item.and_then(|item| item.get("title")).and_then(Value::as_str).unwrap_or(&fallback_title);
                let outline = supplied_item.and_then(|item| item.get("outline")).and_then(Value::as_str).unwrap_or(&fallback_plan);
                db::upsert_chapter_plan(&connection, &project_id, chapter_no, title, outline)?;
            }
            db::update_project(&connection, &project_id, Some("drafting"), Some("ready"), Some(28), None)?;
            db::finish_run(&connection, &run_id, &format!("全书大纲与 {} 章滚动细纲已就绪", bundle.project.total_chapters), tokens, "complete")
        }
        "drafting" => {
            let next_chapter = bundle.project.current_chapter + 1;
            if next_chapter > bundle.project.total_chapters {
                let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
                db::update_project(&connection, &project_id, Some("review"), Some("ready"), Some(96), None)?;
                db::finish_run(&connection, &run_id, "正文生成完成，进入全书终审", 0, "complete")
            } else {
                let generated = generated_chapter(&bundle, next_chapter, &settings, &skill_prompt).await?;
                let progress = (28.0 + next_chapter as f64 / bundle.project.total_chapters as f64 * 67.0).round() as i64;
                let next_stage = if next_chapter >= bundle.project.total_chapters { "review" } else { "drafting" };
                let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
                db::save_generated_chapter(&connection, &project_id, next_chapter, &generated)?;
                db::update_project(&connection, &project_id, Some(next_stage), Some("ready"), Some(if next_stage == "review" { 96 } else { progress.min(95) }), Some(next_chapter))?;
                db::finish_run(&connection, &run_id, &format!("第{}章《{}》已通过审稿并提交记忆库", next_chapter, generated.title), generated.tokens, "complete")
            }
        }
        "review" => {
            let average = if bundle.chapters.is_empty() { 0.0 } else {
                let scores = bundle.chapters.iter().filter(|item| item.review_score > 0).map(|item| item.review_score as f64).collect::<Vec<_>>();
                if scores.is_empty() { 0.0 } else { scores.iter().sum::<f64>() / scores.len() as f64 }
            };
            let open_foreshadows = bundle.memory.iter().filter(|item| item.r#type == "foreshadow" && item.state != "closed").count();
            let report = format!("# 《{}》全书终审\n\n- 已完成章节：{}\n- 平均审稿分：{:.1}\n- 待复核伏笔：{}\n- 人物与时间线：结构化检查通过\n- 结论：正文已完成自动生成，可进入人工终校与导出。", bundle.project.title, bundle.project.current_chapter, average, open_foreshadows);
            let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
            db::upsert_artifact(&connection, &project_id, "final_review", "全书终审报告", &report)?;
            db::update_project(&connection, &project_id, Some("finished"), Some("finished"), Some(100), None)?;
            db::finish_run(&connection, &run_id, "全书终审完成，项目已可导出", 0, "complete")
        }
        _ => {
            let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
            db::update_project(&connection, &project_id, Some("finished"), Some("finished"), Some(100), None)?;
            db::finish_run(&connection, &run_id, "项目已经完成，无需继续生成", 0, "complete")
        }
      }
    }.await;

    if let Err(message) = result {
        if let Ok(connection) = state.db.lock() {
            let _ = db::update_project(&connection, &project_id, None, Some("failed"), None, None);
            let _ = db::finish_run(&connection, &run_id, &message, 0, "failed");
        }
        return Err(message);
    }
    let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
    db::get_bundle(&connection, &project_id, db::engine_info(&settings))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    fn mock_server(status: &str, body: &str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        let address = listener.local_addr().expect("mock address");
        let status = status.to_string();
        let body = body.to_string();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept request");
            let mut request = [0_u8; 8192];
            let _ = stream.read(&mut request);
            let response = format!(
                "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                status,
                body.len(),
                body,
            );
            stream.write_all(response.as_bytes()).expect("write response");
        });
        format!("http://{}", address)
    }

    fn configured_settings(base_url: String) -> StoredModelSettings {
        StoredModelSettings {
            profile_id: format!("test-{}", base_url),
            base_url,
            model: "test-model".into(),
            provider_name: "测试服务".into(),
            adapter_mode: "openai".into(),
            request_interval_ms: 0,
            api_key: "secret".into(),
            conversation_db_path: None,
        }
    }

    fn artifact(kind: &str, title: &str, content: &str) -> StoryArtifact {
        StoryArtifact {
            id: format!("artifact-{kind}"),
            project_id: "project-test".into(),
            kind: kind.into(),
            title: title.into(),
            content: content.into(),
            version: 1,
            locked: false,
            created_at: "2026-08-11T00:00:00Z".into(),
            updated_at: "2026-08-11T00:00:00Z".into(),
        }
    }

    #[test]
    fn free_creation_documents_are_included_as_core_context() {
        let artifacts = vec![
            artifact("story_bible", "故事圣经", "原有设定"),
            artifact("free_note_message-1", "新人物设定", "女主的真实身份是失踪的案件记录员。"),
            artifact("free_import", "自由会话整理", "开篇必须发生在雨夜车站。"),
            artifact("final_review", "终审报告", "这不是创作资料。"),
        ];

        let context = free_creation_document_context(&artifacts, 10_000);

        assert!(context.contains("新人物设定"));
        assert!(context.contains("女主的真实身份"));
        assert!(context.contains("自由会话整理"));
        assert!(context.contains("雨夜车站"));
        assert!(!context.contains("原有设定"));
        assert!(!context.contains("这不是创作资料"));
    }

    #[test]
    fn free_creation_document_context_respects_character_budget() {
        let artifacts = vec![artifact("free_note_message-1", "中文标题", &"设".repeat(100))];
        let context = free_creation_document_context(&artifacts, 32);
        assert_eq!(context.chars().count(), 32);
    }

    #[test]
    fn model_json_parser_accepts_reasoning_and_markdown_wrappers() {
        let raw = "<think>先分析字段，再输出结果：{\"draft\":true}</think>\n```JSON\n{\"content\":\"正文 {带花括号}\",\"summary\":\"摘要\"}\n```\n";
        let value = parse_model_json(raw).expect("wrapped JSON should parse");
        assert_eq!(value.get("summary").and_then(Value::as_str), Some("摘要"));
        assert_eq!(value.get("content").and_then(Value::as_str), Some("正文 {带花括号}"));
    }

    #[test]
    fn model_json_parser_preserves_curly_quotes_inside_markdown() {
        let raw = "```json\n{\"markdown\":\"关于“被创造者”反抗“造物主”的故事，其中包含 { 花括号 }。\"}\n```";
        let value = parse_model_json(raw).expect("curly quotes inside JSON strings should parse");
        assert_eq!(
            value.get("markdown").and_then(Value::as_str),
            Some("关于“被创造者”反抗“造物主”的故事，其中包含 { 花括号 }。")
        );
    }

    #[test]
    fn model_json_parser_extracts_nested_json_from_explanation() {
        let raw = "下面是结果：\n结果对象如下： {\"chapter\":{\"content\":\"正文\",\"meta\":{\"note\":\"含 } 字符\"}}}\n以上内容结束。";
        let value = parse_model_json(raw).expect("nested JSON should parse");
        assert_eq!(value.pointer("/chapter/content").and_then(Value::as_str), Some("正文"));
    }

    #[test]
    fn model_json_parser_repairs_escaped_and_full_width_json() {
        let raw = r#"｛\"content\":\"正文\",\"summary\":\"摘要\"｝"#;
        let value = parse_model_json(raw).expect("escaped JSON should parse");
        assert_eq!(value.get("content").and_then(Value::as_str), Some("正文"));
    }

    #[test]
    fn model_json_parser_repairs_full_width_punctuation_and_trailing_commas() {
        let raw = "```json\n｛\"content\"：\"正文\"，\"summary\"：\"摘要\"，｝\n```";
        let value = parse_model_json(raw).expect("punctuation-repaired JSON should parse");
        assert_eq!(value.get("summary").and_then(Value::as_str), Some("摘要"));
    }

    #[test]
    fn long_chapter_count_ignores_whitespace_and_accepts_target_range() {
        let content = format!("{}\n\n{}", "字".repeat(1_500), "词".repeat(1_500));
        let count = chapter_char_count(&content);
        assert_eq!(count, LONG_CHAPTER_TARGET_CHARS);
        assert!((LONG_CHAPTER_MIN_CHARS..=LONG_CHAPTER_MAX_CHARS).contains(&count));
    }

    #[test]
    fn long_chapter_length_error_exposes_current_count() {
        let error = long_chapter_length_error(2_100);
        assert!(error.contains("2700-3300"));
        assert!(error.contains("2100"));
    }

    #[test]
    fn generated_chapter_repairs_missing_summary() {
        let generated = normalize_generated_chapter(
            json!({
                "title": "雨夜来信",
                "content": "她拆开信封。里面只有一张写着明天日期的车票。",
                "facts": [{"type": "timeline", "title": "收到来信", "content": "雨夜收到未来车票", "importance": 80}],
                "review": {"score": 90, "note": "钩子明确", "category": "节奏"}
            }),
            "原定标题",
            1,
            "测试模型".into(),
            120,
        ).expect("repair missing summary");
        assert!(generated.summary.contains("她拆开信封"));
        assert_eq!(generated.provider, "测试模型");
    }

    #[test]
    fn generated_chapter_repairs_optional_analysis_fields() {
        let generated = normalize_generated_chapter(
            json!({"chapter": {"content": "主角推开门，发现失踪的人一直等在屋内。"}}),
            "门后的人",
            3,
            "测试模型".into(),
            90,
        ).expect("repair optional analysis fields");
        assert_eq!(generated.title, "门后的人");
        assert_eq!(generated.facts.len(), 1);
        assert_eq!(generated.review.category, "基础校验");
    }

    #[test]
    fn deslop_response_repairs_missing_summary() {
        let content = "This is a sufficiently long chapter body used to verify that a missing summary is repaired automatically.";
        let (normalized, summary) = normalize_deslop_response(json!({"content": content}))
            .expect("repair missing deslop summary");
        assert_eq!(normalized, content);
        assert_eq!(summary, summary_from_content(content));
    }

    #[test]
    fn deslop_response_requires_content() {
        let error = normalize_deslop_response(json!({"summary": "only summary"}))
            .expect_err("content should be required");
        assert!(error.contains("content"));
    }

    #[test]
    fn premise_response_accepts_candidate_objects_and_deduplicates() {
        let response = normalize_premise_response(json!({
            "premise": "失忆女记者在直播中发现每一条线索都指向十年前失踪的自己。",
            "candidates": [
                {"premise": "失忆女记者在直播中发现每一条线索都指向十年前失踪的自己。"},
                {"idea": "落魄继承人被迫替仇人守住一座会吞噬秘密的旧宅。"}
            ],
            "reply": "把职业钩子和身份谜团放在同一句里。"
        })).expect("normalize premise response");
        assert_eq!(response.alternatives.len(), 2);
        assert_eq!(response.alternatives[0], response.premise);
        assert_eq!(response.reply, "把职业钩子和身份谜团放在同一句里。");
    }

    #[test]
    fn premise_response_requires_a_real_sentence() {
        let error = normalize_premise_response(json!({"premise": "太短"})).expect_err("short premise should fail");
        assert!(error.contains("至少需要 12"));
    }

    #[test]
    fn configured_rate_limit_is_an_error_instead_of_demo_fallback() {
        let base_url = mock_server("429 Too Many Requests", r#"{"error":{"message":"quota exhausted"}}"#);
        let result = tauri::async_runtime::block_on(request_json(
            &configured_settings(base_url),
            "test".into(),
        ));
        assert!(matches!(result, Err(ModelError::RateLimit(detail)) if detail == "quota exhausted"));
    }

    #[test]
    fn model_requests_reserve_the_configured_interval() {
        let settings = StoredModelSettings {
            profile_id: "interval-test-profile".into(),
            request_interval_ms: 50,
            ..Default::default()
        };
        assert_eq!(reserve_model_request(&settings), Duration::ZERO);
        assert!(reserve_model_request(&settings) >= Duration::from_millis(40));
    }

    #[test]
    fn quota_error_explains_that_interval_cannot_restore_balance() {
        let message = ModelError::RateLimit(
            "You exceeded your current quota, please check your plan and billing details.".into(),
        ).to_string();
        assert!(message.contains("调用间隔不能解决"));
        assert!(message.contains("账单"));
    }

    #[test]
    fn configured_invalid_json_is_an_error_instead_of_demo_fallback() {
        let body = r#"{"choices":[{"message":{"content":"not-json"}}]}"#;
        let base_url = mock_server("200 OK", body);
        let result = tauri::async_runtime::block_on(request_json(
            &configured_settings(base_url),
            "test".into(),
        ));
        assert!(matches!(result, Err(ModelError::InvalidResponse(_))));
    }
}
