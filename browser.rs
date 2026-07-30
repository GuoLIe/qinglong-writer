use crate::{db::AppState, models::BrowserSessionStatus};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, process::Command, time::Duration};
use tauri::State;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_tungstenite::{tungstenite::Message, WebSocketStream};

pub const CDP_PORT: u16 = 9223;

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
    reqwest::Client::builder().timeout(Duration::from_millis(900)).build().ok()?
        .get(format!("http://127.0.0.1:{}/json/version", CDP_PORT)).send().await.ok()?.json().await.ok()
}

pub async fn status_for(app_data_dir: &Path) -> BrowserSessionStatus {
    let profile = app_data_dir.join("browser-profile");
    let chrome = chrome_path();
    let running = version_info().await.is_some();
    BrowserSessionStatus {
        status: if running { "running" } else if chrome.is_some() { "stopped" } else { "unavailable" }.into(),
        chrome_path: chrome.map(|path| path.to_string_lossy().to_string()).unwrap_or_default(),
        profile_path: profile.to_string_lossy().to_string(),
        port: CDP_PORT as i64,
        message: if running { "独立扫榜浏览器已连接" } else if chrome_path().is_some() { "独立扫榜浏览器尚未启动" } else { "未检测到 Google Chrome" }.into(),
    }
}

#[tauri::command]
pub async fn get_browser_status(state: State<'_, AppState>) -> Result<BrowserSessionStatus, String> {
    Ok(status_for(&state.app_data_dir).await)
}

#[tauri::command]
pub async fn launch_scan_browser(state: State<'_, AppState>) -> Result<BrowserSessionStatus, String> {
    ensure_browser(&state.app_data_dir).await
}

pub async fn ensure_browser(app_data_dir: &Path) -> Result<BrowserSessionStatus, String> {
    if version_info().await.is_none() {
        let chrome = chrome_path().ok_or_else(|| "未找到 Google Chrome，请先安装 Chrome".to_string())?;
        let profile = app_data_dir.join("browser-profile");
        std::fs::create_dir_all(&profile).map_err(|error| format!("创建浏览器档案失败：{}", error))?;
        Command::new(chrome)
            .args([
                format!("--remote-debugging-port={}", CDP_PORT),
                format!("--user-data-dir={}", profile.to_string_lossy()),
                "--no-first-run".into(),
                "--no-default-browser-check".into(),
                "--remote-allow-origins=*".into(),
                "about:blank".into(),
            ])
            .spawn().map_err(|error| format!("启动 Chrome 失败：{}", error))?;
        for _ in 0..30 {
            if version_info().await.is_some() { break; }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
    let status = status_for(app_data_dir).await;
    if status.status != "running" { return Err("Chrome 已启动，但 CDP 端口尚未就绪".into()); }
    Ok(status)
}

async fn cdp_command<S>(stream: &mut WebSocketStream<S>, id: i64, method: &str, params: Value) -> Result<Value, String>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    stream.send(Message::Text(json!({"id":id,"method":method,"params":params}).to_string().into())).await.map_err(|error| error.to_string())?;
    while let Some(message) = stream.next().await {
        let message = message.map_err(|error| error.to_string())?;
        let Message::Text(text) = message else { continue; };
        let value: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
        if value.get("id").and_then(Value::as_i64) == Some(id) {
            if let Some(error) = value.get("error") { return Err(format!("CDP 命令失败：{}", error)); }
            return Ok(value.get("result").cloned().unwrap_or(Value::Null));
        }
    }
    Err("CDP 连接提前关闭".into())
}

async fn target_websocket(url: &str) -> Result<String, String> {
    let endpoint = format!("http://127.0.0.1:{}/json/new?{}", CDP_PORT, urlencoding::encode(url));
    let client = reqwest::Client::builder().timeout(Duration::from_secs(5)).build().map_err(|error| error.to_string())?;
    if let Ok(response) = client.put(endpoint).send().await {
        if let Ok(value) = response.json::<Value>().await {
            if let Some(socket) = value.get("webSocketDebuggerUrl").and_then(Value::as_str) { return Ok(socket.to_string()); }
        }
    }
    let targets: Value = client.get(format!("http://127.0.0.1:{}/json/list", CDP_PORT)).send().await.map_err(|error| format!("无法连接扫榜浏览器：{}", error))?.json().await.map_err(|error| error.to_string())?;
    targets.as_array().and_then(|items| items.iter().find(|item| item.get("type").and_then(Value::as_str) == Some("page"))).and_then(|item| item.get("webSocketDebuggerUrl")).and_then(Value::as_str).map(str::to_string).ok_or_else(|| "扫榜浏览器没有可用页面".to_string())
}

pub async fn evaluate_page(url: &str, expression: &str, wait_ms: u64) -> Result<Value, String> {
    if version_info().await.is_none() { return Err("独立扫榜浏览器未启动".into()); }
    let socket = target_websocket(url).await?;
    let (mut stream, _) = tokio_tungstenite::connect_async(socket).await.map_err(|error| format!("连接 Chrome 页面失败：{}", error))?;
    cdp_command(&mut stream, 1, "Page.enable", json!({})).await?;
    cdp_command(&mut stream, 2, "Page.navigate", json!({"url":url})).await?;
    tokio::time::sleep(Duration::from_millis(wait_ms)).await;
    cdp_command(&mut stream, 3, "Runtime.evaluate", json!({"expression":"window.scrollTo(0, document.body.scrollHeight)","returnByValue":true})).await?;
    tokio::time::sleep(Duration::from_millis(900)).await;
    let mut value = Value::Null;
    for attempt in 0..4 {
        let result = cdp_command(
            &mut stream,
            4 + attempt,
            "Runtime.evaluate",
            json!({"expression":expression,"returnByValue":true,"awaitPromise":true}),
        ).await?;
        if let Some(exception) = result.get("exceptionDetails") {
            let detail = exception.pointer("/exception/description").and_then(Value::as_str)
                .or_else(|| exception.get("text").and_then(Value::as_str))
                .unwrap_or("页面脚本执行失败");
            let _ = stream.close(None).await;
            return Err(format!("榜单页面脚本执行失败：{}", detail));
        }
        value = result.pointer("/result/value").cloned().unwrap_or(Value::Null);
        let blocked = value.get("blocked").and_then(Value::as_bool).unwrap_or(false);
        let has_items = value.get("items").and_then(Value::as_array).map(|items| !items.is_empty()).unwrap_or(false);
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
