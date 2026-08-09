use crate::{
    db::{self, AppState},
    models::{BrowserSessionStatus, WebLoginStatus},
    zhipu_web,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use tauri::State;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_tungstenite::{tungstenite::Message, WebSocketStream};

pub const CDP_PORT: u16 = 9223;
const WEB_LOGIN_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const TOKEN_CONFIRM_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const CAPTURE_STATE_TTL: Duration = Duration::from_secs(30);
const MAX_CAPTURE_REQUESTS: usize = 256;
const MAX_REDIRECT_HOPS: usize = 16;
const WEB_LOGIN_PROFILE_ROOT: &str = "web-login-profiles-v2";
const LEGACY_WEB_LOGIN_PROFILE_ROOT: &str = "web-login-profiles";
const WEB_LOGIN_ADAPTERS: [&str; 2] = ["deepseek_web", "zhipu_web"];

#[derive(Clone, Copy)]
struct ProviderLoginConfig {
    adapter: &'static str,
    login_url: &'static str,
    capture_url: &'static str,
}

#[derive(Clone)]
struct DevToolsEndpoint {
    port: u16,
    browser_path: String,
}

struct LoginBrowser {
    endpoint: DevToolsEndpoint,
    active_port_file: PathBuf,
    child: Child,
}

#[derive(Default)]
struct WebLoginRuntime {
    generation: u64,
    profile_id: String,
    provider: String,
    status: String,
    message: String,
    profile_path: String,
    token: Option<String>,
    browser: Option<LoginBrowser>,
}

static WEB_LOGIN: OnceLock<Arc<Mutex<WebLoginRuntime>>> = OnceLock::new();
static WEB_LOGIN_START_BUSY: AtomicBool = AtomicBool::new(false);

struct WebLoginStartGuard;

impl Drop for WebLoginStartGuard {
    fn drop(&mut self) {
        WEB_LOGIN_START_BUSY.store(false, Ordering::Release);
    }
}

fn web_login_runtime() -> &'static Arc<Mutex<WebLoginRuntime>> {
    WEB_LOGIN.get_or_init(|| Arc::new(Mutex::new(WebLoginRuntime::default())))
}

async fn lock_web_login_start() -> WebLoginStartGuard {
    loop {
        if WEB_LOGIN_START_BUSY
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
        {
            return WebLoginStartGuard;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

fn web_login_status(runtime: &WebLoginRuntime) -> WebLoginStatus {
    let token_preview = runtime.token.as_ref().map(|token| {
        let tail = token
            .chars()
            .rev()
            .take(4)
            .collect::<String>()
            .chars()
            .rev()
            .collect::<String>();
        format!("••••{tail}")
    });
    WebLoginStatus {
        profile_id: runtime.profile_id.clone(),
        provider: runtime.provider.clone(),
        status: if runtime.status.is_empty() {
            "idle".into()
        } else {
            runtime.status.clone()
        },
        message: if runtime.message.is_empty() {
            "尚未开始网页登录".into()
        } else {
            runtime.message.clone()
        },
        profile_path: runtime.profile_path.clone(),
        token_ready: runtime.token.is_some(),
        token_preview,
    }
}

fn provider_login_config(adapter: &str) -> Result<ProviderLoginConfig, String> {
    match adapter {
        "deepseek_web" => Ok(ProviderLoginConfig {
            adapter: "deepseek_web",
            login_url: "https://chat.deepseek.com/",
            capture_url: "https://chat.deepseek.com/api/v0/chat/completion",
        }),
        "zhipu_web" => Ok(ProviderLoginConfig {
            adapter: "zhipu_web",
            login_url: "https://chatglm.cn/main/alltoolsdetail?lang=zh",
            capture_url: "https://chatglm.cn/chatglm/backend-api/assistant/stream",
        }),
        _ => Err("仅支持 DeepSeek 网页反代或智谱清言网页反代登录".into()),
    }
}

fn chrome_candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        paths.push(PathBuf::from(local).join("Google/Chrome/Application/chrome.exe"));
    }
    if let Ok(program_files) = std::env::var("PROGRAMFILES") {
        paths.push(PathBuf::from(program_files).join("Google/Chrome/Application/chrome.exe"));
    }
    if let Ok(program_files_x86) = std::env::var("PROGRAMFILES(X86)") {
        paths.push(PathBuf::from(program_files_x86).join("Google/Chrome/Application/chrome.exe"));
    }
    paths
}

fn chrome_path() -> Option<PathBuf> {
    chrome_candidates().into_iter().find(|path| path.exists())
}

async fn version_info() -> Option<Value> {
    version_info_at(CDP_PORT).await
}

async fn version_info_at(port: u16) -> Option<Value> {
    reqwest::Client::builder()
        .timeout(Duration::from_millis(900))
        .build()
        .ok()?
        .get(format!("http://127.0.0.1:{port}/json/version"))
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()
}

pub async fn status_for(app_data_dir: &Path) -> BrowserSessionStatus {
    let profile = app_data_dir.join("browser-profile");
    let chrome = chrome_path();
    let running = version_info().await.is_some();
    BrowserSessionStatus {
        status: if running {
            "running"
        } else if chrome.is_some() {
            "stopped"
        } else {
            "unavailable"
        }
        .into(),
        chrome_path: chrome
            .map(|path| path.to_string_lossy().to_string())
            .unwrap_or_default(),
        profile_path: profile.to_string_lossy().to_string(),
        port: CDP_PORT as i64,
        message: if running {
            "独立扫榜浏览器已连接"
        } else if chrome_path().is_some() {
            "独立扫榜浏览器尚未启动"
        } else {
            "未检测到 Google Chrome"
        }
        .into(),
    }
}

#[tauri::command]
pub async fn get_browser_status(
    state: State<'_, AppState>,
) -> Result<BrowserSessionStatus, String> {
    Ok(status_for(&state.app_data_dir).await)
}

#[tauri::command]
pub async fn launch_scan_browser(
    state: State<'_, AppState>,
) -> Result<BrowserSessionStatus, String> {
    ensure_browser(&state.app_data_dir).await
}

pub async fn ensure_browser(app_data_dir: &Path) -> Result<BrowserSessionStatus, String> {
    if version_info().await.is_none() {
        let chrome =
            chrome_path().ok_or_else(|| "未找到 Google Chrome，请先安装 Chrome".to_string())?;
        let profile = app_data_dir.join("browser-profile");
        std::fs::create_dir_all(&profile)
            .map_err(|error| format!("创建浏览器档案失败：{}", error))?;
        Command::new(chrome)
            .args([
                format!("--remote-debugging-port={}", CDP_PORT),
                format!("--user-data-dir={}", profile.to_string_lossy()),
                "--no-first-run".into(),
                "--no-default-browser-check".into(),
                "--remote-debugging-address=127.0.0.1".into(),
                "about:blank".into(),
            ])
            .spawn()
            .map_err(|error| format!("启动 Chrome 失败：{}", error))?;
        for _ in 0..30 {
            if version_info().await.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
    let status = status_for(app_data_dir).await;
    if status.status != "running" {
        return Err("Chrome 已启动，但 CDP 端口尚未就绪".into());
    }
    Ok(status)
}

async fn cdp_command<S>(
    stream: &mut WebSocketStream<S>,
    id: i64,
    method: &str,
    params: Value,
) -> Result<Value, String>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    stream
        .send(Message::Text(
            json!({"id":id,"method":method,"params":params})
                .to_string()
                .into(),
        ))
        .await
        .map_err(|error| error.to_string())?;
    while let Some(message) = stream.next().await {
        let message = message.map_err(|error| error.to_string())?;
        let Message::Text(text) = message else {
            continue;
        };
        let value: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
        if value.get("id").and_then(Value::as_i64) == Some(id) {
            if let Some(error) = value.get("error") {
                return Err(format!("CDP 命令失败：{}", error));
            }
            return Ok(value.get("result").cloned().unwrap_or(Value::Null));
        }
    }
    Err("CDP 连接提前关闭".into())
}

async fn target_websocket(url: &str) -> Result<String, String> {
    let endpoint = format!(
        "http://127.0.0.1:{}/json/new?{}",
        CDP_PORT,
        urlencoding::encode(url)
    );
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|error| error.to_string())?;
    if let Ok(response) = client.put(endpoint).send().await {
        if let Ok(value) = response.json::<Value>().await {
            if let Some(socket) = value.get("webSocketDebuggerUrl").and_then(Value::as_str) {
                return Ok(socket.to_string());
            }
        }
    }
    let targets: Value = client
        .get(format!("http://127.0.0.1:{}/json/list", CDP_PORT))
        .send()
        .await
        .map_err(|error| format!("无法连接扫榜浏览器：{}", error))?
        .json()
        .await
        .map_err(|error| error.to_string())?;
    targets
        .as_array()
        .and_then(|items| {
            items
                .iter()
                .find(|item| item.get("type").and_then(Value::as_str) == Some("page"))
        })
        .and_then(|item| item.get("webSocketDebuggerUrl"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "扫榜浏览器没有可用页面".to_string())
}

pub async fn evaluate_page(url: &str, expression: &str, wait_ms: u64) -> Result<Value, String> {
    if version_info().await.is_none() {
        return Err("独立扫榜浏览器未启动".into());
    }
    let socket = target_websocket(url).await?;
    let (mut stream, _) = tokio_tungstenite::connect_async(socket)
        .await
        .map_err(|error| format!("连接 Chrome 页面失败：{}", error))?;
    cdp_command(&mut stream, 1, "Page.enable", json!({})).await?;
    cdp_command(&mut stream, 2, "Page.navigate", json!({"url":url})).await?;
    tokio::time::sleep(Duration::from_millis(wait_ms)).await;
    cdp_command(
        &mut stream,
        3,
        "Runtime.evaluate",
        json!({"expression":"window.scrollTo(0, document.body.scrollHeight)","returnByValue":true}),
    )
    .await?;
    tokio::time::sleep(Duration::from_millis(900)).await;
    let mut value = Value::Null;
    for attempt in 0..4 {
        let result = cdp_command(
            &mut stream,
            4 + attempt,
            "Runtime.evaluate",
            json!({"expression":expression,"returnByValue":true,"awaitPromise":true}),
        )
        .await?;
        if let Some(exception) = result.get("exceptionDetails") {
            let detail = exception
                .pointer("/exception/description")
                .and_then(Value::as_str)
                .or_else(|| exception.get("text").and_then(Value::as_str))
                .unwrap_or("页面脚本执行失败");
            let _ = stream.close(None).await;
            return Err(format!("榜单页面脚本执行失败：{}", detail));
        }
        value = result
            .pointer("/result/value")
            .cloned()
            .unwrap_or(Value::Null);
        let blocked = value
            .get("blocked")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let has_items = value
            .get("items")
            .and_then(Value::as_array)
            .map(|items| !items.is_empty())
            .unwrap_or(false);
        if blocked || has_items {
            break;
        }
        if attempt < 3 {
            tokio::time::sleep(Duration::from_millis(1_800)).await;
            cdp_command(
                &mut stream,
                20 + attempt,
                "Runtime.evaluate",
                json!({"expression":"window.scrollTo(0, document.body.scrollHeight)","returnByValue":true}),
            ).await?;
        }
    }
    let _ = stream.close(None).await;
    Ok(value)
}

async fn login_target_websocket(url: &str, port: u16) -> Result<String, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|error| error.to_string())?;
    let endpoint = format!(
        "http://127.0.0.1:{port}/json/new?{}",
        urlencoding::encode(url)
    );
    if let Ok(response) = client.put(endpoint).send().await {
        if let Ok(target) = response.json::<Value>().await {
            if let Some(socket) = target.get("webSocketDebuggerUrl").and_then(Value::as_str) {
                return Ok(socket.into());
            }
        }
    }
    let targets: Value = client
        .get(format!("http://127.0.0.1:{port}/json/list"))
        .send()
        .await
        .map_err(|error| format!("打开登录页面失败：{error}"))?
        .json()
        .await
        .map_err(|error| error.to_string())?;
    targets
        .as_array()
        .and_then(|items| {
            items
                .iter()
                .find(|item| item.get("type").and_then(Value::as_str) == Some("page"))
        })
        .and_then(|item| item.get("webSocketDebuggerUrl"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "登录浏览器没有可用页面".into())
}

fn read_devtools_endpoint(active_port_file: &Path) -> Option<DevToolsEndpoint> {
    let contents = std::fs::read_to_string(active_port_file).ok()?;
    let mut lines = contents.lines();
    let port = lines.next()?.trim().parse::<u16>().ok()?;
    let browser_path = lines.next()?.trim();
    if port == 0 || !browser_path.starts_with("/devtools/browser/") {
        return None;
    }
    Some(DevToolsEndpoint {
        port,
        browser_path: browser_path.to_string(),
    })
}

async fn login_endpoint_is_open(endpoint: &DevToolsEndpoint) -> bool {
    version_info_at(endpoint.port)
        .await
        .and_then(|version| {
            version
                .get("webSocketDebuggerUrl")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .is_some_and(|socket| socket.ends_with(&endpoint.browser_path))
}

async fn close_browser_endpoint(endpoint: &DevToolsEndpoint) {
    // Never send Browser.close to the long-lived scan endpoint. Login Chrome
    // uses an OS-assigned port, and the path check also guards against reuse.
    if endpoint.port == CDP_PORT {
        return;
    }
    let Some(socket) = version_info_at(endpoint.port)
        .await
        .and_then(|version| {
            version
                .get("webSocketDebuggerUrl")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .filter(|socket| socket.ends_with(&endpoint.browser_path))
    else {
        return;
    };
    let close = async {
        let (mut stream, _) = tokio_tungstenite::connect_async(socket)
            .await
            .map_err(|error| error.to_string())?;
        let _ = cdp_command(&mut stream, 1, "Browser.close", json!({})).await;
        let _ = stream.close(None).await;
        Ok::<(), String>(())
    };
    let _ = tokio::time::timeout(Duration::from_secs(2), close).await;
}

async fn close_login_browser(mut browser: LoginBrowser) {
    close_browser_endpoint(&browser.endpoint).await;
    for _ in 0..10 {
        let process_exited = matches!(browser.child.try_wait(), Ok(Some(_)));
        if process_exited && !login_endpoint_is_open(&browser.endpoint).await {
            let _ = std::fs::remove_file(&browser.active_port_file);
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let _ = browser.child.kill();
    let _ = browser.child.wait();
    if login_endpoint_is_open(&browser.endpoint).await {
        close_browser_endpoint(&browser.endpoint).await;
    }
    let _ = std::fs::remove_file(&browser.active_port_file);
}

fn web_login_profile_path(app_data_dir: &Path, adapter: &str, profile_id: &str) -> PathBuf {
    let profile_hash = format!("{:x}", Sha256::digest(profile_id.as_bytes()));
    app_data_dir
        .join(WEB_LOGIN_PROFILE_ROOT)
        .join(adapter)
        .join(profile_hash)
}

fn legacy_web_login_active_port_files(app_data_dir: &Path) -> [PathBuf; 2] {
    WEB_LOGIN_ADAPTERS.map(|adapter| {
        app_data_dir
            .join(LEGACY_WEB_LOGIN_PROFILE_ROOT)
            .join(adapter)
            .join("DevToolsActivePort")
    })
}

async fn close_stale_login_endpoint(active_port_file: &Path) -> Result<(), String> {
    if !active_port_file.exists() {
        return Ok(());
    }
    let endpoint = read_devtools_endpoint(active_port_file).ok_or_else(|| {
        format!(
            "登录浏览器调试端点文件无效，已拒绝复用其登录状态：{}",
            active_port_file.display()
        )
    })?;
    close_browser_endpoint(&endpoint).await;
    for _ in 0..20 {
        if !login_endpoint_is_open(&endpoint).await {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    if login_endpoint_is_open(&endpoint).await {
        return Err("无法关闭上一次遗留的登录浏览器调试端点".into());
    }
    match std::fs::remove_file(active_port_file) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("清理登录浏览器调试端点文件失败：{error}")),
    }
}

async fn close_legacy_web_login_endpoints(app_data_dir: &Path) -> Result<(), String> {
    for active_port_file in legacy_web_login_active_port_files(app_data_dir) {
        close_stale_login_endpoint(&active_port_file).await?;
    }
    Ok(())
}

fn web_login_generation_is(generation: u64, expected_status: &str) -> bool {
    web_login_runtime()
        .lock()
        .map(|runtime| runtime.generation == generation && runtime.status == expected_status)
        .unwrap_or(false)
}

async fn launch_web_login_browser(
    app_data_dir: &Path,
    config: ProviderLoginConfig,
    profile_id: &str,
    generation: u64,
) -> Result<(String, LoginBrowser), String> {
    let profile = web_login_profile_path(app_data_dir, config.adapter, profile_id);
    std::fs::create_dir_all(&profile).map_err(|error| format!("创建隔离登录档案失败：{error}"))?;
    let active_port_file = profile.join("DevToolsActivePort");
    close_stale_login_endpoint(&active_port_file).await?;
    let chrome =
        chrome_path().ok_or_else(|| "未找到 Google Chrome，请先安装 Chrome".to_string())?;
    let mut child = Command::new(chrome)
        .args([
            "--remote-debugging-port=0".into(),
            format!("--user-data-dir={}", profile.to_string_lossy()),
            "--no-first-run".into(),
            "--no-default-browser-check".into(),
            "--remote-debugging-address=127.0.0.1".into(),
            "about:blank".into(),
        ])
        .spawn()
        .map_err(|error| format!("启动隔离登录 Chrome 失败：{error}"))?;

    let mut discovered_endpoint = None;
    for _ in 0..40 {
        if !web_login_generation_is(generation, "starting") {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(&active_port_file);
            return Err("网页登录已取消".into());
        }
        if let Ok(Some(status)) = child.try_wait() {
            let _ = std::fs::remove_file(&active_port_file);
            return Err(format!("隔离登录 Chrome 提前退出：{status}"));
        }
        if let Some(endpoint) = read_devtools_endpoint(&active_port_file) {
            discovered_endpoint = Some(endpoint.clone());
            if endpoint.port == CDP_PORT {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&active_port_file);
                return Err("登录浏览器随机端口与扫榜端口冲突".into());
            }
            if login_endpoint_is_open(&endpoint).await {
                return Ok((
                    profile.to_string_lossy().to_string(),
                    LoginBrowser {
                        endpoint,
                        active_port_file,
                        child,
                    },
                ));
            }
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    if let Some(endpoint) = discovered_endpoint.as_ref() {
        close_browser_endpoint(endpoint).await;
    }
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_file(&active_port_file);
    Err("隔离登录浏览器未能连接到随机环回 CDP 端点".into())
}

fn allowed_capture_request(provider: &str, method: &str, url: &str) -> bool {
    if !method.eq_ignore_ascii_case("POST") {
        return false;
    }
    provider_login_config(provider)
        .map(|config| {
            url == config.capture_url
                || url
                    .strip_prefix(config.capture_url)
                    .is_some_and(|suffix| suffix.starts_with('?'))
        })
        .unwrap_or(false)
}

fn bearer_from_headers(headers: &serde_json::Map<String, Value>) -> Option<String> {
    headers.iter().find_map(|(key, value)| {
        if !key.eq_ignore_ascii_case("authorization") {
            return None;
        }
        let value = value.as_str()?.trim();
        let mut parts = value.split_whitespace();
        let scheme = parts.next()?;
        let token = parts.next()?;
        if !scheme.eq_ignore_ascii_case("bearer") || parts.next().is_some() {
            return None;
        }
        ((12..=8192).contains(&token.len()) && token.is_ascii()).then(|| token.to_string())
    })
}

#[derive(Default)]
struct CaptureHop {
    allowed: bool,
}

struct CaptureRequestState {
    hops: Vec<CaptureHop>,
    extra_tokens: Vec<Option<String>>,
    final_response_seen: bool,
    invalid: bool,
    last_seen: Instant,
}

impl CaptureRequestState {
    fn new() -> Self {
        Self {
            hops: Vec::new(),
            extra_tokens: Vec::new(),
            final_response_seen: false,
            invalid: false,
            last_seen: Instant::now(),
        }
    }

    fn extra_info_candidate(&self) -> Option<String> {
        if self.invalid
            || !self.final_response_seen
            || self.hops.is_empty()
            || self.hops.len() != self.extra_tokens.len()
        {
            return None;
        }
        let mut candidate = None;
        for (hop, token) in self.hops.iter().zip(&self.extra_tokens) {
            if !hop.allowed {
                continue;
            }
            let Some(token) = token else {
                continue;
            };
            if candidate.is_some() {
                // Multiple token-bearing allowlisted hops are ambiguous. A new
                // user request will provide a fresh requestId, so fail closed.
                return None;
            }
            candidate = Some(token.clone());
        }
        candidate
    }
}

#[derive(Default)]
struct CaptureTracker {
    requests: HashMap<String, CaptureRequestState>,
}

impl CaptureTracker {
    fn observe(&mut self, provider: &str, event: &Value) -> Option<String> {
        self.requests
            .retain(|_, state| state.last_seen.elapsed() < CAPTURE_STATE_TTL);
        let method = event.get("method").and_then(Value::as_str)?;
        let params = event.get("params")?;
        let request_id = params.get("requestId").and_then(Value::as_str)?;
        if request_id.is_empty() {
            return None;
        }
        if !self.requests.contains_key(request_id) && self.requests.len() >= MAX_CAPTURE_REQUESTS {
            // Dropping all correlation data is safer than retaining a partial
            // redirect chain under memory pressure.
            self.requests.clear();
        }

        let mut remove_after_observation = false;
        let candidate = {
            let state = self
                .requests
                .entry(request_id.to_string())
                .or_insert_with(CaptureRequestState::new);
            state.last_seen = Instant::now();
            let direct_token = match method {
                "Network.requestWillBeSent" => {
                    let is_redirect = params
                        .get("redirectResponse")
                        .is_some_and(|value| !value.is_null());
                    if state.final_response_seen
                        || (state.hops.is_empty() && is_redirect)
                        || (!state.hops.is_empty() && !is_redirect)
                        || state.hops.len() >= MAX_REDIRECT_HOPS
                    {
                        state.invalid = true;
                    }
                    let request_method = params
                        .pointer("/request/method")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let url = params
                        .pointer("/request/url")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let allowed = allowed_capture_request(provider, request_method, url);
                    state.hops.push(CaptureHop { allowed });
                    if allowed && !state.invalid {
                        params
                            .pointer("/request/headers")
                            .and_then(Value::as_object)
                            .and_then(bearer_from_headers)
                    } else {
                        None
                    }
                }
                "Network.requestWillBeSentExtraInfo" => {
                    if state.extra_tokens.len() >= MAX_REDIRECT_HOPS {
                        state.invalid = true;
                    } else {
                        state.extra_tokens.push(
                            params
                                .get("headers")
                                .and_then(Value::as_object)
                                .and_then(bearer_from_headers),
                        );
                    }
                    None
                }
                "Network.responseReceived" => {
                    if state.hops.is_empty() || state.final_response_seen {
                        state.invalid = true;
                    }
                    state.final_response_seen = true;
                    None
                }
                "Network.loadingFinished" => {
                    remove_after_observation = true;
                    None
                }
                "Network.loadingFailed" => {
                    state.invalid = true;
                    remove_after_observation = true;
                    None
                }
                _ => return None,
            };
            direct_token.or_else(|| state.extra_info_candidate())
        };

        if candidate.is_some() || remove_after_observation {
            self.requests.remove(request_id);
        }
        candidate
    }
}

fn set_web_login_error(generation: u64, message: String) -> Option<LoginBrowser> {
    if let Ok(mut runtime) = web_login_runtime().lock() {
        if runtime.generation == generation
            && matches!(runtime.status.as_str(), "starting" | "awaiting_login")
        {
            runtime.token = None;
            runtime.status = "error".into();
            runtime.message = message;
            return runtime.browser.take();
        }
    }
    None
}

fn set_web_login_expired(generation: u64, message: &str) -> Option<LoginBrowser> {
    if let Ok(mut runtime) = web_login_runtime().lock() {
        if runtime.generation == generation && runtime.status == "awaiting_login" {
            runtime.token = None;
            runtime.status = "expired".into();
            runtime.message = message.into();
            return runtime.browser.take();
        }
    }
    None
}

fn expire_web_login_token(generation: u64) -> Option<LoginBrowser> {
    if let Ok(mut runtime) = web_login_runtime().lock() {
        if runtime.generation == generation && runtime.status == "token_ready" {
            runtime.token = None;
            runtime.status = "expired".into();
            runtime.message = "令牌确认已超时并从内存清除，请重新开始网页登录。".into();
            return runtime.browser.take();
        }
    }
    None
}

fn set_web_login_token(generation: u64, token: String) -> bool {
    if let Ok(mut runtime) = web_login_runtime().lock() {
        if runtime.generation == generation && runtime.status == "awaiting_login" {
            runtime.token = Some(token);
            runtime.status = "token_ready".into();
            runtime.message = "已检测到登录令牌。请确认后保存到 Windows 凭据库。".into();
            return true;
        }
    }
    false
}

async fn fail_web_login(generation: u64, message: String) {
    if let Some(browser) = set_web_login_error(generation, message) {
        close_login_browser(browser).await;
    }
}

async fn monitor_web_login(generation: u64, config: ProviderLoginConfig, port: u16) {
    let socket = match login_target_websocket(config.login_url, port).await {
        Ok(value) => value,
        Err(error) => {
            fail_web_login(generation, error).await;
            return;
        }
    };
    let (mut stream, _) = match tokio_tungstenite::connect_async(socket).await {
        Ok(value) => value,
        Err(error) => {
            fail_web_login(generation, format!("连接登录页面失败：{error}")).await;
            return;
        }
    };
    if let Err(error) = cdp_command(
        &mut stream,
        1,
        "Network.enable",
        json!({"maxTotalBufferSize": 0}),
    )
    .await
    {
        let _ = stream.close(None).await;
        fail_web_login(generation, format!("无法启用网页登录监听：{error}")).await;
        return;
    }
    if let Err(error) = cdp_command(
        &mut stream,
        2,
        "Page.navigate",
        json!({"url": config.login_url}),
    )
    .await
    {
        let _ = stream.close(None).await;
        fail_web_login(generation, format!("打开登录页面失败：{error}")).await;
        return;
    }
    let outcome = tokio::time::timeout(WEB_LOGIN_TIMEOUT, async {
        let mut tracker = CaptureTracker::default();
        loop {
            let active = web_login_runtime()
                .lock()
                .map(|runtime| {
                    runtime.generation == generation && runtime.status == "awaiting_login"
                })
                .unwrap_or(false);
            if !active {
                return Ok(false);
            }
            let Some(message) = stream.next().await else {
                return Err("登录页面连接已关闭，请重新开始。".to_string());
            };
            let message = match message {
                Ok(value) => value,
                Err(error) => return Err(format!("登录页面连接中断：{error}")),
            };
            let Message::Text(text) = message else {
                continue;
            };
            let Ok(event) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            if config.adapter == "zhipu_web"
                && event.get("method").and_then(Value::as_str) == Some("Network.requestWillBeSent")
            {
                if let Some(url) = event.pointer("/params/request/url").and_then(Value::as_str) {
                    zhipu_web::set_sign_script_url(url);
                }
            }
            if let Some(token) = tracker.observe(config.adapter, &event) {
                return Ok(set_web_login_token(generation, token));
            }
        }
    })
    .await;
    let _ = stream.close(None).await;
    match outcome {
        Ok(Ok(true)) => {
            tokio::time::sleep(TOKEN_CONFIRM_TIMEOUT).await;
            if let Some(browser) = expire_web_login_token(generation) {
                close_login_browser(browser).await;
            }
        }
        Ok(Ok(false)) => {}
        Ok(Err(error)) => fail_web_login(generation, error).await,
        Err(_) => {
            if let Some(browser) = set_web_login_expired(
                generation,
                "网页登录等待已超时，未保存任何令牌。请重新开始。",
            ) {
                close_login_browser(browser).await;
            }
        }
    }
}

#[tauri::command]
pub async fn start_web_login(
    state: State<'_, AppState>,
    profile_id: String,
) -> Result<WebLoginStatus, String> {
    let adapter = {
        let connection = state
            .db
            .lock()
            .map_err(|_| "本地数据库锁定失败".to_string())?;
        connection
            .query_row(
                "SELECT adapter_mode FROM model_profiles WHERE id=?",
                [&profile_id],
                |row| row.get::<_, String>(0),
            )
            .map_err(|_| "模型档案不存在".to_string())?
    };
    let config = provider_login_config(&adapter)?;
    let _start_guard = lock_web_login_start().await;
    close_legacy_web_login_endpoints(&state.app_data_dir).await?;
    let (generation, previous_browser) = {
        let mut runtime = web_login_runtime()
            .lock()
            .map_err(|_| "网页登录状态不可用".to_string())?;
        runtime.generation = runtime.generation.wrapping_add(1);
        runtime.profile_id = profile_id.clone();
        runtime.provider = config.adapter.into();
        runtime.status = "starting".into();
        runtime.message = "正在启动隔离登录浏览器…".into();
        runtime.profile_path.clear();
        runtime.token = None;
        (runtime.generation, runtime.browser.take())
    };
    if let Some(browser) = previous_browser {
        close_login_browser(browser).await;
    }
    let (profile_path, browser) =
        match launch_web_login_browser(&state.app_data_dir, config, &profile_id, generation).await {
            Ok(value) => value,
            Err(error) => {
                if web_login_generation_is(generation, "starting") {
                    fail_web_login(generation, error.clone()).await;
                    return Err(error);
                }
                return get_web_login_status().await;
            }
        };
    let port = browser.endpoint.port;
    let mut browser = Some(browser);
    let installed = {
        let mut runtime = web_login_runtime()
            .lock()
            .map_err(|_| "网页登录状态不可用".to_string())?;
        if runtime.generation == generation && runtime.status == "starting" {
            runtime.status = "awaiting_login".into();
            runtime.message = "已打开隔离浏览器。请自行登录并完成验证码或多因素验证，然后发送一条测试消息；应用不会读取密码。".into();
            runtime.profile_path = profile_path;
            runtime.browser = browser.take();
            true
        } else {
            false
        }
    };
    if !installed {
        if let Some(browser) = browser {
            close_login_browser(browser).await;
        }
        return get_web_login_status().await;
    }
    tokio::spawn(monitor_web_login(generation, config, port));
    get_web_login_status().await
}

#[tauri::command]
pub async fn get_web_login_status() -> Result<WebLoginStatus, String> {
    let runtime = web_login_runtime()
        .lock()
        .map_err(|_| "网页登录状态不可用".to_string())?;
    Ok(web_login_status(&runtime))
}

#[tauri::command]
pub async fn cancel_web_login() -> Result<WebLoginStatus, String> {
    let (browser, status) = {
        let mut runtime = web_login_runtime()
            .lock()
            .map_err(|_| "网页登录状态不可用".to_string())?;
        runtime.generation = runtime.generation.wrapping_add(1);
        runtime.token = None;
        runtime.status = "cancelled".into();
        runtime.message = "已取消且未保存任何令牌；专用登录浏览器已关闭，登录档案仍保留。".into();
        let browser = runtime.browser.take();
        (browser, web_login_status(&runtime))
    };
    if let Some(browser) = browser {
        close_login_browser(browser).await;
    }
    Ok(status)
}

#[tauri::command]
pub async fn confirm_web_login_token(
    state: State<'_, AppState>,
    profile_id: String,
) -> Result<WebLoginStatus, String> {
    let (generation, adapter, token) = {
        let mut runtime = web_login_runtime()
            .lock()
            .map_err(|_| "网页登录状态不可用".to_string())?;
        if runtime.profile_id != profile_id || runtime.status != "token_ready" {
            return Err("没有等待确认的网页登录令牌".into());
        }
        let token = runtime
            .token
            .clone()
            .ok_or_else(|| "没有可保存的令牌".to_string())?;
        runtime.status = "confirming".into();
        runtime.message = "正在验证网页登录所需信息…".into();
        (runtime.generation, runtime.provider.clone(), token)
    };

    if adapter == "zhipu_web" {
        if let Err(error) = zhipu_web::prepare_sign_secret().await {
            let message = format!("智谱签名密钥准备失败，令牌未保存：{error}");
            let browser = {
                let mut runtime = web_login_runtime()
                    .lock()
                    .map_err(|_| "网页登录状态不可用".to_string())?;
                if runtime.generation == generation && runtime.status == "confirming" {
                    runtime.token = None;
                    runtime.status = "error".into();
                    runtime.message = message.clone();
                    runtime.browser.take()
                } else {
                    None
                }
            };
            if let Some(browser) = browser {
                close_login_browser(browser).await;
            }
            return Err(message);
        }
    }

    let (save_result, browser, status) = {
        let mut runtime = web_login_runtime()
            .lock()
            .map_err(|_| "网页登录状态不可用".to_string())?;
        if runtime.generation != generation
            || runtime.profile_id != profile_id
            || runtime.provider != adapter
            || runtime.status != "confirming"
            || runtime.token.as_deref() != Some(token.as_str())
        {
            return Err("网页登录状态已变更，令牌未保存".into());
        }
        let save_result = state
            .db
            .lock()
            .map_err(|_| "本地数据库锁定失败".to_string())
            .and_then(|connection| {
                db::save_confirmed_web_login_token(&connection, &profile_id, &adapter, &token)
            });
        runtime.token = None;
        match &save_result {
            Ok(()) => {
                runtime.status = "saved".into();
                runtime.message = "令牌已保存到 Windows 凭据库；专用登录浏览器已关闭。".into();
            }
            Err(error) => {
                runtime.status = "error".into();
                runtime.message = format!("令牌保存失败：{error}");
            }
        }
        let browser = runtime.browser.take();
        (save_result, browser, web_login_status(&runtime))
    };
    if let Some(browser) = browser {
        close_login_browser(browser).await;
    }
    save_result?;
    Ok(status)
}

#[cfg(test)]
mod web_login_tests {
    use super::{
        allowed_capture_request, bearer_from_headers, close_legacy_web_login_endpoints,
        legacy_web_login_active_port_files, web_login_profile_path, CaptureTracker,
    };
    use serde_json::{json, Map, Value};
    use std::{fs, path::Path};
    use uuid::Uuid;

    const CAPTURE_URL: &str = "https://chat.deepseek.com/api/v0/chat/completion";

    #[test]
    fn login_profile_paths_are_isolated_by_profile_and_adapter() {
        let app_data = Path::new("app-data");
        let deepseek_a = web_login_profile_path(app_data, "deepseek_web", "profile-a");
        let deepseek_b = web_login_profile_path(app_data, "deepseek_web", "profile-b");
        let zhipu_a = web_login_profile_path(app_data, "zhipu_web", "profile-a");

        assert_ne!(deepseek_a, deepseek_b);
        assert_ne!(deepseek_a, zhipu_a);
        assert_eq!(
            deepseek_a,
            web_login_profile_path(app_data, "deepseek_web", "profile-a")
        );
        assert!(deepseek_a.starts_with(app_data.join("web-login-profiles-v2")));
        assert!(!deepseek_a.to_string_lossy().contains("profile-a"));
        let profile_hash = deepseek_a
            .file_name()
            .and_then(|value| value.to_str())
            .expect("profile hash");
        assert_eq!(profile_hash.len(), 64);
        assert!(profile_hash.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }

    #[test]
    fn legacy_cleanup_covers_both_web_adapters() {
        let app_data = Path::new("app-data");
        assert_eq!(
            legacy_web_login_active_port_files(app_data),
            [
                app_data
                    .join("web-login-profiles")
                    .join("deepseek_web")
                    .join("DevToolsActivePort"),
                app_data
                    .join("web-login-profiles")
                    .join("zhipu_web")
                    .join("DevToolsActivePort"),
            ]
        );
    }

    #[test]
    fn invalid_legacy_endpoint_blocks_new_login_cleanup() {
        let app_data = std::env::temp_dir().join(format!(
            "qinglong-legacy-login-test-{}",
            Uuid::new_v4().simple()
        ));
        let marker = app_data
            .join("web-login-profiles")
            .join("deepseek_web")
            .join("DevToolsActivePort");
        fs::create_dir_all(&marker).expect("create invalid legacy endpoint marker");

        let result = tauri::async_runtime::block_on(close_legacy_web_login_endpoints(&app_data));
        fs::remove_dir_all(&app_data).expect("clean test directory");

        assert!(result.is_err());
    }

    fn request_event(request_id: &str, method: &str, url: &str, redirect: bool) -> Value {
        let mut event = json!({
            "method": "Network.requestWillBeSent",
            "params": {
                "requestId": request_id,
                "request": { "method": method, "url": url, "headers": {} }
            }
        });
        if redirect {
            event["params"]["redirectResponse"] = json!({
                "status": 307,
                "url": "https://example.invalid/redirect"
            });
        }
        event
    }

    fn extra_info_event(request_id: &str, token: &str) -> Value {
        json!({
            "method": "Network.requestWillBeSentExtraInfo",
            "params": {
                "requestId": request_id,
                "headers": { "Authorization": format!("Bearer {token}") }
            }
        })
    }

    fn response_event(request_id: &str) -> Value {
        json!({
            "method": "Network.responseReceived",
            "params": { "requestId": request_id, "response": { "status": 200 } }
        })
    }

    #[test]
    fn capture_allowlist_requires_exact_post_endpoint() {
        assert!(allowed_capture_request(
            "deepseek_web",
            "POST",
            "https://chat.deepseek.com/api/v0/chat/completion"
        ));
        assert!(allowed_capture_request(
            "zhipu_web",
            "post",
            "https://chatglm.cn/chatglm/backend-api/assistant/stream?lang=zh"
        ));
        assert!(!allowed_capture_request(
            "deepseek_web",
            "GET",
            "https://chat.deepseek.com/api/v0/chat/completion"
        ));
        assert!(!allowed_capture_request(
            "deepseek_web",
            "POST",
            "https://chat.deepseek.com/api/v0/users/me"
        ));
        assert!(!allowed_capture_request(
            "deepseek_web",
            "POST",
            "https://chat.deepseek.com.evil.example/api/v0/chat/completion"
        ));
    }

    #[test]
    fn bearer_parser_accepts_only_one_bounded_ascii_token() {
        let mut headers = Map::<String, Value>::new();
        headers.insert("Authorization".into(), json!("bEaReR abcdefghijklmnop"));
        assert_eq!(
            bearer_from_headers(&headers).as_deref(),
            Some("abcdefghijklmnop")
        );
        headers.insert("Authorization".into(), json!("Bearer short"));
        assert!(bearer_from_headers(&headers).is_none());
        headers.insert("Authorization".into(), json!("Bearer valid-token extra"));
        assert!(bearer_from_headers(&headers).is_none());
    }

    #[test]
    fn redirect_hops_pair_delayed_extra_info_in_protocol_order() {
        let mut tracker = CaptureTracker::default();
        let request_id = "redirect-request";
        let wrong = "wrong-bearer-for-first-hop";
        let expected = "correct-bearer-for-allowed-hop";

        // CDP may emit both requestWillBeSent events before either ExtraInfo.
        // The reused requestId must not make the first hop's Bearer eligible.
        assert!(tracker
            .observe(
                "deepseek_web",
                &request_event(
                    request_id,
                    "POST",
                    "https://chat.deepseek.com/api/v0/users/me",
                    false,
                ),
            )
            .is_none());
        assert!(tracker
            .observe(
                "deepseek_web",
                &request_event(request_id, "POST", CAPTURE_URL, true),
            )
            .is_none());
        assert!(tracker
            .observe("deepseek_web", &response_event(request_id))
            .is_none());
        assert!(tracker
            .observe("deepseek_web", &extra_info_event(request_id, wrong))
            .is_none());
        assert_eq!(
            tracker
                .observe("deepseek_web", &extra_info_event(request_id, expected),)
                .as_deref(),
            Some(expected)
        );
    }

    #[test]
    fn redirect_extra_info_can_precede_its_request_event_without_being_lost() {
        let mut tracker = CaptureTracker::default();
        let request_id = "redirect-extra-first";
        let wrong = "first-hop-disallowed-bearer";
        let expected = "redirect-hop-allowed-bearer";

        assert!(tracker
            .observe(
                "deepseek_web",
                &request_event(
                    request_id,
                    "GET",
                    "https://chat.deepseek.com/api/v0/users/me",
                    false,
                ),
            )
            .is_none());
        assert!(tracker
            .observe("deepseek_web", &extra_info_event(request_id, wrong))
            .is_none());
        // ExtraInfo is independently ordered and may lead the corresponding
        // requestWillBeSent for the redirected hop.
        assert!(tracker
            .observe("deepseek_web", &extra_info_event(request_id, expected),)
            .is_none());
        assert!(tracker
            .observe(
                "deepseek_web",
                &request_event(request_id, "POST", CAPTURE_URL, true),
            )
            .is_none());
        assert_eq!(
            tracker
                .observe("deepseek_web", &response_event(request_id))
                .as_deref(),
            Some(expected)
        );
    }

    #[test]
    fn redirect_with_missing_extra_info_fails_closed() {
        let mut tracker = CaptureTracker::default();
        let request_id = "missing-extra";
        let wrong = "bearer-from-disallowed-final-hop";

        assert!(tracker
            .observe(
                "deepseek_web",
                &request_event(request_id, "POST", CAPTURE_URL, false),
            )
            .is_none());
        assert!(tracker
            .observe(
                "deepseek_web",
                &request_event(
                    request_id,
                    "POST",
                    "https://chat.deepseek.com/api/v0/users/me",
                    true,
                ),
            )
            .is_none());
        assert!(tracker
            .observe("deepseek_web", &response_event(request_id))
            .is_none());
        // If the allowed hop omitted ExtraInfo, positional pairing is
        // incomplete. Never treat the later disallowed hop's token as valid.
        assert!(tracker
            .observe("deepseek_web", &extra_info_event(request_id, wrong))
            .is_none());
        assert!(tracker
            .observe(
                "deepseek_web",
                &json!({
                    "method": "Network.loadingFinished",
                    "params": { "requestId": request_id }
                }),
            )
            .is_none());
    }

    #[test]
    fn single_hop_extra_info_may_arrive_before_request_event() {
        let mut tracker = CaptureTracker::default();
        let request_id = "extra-first";
        let expected = "single-hop-bearer-token";

        assert!(tracker
            .observe("deepseek_web", &extra_info_event(request_id, expected),)
            .is_none());
        assert!(tracker
            .observe(
                "deepseek_web",
                &request_event(request_id, "POST", CAPTURE_URL, false),
            )
            .is_none());
        assert_eq!(
            tracker
                .observe("deepseek_web", &response_event(request_id))
                .as_deref(),
            Some(expected)
        );
    }
}
