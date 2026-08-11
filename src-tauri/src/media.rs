use crate::{
    db::{self, AppState},
    video_plan::{self, VideoCharacter, VideoScene, VideoShot, VideoWorkbench},
};
use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use futures_util::StreamExt;
use keyring::{Entry, Error as KeyringError};
use reqwest::{
    multipart::{Form, Part},
    redirect::Policy,
    Client, Response, Url,
};
use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Write as _,
    net::IpAddr,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    },
    time::Duration,
};
use tauri::{AppHandle, Manager, State};
use tokio::io::AsyncWriteExt;

const CREDENTIAL_SERVICE: &str = "com.qinglong.storyassistant";
// GPT Image returns high-quality images as Base64 inside JSON. The JSON envelope
// is roughly 4/3 of the binary size, so it must be larger than MAX_IMAGE_BYTES.
const MAX_JSON_BYTES: usize = 48 * 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;
const MAX_VIDEO_BYTES: usize = 256 * 1024 * 1024;
const MIN_VIDEO_BYTES: usize = 1024;
const MAX_VIDEO_REFERENCE_CHARS: usize = 20_900_000;
static FFMPEG_PATH: OnceLock<PathBuf> = OnceLock::new();
static VIDEO_REFRESH_RUNNING: AtomicBool = AtomicBool::new(false);

struct VideoRefreshGuard;

impl VideoRefreshGuard {
    fn acquire() -> Option<Self> {
        VIDEO_REFRESH_RUNNING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self)
    }
}

impl Drop for VideoRefreshGuard {
    fn drop(&mut self) {
        VIDEO_REFRESH_RUNNING.store(false, Ordering::Release);
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaProfile {
    pub id: String,
    pub name: String,
    pub capability: String,
    pub provider_name: String,
    pub adapter_mode: String,
    pub base_url: String,
    pub model: String,
    pub size: String,
    pub has_api_key: bool,
    pub is_default: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveMediaProfileInput {
    pub id: Option<String>,
    pub name: String,
    pub capability: String,
    pub provider_name: String,
    #[serde(default)]
    pub adapter_mode: String,
    pub base_url: String,
    pub model: String,
    pub size: String,
    pub api_key: Option<String>,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoProjectSettings {
    pub project_id: String,
    pub image_profile_id: Option<String>,
    pub video_profile_id: Option<String>,
    pub aspect_ratio: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveVideoProjectSettingsInput {
    pub project_id: String,
    pub image_profile_id: Option<String>,
    pub video_profile_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoAsset {
    pub id: String,
    pub project_id: String,
    pub asset_type: String,
    pub entity_id: String,
    pub consistency_key: String,
    pub prompt: String,
    pub provider_profile_id: Option<String>,
    pub status: String,
    pub progress: i64,
    pub mime_type: String,
    pub has_file: bool,
    pub error: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoJob {
    pub id: String,
    pub project_id: String,
    pub asset_id: String,
    pub provider_profile_id: Option<String>,
    pub job_type: String,
    pub remote_job_id: String,
    pub status: String,
    pub progress: i64,
    pub prompt: String,
    pub error: String,
    pub created_at: String,
    pub updated_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderEngineStatus {
    pub available: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoProductionState {
    pub workbench: VideoWorkbench,
    pub profiles: Vec<MediaProfile>,
    pub settings: VideoProjectSettings,
    pub assets: Vec<VideoAsset>,
    pub jobs: Vec<VideoJob>,
    pub character_references_ready: bool,
    pub render_engine: RenderEngineStatus,
}

#[derive(Debug, Clone)]
struct LoadedProfile {
    id: String,
    base_url: String,
    model: String,
    size: String,
    api_key: String,
}

#[derive(Debug, Clone)]
struct StoredAsset {
    local_path: String,
    mime_type: String,
    status: String,
}

#[derive(Debug, Deserialize)]
struct RemoteVideo {
    id: String,
    status: String,
    #[serde(default)]
    progress: f64,
    #[serde(default)]
    error: Option<RemoteVideoError>,
}

#[derive(Debug, Deserialize)]
struct RemoteVideoError {
    #[serde(default)]
    message: String,
}

fn excerpt(value: &str, limit: usize) -> String {
    let mut output = value.trim().chars().take(limit).collect::<String>();
    if value.trim().chars().count() > limit {
        output.push('…');
    }
    output
}

fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<IpAddr>()
            .map(|address| address.is_loopback())
            .unwrap_or(false)
}

fn normalize_base_url(value: &str) -> Result<String, String> {
    let mut url = Url::parse(value.trim()).map_err(|_| "媒体服务 Base URL 格式无效".to_string())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("媒体服务只支持 http 或 https".to_string());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("请勿把账号或密钥写入媒体服务地址".to_string());
    }
    let host = url
        .host_str()
        .ok_or_else(|| "媒体服务地址缺少主机名".to_string())?;
    if url.scheme() == "http" && !is_loopback_host(host) {
        return Err("非本机媒体服务必须使用 HTTPS，避免 API Key 明文传输".to_string());
    }
    url.set_query(None);
    url.set_fragment(None);
    let normalized = url.as_str().trim_end_matches('/').to_string();
    if normalized.is_empty() {
        return Err("媒体服务 Base URL 不能为空".to_string());
    }
    Ok(normalized)
}

fn valid_size(capability: &str, value: &str) -> String {
    let trimmed = value.trim();
    if capability == "image" {
        match trimmed {
            "1024x1024" | "1024x1536" | "1536x1024" | "auto" => trimmed.to_string(),
            _ => "1024x1536".to_string(),
        }
    } else {
        match trimmed {
            "720x1280" | "1280x720" | "1024x1792" | "1792x1024" => trimmed.to_string(),
            _ => "720x1280".to_string(),
        }
    }
}

fn media_credential_entry(profile_id: &str) -> Result<Entry, String> {
    Entry::new(CREDENTIAL_SERVICE, &format!("media-profile:{profile_id}"))
        .map_err(|error| format!("无法访问系统凭据库：{error}"))
}

fn media_profile_from_row(
    row: &Row<'_>,
) -> rusqlite::Result<(
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    bool,
    String,
    String,
)> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get::<_, i64>(8)? != 0,
        row.get(9)?,
        row.get(10)?,
    ))
}

fn list_profiles_from_db(state: &State<'_, AppState>) -> Result<Vec<MediaProfile>, String> {
    let rows = {
        let connection = state
            .db
            .lock()
            .map_err(|_| "本地数据库锁定失败".to_string())?;
        let mut statement = connection
            .prepare(
                "SELECT id,name,capability,provider_name,adapter_mode,base_url,model,size,is_default,created_at,updated_at
                 FROM media_profiles ORDER BY capability,is_default DESC,created_at",
            )
            .map_err(|error| error.to_string())?;
        let values = statement
            .query_map([], media_profile_from_row)
            .map_err(|error| error.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        values
    };
    Ok(rows
        .into_iter()
        .map(|row| MediaProfile {
            has_api_key: media_credential_entry(&row.0)
                .and_then(|entry| entry.get_password().map_err(|error| error.to_string()))
                .map(|value| !value.trim().is_empty())
                .unwrap_or(false),
            id: row.0,
            name: row.1,
            capability: row.2,
            provider_name: row.3,
            adapter_mode: row.4,
            base_url: row.5,
            model: row.6,
            size: row.7,
            is_default: row.8,
            created_at: row.9,
            updated_at: row.10,
        })
        .collect())
}

fn load_profile(
    state: &State<'_, AppState>,
    profile_id: &str,
    capability: &str,
) -> Result<LoadedProfile, String> {
    let row = {
        let connection = state
            .db
            .lock()
            .map_err(|_| "本地数据库锁定失败".to_string())?;
        connection
            .query_row(
                "SELECT id,capability,base_url,model,size FROM media_profiles WHERE id=?",
                [profile_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "媒体模型档案不存在".to_string())?
    };
    if row.1 != capability {
        return Err(format!(
            "所选模型不是{}模型",
            if capability == "image" {
                "图像"
            } else {
                "视频"
            }
        ));
    }
    let api_key = match media_credential_entry(&row.0)?.get_password() {
        Ok(value) => value.trim().to_string(),
        Err(KeyringError::NoEntry) => String::new(),
        Err(error) => return Err(format!("读取媒体模型凭据失败：{error}")),
    };
    if api_key.is_empty() {
        return Err("所选媒体模型尚未保存 API Key".to_string());
    }
    Ok(LoadedProfile {
        id: row.0,
        base_url: row.2,
        model: row.3,
        size: row.4,
        api_key,
    })
}

fn project_settings(
    state: &State<'_, AppState>,
    project_id: &str,
) -> Result<VideoProjectSettings, String> {
    let connection = state
        .db
        .lock()
        .map_err(|_| "本地数据库锁定失败".to_string())?;
    let stored = connection
        .query_row(
            "SELECT project_id,image_profile_id,video_profile_id,aspect_ratio,updated_at FROM project_video_settings WHERE project_id=?",
            [project_id],
            |row| {
                Ok(VideoProjectSettings {
                    project_id: row.get(0)?,
                    image_profile_id: row.get(1)?,
                    video_profile_id: row.get(2)?,
                    aspect_ratio: row.get(3)?,
                    updated_at: row.get(4)?,
                })
            },
        )
        .optional()
        .map_err(|error| error.to_string())?;
    if let Some(settings) = stored {
        return Ok(settings);
    }
    let image_profile_id = connection
        .query_row(
            "SELECT id FROM media_profiles WHERE capability='image' ORDER BY is_default DESC,created_at LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let video_profile_id = connection
        .query_row(
            "SELECT id FROM media_profiles WHERE capability='video' ORDER BY is_default DESC,created_at LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    Ok(VideoProjectSettings {
        project_id: project_id.to_string(),
        image_profile_id,
        video_profile_id,
        aspect_ratio: "9:16".to_string(),
        updated_at: String::new(),
    })
}

fn asset_from_row(row: &Row<'_>) -> rusqlite::Result<VideoAsset> {
    let local_path: String = row.get(6)?;
    Ok(VideoAsset {
        id: row.get(0)?,
        project_id: row.get(1)?,
        asset_type: row.get(2)?,
        entity_id: row.get(3)?,
        consistency_key: row.get(4)?,
        prompt: row.get(5)?,
        provider_profile_id: row.get(8)?,
        status: row.get(9)?,
        progress: row.get(11)?,
        mime_type: row.get(7)?,
        has_file: !local_path.trim().is_empty() && Path::new(&local_path).is_file(),
        error: row.get(12)?,
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
    })
}

fn job_from_row(row: &Row<'_>) -> rusqlite::Result<VideoJob> {
    Ok(VideoJob {
        id: row.get(0)?,
        project_id: row.get(1)?,
        asset_id: row.get(2)?,
        provider_profile_id: row.get(3)?,
        job_type: row.get(4)?,
        remote_job_id: row.get(5)?,
        status: row.get(6)?,
        progress: row.get(7)?,
        prompt: row.get(8)?,
        error: row.get(9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
        finished_at: row.get(12)?,
    })
}

fn list_assets(state: &State<'_, AppState>, project_id: &str) -> Result<Vec<VideoAsset>, String> {
    let connection = state
        .db
        .lock()
        .map_err(|_| "本地数据库锁定失败".to_string())?;
    let mut statement = connection
        .prepare(
            "SELECT id,project_id,asset_type,entity_id,consistency_key,prompt,local_path,mime_type,provider_profile_id,status,remote_job_id,progress,error,created_at,updated_at
             FROM video_assets WHERE project_id=? ORDER BY created_at",
        )
        .map_err(|error| error.to_string())?;
    let values = statement
        .query_map([project_id], asset_from_row)
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    Ok(values)
}

fn list_jobs(state: &State<'_, AppState>, project_id: &str) -> Result<Vec<VideoJob>, String> {
    let connection = state
        .db
        .lock()
        .map_err(|_| "本地数据库锁定失败".to_string())?;
    let mut statement = connection
        .prepare(
            "SELECT id,project_id,asset_id,provider_profile_id,job_type,remote_job_id,status,progress,prompt,error,created_at,updated_at,finished_at
             FROM video_jobs WHERE project_id=? ORDER BY created_at DESC LIMIT 200",
        )
        .map_err(|error| error.to_string())?;
    let values = statement
        .query_map([project_id], job_from_row)
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    Ok(values)
}

fn stored_asset(
    state: &State<'_, AppState>,
    project_id: &str,
    asset_type: &str,
    entity_id: &str,
) -> Result<Option<StoredAsset>, String> {
    let connection = state
        .db
        .lock()
        .map_err(|_| "本地数据库锁定失败".to_string())?;
    connection
        .query_row(
            "SELECT local_path,mime_type,status FROM video_assets WHERE project_id=? AND asset_type=? AND entity_id=?",
            params![project_id, asset_type, entity_id],
            |row| {
                Ok(StoredAsset {
                    local_path: row.get(0)?,
                    mime_type: row.get(1)?,
                    status: row.get(2)?,
                })
            },
        )
        .optional()
        .map_err(|error| error.to_string())
}

fn begin_job(
    state: &State<'_, AppState>,
    project_id: &str,
    asset_type: &str,
    entity_id: &str,
    consistency_key: &str,
    prompt: &str,
    provider_profile_id: Option<&str>,
    job_type: &str,
) -> Result<(String, String), String> {
    let timestamp = db::now();
    let mut connection = state
        .db
        .lock()
        .map_err(|_| "本地数据库锁定失败".to_string())?;
    let transaction = connection
        .transaction()
        .map_err(|error| error.to_string())?;
    let existing_id = transaction
        .query_row(
            "SELECT id FROM video_assets WHERE project_id=? AND asset_type=? AND entity_id=?",
            params![project_id, asset_type, entity_id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    if let Some(existing_asset_id) = existing_id.as_deref() {
        let active: i64 = transaction
            .query_row(
                "SELECT COUNT(*) FROM video_jobs WHERE asset_id=? AND status IN ('queued','in_progress')",
                [existing_asset_id],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())?;
        if active > 0 {
            return Err("该素材已有生成任务正在进行，请等待完成后再重试".to_string());
        }
        let submission_unknown: i64 = transaction
            .query_row(
                "SELECT COUNT(*) FROM video_jobs WHERE asset_id=? AND status='submission_unknown'",
                [existing_asset_id],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())?;
        if submission_unknown > 0 {
            return Err(
                "上次视频提交的结果未知，供应商可能已经受理并计费。请先在任务台停止跟踪，确认风险后再重新生成"
                    .to_string(),
            );
        }
    }
    let asset_id = existing_id.unwrap_or_else(|| db::new_id("video_asset"));
    transaction
        .execute(
            "INSERT INTO video_assets(id,project_id,asset_type,entity_id,consistency_key,prompt,local_path,mime_type,provider_profile_id,status,remote_job_id,progress,error,created_at,updated_at)
             VALUES(?,?,?,?,?,?,'','',?,'in_progress','',0,'',?,?)
             ON CONFLICT(project_id,asset_type,entity_id) DO UPDATE SET consistency_key=excluded.consistency_key,prompt=excluded.prompt,provider_profile_id=excluded.provider_profile_id,status='in_progress',remote_job_id='',progress=0,error='',updated_at=excluded.updated_at",
            params![asset_id, project_id, asset_type, entity_id, consistency_key, prompt, provider_profile_id, timestamp, timestamp],
        )
        .map_err(|error| error.to_string())?;
    let job_id = db::new_id("video_job");
    transaction
        .execute(
            "INSERT INTO video_jobs(id,project_id,asset_id,provider_profile_id,job_type,remote_job_id,status,progress,prompt,error,created_at,updated_at,finished_at)
             VALUES(?,?,?,?,?,'','in_progress',0,?,'',?,?,NULL)",
            params![job_id, project_id, asset_id, provider_profile_id, job_type, prompt, timestamp, timestamp],
        )
        .map_err(|error| error.to_string())?;
    transaction.commit().map_err(|error| error.to_string())?;
    Ok((asset_id, job_id))
}

fn fail_job(
    state: &State<'_, AppState>,
    asset_id: &str,
    job_id: &str,
    message: &str,
) -> Result<(), String> {
    let timestamp = db::now();
    let mut connection = state
        .db
        .lock()
        .map_err(|_| "本地数据库锁定失败".to_string())?;
    let transaction = connection
        .transaction()
        .map_err(|error| error.to_string())?;
    let updated = transaction
        .execute(
            "UPDATE video_jobs SET status='failed',progress=0,error=?,updated_at=?,finished_at=? WHERE id=? AND asset_id=? AND status IN ('queued','in_progress')",
            params![excerpt(message, 1000), timestamp, timestamp, job_id, asset_id],
        )
        .map_err(|error| error.to_string())?;
    if updated == 0 {
        return Ok(());
    }
    transaction
        .execute(
            "UPDATE video_assets SET status='failed',progress=0,error=?,updated_at=? WHERE id=? AND status IN ('queued','in_progress')",
            params![excerpt(message, 1000), timestamp, asset_id],
        )
        .map_err(|error| error.to_string())?;
    transaction.commit().map_err(|error| error.to_string())?;
    Ok(())
}

fn complete_asset(
    state: &AppState,
    asset_id: &str,
    job_id: &str,
    path: &Path,
    mime_type: &str,
) -> Result<(), String> {
    let timestamp = db::now();
    let mut connection = state
        .db
        .lock()
        .map_err(|_| "本地数据库锁定失败".to_string())?;
    let transaction = connection
        .transaction()
        .map_err(|error| error.to_string())?;
    let updated = transaction
        .execute(
            "UPDATE video_jobs SET status='complete',progress=100,error='',updated_at=?,finished_at=? WHERE id=? AND asset_id=? AND status IN ('queued','in_progress')",
            params![timestamp, timestamp, job_id, asset_id],
        )
        .map_err(|error| error.to_string())?;
    if updated == 0 {
        drop(transaction);
        let _ = fs::remove_file(path);
        return Ok(());
    }
    let updated = transaction
        .execute(
            "UPDATE video_assets SET local_path=?,mime_type=?,status='complete',progress=100,error='',updated_at=? WHERE id=? AND status IN ('queued','in_progress')",
            params![path.to_string_lossy(), mime_type, timestamp, asset_id],
        )
        .map_err(|error| error.to_string())?;
    if updated == 0 {
        drop(transaction);
        let _ = fs::remove_file(path);
        return Ok(());
    }
    transaction.commit().map_err(|error| error.to_string())?;
    Ok(())
}

fn safe_component(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                character
            } else {
                '_'
            }
        })
        .collect::<String>()
        .chars()
        .take(120)
        .collect()
}

fn media_root(state: &State<'_, AppState>) -> PathBuf {
    state.app_data_dir.join("video-media")
}

pub(crate) fn delete_project_media_files(
    state: &State<'_, AppState>,
    project_id: &str,
) -> Result<(), String> {
    let root = media_root(state);
    let target = root.join(safe_component(project_id));
    if !target.exists() {
        return Ok(());
    }
    let canonical_root = root
        .canonicalize()
        .map_err(|error| format!("无法解析视频素材目录：{error}"))?;
    let canonical_target = target
        .canonicalize()
        .map_err(|error| format!("无法解析项目视频素材目录：{error}"))?;
    if canonical_target == canonical_root || !canonical_target.starts_with(&canonical_root) {
        return Err("拒绝清理视频素材库范围之外的目录".to_string());
    }
    fs::remove_dir_all(&canonical_target).map_err(|error| format!("清理项目视频素材失败：{error}"))
}

fn media_output_path(
    state: &State<'_, AppState>,
    project_id: &str,
    asset_type: &str,
    entity_id: &str,
    job_id: &str,
    extension: &str,
) -> Result<PathBuf, String> {
    let directory = media_root(state)
        .join(safe_component(project_id))
        .join(safe_component(asset_type));
    fs::create_dir_all(&directory).map_err(|error| format!("创建视频素材目录失败：{error}"))?;
    Ok(directory.join(format!(
        "{}-{}.{}",
        safe_component(entity_id),
        safe_component(job_id),
        extension
    )))
}

fn write_media_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "媒体输出目录无效".to_string())?;
    fs::create_dir_all(parent).map_err(|error| format!("创建媒体输出目录失败：{error}"))?;
    let temporary = parent.join(format!(".{}.tmp", db::new_id("media")));
    fs::write(&temporary, bytes).map_err(|error| format!("写入媒体临时文件失败：{error}"))?;
    fs::rename(&temporary, path).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        format!("保存媒体文件失败：{error}")
    })
}

async fn read_limited(response: Response, maximum: usize) -> Result<Vec<u8>, String> {
    if let Some(length) = response.content_length() {
        if length > maximum as u64 {
            return Err(format!(
                "媒体服务响应超过 {} MiB 上限",
                maximum / 1024 / 1024
            ));
        }
    }
    let mut output = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|error| format!("读取媒体服务响应失败：{error}"))?;
        if output.len().saturating_add(chunk.len()) > maximum {
            return Err(format!(
                "媒体服务响应超过 {} MiB 上限",
                maximum / 1024 / 1024
            ));
        }
        output.extend_from_slice(&chunk);
    }
    Ok(output)
}

fn provider_error(status: reqwest::StatusCode, body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    let message = serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|value| {
            value
                .pointer("/error/message")
                .or_else(|| value.get("message"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| excerpt(&text, 500));
    format!("媒体服务请求失败（HTTP {}）：{}", status.as_u16(), message)
}

fn media_client(timeout_seconds: u64) -> Result<Client, String> {
    Client::builder()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(timeout_seconds))
        .user_agent("Qinglong-Story-Studio/0.2 Media-Pipeline")
        .build()
        .map_err(|error| format!("初始化媒体请求失败：{error}"))
}

async fn response_json(response: Response) -> Result<Value, String> {
    let status = response.status();
    let body = read_limited(response, MAX_JSON_BYTES).await?;
    if !status.is_success() {
        return Err(provider_error(status, &body));
    }
    serde_json::from_slice(&body).map_err(|error| format!("媒体服务返回了无效 JSON：{error}"))
}

fn data_url(bytes: &[u8], mime_type: &str) -> String {
    format!("data:{mime_type};base64,{}", BASE64_STANDARD.encode(bytes))
}

fn video_reference_data_url(bytes: &[u8], mime_type: &str) -> Result<String, String> {
    let value = data_url(bytes, mime_type);
    if value.len() > MAX_VIDEO_REFERENCE_CHARS {
        return Err(
            "分镜图超过视频接口 20 MiB 的首帧上限，请使用 JPEG 输出或降低图像尺寸后重试"
                .to_string(),
        );
    }
    Ok(value)
}

fn video_dimensions(size: &str) -> Result<(u32, u32), String> {
    let (width, height) = size
        .split_once('x')
        .ok_or_else(|| "视频输出尺寸格式无效".to_string())?;
    let width = width
        .parse::<u32>()
        .map_err(|_| "视频输出宽度无效".to_string())?;
    let height = height
        .parse::<u32>()
        .map_err(|_| "视频输出高度无效".to_string())?;
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return Err("视频输出尺寸超出支持范围".to_string());
    }
    Ok((width, height))
}

fn normalized_video_reference(bytes: &[u8], size: &str) -> Result<Vec<u8>, String> {
    let (width, height) = video_dimensions(size)?;
    let ffmpeg = find_ffmpeg().ok_or_else(|| {
        "未检测到内置 FFmpeg，无法把分镜图转换为视频接口要求的精确尺寸".to_string()
    })?;
    let filter = format!(
        "scale={width}:{height}:force_original_aspect_ratio=increase,crop={width}:{height}"
    );
    let mut command = Command::new(ffmpeg);
    command
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-i",
            "pipe:0",
            "-vf",
            &filter,
            "-frames:v",
            "1",
            "-an",
            "-sn",
            "-c:v",
            "mjpeg",
            "-q:v",
            "2",
            "-f",
            "image2pipe",
            "pipe:1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_command_window(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| format!("启动视频首帧转换失败：{error}"))?;
    child
        .stdin
        .take()
        .ok_or_else(|| "无法写入视频首帧转换输入".to_string())?
        .write_all(bytes)
        .map_err(|error| format!("写入视频首帧转换输入失败：{error}"))?;
    let output = child
        .wait_with_output()
        .map_err(|error| format!("等待视频首帧转换失败：{error}"))?;
    if !output.status.success() {
        return Err(format!(
            "视频首帧转换失败：{}",
            excerpt(&String::from_utf8_lossy(&output.stderr), 600)
        ));
    }
    if output.stdout.len() > MAX_IMAGE_BYTES {
        return Err("转换后的视频首帧参考图超过 32 MiB 上限".to_string());
    }
    if !matches!(image_mime(&output.stdout), Some(("image/jpeg", _))) {
        return Err("视频首帧转换没有返回有效 JPEG".to_string());
    }
    Ok(output.stdout)
}

fn image_mime(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(("image/png", "png"))
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(("image/jpeg", "jpg"))
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(("image/webp", "webp"))
    } else {
        None
    }
}

fn safe_download_url(value: &str, profile: &LoadedProfile) -> Result<Url, String> {
    let url = Url::parse(value).map_err(|_| "图像服务返回了无效下载地址".to_string())?;
    let host = url
        .host_str()
        .ok_or_else(|| "图像下载地址缺少主机名".to_string())?;
    if url.scheme() != "https" && !(url.scheme() == "http" && is_loopback_host(host)) {
        return Err("图像下载地址必须使用 HTTPS；仅本机环回地址允许 HTTP".to_string());
    }
    let base = Url::parse(&profile.base_url).map_err(|_| "媒体模型 Base URL 无效".to_string())?;
    if url.origin() != base.origin() {
        return Err("为防止服务端下载跳转，图像结果必须返回 Base64 或同源下载地址".to_string());
    }
    if let Ok(address) = host.parse::<IpAddr>() {
        if !address.is_loopback() && is_private_or_link_local(address) {
            return Err("为防止访问内网，拒绝媒体服务返回的私网下载地址".to_string());
        }
    }
    Ok(url)
}

fn is_private_or_link_local(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            address.is_private() || address.is_unspecified() || address.is_link_local()
        }
        IpAddr::V6(address) => {
            address.is_unspecified() || address.is_unique_local() || address.is_unicast_link_local()
        }
    }
}

async fn download_image_url(profile: &LoadedProfile, value: &str) -> Result<Vec<u8>, String> {
    let url = safe_download_url(value, profile)?;
    let response = media_client(120)?
        .get(url)
        .bearer_auth(&profile.api_key)
        .send()
        .await
        .map_err(|error| format!("下载生成图像失败：{error}"))?;
    let status = response.status();
    let body = read_limited(response, MAX_IMAGE_BYTES).await?;
    if !status.is_success() {
        return Err(provider_error(status, &body));
    }
    Ok(body)
}

async fn extract_image(profile: &LoadedProfile, payload: Value) -> Result<Vec<u8>, String> {
    if let Some(encoded) = payload.pointer("/data/0/b64_json").and_then(Value::as_str) {
        return BASE64_STANDARD
            .decode(encoded)
            .map_err(|error| format!("图像服务返回的 Base64 无效：{error}"));
    }
    if let Some(url) = payload.pointer("/data/0/url").and_then(Value::as_str) {
        return download_image_url(profile, url).await;
    }
    Err("图像服务未返回 data[0].b64_json 或 data[0].url".to_string())
}

async fn request_image(
    profile: &LoadedProfile,
    prompt: &str,
    references: Vec<(Vec<u8>, String, String)>,
) -> Result<Vec<u8>, String> {
    let client = media_client(240)?;
    let endpoint = if references.is_empty() {
        format!(
            "{}/images/generations",
            profile.base_url.trim_end_matches('/')
        )
    } else {
        format!("{}/images/edits", profile.base_url.trim_end_matches('/'))
    };
    let response = if references.is_empty() {
        client
            .post(endpoint)
            .bearer_auth(&profile.api_key)
            .json(&json!({
                "model": profile.model,
                "prompt": prompt,
                "size": profile.size,
                "quality": "high",
                "output_format": "jpeg",
                "output_compression": 95,
                "n": 1
            }))
            .send()
            .await
            .map_err(|error| format!("调用图像模型失败：{error}"))?
    } else {
        let mut form = Form::new()
            .text("model", profile.model.clone())
            .text("prompt", prompt.to_string())
            .text("size", profile.size.clone())
            .text("quality", "high")
            .text("input_fidelity", "high")
            .text("output_format", "jpeg")
            .text("output_compression", "95")
            .text("n", "1");
        for (bytes, mime_type, file_name) in references {
            let part = Part::bytes(bytes)
                .file_name(file_name)
                .mime_str(&mime_type)
                .map_err(|error| format!("参考图 MIME 类型无效：{error}"))?;
            form = form.part("image[]", part);
        }
        client
            .post(endpoint)
            .bearer_auth(&profile.api_key)
            .multipart(form)
            .send()
            .await
            .map_err(|error| format!("调用图像编辑模型失败：{error}"))?
    };
    let payload = response_json(response).await?;
    let bytes = extract_image(profile, payload).await?;
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err("生成图像超过 32 MiB 上限".to_string());
    }
    if image_mime(&bytes).is_none() {
        return Err("图像服务返回的内容不是受支持的 PNG、JPEG 或 WebP 图像".to_string());
    }
    Ok(bytes)
}

fn find_character<'a>(
    workbench: &'a VideoWorkbench,
    character_id: &str,
) -> Result<&'a VideoCharacter, String> {
    workbench
        .characters
        .iter()
        .find(|character| character.id == character_id)
        .ok_or_else(|| "人物一致性卡不存在或已经变化，请刷新视频工坊".to_string())
}

fn find_shot<'a>(
    workbench: &'a VideoWorkbench,
    shot_id: &str,
) -> Result<(&'a VideoScene, &'a VideoShot), String> {
    workbench
        .scenes
        .iter()
        .find_map(|scene| {
            scene
                .shots
                .iter()
                .find(|shot| shot.id == shot_id)
                .map(|shot| (scene, shot))
        })
        .ok_or_else(|| "分镜不存在或正文已经变化，请刷新视频工坊".to_string())
}

fn render_engine_status() -> RenderEngineStatus {
    match find_ffmpeg() {
        Some(path) => RenderEngineStatus {
            available: true,
            message: if path == PathBuf::from("ffmpeg") {
                "已检测到系统 FFmpeg；青龙会在后台调用，无需单独启动".to_string()
            } else {
                format!("已检测到内置渲染引擎：{}", path.to_string_lossy())
            },
        },
        None => RenderEngineStatus {
            available: false,
            message:
                "未检测到 FFmpeg。图片与镜头视频仍可生成，但最终合成需要在安装包中捆绑 FFmpeg。"
                    .to_string(),
        },
    }
}

fn mark_stale(
    stale: &mut HashSet<String>,
    reasons: &mut HashMap<String, String>,
    asset: &VideoAsset,
    reason: impl Into<String>,
) {
    if asset.status == "complete" && stale.insert(asset.id.clone()) {
        reasons.insert(asset.id.clone(), reason.into());
    }
}

fn asset_is_current(asset: Option<&VideoAsset>, stale: &HashSet<String>) -> bool {
    asset
        .map(|value| value.status == "complete" && value.has_file && !stale.contains(&value.id))
        .unwrap_or(false)
}

fn reconcile_asset_freshness(
    state: &State<'_, AppState>,
    project_id: &str,
    workbench: &VideoWorkbench,
    assets: &[VideoAsset],
) -> Result<bool, String> {
    let find_asset = |asset_type: &str, entity_id: &str| {
        assets
            .iter()
            .find(|asset| asset.asset_type == asset_type && asset.entity_id == entity_id)
    };
    let mut stale = HashSet::new();
    let mut reasons = HashMap::new();

    for asset in assets
        .iter()
        .filter(|asset| asset.status == "complete" && !asset.has_file)
    {
        mark_stale(
            &mut stale,
            &mut reasons,
            asset,
            "本地素材文件缺失，请重新生成",
        );
    }

    for asset in assets
        .iter()
        .filter(|asset| asset.asset_type == "storyboard_image" && asset.status == "complete")
    {
        let Some((_, shot)) = workbench.scenes.iter().find_map(|scene| {
            scene
                .shots
                .iter()
                .find(|shot| shot.id == asset.entity_id)
                .map(|shot| (scene, shot))
        }) else {
            mark_stale(&mut stale, &mut reasons, asset, "正文或分镜结构已经变化");
            continue;
        };
        if asset.prompt != storyboard_prompt(shot) {
            mark_stale(
                &mut stale,
                &mut reasons,
                asset,
                "镜头内容已经变化，需要重绘分镜图",
            );
            continue;
        }
        for consistency_key in &shot.consistency_keys {
            let Some(character) = workbench
                .characters
                .iter()
                .find(|character| &character.consistency_key == consistency_key)
            else {
                mark_stale(
                    &mut stale,
                    &mut reasons,
                    asset,
                    "镜头人物已经变化，需要重绘分镜图",
                );
                break;
            };
            let reference = find_asset("character_reference", &character.id);
            if !asset_is_current(reference, &stale)
                || reference
                    .map(|value| value.updated_at.as_str() > asset.updated_at.as_str())
                    .unwrap_or(true)
            {
                mark_stale(
                    &mut stale,
                    &mut reasons,
                    asset,
                    format!("人物“{}”的定妆参考已变化，需要重绘分镜图", character.name),
                );
                break;
            }
        }
    }

    for asset in assets
        .iter()
        .filter(|asset| asset.asset_type == "shot_video" && asset.status == "complete")
    {
        let Some((_, shot)) = workbench.scenes.iter().find_map(|scene| {
            scene
                .shots
                .iter()
                .find(|shot| shot.id == asset.entity_id)
                .map(|shot| (scene, shot))
        }) else {
            mark_stale(&mut stale, &mut reasons, asset, "正文或分镜结构已经变化");
            continue;
        };
        let storyboard = find_asset("storyboard_image", &shot.id);
        if asset.prompt != shot_video_prompt(shot)
            || !asset_is_current(storyboard, &stale)
            || storyboard
                .map(|value| value.updated_at.as_str() > asset.updated_at.as_str())
                .unwrap_or(true)
        {
            mark_stale(
                &mut stale,
                &mut reasons,
                asset,
                "分镜图或镜头内容已经变化，需要重新生成视频",
            );
        }
    }

    for asset in assets
        .iter()
        .filter(|asset| asset.asset_type == "scene_video" && asset.status == "complete")
    {
        let Some(scene) = workbench
            .scenes
            .iter()
            .find(|scene| scene.id == asset.entity_id && scene.status == "ready")
        else {
            mark_stale(&mut stale, &mut reasons, asset, "章节不再处于可生产状态");
            continue;
        };
        let current = !scene.shots.is_empty()
            && scene.shots.iter().all(|shot| {
                let clip = find_asset("shot_video", &shot.id);
                asset_is_current(clip, &stale)
                    && clip
                        .map(|value| value.updated_at.as_str() <= asset.updated_at.as_str())
                        .unwrap_or(false)
            });
        if !current {
            mark_stale(
                &mut stale,
                &mut reasons,
                asset,
                "本场镜头已经变化，需要重新合成",
            );
        }
    }

    for asset in assets
        .iter()
        .filter(|asset| asset.asset_type == "project_video" && asset.status == "complete")
    {
        let ready_scenes = workbench
            .scenes
            .iter()
            .filter(|scene| scene.status == "ready" && !scene.shots.is_empty())
            .collect::<Vec<_>>();
        let current = !ready_scenes.is_empty()
            && ready_scenes.iter().all(|scene| {
                let scene_asset = find_asset("scene_video", &scene.id);
                asset_is_current(scene_asset, &stale)
                    && scene_asset
                        .map(|value| value.updated_at.as_str() <= asset.updated_at.as_str())
                        .unwrap_or(false)
            });
        if !current {
            mark_stale(
                &mut stale,
                &mut reasons,
                asset,
                "场景视频已经变化，需要重新合成整片",
            );
        }
    }

    if stale.is_empty() {
        return Ok(false);
    }
    let timestamp = db::now();
    let mut connection = state
        .db
        .lock()
        .map_err(|_| "本地数据库锁定失败".to_string())?;
    let transaction = connection
        .transaction()
        .map_err(|error| error.to_string())?;
    for asset_id in stale {
        transaction
            .execute(
                "UPDATE video_assets SET status='stale',progress=0,error=?,updated_at=? WHERE id=? AND project_id=? AND status='complete'",
                params![reasons.remove(&asset_id).unwrap_or_else(|| "上游内容已经变化".to_string()), timestamp, asset_id, project_id],
            )
            .map_err(|error| error.to_string())?;
    }
    transaction.commit().map_err(|error| error.to_string())?;
    Ok(true)
}

fn production_state(
    state: &State<'_, AppState>,
    project_id: &str,
) -> Result<VideoProductionState, String> {
    let mut workbench = video_plan::video_workbench_for_project(state, project_id)?;
    let profiles = list_profiles_from_db(state)?;
    let settings = project_settings(state, project_id)?;
    let mut assets = list_assets(state, project_id)?;
    if reconcile_asset_freshness(state, project_id, &workbench, &assets)? {
        assets = list_assets(state, project_id)?;
    }
    let jobs = list_jobs(state, project_id)?;
    let active_jobs = jobs
        .iter()
        .filter(|job| matches!(job.status.as_str(), "queued" | "in_progress"))
        .count() as i64;
    workbench.stats.tasks = active_jobs;
    let ready_scenes = workbench
        .scenes
        .iter()
        .filter(|scene| scene.status == "ready" && !scene.shots.is_empty())
        .collect::<Vec<_>>();
    let required_keys = ready_scenes
        .iter()
        .flat_map(|scene| scene.shots.iter())
        .flat_map(|shot| shot.consistency_keys.iter().cloned())
        .collect::<HashSet<_>>();
    let character_references_ready = !ready_scenes.is_empty()
        && required_keys.iter().all(|consistency_key| {
            workbench
                .characters
                .iter()
                .find(|character| &character.consistency_key == consistency_key)
                .map(|character| {
                    assets.iter().any(|asset| {
                        asset.asset_type == "character_reference"
                            && asset.entity_id == character.id
                            && asset.status == "complete"
                            && asset.has_file
                    })
                })
                .unwrap_or(false)
        });
    Ok(VideoProductionState {
        workbench,
        profiles,
        settings,
        assets,
        jobs,
        character_references_ready,
        render_engine: render_engine_status(),
    })
}

#[tauri::command]
pub fn get_video_production(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<VideoProductionState, String> {
    production_state(&state, &project_id)
}

#[tauri::command]
pub fn list_media_profiles(state: State<'_, AppState>) -> Result<Vec<MediaProfile>, String> {
    list_profiles_from_db(&state)
}

#[tauri::command]
pub fn save_media_profile(
    state: State<'_, AppState>,
    input: SaveMediaProfileInput,
) -> Result<MediaProfile, String> {
    if input.name.trim().is_empty() {
        return Err("媒体模型档案名称不能为空".to_string());
    }
    let capability = input.capability.trim().to_ascii_lowercase();
    if !matches!(capability.as_str(), "image" | "video") {
        return Err("媒体模型能力只支持 image 或 video".to_string());
    }
    if input.model.trim().is_empty() {
        return Err("媒体模型 ID 不能为空".to_string());
    }
    if !input.adapter_mode.trim().is_empty() && input.adapter_mode.trim() != "openai" {
        return Err("当前版本仅支持声明式 OpenAI 媒体接口，不能执行自定义供应商脚本".to_string());
    }
    let base_url = normalize_base_url(&input.base_url)?;
    let id = input.id.unwrap_or_else(|| db::new_id("media_profile"));
    let timestamp = db::now();
    let provider_name = if input.provider_name.trim().is_empty() {
        "OpenAI 兼容媒体服务".to_string()
    } else {
        input.provider_name.trim().to_string()
    };
    let size = valid_size(&capability, &input.size);
    {
        let connection = state
            .db
            .lock()
            .map_err(|_| "本地数据库锁定失败".to_string())?;
        if input.is_default {
            connection
                .execute(
                    "UPDATE media_profiles SET is_default=0 WHERE capability=?",
                    [capability.as_str()],
                )
                .map_err(|error| error.to_string())?;
        }
        connection
            .execute(
                "INSERT INTO media_profiles(id,name,capability,provider_name,adapter_mode,base_url,model,size,is_default,created_at,updated_at)
                 VALUES(?,?,?,?,?,?,?,?,?,?,?)
                 ON CONFLICT(id) DO UPDATE SET name=excluded.name,capability=excluded.capability,provider_name=excluded.provider_name,adapter_mode=excluded.adapter_mode,base_url=excluded.base_url,model=excluded.model,size=excluded.size,is_default=excluded.is_default,updated_at=excluded.updated_at",
                params![id, input.name.trim(), capability, provider_name, "openai", base_url, input.model.trim(), size, if input.is_default { 1 } else { 0 }, timestamp, timestamp],
            )
            .map_err(|error| error.to_string())?;
    }
    if let Some(api_key) = input.api_key.filter(|value| !value.trim().is_empty()) {
        let normalized = db::normalize_bearer_token(&api_key);
        media_credential_entry(&id)?
            .set_password(&normalized)
            .map_err(|error| format!("保存媒体模型 API Key 失败：{error}"))?;
    }
    list_profiles_from_db(&state)?
        .into_iter()
        .find(|profile| profile.id == id)
        .ok_or_else(|| "媒体模型档案保存失败".to_string())
}

#[tauri::command]
pub fn delete_media_profile(
    state: State<'_, AppState>,
    profile_id: String,
) -> Result<Vec<MediaProfile>, String> {
    let mut connection = state
        .db
        .lock()
        .map_err(|_| "本地数据库锁定失败".to_string())?;
    let transaction = connection
        .transaction()
        .map_err(|error| error.to_string())?;
    let active_jobs: i64 = transaction
        .query_row(
            "SELECT COUNT(*) FROM video_jobs WHERE provider_profile_id=? AND status IN ('queued','in_progress')",
            [profile_id.as_str()],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    if active_jobs > 0 {
        return Err("该媒体模型仍有生成任务在运行，完成后才能删除".to_string());
    }
    transaction
        .execute(
            "UPDATE project_video_settings SET image_profile_id=NULL WHERE image_profile_id=?",
            [profile_id.as_str()],
        )
        .map_err(|error| error.to_string())?;
    transaction
        .execute(
            "UPDATE project_video_settings SET video_profile_id=NULL WHERE video_profile_id=?",
            [profile_id.as_str()],
        )
        .map_err(|error| error.to_string())?;
    let affected = transaction
        .execute(
            "DELETE FROM media_profiles WHERE id=?",
            [profile_id.as_str()],
        )
        .map_err(|error| error.to_string())?;
    if affected == 0 {
        return Err("媒体模型档案不存在".to_string());
    }
    transaction.commit().map_err(|error| error.to_string())?;
    drop(connection);
    if let Ok(entry) = media_credential_entry(&profile_id) {
        let _ = entry.delete_credential();
    }
    list_profiles_from_db(&state)
}

#[tauri::command]
pub fn save_video_project_settings(
    state: State<'_, AppState>,
    input: SaveVideoProjectSettingsInput,
) -> Result<VideoProductionState, String> {
    video_plan::video_workbench_for_project(&state, &input.project_id)?;
    let profiles = list_profiles_from_db(&state)?;
    if let Some(profile_id) = input.image_profile_id.as_deref() {
        if !profiles
            .iter()
            .any(|profile| profile.id == profile_id && profile.capability == "image")
        {
            return Err("选择的图像模型档案不存在".to_string());
        }
    }
    if let Some(profile_id) = input.video_profile_id.as_deref() {
        if !profiles
            .iter()
            .any(|profile| profile.id == profile_id && profile.capability == "video")
        {
            return Err("选择的视频模型档案不存在".to_string());
        }
    }
    let timestamp = db::now();
    {
        let connection = state
            .db
            .lock()
            .map_err(|_| "本地数据库锁定失败".to_string())?;
        connection
            .execute(
                "INSERT INTO project_video_settings(project_id,image_profile_id,video_profile_id,aspect_ratio,updated_at)
                 VALUES(?,?,?,'9:16',?)
                 ON CONFLICT(project_id) DO UPDATE SET image_profile_id=excluded.image_profile_id,video_profile_id=excluded.video_profile_id,updated_at=excluded.updated_at",
                params![input.project_id, input.image_profile_id, input.video_profile_id, timestamp],
            )
            .map_err(|error| error.to_string())?;
    }
    production_state(&state, &input.project_id)
}

fn image_output(
    state: &State<'_, AppState>,
    project_id: &str,
    asset_type: &str,
    entity_id: &str,
    job_id: &str,
    bytes: &[u8],
) -> Result<(PathBuf, &'static str), String> {
    let (mime_type, extension) =
        image_mime(bytes).ok_or_else(|| "生成结果不是受支持的图像格式".to_string())?;
    let path = media_output_path(state, project_id, asset_type, entity_id, job_id, extension)?;
    write_media_file(&path, bytes)?;
    Ok((path, mime_type))
}

async fn run_image_job(
    state: &State<'_, AppState>,
    project_id: &str,
    asset_type: &str,
    entity_id: &str,
    consistency_key: &str,
    prompt: &str,
    profile: &LoadedProfile,
    references: Vec<(Vec<u8>, String, String)>,
    job_type: &str,
) -> Result<(), String> {
    let (asset_id, job_id) = begin_job(
        state,
        project_id,
        asset_type,
        entity_id,
        consistency_key,
        prompt,
        Some(&profile.id),
        job_type,
    )?;
    let result = async {
        let bytes = request_image(profile, prompt, references).await?;
        let (path, mime_type) =
            image_output(state, project_id, asset_type, entity_id, &job_id, &bytes)?;
        complete_asset(state, &asset_id, &job_id, &path, mime_type)
    }
    .await;
    if let Err(error) = result {
        fail_job(state, &asset_id, &job_id, &error)?;
        return Err(error);
    }
    Ok(())
}

fn character_prompt(character: &VideoCharacter) -> String {
    let aliases = if character.aliases.is_empty() {
        "无".to_string()
    } else {
        character.aliases.join("、")
    };
    format!(
        "为竖屏动画短剧制作一张角色定妆参考图。角色唯一标识：{}。姓名：{}；别名：{}。固定外观与身份：{}。\n\
         画面要求：同一角色的正面全身与半身定妆展示，纯净中性背景，脸部清晰，发型、年龄基线、体型、服饰主色和标志物明确；自然站姿，无遮挡，不添加文字、水印、边框或其他人物。\n\
         这张图将作为整部长篇小说所有章节的永久人物参考，必须形成可重复识别、不会随镜头改变的单一身份。",
        character.consistency_key,
        character.name,
        aliases,
        character.description
    )
}

fn storyboard_prompt(shot: &VideoShot) -> String {
    format!(
        "{}\n参考图中的每个人物必须保持同一张脸、同一发型、年龄基线、体型、服饰主色和标志物；参考图只定义人物身份，剧情动作与环境严格服从本镜头。画面中不得出现提示词、角色 ID、字幕、水印或边框。",
        shot.image_prompt
    )
}

fn shot_video_prompt(shot: &VideoShot) -> String {
    format!(
        "{} 分镜图是本镜头的唯一首帧与人物身份基准；不得换脸、改变发型、年龄、体型、服饰主色或人物数量。禁止字幕、水印、镜外新人物和无关转场。",
        shot.video_prompt
    )
}

#[tauri::command]
pub async fn generate_character_reference(
    state: State<'_, AppState>,
    project_id: String,
    character_id: String,
    profile_id: String,
) -> Result<VideoProductionState, String> {
    let workbench = video_plan::video_workbench_for_project(&state, &project_id)?;
    let character = find_character(&workbench, &character_id)?.clone();
    if !character.locked {
        return Err("该人物存在缺失或冲突设定，请先在故事记忆中确认外观后再生成定妆图".to_string());
    }
    let profile = load_profile(&state, &profile_id, "image")?;
    let prompt = character_prompt(&character);
    run_image_job(
        &state,
        &project_id,
        "character_reference",
        &character.id,
        &character.consistency_key,
        &prompt,
        &profile,
        Vec::new(),
        "character_image",
    )
    .await?;
    production_state(&state, &project_id)
}

fn canonical_media_file(state: &State<'_, AppState>, value: &str) -> Result<PathBuf, String> {
    let root = media_root(state);
    fs::create_dir_all(&root).map_err(|error| format!("创建视频素材目录失败：{error}"))?;
    let canonical_root = root
        .canonicalize()
        .map_err(|error| format!("无法解析视频素材目录：{error}"))?;
    let canonical_path = PathBuf::from(value)
        .canonicalize()
        .map_err(|error| format!("媒体文件不存在：{error}"))?;
    if !canonical_path.starts_with(&canonical_root) || !canonical_path.is_file() {
        return Err("媒体路径不在青龙视频素材库中".to_string());
    }
    Ok(canonical_path)
}

fn read_reference_file(
    state: &State<'_, AppState>,
    asset: &StoredAsset,
) -> Result<(Vec<u8>, String, String), String> {
    if asset.status != "complete" || asset.local_path.trim().is_empty() {
        return Err("人物参考图尚未完成".to_string());
    }
    let path = canonical_media_file(state, &asset.local_path)?;
    let metadata = fs::metadata(&path).map_err(|error| format!("读取参考图信息失败：{error}"))?;
    if metadata.len() > MAX_IMAGE_BYTES as u64 {
        return Err("人物参考图超过 32 MiB 上限".to_string());
    }
    let bytes = fs::read(&path).map_err(|error| format!("读取人物参考图失败：{error}"))?;
    let (detected_mime, _) = image_mime(&bytes).ok_or_else(|| "人物参考图格式无效".to_string())?;
    let mime_type = if asset.mime_type.starts_with("image/") {
        asset.mime_type.clone()
    } else {
        detected_mime.to_string()
    };
    let file_name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("reference.png")
        .to_string();
    Ok((bytes, mime_type, file_name))
}

#[tauri::command]
pub fn import_character_reference(
    state: State<'_, AppState>,
    project_id: String,
    character_id: String,
) -> Result<Option<VideoProductionState>, String> {
    let workbench = video_plan::video_workbench_for_project(&state, &project_id)?;
    let character = find_character(&workbench, &character_id)?.clone();
    let Some(source) = rfd::FileDialog::new()
        .set_title("选择人物定妆参考图")
        .add_filter("图像文件", &["png", "jpg", "jpeg", "webp"])
        .pick_file()
    else {
        return Ok(None);
    };
    let metadata = fs::metadata(&source).map_err(|error| format!("读取参考图信息失败：{error}"))?;
    if metadata.len() > MAX_IMAGE_BYTES as u64 {
        return Err("人物参考图超过 32 MiB 上限".to_string());
    }
    let bytes = fs::read(&source).map_err(|error| format!("读取参考图失败：{error}"))?;
    let (mime_type, extension) =
        image_mime(&bytes).ok_or_else(|| "只支持有效的 PNG、JPEG 或 WebP 图片".to_string())?;
    let prompt = format!(
        "用户为角色“{}”锁定的长期定妆参考图（{}）",
        character.name, character.consistency_key
    );
    let (asset_id, job_id) = begin_job(
        &state,
        &project_id,
        "character_reference",
        &character.id,
        &character.consistency_key,
        &prompt,
        None,
        "character_import",
    )?;
    let path = media_output_path(
        &state,
        &project_id,
        "character_reference",
        &character.id,
        &job_id,
        extension,
    )?;
    if let Err(error) = write_media_file(&path, &bytes)
        .and_then(|_| complete_asset(&state, &asset_id, &job_id, &path, mime_type))
    {
        fail_job(&state, &asset_id, &job_id, &error)?;
        return Err(error);
    }
    production_state(&state, &project_id).map(Some)
}

fn shot_reference_characters<'a>(
    characters: &'a [VideoCharacter],
    shot: &VideoShot,
) -> Result<Vec<&'a VideoCharacter>, String> {
    let mut resolved = Vec::new();
    for consistency_key in &shot.consistency_keys {
        let character = characters
            .iter()
            .find(|character| &character.consistency_key == consistency_key)
            .ok_or_else(|| {
                format!("镜头引用的人物一致性键“{consistency_key}”已经变化，请刷新视频计划")
            })?;
        resolved.push(character);
    }
    Ok(resolved)
}

fn shot_reference_files(
    state: &State<'_, AppState>,
    project_id: &str,
    workbench: &VideoWorkbench,
    shot: &VideoShot,
) -> Result<Vec<(Vec<u8>, String, String)>, String> {
    let characters = shot_reference_characters(&workbench.characters, shot)?;
    let mut references = Vec::new();
    for character in characters {
        let asset = stored_asset(state, project_id, "character_reference", &character.id)?
            .ok_or_else(|| format!("请先为人物“{}”生成或导入定妆参考图", character.name))?;
        references.push(read_reference_file(state, &asset)?);
    }
    if references.len() > 16 {
        return Err("单个分镜关联的人物参考图超过 16 张，请拆分镜头".to_string());
    }
    Ok(references)
}

#[tauri::command]
pub async fn generate_storyboard_image(
    state: State<'_, AppState>,
    project_id: String,
    shot_id: String,
    profile_id: String,
) -> Result<VideoProductionState, String> {
    let workbench = video_plan::video_workbench_for_project(&state, &project_id)?;
    let (scene, shot) = find_shot(&workbench, &shot_id)?;
    if scene.status != "ready" {
        return Err("该章节正文或记忆仍待确认，暂不能生成分镜图".to_string());
    }
    let references = shot_reference_files(&state, &project_id, &workbench, shot)?;
    let profile = load_profile(&state, &profile_id, "image")?;
    let consistency_key = shot.consistency_keys.join(",");
    let prompt = storyboard_prompt(shot);
    run_image_job(
        &state,
        &project_id,
        "storyboard_image",
        &shot.id,
        &consistency_key,
        &prompt,
        &profile,
        references,
        "storyboard_image",
    )
    .await?;
    production_state(&state, &project_id)
}

fn video_seconds(value: i64) -> &'static str {
    if value <= 4 {
        "4"
    } else if value <= 8 {
        "8"
    } else {
        "12"
    }
}

fn video_create_payload(
    model: &str,
    prompt: &str,
    duration_seconds: i64,
    size: &str,
    reference_image_url: &str,
) -> Value {
    json!({
        "model": model,
        "prompt": prompt,
        "seconds": video_seconds(duration_seconds),
        "size": size,
        "input_reference": {
            "image_url": reference_image_url
        }
    })
}

fn build_video_create_request(
    client: &Client,
    endpoint: &str,
    api_key: &str,
    payload: &Value,
) -> Result<reqwest::Request, String> {
    client
        .post(endpoint)
        .bearer_auth(api_key)
        .json(payload)
        .build()
        .map_err(|error| format!("构建视频生成请求失败：{error}"))
}

fn video_format(
    bytes: &[u8],
    total_bytes: usize,
    _content_type: Option<&str>,
) -> Result<(&'static str, &'static str), String> {
    if total_bytes < MIN_VIDEO_BYTES {
        return Err("视频服务返回了空文件或不完整的视频内容".to_string());
    }
    if bytes.len() > 12 && &bytes[4..8] == b"ftyp" {
        return Ok(("video/mp4", "mp4"));
    }
    if bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        return Ok(("video/webm", "webm"));
    }
    Err("视频服务返回的内容不是受支持的 MP4 或 WebM".to_string())
}

async fn download_video_to_file(
    profile: &LoadedProfile,
    remote_job_id: &str,
    temporary_path: &Path,
) -> Result<(String, String), String> {
    let endpoint = format!(
        "{}/videos/{}/content?variant=video",
        profile.base_url.trim_end_matches('/'),
        urlencoding::encode(remote_job_id)
    );
    let response = media_client(240)?
        .get(endpoint)
        .bearer_auth(&profile.api_key)
        .send()
        .await
        .map_err(|error| format!("下载生成视频失败：{error}"))?;
    let status = response.status();
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    if !status.is_success() {
        let body = read_limited(response, MAX_JSON_BYTES).await?;
        return Err(provider_error(status, &body));
    }
    if let Some(length) = response.content_length() {
        if length > MAX_VIDEO_BYTES as u64 {
            return Err("生成视频超过 256 MiB 上限".to_string());
        }
        if length < MIN_VIDEO_BYTES as u64 {
            return Err("视频服务返回了空文件或不完整的视频内容".to_string());
        }
    }
    let mut file = tokio::fs::File::create(temporary_path)
        .await
        .map_err(|error| format!("创建视频下载临时文件失败：{error}"))?;
    let mut prefix = Vec::new();
    let mut total = 0usize;
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|error| format!("下载生成视频失败：{error}"))?;
        total = total.saturating_add(chunk.len());
        if total > MAX_VIDEO_BYTES {
            return Err("生成视频超过 256 MiB 上限".to_string());
        }
        if prefix.len() < 32 {
            let take = (32 - prefix.len()).min(chunk.len());
            prefix.extend_from_slice(&chunk[..take]);
        }
        file.write_all(&chunk)
            .await
            .map_err(|error| format!("写入视频下载临时文件失败：{error}"))?;
    }
    file.flush()
        .await
        .map_err(|error| format!("刷新视频下载临时文件失败：{error}"))?;
    drop(file);
    let (mime_type, extension) = video_format(&prefix, total, content_type.as_deref())?;
    Ok((mime_type.to_string(), extension.to_string()))
}

fn update_remote_video(
    state: &AppState,
    asset_id: &str,
    job_id: &str,
    remote: &RemoteVideo,
) -> Result<bool, String> {
    let status = match remote.status.as_str() {
        // A remote completion is not a local completion. Keep it active until
        // the content has been downloaded, validated and atomically saved.
        "completed" => "in_progress",
        "failed" | "cancelled" => "failed",
        "queued" => "queued",
        "in_progress" => "in_progress",
        _ => "failed",
    };
    let progress = if remote.status == "completed" {
        99
    } else {
        remote.progress.round().clamp(0.0, 99.0) as i64
    };
    let error = remote
        .error
        .as_ref()
        .map(|value| value.message.as_str())
        .filter(|value| !value.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            if matches!(
                remote.status.as_str(),
                "queued" | "in_progress" | "completed"
            ) {
                String::new()
            } else if remote.status == "failed" || remote.status == "cancelled" {
                "视频生成任务失败".to_string()
            } else {
                format!("视频服务返回未知任务状态：{}", remote.status)
            }
        });
    let timestamp = db::now();
    let finished_at = if status == "failed" {
        Some(timestamp.clone())
    } else {
        None
    };
    let mut connection = state
        .db
        .lock()
        .map_err(|_| "本地数据库锁定失败".to_string())?;
    let transaction = connection
        .transaction()
        .map_err(|error| error.to_string())?;
    let updated = transaction
        .execute(
            "UPDATE video_jobs SET remote_job_id=?,status=?,progress=?,error=?,updated_at=?,finished_at=? WHERE id=? AND asset_id=? AND status IN ('queued','in_progress')",
            params![remote.id, status, progress, error, timestamp, finished_at, job_id, asset_id],
        )
        .map_err(|db_error| db_error.to_string())?;
    if updated == 0 {
        return Ok(false);
    }
    let updated = transaction
        .execute(
            "UPDATE video_assets SET remote_job_id=?,status=?,progress=?,error=?,updated_at=? WHERE id=? AND status IN ('queued','in_progress')",
            params![remote.id, status, progress, error, timestamp, asset_id],
        )
        .map_err(|db_error| db_error.to_string())?;
    if updated == 0 {
        return Ok(false);
    }
    transaction.commit().map_err(|error| error.to_string())?;
    Ok(true)
}

async fn finish_remote_video(
    state: &State<'_, AppState>,
    profile: &LoadedProfile,
    project_id: &str,
    asset_id: &str,
    asset_type: &str,
    entity_id: &str,
    job_id: &str,
    remote_job_id: &str,
) -> Result<(), String> {
    let temporary =
        media_output_path(state, project_id, asset_type, entity_id, job_id, "download")?;
    let (mime_type, extension) =
        match download_video_to_file(profile, remote_job_id, &temporary).await {
            Ok(value) => value,
            Err(error) => {
                let _ = tokio::fs::remove_file(&temporary).await;
                return Err(error);
            }
        };
    let path = media_output_path(state, project_id, asset_type, entity_id, job_id, &extension)?;
    tokio::fs::rename(&temporary, &path)
        .await
        .map_err(|error| {
            let _ = fs::remove_file(&temporary);
            format!("保存下载视频失败：{error}")
        })?;
    complete_asset(state, asset_id, job_id, &path, &mime_type)
}

#[tauri::command]
pub async fn start_shot_video(
    state: State<'_, AppState>,
    project_id: String,
    shot_id: String,
    profile_id: String,
) -> Result<VideoProductionState, String> {
    let workbench = video_plan::video_workbench_for_project(&state, &project_id)?;
    let (scene, shot) = find_shot(&workbench, &shot_id)?;
    if scene.status != "ready" {
        return Err("该章节正文或记忆仍待确认，暂不能生成镜头视频".to_string());
    }
    let storyboard = stored_asset(&state, &project_id, "storyboard_image", &shot.id)?
        .ok_or_else(|| "请先生成本镜头的分镜图".to_string())?;
    if storyboard.status != "complete" || storyboard.local_path.trim().is_empty() {
        return Err("本镜头分镜图尚未完成".to_string());
    }
    let storyboard_path = canonical_media_file(&state, &storyboard.local_path)?;
    let storyboard_bytes =
        fs::read(&storyboard_path).map_err(|error| format!("读取分镜图失败：{error}"))?;
    image_mime(&storyboard_bytes).ok_or_else(|| "分镜图格式无效".to_string())?;
    let profile = load_profile(&state, &profile_id, "video")?;
    // The video API requires the reference image to exactly match the requested
    // output size. Normalize deterministically so the default image and video
    // profile dimensions can be used together without a provider-side rejection.
    let storyboard_bytes = tauri::async_runtime::spawn_blocking({
        let size = profile.size.clone();
        move || normalized_video_reference(&storyboard_bytes, &size)
    })
    .await
    .map_err(|error| format!("视频首帧转换任务异常结束：{error}"))??;
    let input_reference = video_reference_data_url(&storyboard_bytes, "image/jpeg")?;
    let prompt = shot_video_prompt(shot);
    let (asset_id, job_id) = begin_job(
        &state,
        &project_id,
        "shot_video",
        &shot.id,
        &shot.consistency_keys.join(","),
        &prompt,
        Some(&profile.id),
        "shot_video",
    )?;
    let payload = video_create_payload(
        &profile.model,
        &prompt,
        shot.duration_seconds,
        &profile.size,
        &input_reference,
    );
    let result = async {
        let client = media_client(120)?;
        let endpoint = format!("{}/videos", profile.base_url.trim_end_matches('/'));
        let request = build_video_create_request(&client, &endpoint, &profile.api_key, &payload)?;
        let response = match client.execute(request).await {
            Ok(response) => response,
            Err(error) => {
                return Err(mark_submission_unknown(
                    &state,
                    &asset_id,
                    &job_id,
                    &format!("网络未能确认供应商响应：{error}"),
                )?);
            }
        };
        let status = response.status();
        let payload = match response_json(response).await {
            Ok(payload) => payload,
            Err(error) if status.is_success() => {
                return Err(mark_submission_unknown(&state, &asset_id, &job_id, &error)?);
            }
            Err(error) => return Err(error),
        };
        let remote: RemoteVideo = match serde_json::from_value(payload) {
            Ok(remote) => remote,
            Err(error) => {
                return Err(mark_submission_unknown(
                    &state,
                    &asset_id,
                    &job_id,
                    &format!("供应商成功响应中缺少可识别的任务 ID：{error}"),
                )?);
            }
        };
        if !update_remote_video(&state, &asset_id, &job_id, &remote)? {
            return Ok(());
        }
        match remote.status.as_str() {
            "failed" | "cancelled" => Err(remote
                .error
                .as_ref()
                .map(|value| value.message.clone())
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_else(|| "视频生成任务失败".to_string())),
            "completed" => {
                if let Err(error) = finish_remote_video(
                    &state,
                    &profile,
                    &project_id,
                    &asset_id,
                    "shot_video",
                    &shot.id,
                    &job_id,
                    &remote.id,
                )
                .await
                {
                    record_active_error(&state, &asset_id, &job_id, &error)?;
                }
                Ok(())
            }
            "queued" | "in_progress" => Ok(()),
            _ => Err(format!("视频服务返回未知任务状态：{}", remote.status)),
        }
    }
    .await;
    if let Err(error) = result {
        fail_job(&state, &asset_id, &job_id, &error)?;
        return Err(error);
    }
    production_state(&state, &project_id)
}

#[derive(Debug, Clone)]
struct ActiveRemoteJob {
    job_id: String,
    asset_id: String,
    project_id: String,
    asset_type: String,
    entity_id: String,
    profile_id: String,
    remote_job_id: String,
}

fn active_remote_jobs(
    state: &State<'_, AppState>,
    project_id: &str,
) -> Result<Vec<ActiveRemoteJob>, String> {
    let connection = state
        .db
        .lock()
        .map_err(|_| "本地数据库锁定失败".to_string())?;
    let mut statement = connection
        .prepare(
            "SELECT j.id,j.asset_id,j.project_id,a.asset_type,a.entity_id,j.provider_profile_id,j.remote_job_id
             FROM video_jobs j JOIN video_assets a ON a.id=j.asset_id
             WHERE j.project_id=? AND j.job_type='shot_video' AND j.status IN ('queued','in_progress') AND j.remote_job_id<>''
             ORDER BY j.created_at LIMIT 24",
        )
        .map_err(|error| error.to_string())?;
    let values = statement
        .query_map([project_id], |row| {
            Ok(ActiveRemoteJob {
                job_id: row.get(0)?,
                asset_id: row.get(1)?,
                project_id: row.get(2)?,
                asset_type: row.get(3)?,
                entity_id: row.get(4)?,
                profile_id: row.get(5)?,
                remote_job_id: row.get(6)?,
            })
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    Ok(values)
}

fn active_remote_project_ids(state: &State<'_, AppState>) -> Result<Vec<String>, String> {
    let connection = state
        .db
        .lock()
        .map_err(|_| "本地数据库锁定失败".to_string())?;
    let mut statement = connection
        .prepare(
            "SELECT DISTINCT project_id FROM video_jobs
             WHERE job_type='shot_video' AND status IN ('queued','in_progress') AND remote_job_id<>''
             ORDER BY project_id",
        )
        .map_err(|error| error.to_string())?;
    let project_ids = statement
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    Ok(project_ids)
}

fn record_active_error(
    state: &AppState,
    asset_id: &str,
    job_id: &str,
    error: &str,
) -> Result<(), String> {
    let timestamp = db::now();
    let mut connection = state
        .db
        .lock()
        .map_err(|_| "本地数据库锁定失败".to_string())?;
    let transaction = connection
        .transaction()
        .map_err(|db_error| db_error.to_string())?;
    let updated = transaction
        .execute(
            "UPDATE video_jobs SET error=?,updated_at=? WHERE id=? AND asset_id=? AND status IN ('queued','in_progress')",
            params![excerpt(error, 1000), timestamp, job_id, asset_id],
        )
        .map_err(|db_error| db_error.to_string())?;
    if updated == 0 {
        return Ok(());
    }
    transaction
        .execute(
            "UPDATE video_assets SET error=?,updated_at=? WHERE id=? AND status IN ('queued','in_progress')",
            params![excerpt(error, 1000), timestamp, asset_id],
        )
        .map_err(|db_error| db_error.to_string())?;
    transaction
        .commit()
        .map_err(|db_error| db_error.to_string())?;
    Ok(())
}

fn mark_submission_unknown(
    state: &AppState,
    asset_id: &str,
    job_id: &str,
    detail: &str,
) -> Result<String, String> {
    let message = format!(
        "视频任务提交结果未知：{}。供应商可能已经受理并继续计费；请勿直接重试，先在供应商控制台确认，或在任务台明确停止跟踪后再重新生成",
        excerpt(detail, 500)
    );
    let timestamp = db::now();
    let mut connection = state
        .db
        .lock()
        .map_err(|_| "本地数据库锁定失败".to_string())?;
    let transaction = connection
        .transaction()
        .map_err(|error| error.to_string())?;
    let updated = transaction
        .execute(
            "UPDATE video_jobs SET status='submission_unknown',progress=0,error=?,updated_at=?,finished_at=NULL WHERE id=? AND asset_id=? AND status IN ('queued','in_progress')",
            params![message, timestamp, job_id, asset_id],
        )
        .map_err(|error| error.to_string())?;
    if updated > 0 {
        transaction
            .execute(
                "UPDATE video_assets SET status='failed',progress=0,error=?,updated_at=? WHERE id=? AND status IN ('queued','in_progress')",
                params![message, timestamp, asset_id],
            )
            .map_err(|error| error.to_string())?;
    }
    transaction.commit().map_err(|error| error.to_string())?;
    Ok(message)
}

fn record_poll_error(
    state: &State<'_, AppState>,
    job: &ActiveRemoteJob,
    error: &str,
) -> Result<(), String> {
    record_active_error(state, &job.asset_id, &job.job_id, error)
}

async fn poll_video_jobs(state: &State<'_, AppState>, project_id: &str) -> Result<(), String> {
    let Some(_guard) = VideoRefreshGuard::acquire() else {
        return Ok(());
    };
    let jobs = active_remote_jobs(state, project_id)?;
    for job in jobs {
        let profile = match load_profile(state, &job.profile_id, "video") {
            Ok(profile) => profile,
            Err(error) => {
                fail_job(state, &job.asset_id, &job.job_id, &error)?;
                continue;
            }
        };
        let result = async {
            let endpoint = format!(
                "{}/videos/{}",
                profile.base_url.trim_end_matches('/'),
                urlencoding::encode(&job.remote_job_id)
            );
            let response = media_client(45)?
                .get(endpoint)
                .bearer_auth(&profile.api_key)
                .send()
                .await
                .map_err(|error| format!("查询视频任务失败：{error}"))?;
            let payload = response_json(response).await?;
            let remote: RemoteVideo = serde_json::from_value(payload)
                .map_err(|error| format!("视频服务任务状态不兼容：{error}"))?;
            if !update_remote_video(state, &job.asset_id, &job.job_id, &remote)? {
                return Ok(());
            }
            if remote.status == "completed" {
                finish_remote_video(
                    state,
                    &profile,
                    &job.project_id,
                    &job.asset_id,
                    &job.asset_type,
                    &job.entity_id,
                    &job.job_id,
                    &remote.id,
                )
                .await?;
            } else if matches!(remote.status.as_str(), "failed" | "cancelled") {
                return Err(remote
                    .error
                    .as_ref()
                    .map(|value| value.message.clone())
                    .filter(|value| !value.trim().is_empty())
                    .unwrap_or_else(|| "视频生成任务失败".to_string()));
            }
            Ok(())
        }
        .await;
        if let Err(error) = result {
            record_poll_error(state, &job, &error)?;
        }
    }
    Ok(())
}

pub fn start_video_job_monitor(app_handle: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            let project_ids = {
                let state = app_handle.state::<AppState>();
                active_remote_project_ids(&state).unwrap_or_default()
            };
            for project_id in project_ids {
                let state = app_handle.state::<AppState>();
                let _ = poll_video_jobs(&state, &project_id).await;
            }
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
    });
}

#[tauri::command]
pub async fn refresh_video_jobs(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<VideoProductionState, String> {
    poll_video_jobs(&state, &project_id).await?;
    production_state(&state, &project_id)
}

#[tauri::command]
pub fn abandon_video_job(
    state: State<'_, AppState>,
    project_id: String,
    job_id: String,
) -> Result<VideoProductionState, String> {
    let message = "用户已停止本地跟踪；供应商端任务可能仍会继续运行并产生费用";
    {
        let mut connection = state
            .db
            .lock()
            .map_err(|_| "本地数据库锁定失败".to_string())?;
        let transaction = connection
            .transaction()
            .map_err(|error| error.to_string())?;
        let asset_id = transaction
            .query_row(
                "SELECT asset_id FROM video_jobs WHERE id=? AND project_id=? AND status IN ('queued','in_progress','submission_unknown')",
                params![job_id, project_id],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "该视频任务已经结束或不存在".to_string())?;
        let timestamp = db::now();
        transaction
            .execute(
                "UPDATE video_jobs SET status='cancelled',progress=0,error=?,updated_at=?,finished_at=? WHERE id=? AND status IN ('queued','in_progress','submission_unknown')",
                params![message, timestamp, timestamp, job_id],
            )
            .map_err(|error| error.to_string())?;
        transaction
            .execute(
                "UPDATE video_assets SET status='failed',remote_job_id='',progress=0,error=?,updated_at=? WHERE id=? AND status IN ('queued','in_progress','failed')",
                params![message, timestamp, asset_id],
            )
            .map_err(|error| error.to_string())?;
        transaction.commit().map_err(|error| error.to_string())?;
    }
    production_state(&state, &project_id)
}

#[tauri::command]
pub fn get_video_asset_preview_path(
    state: State<'_, AppState>,
    asset_id: String,
) -> Result<String, String> {
    let path = {
        let connection = state
            .db
            .lock()
            .map_err(|_| "本地数据库锁定失败".to_string())?;
        connection
            .query_row(
                "SELECT local_path FROM video_assets WHERE id=? AND status='complete'",
                [asset_id],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "视频素材不存在或尚未完成".to_string())?
    };
    let canonical = canonical_media_file(&state, &path)?;
    Ok(canonical.to_string_lossy().to_string())
}

#[tauri::command]
pub fn export_video_asset(
    state: State<'_, AppState>,
    asset_id: String,
) -> Result<Option<String>, String> {
    let (path, mime_type, asset_type) = {
        let connection = state
            .db
            .lock()
            .map_err(|_| "本地数据库锁定失败".to_string())?;
        connection
            .query_row(
                "SELECT local_path,mime_type,asset_type FROM video_assets WHERE id=? AND status='complete'",
                [asset_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "视频素材不存在或尚未完成".to_string())?
    };
    let source = canonical_media_file(&state, &path)?;
    let extension = if mime_type == "video/webm" {
        "webm"
    } else if mime_type.starts_with("video/") {
        "mp4"
    } else if mime_type == "image/jpeg" {
        "jpg"
    } else if mime_type == "image/webp" {
        "webp"
    } else {
        "png"
    };
    let file_name = format!("qinglong-{}.{}", safe_component(&asset_type), extension);
    let Some(target) = rfd::FileDialog::new()
        .set_title("导出青龙视频素材")
        .set_file_name(&file_name)
        .save_file()
    else {
        return Ok(None);
    };
    fs::copy(&source, &target).map_err(|error| format!("导出视频素材失败：{error}"))?;
    Ok(Some(target.to_string_lossy().to_string()))
}

#[cfg(target_os = "windows")]
fn hide_command_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(target_os = "windows"))]
fn hide_command_window(_command: &mut Command) {}

fn find_ffmpeg() -> Option<PathBuf> {
    if let Some(path) = FFMPEG_PATH.get() {
        return Some(path.clone());
    }
    if let Some(value) = std::env::var_os("QINGLONG_FFMPEG_PATH") {
        let path = PathBuf::from(value);
        if path.is_file() {
            let _ = FFMPEG_PATH.set(path.clone());
            return Some(path);
        }
    }
    if let Ok(executable) = std::env::current_exe() {
        if let Some(directory) = executable.parent() {
            let file_name = if cfg!(target_os = "windows") {
                "ffmpeg.exe"
            } else {
                "ffmpeg"
            };
            for candidate in [
                directory.join(file_name),
                directory.join("resources").join(file_name),
                directory.join("resources").join("ffmpeg").join(file_name),
                directory.join("bin").join(file_name),
            ] {
                if candidate.is_file() {
                    let _ = FFMPEG_PATH.set(candidate.clone());
                    return Some(candidate);
                }
            }
        }
    }
    let mut command = Command::new("ffmpeg");
    command.arg("-version");
    hide_command_window(&mut command);
    let detected = command
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|_| PathBuf::from("ffmpeg"));
    if let Some(path) = detected.as_ref() {
        let _ = FFMPEG_PATH.set(path.clone());
    }
    detected
}

fn ffmpeg_concat_line(path: &Path) -> String {
    let normalized = path.to_string_lossy().replace('\\', "/");
    format!(
        "file '{}'\n",
        normalized.replace('’', "'").replace('\'', "'\\''")
    )
}

fn run_ffmpeg_concat(
    ffmpeg: &Path,
    sources: &[PathBuf],
    output: &Path,
    list_path: &Path,
) -> Result<(), String> {
    let list = sources
        .iter()
        .map(|path| ffmpeg_concat_line(path))
        .collect::<String>();
    fs::write(list_path, list).map_err(|error| format!("写入视频合成清单失败：{error}"))?;

    let run = |copy_streams: bool| -> Result<std::process::Output, String> {
        let mut command = Command::new(ffmpeg);
        command
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-y",
                "-f",
                "concat",
                "-safe",
                "0",
                "-i",
            ])
            .arg(list_path);
        if copy_streams {
            command.args(["-c", "copy", "-movflags", "+faststart"]);
        } else {
            command.args([
                "-c:v",
                "mpeg4",
                "-q:v",
                "3",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-movflags",
                "+faststart",
            ]);
        }
        command.arg(output);
        hide_command_window(&mut command);
        command
            .output()
            .map_err(|error| format!("启动 FFmpeg 失败：{error}"))
    };

    let first = run(true)?;
    if first.status.success()
        && output
            .metadata()
            .map(|value| value.len() > 1024)
            .unwrap_or(false)
    {
        let _ = fs::remove_file(list_path);
        return Ok(());
    }
    let second = run(false)?;
    let _ = fs::remove_file(list_path);
    if second.status.success()
        && output
            .metadata()
            .map(|value| value.len() > 1024)
            .unwrap_or(false)
    {
        return Ok(());
    }
    let detail = String::from_utf8_lossy(&second.stderr);
    Err(format!("FFmpeg 合成失败：{}", excerpt(&detail, 1200)))
}

async fn compose_video_asset(
    state: &State<'_, AppState>,
    project_id: &str,
    asset_type: &str,
    entity_id: &str,
    source_paths: Vec<PathBuf>,
    prompt: &str,
) -> Result<(), String> {
    if source_paths.is_empty() {
        return Err("没有可合成的视频片段".to_string());
    }
    let ffmpeg = find_ffmpeg().ok_or_else(|| {
        "未检测到 FFmpeg。开发环境可安装 FFmpeg，正式安装包应把 ffmpeg 可执行文件放在青龙程序的 resources 目录。"
            .to_string()
    })?;
    let (asset_id, job_id) = begin_job(
        state, project_id, asset_type, entity_id, "", prompt, None, "compose",
    )?;
    let output = media_output_path(state, project_id, asset_type, entity_id, &job_id, "mp4")?;
    let list_path = output.with_extension(format!("{}.concat.txt", safe_component(&job_id)));
    let result = tauri::async_runtime::spawn_blocking({
        let ffmpeg = ffmpeg.clone();
        let output = output.clone();
        let list_path = list_path.clone();
        move || run_ffmpeg_concat(&ffmpeg, &source_paths, &output, &list_path)
    })
    .await
    .map_err(|error| format!("视频合成任务异常结束：{error}"))?;
    if let Err(error) = result {
        fail_job(state, &asset_id, &job_id, &error)?;
        return Err(error);
    }
    complete_asset(state, &asset_id, &job_id, &output, "video/mp4")
}

fn complete_video_path(
    state: &State<'_, AppState>,
    project_id: &str,
    asset_type: &str,
    entity_id: &str,
) -> Result<PathBuf, String> {
    let asset = stored_asset(state, project_id, asset_type, entity_id)?
        .ok_or_else(|| format!("缺少 {} 素材", entity_id))?;
    if asset.status != "complete" || asset.local_path.trim().is_empty() {
        return Err(format!("素材 {} 尚未生成完成", entity_id));
    }
    canonical_media_file(state, &asset.local_path)
}

#[tauri::command]
pub async fn compose_scene_video(
    state: State<'_, AppState>,
    project_id: String,
    scene_id: String,
) -> Result<VideoProductionState, String> {
    let workbench = video_plan::video_workbench_for_project(&state, &project_id)?;
    let scene = workbench
        .scenes
        .iter()
        .find(|scene| scene.id == scene_id)
        .ok_or_else(|| "场景不存在或正文已经变化，请刷新视频工坊".to_string())?;
    if scene.status != "ready" {
        return Err("该章节尚未完成或记忆分析已过期，暂不能合成场景视频".to_string());
    }
    let source_paths = scene
        .shots
        .iter()
        .map(|shot| complete_video_path(&state, &project_id, "shot_video", &shot.id))
        .collect::<Result<Vec<_>, _>>()?;
    let prompt = format!("合成第 {} 章场景：{}", scene.chapter_no, scene.title);
    compose_video_asset(
        &state,
        &project_id,
        "scene_video",
        &scene.id,
        source_paths,
        &prompt,
    )
    .await?;
    production_state(&state, &project_id)
}

#[tauri::command]
pub async fn compose_project_video(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<VideoProductionState, String> {
    let workbench = video_plan::video_workbench_for_project(&state, &project_id)?;
    let scenes = workbench
        .scenes
        .iter()
        .filter(|scene| scene.status == "ready" && !scene.shots.is_empty())
        .collect::<Vec<_>>();
    if scenes.is_empty() {
        return Err("当前项目没有可合成的场景".to_string());
    }
    let source_paths = scenes
        .iter()
        .map(|scene| complete_video_path(&state, &project_id, "scene_video", &scene.id))
        .collect::<Result<Vec<_>, _>>()?;
    let prompt = format!("合成项目成片：{}", workbench.title);
    compose_video_asset(
        &state,
        &project_id,
        "project_video",
        &project_id,
        source_paths,
        &prompt,
    )
    .await?;
    production_state(&state, &project_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cancellation_race_state() -> AppState {
        let connection = rusqlite::Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE video_assets (
                    id TEXT PRIMARY KEY, local_path TEXT NOT NULL DEFAULT '',
                    mime_type TEXT NOT NULL DEFAULT '', status TEXT NOT NULL,
                    remote_job_id TEXT NOT NULL DEFAULT '', progress INTEGER NOT NULL DEFAULT 0,
                    error TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL
                 );
                 CREATE TABLE video_jobs (
                    id TEXT PRIMARY KEY, asset_id TEXT NOT NULL,
                    remote_job_id TEXT NOT NULL DEFAULT '', status TEXT NOT NULL,
                    progress INTEGER NOT NULL DEFAULT 0, error TEXT NOT NULL DEFAULT '',
                    updated_at TEXT NOT NULL, finished_at TEXT
                 );",
            )
            .unwrap();
        AppState {
            db: std::sync::Mutex::new(connection),
            settings_path: PathBuf::new(),
            app_data_dir: PathBuf::new(),
            cancelled_scan_jobs: std::sync::Mutex::new(HashSet::new()),
        }
    }

    fn jpeg_dimensions(bytes: &[u8]) -> Option<(u16, u16)> {
        if !bytes.starts_with(&[0xff, 0xd8]) {
            return None;
        }
        let mut offset = 2usize;
        while offset + 4 <= bytes.len() {
            if bytes[offset] != 0xff {
                offset += 1;
                continue;
            }
            let marker = bytes[offset + 1];
            offset += 2;
            if matches!(marker, 0xd8 | 0xd9) {
                continue;
            }
            if marker == 0xda || offset + 2 > bytes.len() {
                break;
            }
            let length = u16::from_be_bytes([bytes[offset], bytes[offset + 1]]) as usize;
            if length < 2 || offset + length > bytes.len() {
                return None;
            }
            if matches!(
                marker,
                0xc0 | 0xc1
                    | 0xc2
                    | 0xc3
                    | 0xc5
                    | 0xc6
                    | 0xc7
                    | 0xc9
                    | 0xca
                    | 0xcb
                    | 0xcd
                    | 0xce
                    | 0xcf
            ) && length >= 7
            {
                let height = u16::from_be_bytes([bytes[offset + 3], bytes[offset + 4]]);
                let width = u16::from_be_bytes([bytes[offset + 5], bytes[offset + 6]]);
                return Some((width, height));
            }
            offset += length;
        }
        None
    }

    #[test]
    fn plain_http_is_only_allowed_for_loopback_media_services() {
        assert!(normalize_base_url("http://127.0.0.1:8188/v1").is_ok());
        assert!(normalize_base_url("http://localhost:3000/v1").is_ok());
        assert!(normalize_base_url("http://example.com/v1").is_err());
        assert_eq!(
            normalize_base_url("https://api.openai.com/v1/").unwrap(),
            "https://api.openai.com/v1"
        );
    }

    #[test]
    fn media_file_names_never_accept_path_separators() {
        assert_eq!(safe_component("../shot:1\\bad"), "___shot_1_bad");
    }

    #[test]
    fn video_duration_is_rounded_to_supported_values() {
        assert_eq!(video_seconds(3), "4");
        assert_eq!(video_seconds(6), "8");
        assert_eq!(video_seconds(9), "12");
    }

    #[test]
    fn video_create_request_uses_json_reference_object() {
        let payload = video_create_payload(
            "sora-2-pro",
            "保持人物外观一致",
            8,
            "1024x1792",
            "data:image/png;base64,cmVmZXJlbmNlLWltYWdl",
        );
        let client = media_client(5).unwrap();
        let request = build_video_create_request(
            &client,
            "https://api.openai.com/v1/videos",
            "test-key",
            &payload,
        )
        .unwrap();

        assert_eq!(request.method(), reqwest::Method::POST);
        assert_eq!(request.url().path(), "/v1/videos");
        let content_type = request
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap();
        assert_eq!(content_type, "application/json");
        assert!(!content_type.starts_with("multipart/form-data"));

        let body = request.body().and_then(|body| body.as_bytes()).unwrap();
        let actual: Value = serde_json::from_slice(body).unwrap();
        assert_eq!(actual["model"], "sora-2-pro");
        assert_eq!(actual["seconds"], "8");
        assert_eq!(actual["size"], "1024x1792");
        assert!(actual["input_reference"].is_object());
        assert_eq!(
            actual
                .pointer("/input_reference/image_url")
                .and_then(Value::as_str),
            Some("data:image/png;base64,cmVmZXJlbmNlLWltYWdl")
        );
    }

    #[test]
    fn video_headers_cannot_replace_a_real_container_signature() {
        assert!(video_format(&[], 4096, Some("video/mp4")).is_err());

        let mut mp4_prefix = vec![0, 0, 0, 24];
        mp4_prefix.extend_from_slice(b"ftypisom00000000");
        assert!(video_format(&mp4_prefix, 512, Some("video/mp4")).is_err());
        assert_eq!(
            video_format(&mp4_prefix, 4096, Some("application/octet-stream")).unwrap(),
            ("video/mp4", "mp4")
        );
    }

    #[test]
    fn storyboard_reference_is_normalized_to_the_video_dimensions() {
        if find_ffmpeg().is_none() {
            return;
        }
        let mut source = b"P6\n2 3\n255\n".to_vec();
        for _ in 0..6 {
            source.extend_from_slice(&[220, 40, 40]);
        }
        let output = normalized_video_reference(&source, "72x128").unwrap();
        assert!(output.starts_with(&[0xff, 0xd8, 0xff]));
        assert_eq!(jpeg_dimensions(&output), Some((72, 128)));
    }

    #[test]
    fn shot_references_resolve_by_stable_key_after_display_name_changes() {
        let characters = vec![VideoCharacter {
            id: "character-1".to_string(),
            name: "角色的新显示名".to_string(),
            aliases: vec!["旧显示名".to_string()],
            description: "固定外观".to_string(),
            chapter_no: 1,
            importance: 10,
            consistency_key: "ql-stable-key".to_string(),
            locked: true,
            conflicts: Vec::new(),
        }];
        let shot = VideoShot {
            id: "shot-1".to_string(),
            index: 1,
            summary: "测试镜头".to_string(),
            camera: "中景".to_string(),
            image_prompt: "测试图片".to_string(),
            video_prompt: "测试视频".to_string(),
            characters: vec!["旧显示名".to_string()],
            consistency_keys: vec!["ql-stable-key".to_string()],
            duration_seconds: 4,
        };

        let resolved = shot_reference_characters(&characters, &shot).unwrap();
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].id, "character-1");
        assert_eq!(resolved[0].name, "角色的新显示名");
    }

    #[test]
    fn cancelled_job_cannot_overwrite_a_newer_asset_generation() {
        let state = cancellation_race_state();
        {
            let connection = state.db.lock().unwrap();
            connection
                .execute(
                    "INSERT INTO video_assets(id,status,remote_job_id,progress,updated_at) VALUES('asset-1','in_progress','new-remote',7,'now')",
                    [],
                )
                .unwrap();
            connection
                .execute(
                    "INSERT INTO video_jobs(id,asset_id,remote_job_id,status,progress,updated_at,finished_at) VALUES('old-job','asset-1','old-remote','cancelled',0,'now','now')",
                    [],
                )
                .unwrap();
            connection
                .execute(
                    "INSERT INTO video_jobs(id,asset_id,remote_job_id,status,progress,updated_at) VALUES('new-job','asset-1','new-remote','in_progress',7,'now')",
                    [],
                )
                .unwrap();
        }

        let remote = RemoteVideo {
            id: "old-remote".to_string(),
            status: "completed".to_string(),
            progress: 100.0,
            error: None,
        };
        assert!(!update_remote_video(&state, "asset-1", "old-job", &remote).unwrap());

        let late_file = std::env::temp_dir().join(format!(
            "qinglong-cancelled-video-{}.mp4",
            db::new_id("test")
        ));
        fs::write(&late_file, b"late result").unwrap();
        complete_asset(&state, "asset-1", "old-job", &late_file, "video/mp4").unwrap();
        assert!(!late_file.exists());

        let connection = state.db.lock().unwrap();
        let asset: (String, String, i64, String) = connection
            .query_row(
                "SELECT status,remote_job_id,progress,local_path FROM video_assets WHERE id='asset-1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(
            asset,
            ("in_progress".into(), "new-remote".into(), 7, "".into())
        );
        let old_status: String = connection
            .query_row(
                "SELECT status FROM video_jobs WHERE id='old-job'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(old_status, "cancelled");
    }

    #[test]
    fn uncertain_submission_requires_an_explicit_user_decision() {
        let state = cancellation_race_state();
        {
            let connection = state.db.lock().unwrap();
            connection
                .execute(
                    "INSERT INTO video_assets(id,status,progress,updated_at) VALUES('asset-unknown','in_progress',0,'now')",
                    [],
                )
                .unwrap();
            connection
                .execute(
                    "INSERT INTO video_jobs(id,asset_id,status,progress,updated_at) VALUES('job-unknown','asset-unknown','in_progress',0,'now')",
                    [],
                )
                .unwrap();
        }

        let message =
            mark_submission_unknown(&state, "asset-unknown", "job-unknown", "response timed out")
                .unwrap();
        assert!(message.contains("请勿直接重试"));

        let connection = state.db.lock().unwrap();
        let job: (String, String) = connection
            .query_row(
                "SELECT status,error FROM video_jobs WHERE id='job-unknown'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(job.0, "submission_unknown");
        assert!(job.1.contains("供应商可能已经受理"));
        let asset_status: String = connection
            .query_row(
                "SELECT status FROM video_assets WHERE id='asset-unknown'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(asset_status, "failed");
    }

    #[test]
    fn image_signatures_are_checked_before_saving() {
        assert_eq!(image_mime(b"\x89PNG\r\n\x1a\nrest").unwrap().0, "image/png");
        assert_eq!(
            image_mime(&[0xff, 0xd8, 0xff, 0x00]).unwrap().0,
            "image/jpeg"
        );
        assert!(image_mime(b"not an image").is_none());
    }
}
