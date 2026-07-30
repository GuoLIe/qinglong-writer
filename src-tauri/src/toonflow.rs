use crate::{
    db::{self, AppState},
    models::{Chapter, EngineInfo, MemoryItem, ProjectBundle},
};
use chrono::Utc;
use reqwest::{redirect::Policy, Client, Url};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, time::Duration};
use tauri::State;

const TRANSFER_FORMAT_VERSION: &str = "qinglong.toonflow-transfer/v1";
const DEFAULT_ASPECT_RATIO: &str = "9:16";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoCharacter {
    pub id: String,
    pub name: String,
    pub description: String,
    pub chapter_no: i64,
    pub importance: i64,
    pub consistency_key: String,
    pub locked: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoScene {
    pub id: String,
    pub chapter_no: i64,
    pub title: String,
    pub summary: String,
    pub characters: Vec<String>,
    pub shot_count: i64,
    pub status: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoWorkbenchStats {
    pub characters: i64,
    pub scenes: i64,
    pub storyboards: i64,
    pub tasks: i64,
    pub completed_chapters: i64,
    pub total_chapters: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoWorkbench {
    pub project_id: String,
    pub title: String,
    pub format_version: String,
    pub aspect_ratio: String,
    pub characters: Vec<VideoCharacter>,
    pub scenes: Vec<VideoScene>,
    pub stats: VideoWorkbenchStats,
    pub warnings: Vec<String>,
    pub ready: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToonflowServiceStatus {
    pub reachable: bool,
    pub base_url: String,
    pub http_status: Option<u16>,
    pub version: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToonflowSyncResult {
    pub toonflow_project_id: i64,
    pub project_name: String,
    pub chapters_synced: i64,
    pub characters_synced: i64,
    pub message: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ToonflowTransferPackage {
    schema_version: String,
    generated_at: String,
    source_app: String,
    integration_mode: String,
    license_notice: String,
    project: TransferProject,
    chapters: Vec<TransferChapter>,
    workbench: VideoWorkbench,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TransferProject {
    id: String,
    title: String,
    genre: String,
    platform: String,
    premise: String,
    tone: String,
    kind: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TransferChapter {
    source_id: String,
    chapter_no: i64,
    title: String,
    outline: String,
    content: String,
    summary: String,
    status: String,
}

#[derive(Debug, Deserialize)]
struct ApiEnvelope<T> {
    code: i64,
    data: T,
    #[serde(default)]
    message: String,
}

#[derive(Debug, Deserialize)]
struct LoginData {
    token: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteProject {
    id: i64,
    name: Option<String>,
    create_time: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteNovel {
    id: i64,
    #[serde(default)]
    index: i64,
    #[serde(default)]
    chapter: String,
    event: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RemoteAsset {
    id: i64,
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RemoteAssetPage {
    data: Vec<RemoteAsset>,
}

fn stable_key(project_id: &str, value: &str) -> String {
    let digest = md5::compute(format!("{project_id}:{value}"));
    format!("ql-{:x}", digest)[..15].to_string()
}

fn excerpt(value: &str, max_chars: usize) -> String {
    let trimmed = value.trim();
    let mut result = trimmed.chars().take(max_chars).collect::<String>();
    if trimmed.chars().count() > max_chars {
        result.push('…');
    }
    result
}

fn estimated_shots(chapter: &Chapter) -> i64 {
    let source = if chapter.content.trim().is_empty() {
        chapter.outline.as_str()
    } else {
        chapter.content.as_str()
    };
    let characters = source.chars().filter(|character| !character.is_whitespace()).count() as i64;
    ((characters + 449) / 450).clamp(1, 12)
}

fn merge_character_memories(project_id: &str, memory: &[MemoryItem]) -> Vec<VideoCharacter> {
    #[derive(Default)]
    struct CharacterAggregate {
        name: String,
        descriptions: Vec<String>,
        first_chapter: i64,
        importance: i64,
    }

    let mut grouped: BTreeMap<String, CharacterAggregate> = BTreeMap::new();
    for item in memory.iter().filter(|item| item.r#type == "character" && item.state != "archived") {
        let name = item.title.trim();
        if name.is_empty() {
            continue;
        }
        let normalized = name.to_lowercase();
        let aggregate = grouped.entry(normalized).or_default();
        if aggregate.name.is_empty() {
            aggregate.name = name.to_string();
        }
        if aggregate.first_chapter == 0 || (item.chapter_no > 0 && item.chapter_no < aggregate.first_chapter) {
            aggregate.first_chapter = item.chapter_no;
        }
        aggregate.importance = aggregate.importance.max(item.importance);
        let description = item.content.trim();
        if !description.is_empty() && !aggregate.descriptions.iter().any(|existing| existing == description) {
            aggregate.descriptions.push(description.to_string());
        }
    }

    let mut characters = grouped
        .into_values()
        .map(|aggregate| {
            let consistency_key = stable_key(project_id, &aggregate.name.to_lowercase());
            VideoCharacter {
                id: consistency_key.clone(),
                name: aggregate.name,
                description: aggregate.descriptions.join("；"),
                chapter_no: aggregate.first_chapter,
                importance: aggregate.importance,
                consistency_key,
                locked: true,
            }
        })
        .collect::<Vec<_>>();
    characters.sort_by(|left, right| right.importance.cmp(&left.importance).then_with(|| left.name.cmp(&right.name)));
    characters
}

fn build_scene(project_id: &str, chapter: &Chapter, characters: &[VideoCharacter]) -> VideoScene {
    let text = format!("{}\n{}\n{}", chapter.title, chapter.summary, chapter.content);
    let mentioned = characters
        .iter()
        .filter(|character| text.contains(&character.name))
        .map(|character| character.name.clone())
        .collect::<Vec<_>>();
    let summary_source = if chapter.summary.trim().is_empty() {
        if chapter.outline.trim().is_empty() {
            chapter.content.as_str()
        } else {
            chapter.outline.as_str()
        }
    } else {
        chapter.summary.as_str()
    };
    let ready = chapter.status == "complete" && !chapter.content.trim().is_empty();
    VideoScene {
        id: stable_key(project_id, &format!("chapter-{}", chapter.chapter_no)),
        chapter_no: chapter.chapter_no,
        title: chapter.title.clone(),
        summary: excerpt(summary_source, 180),
        characters: mentioned,
        shot_count: estimated_shots(chapter),
        status: if ready { "ready" } else { "draft" }.to_string(),
    }
}

fn build_workbench(bundle: &ProjectBundle) -> VideoWorkbench {
    let characters = merge_character_memories(&bundle.project.id, &bundle.memory);
    let scenes = bundle
        .chapters
        .iter()
        .filter(|chapter| {
            !chapter.content.trim().is_empty()
                || !chapter.outline.trim().is_empty()
                || !chapter.summary.trim().is_empty()
        })
        .map(|chapter| build_scene(&bundle.project.id, chapter, &characters))
        .collect::<Vec<_>>();
    let completed_chapters = bundle
        .chapters
        .iter()
        .filter(|chapter| chapter.status == "complete" && !chapter.content.trim().is_empty())
        .count() as i64;
    let storyboards = scenes.iter().map(|scene| scene.shot_count).sum::<i64>();
    let tasks = scenes
        .iter()
        .filter(|scene| scene.status == "ready")
        .map(|scene| scene.shot_count)
        .sum::<i64>();
    let mut warnings = Vec::new();
    if completed_chapters == 0 {
        warnings.push("尚无已完成正文，需先生成至少一章才能同步视频生产流程。".to_string());
    }
    if characters.is_empty() {
        warnings.push("尚未形成角色记忆卡；长篇视频在生成前应先补齐角色外观与身份设定。".to_string());
    }
    let stale = bundle
        .chapters
        .iter()
        .filter(|chapter| chapter.analysis_status == "stale")
        .count();
    if stale > 0 {
        warnings.push(format!("{stale} 个章节的记忆分析已过期，重新分析后人物一致性更可靠。"));
    }
    if characters.iter().any(|character| character.description.trim().is_empty()) {
        warnings.push("部分角色缺少固定外观描述，同步后请先完善角色锚点并选定统一参考图。".to_string());
    }
    let ready = completed_chapters > 0 && !characters.is_empty();
    VideoWorkbench {
        project_id: bundle.project.id.clone(),
        title: bundle.project.title.clone(),
        format_version: TRANSFER_FORMAT_VERSION.to_string(),
        aspect_ratio: DEFAULT_ASPECT_RATIO.to_string(),
        stats: VideoWorkbenchStats {
            characters: characters.len() as i64,
            scenes: scenes.len() as i64,
            storyboards,
            tasks,
            completed_chapters,
            total_chapters: bundle.chapters.len() as i64,
        },
        characters,
        scenes,
        warnings,
        ready,
    }
}

fn load_bundle(state: &State<'_, AppState>, project_id: &str) -> Result<ProjectBundle, String> {
    let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
    let mut bundle = db::get_bundle(
        &connection,
        project_id,
        EngineInfo {
            mode: "local".to_string(),
            provider: "青龙视频工坊".to_string(),
        },
    )?;
    // The normal project view intentionally caps memory rows for UI speed.
    // Video continuity must inspect the complete character history of a long novel.
    bundle.memory = db::list_video_character_memory(&connection, project_id)?;
    Ok(bundle)
}

#[tauri::command]
pub fn get_video_workbench(state: State<'_, AppState>, project_id: String) -> Result<VideoWorkbench, String> {
    let bundle = load_bundle(&state, &project_id)?;
    Ok(build_workbench(&bundle))
}

fn safe_file_name(value: &str) -> String {
    value
        .chars()
        .map(|character| if r#"<>:"/\|?*"#.contains(character) { '_' } else { character })
        .collect()
}

#[tauri::command]
pub fn export_toonflow_package(state: State<'_, AppState>, project_id: String) -> Result<Option<String>, String> {
    let bundle = load_bundle(&state, &project_id)?;
    let workbench = build_workbench(&bundle);
    let package = ToonflowTransferPackage {
        schema_version: TRANSFER_FORMAT_VERSION.to_string(),
        generated_at: Utc::now().to_rfc3339(),
        source_app: "Qinglong Story Studio".to_string(),
        integration_mode: "independent loopback connector".to_string(),
        license_notice: "此文件不包含 Toonflow 源码、模型或素材；使用 Toonflow 前请自行安装并遵守其许可证及补充商业条款。".to_string(),
        project: TransferProject {
            id: bundle.project.id.clone(),
            title: bundle.project.title.clone(),
            genre: bundle.project.genre.clone(),
            platform: bundle.project.platform.clone(),
            premise: bundle.project.premise.clone(),
            tone: bundle.project.tone.clone(),
            kind: bundle.project.kind.clone(),
        },
        chapters: bundle
            .chapters
            .iter()
            .filter(|chapter| !chapter.content.trim().is_empty() || !chapter.outline.trim().is_empty())
            .map(|chapter| TransferChapter {
                source_id: chapter.id.clone(),
                chapter_no: chapter.chapter_no,
                title: chapter.title.clone(),
                outline: chapter.outline.clone(),
                content: chapter.content.clone(),
                summary: chapter.summary.clone(),
                status: chapter.status.clone(),
            })
            .collect(),
        workbench,
    };
    let content = serde_json::to_string_pretty(&package).map_err(|error| format!("生成 Toonflow 交接包失败：{error}"))?;
    let file_name = format!("{}-toonflow.json", safe_file_name(&bundle.project.title));
    let Some(path) = rfd::FileDialog::new()
        .set_title("导出 Toonflow 交接包")
        .set_file_name(&file_name)
        .add_filter("JSON 数据包", &["json"])
        .save_file()
    else {
        return Ok(None);
    };
    fs::write(&path, content).map_err(|error| format!("写入 Toonflow 交接包失败：{error}"))?;
    Ok(Some(path.to_string_lossy().to_string()))
}

fn normalize_loopback_base(base_url: &str) -> Result<Url, String> {
    let input = base_url.trim();
    if input.is_empty() {
        return Err("请输入 Toonflow 本地服务地址".to_string());
    }
    let mut url = Url::parse(input).map_err(|_| "Toonflow 服务地址格式无效".to_string())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("Toonflow 服务地址仅支持 http 或 https".to_string());
    }
    let host = url.host_str().unwrap_or_default();
    if !matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]") {
        return Err("为避免凭据泄露，连接器只允许访问本机 Toonflow 服务".to_string());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("请勿在 Toonflow 服务地址中包含用户名或密码".to_string());
    }
    url.set_path("/");
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

fn local_client(timeout_seconds: u64) -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(timeout_seconds))
        .redirect(Policy::none())
        .user_agent("Qinglong-Story-Studio/0.2 Toonflow-Connector")
        .build()
        .map_err(|error| format!("初始化 Toonflow 连接器失败：{error}"))
}

fn response_error(status: reqwest::StatusCode, value: &Value) -> String {
    let message = value
        .get("message")
        .and_then(Value::as_str)
        .or_else(|| value.get("error").and_then(Value::as_str))
        .unwrap_or("未返回错误详情");
    format!("Toonflow 请求失败（HTTP {}）：{}", status.as_u16(), excerpt(message, 240))
}

async fn post_api<T: DeserializeOwned>(
    client: &Client,
    base: &Url,
    path: &str,
    token: Option<&str>,
    body: Value,
) -> Result<T, String> {
    let endpoint = base.join(path).map_err(|error| format!("构造 Toonflow API 地址失败：{error}"))?;
    let mut request = client.post(endpoint).json(&body);
    if let Some(token) = token {
        request = request.header(reqwest::header::AUTHORIZATION, token);
    }
    let response = request.send().await.map_err(|error| format!("无法连接 Toonflow：{error}"))?;
    let status = response.status();
    let value = response
        .json::<Value>()
        .await
        .map_err(|error| format!("Toonflow 返回了无法解析的响应：{error}"))?;
    if !status.is_success() {
        return Err(response_error(status, &value));
    }
    let envelope: ApiEnvelope<T> =
        serde_json::from_value(value).map_err(|error| format!("Toonflow 响应结构不兼容：{error}"))?;
    if envelope.code != 200 {
        return Err(format!("Toonflow 请求失败：{}", envelope.message));
    }
    Ok(envelope.data)
}

#[tauri::command]
pub async fn check_toonflow_service(base_url: String) -> Result<ToonflowServiceStatus, String> {
    let base = normalize_loopback_base(&base_url)?;
    let client = local_client(5)?;
    let response = match client.get(base.clone()).send().await {
        Ok(response) => response,
        Err(error) => {
            return Ok(ToonflowServiceStatus {
                reachable: false,
                base_url: base.to_string().trim_end_matches('/').to_string(),
                http_status: None,
                version: None,
                message: format!("未检测到 Toonflow 本地服务：{error}"),
            });
        }
    };
    let status = response.status();
    Ok(ToonflowServiceStatus {
        reachable: true,
        base_url: base.to_string().trim_end_matches('/').to_string(),
        http_status: Some(status.as_u16()),
        version: None,
        message: if status.is_success() {
            "已检测到 Toonflow 本地服务；登录后即可同步。".to_string()
        } else {
            format!("已连接本机服务（HTTP {}），请确认该地址是否为 Toonflow。", status.as_u16())
        },
    })
}

fn remote_project_name(bundle: &ProjectBundle) -> String {
    format!(
        "{} [青龙:{}]",
        bundle.project.title.trim(),
        &stable_key(&bundle.project.id, "toonflow-project")[..11]
    )
}

fn project_payload(bundle: &ProjectBundle, name: &str) -> Value {
    json!({
        "projectType": "novel",
        "name": name,
        "intro": bundle.project.premise,
        "type": bundle.project.genre,
        "artStyle": bundle.project.tone,
        "directorManual": "",
        "videoRatio": DEFAULT_ASPECT_RATIO,
        "imageModel": "",
        "videoModel": "",
        "imageQuality": "2K",
        "mode": "normal"
    })
}

fn chapter_name(bundle: &ProjectBundle, chapter: &Chapter) -> String {
    let unit = if bundle.project.kind == "short" { "节" } else { "章" };
    format!("[青龙#{}] 第{}{} {}", chapter.chapter_no, chapter.chapter_no, unit, chapter.title.trim())
}

fn character_prompt(character: &VideoCharacter) -> String {
    format!(
        "人物一致性锚点。姓名：{}。固定设定：{}。跨镜头始终保持脸型、发型、发色、年龄、体型、服饰标识与主色方案一致；只允许表情、姿势和环境光变化。",
        character.name,
        if character.description.trim().is_empty() {
            "待补充固定外观"
        } else {
            character.description.as_str()
        }
    )
}

#[tauri::command]
pub async fn sync_project_to_toonflow(
    state: State<'_, AppState>,
    project_id: String,
    base_url: String,
    username: String,
    password: String,
) -> Result<ToonflowSyncResult, String> {
    if username.trim().is_empty() || password.is_empty() {
        return Err("请输入 Toonflow 用户名和密码".to_string());
    }
    let base = normalize_loopback_base(&base_url)?;
    let bundle = load_bundle(&state, &project_id)?;
    let workbench = build_workbench(&bundle);
    let completed = bundle
        .chapters
        .iter()
        .filter(|chapter| chapter.status == "complete" && !chapter.content.trim().is_empty())
        .cloned()
        .collect::<Vec<_>>();
    if completed.is_empty() {
        return Err("至少需要一章已完成正文才能同步到 Toonflow".to_string());
    }

    let client = local_client(30)?;
    let login: LoginData = post_api(
        &client,
        &base,
        "api/login/login",
        None,
        json!({ "username": username.trim(), "password": password }),
    )
    .await?;
    if login.token.trim().is_empty() {
        return Err("Toonflow 登录成功但未返回访问令牌".to_string());
    }
    let token = login.token;
    let name = remote_project_name(&bundle);
    let mut projects: Vec<RemoteProject> =
        post_api(&client, &base, "api/project/getProject", Some(&token), json!({})).await?;
    projects.sort_by_key(|project| project.create_time.unwrap_or_default());
    let mut remote = projects
        .into_iter()
        .rev()
        .find(|project| project.name.as_deref() == Some(name.as_str()));
    if remote.is_none() {
        let _: Value = post_api(
            &client,
            &base,
            "api/project/addProject",
            Some(&token),
            project_payload(&bundle, &name),
        )
        .await?;
        let mut refreshed: Vec<RemoteProject> =
            post_api(&client, &base, "api/project/getProject", Some(&token), json!({})).await?;
        refreshed.sort_by_key(|project| project.create_time.unwrap_or_default());
        remote = refreshed
            .into_iter()
            .rev()
            .find(|project| project.name.as_deref() == Some(name.as_str()));
    }
    let remote = remote.ok_or_else(|| "Toonflow 已创建项目，但无法读取新项目编号".to_string())?;

    let mut edit_payload = project_payload(&bundle, &name);
    edit_payload["id"] = json!(remote.id);
    let _: Value = post_api(
        &client,
        &base,
        "api/project/editProject",
        Some(&token),
        edit_payload,
    )
    .await?;

    let existing_novels: Vec<RemoteNovel> = post_api(
        &client,
        &base,
        "api/novel/getNovelData",
        Some(&token),
        json!({ "projectId": remote.id }),
    )
    .await?;
    let mut missing = Vec::new();
    for chapter in &completed {
        let marker = format!("[青龙#{}]", chapter.chapter_no);
        if let Some(existing) = existing_novels.iter().find(|item| item.chapter.starts_with(&marker)) {
            let _: Value = post_api(
                &client,
                &base,
                "api/novel/updateNovel",
                Some(&token),
                json!({
                    "id": existing.id,
                    "index": existing.index,
                    "reel": "青龙小说助手同步",
                    "chapter": chapter_name(&bundle, chapter),
                    "chapterData": chapter.content,
                    "event": existing.event.clone().unwrap_or_default()
                }),
            )
            .await?;
        } else {
            missing.push(json!({
                "index": chapter.chapter_no,
                "reel": "青龙小说助手同步",
                "chapter": chapter_name(&bundle, chapter),
                "chapterData": chapter.content
            }));
        }
    }
    for chunk in missing.chunks(20) {
        let _: Value = post_api(
            &client,
            &base,
            "api/novel/addNovel",
            Some(&token),
            json!({ "projectId": remote.id, "data": chunk }),
        )
        .await?;
    }

    let asset_page: RemoteAssetPage = post_api(
        &client,
        &base,
        "api/assets/getAssetsApi",
        Some(&token),
        json!({ "projectId": remote.id, "type": "role", "page": 1, "limit": 5000 }),
    )
    .await?;
    for character in &workbench.characters {
        let prompt = character_prompt(character);
        let remark = format!(
            "由青龙小说助手同步；一致性键：{}。生成首张定稿图后，请在该角色全部镜头复用同一参考图。",
            character.consistency_key
        );
        if let Some(existing) = asset_page.data.iter().find(|asset| asset.name.as_deref() == Some(character.name.as_str())) {
            let _: Value = post_api(
                &client,
                &base,
                "api/assets/updateAssets",
                Some(&token),
                json!({
                    "id": existing.id,
                    "name": character.name,
                    "describe": character.description,
                    "remark": remark,
                    "prompt": prompt
                }),
            )
            .await?;
        } else {
            let _: Value = post_api(
                &client,
                &base,
                "api/assets/addAssets",
                Some(&token),
                json!({
                    "name": character.name,
                    "describe": character.description,
                    "type": "role",
                    "projectId": remote.id,
                    "remark": remark,
                    "prompt": prompt
                }),
            )
            .await?;
        }
    }

    Ok(ToonflowSyncResult {
        toonflow_project_id: remote.id,
        project_name: name,
        chapters_synced: completed.len() as i64,
        characters_synced: workbench.characters.len() as i64,
        message: format!(
            "已同步 {} 章正文和 {} 个角色一致性锚点；下一步可在 Toonflow 中生成剧本、分镜与视频。",
            completed.len(),
            workbench.characters.len()
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::{build_workbench, normalize_loopback_base, stable_key};
    use crate::models::{
        Chapter, EngineInfo, MemoryItem, ProjectBundle, StoryProject,
    };

    fn sample_bundle() -> ProjectBundle {
        ProjectBundle {
            project: StoryProject {
                id: "project-long".into(),
                title: "长篇测试".into(),
                genre: "奇幻".into(),
                platform: "短视频".into(),
                premise: "守城者寻找失踪的导师。".into(),
                tone: "电影感".into(),
                target_words: 100_000,
                total_chapters: 50,
                current_chapter: 1,
                stage: "drafting".into(),
                status: "ready".into(),
                progress: 10,
                created_at: "2026-01-01T00:00:00Z".into(),
                updated_at: "2026-01-01T00:00:00Z".into(),
                kind: "long".into(),
            },
            artifacts: Vec::new(),
            chapters: vec![Chapter {
                id: "chapter-1".into(),
                project_id: "project-long".into(),
                chapter_no: 1,
                title: "雨夜入城".into(),
                outline: "林舟在雨夜入城。".into(),
                content: "林舟披着旧黑斗篷，在雨夜走入城门。".into(),
                summary: "林舟抵达边城。".into(),
                status: "complete".into(),
                word_count: 18,
                review_score: 90,
                created_at: "2026-01-01T00:00:00Z".into(),
                updated_at: "2026-01-01T00:00:00Z".into(),
                analysis_status: "current".into(),
            }],
            memory: vec![
                MemoryItem {
                    id: "memory-1".into(),
                    project_id: "project-long".into(),
                    chapter_no: 1,
                    r#type: "character".into(),
                    title: "林舟".into(),
                    content: "二十七岁，黑色短发，左眉有浅疤，常穿旧黑斗篷。".into(),
                    state: "active".into(),
                    importance: 10,
                    created_at: "2026-01-01T00:00:00Z".into(),
                },
                MemoryItem {
                    id: "memory-2".into(),
                    project_id: "project-long".into(),
                    chapter_no: 8,
                    r#type: "character".into(),
                    title: "林舟".into(),
                    content: "佩戴银色旧戒指。".into(),
                    state: "active".into(),
                    importance: 9,
                    created_at: "2026-01-08T00:00:00Z".into(),
                },
            ],
            runs: Vec::new(),
            issues: Vec::new(),
            engine: EngineInfo {
                mode: "local".into(),
                provider: "test".into(),
            },
            short_spec: None,
        }
    }

    #[test]
    fn consistency_key_is_stable_and_scoped_to_project() {
        let first = stable_key("project-a", "hero");
        assert_eq!(first, stable_key("project-a", "hero"));
        assert_ne!(first, stable_key("project-b", "hero"));
        assert!(first.starts_with("ql-"));
    }

    #[test]
    fn connector_only_accepts_loopback_hosts() {
        assert!(normalize_loopback_base("http://127.0.0.1:10588").is_ok());
        assert!(normalize_loopback_base("http://localhost:10588").is_ok());
        assert!(normalize_loopback_base("http://[::1]:10588").is_ok());
        assert!(normalize_loopback_base("https://example.com").is_err());
        assert!(normalize_loopback_base("file:///tmp/toonflow").is_err());
    }

    #[test]
    fn workbench_merges_character_facts_into_one_locked_anchor() {
        let workbench = build_workbench(&sample_bundle());
        assert!(workbench.ready);
        assert_eq!(workbench.characters.len(), 1);
        assert!(workbench.characters[0].locked);
        assert!(workbench.characters[0].description.contains("左眉有浅疤"));
        assert!(workbench.characters[0].description.contains("银色旧戒指"));
        assert_eq!(workbench.scenes[0].characters, vec!["林舟"]);
        assert_eq!(workbench.stats.completed_chapters, 1);
    }
}
