mod browser;
mod db;
mod deepseek_web;
mod engine;
mod media;
mod models;
mod scan;
mod video_plan;
mod zhipu_web;

use db::AppState;
use models::*;
use std::{fs, time::Duration};
use tauri::{Manager, State};

fn locked() -> String { "本地数据库锁定失败".into() }

#[tauri::command]
fn list_projects(state: State<'_, AppState>) -> Result<ProjectListResponse, String> {
    let settings = db::read_settings(&state.settings_path)?;
    let connection = state.db.lock().map_err(|_| locked())?;
    Ok(ProjectListResponse { projects: db::list_projects(&connection)?, engine: db::engine_info(&settings) })
}

#[tauri::command]
fn get_project_bundle(state: State<'_, AppState>, project_id: String) -> Result<ProjectBundle, String> {
    let settings = db::read_settings(&state.settings_path)?;
    let connection = state.db.lock().map_err(|_| locked())?;
    db::get_bundle(&connection, &project_id, db::engine_info(&settings))
}

#[tauri::command]
fn create_project(state: State<'_, AppState>, input: CreateProjectInput) -> Result<ProjectBundle, String> {
    let settings = db::read_settings(&state.settings_path)?;
    let connection = state.db.lock().map_err(|_| locked())?;
    let project_id = db::create_project(&connection, input)?;
    db::get_bundle(&connection, &project_id, db::engine_info(&settings))
}

#[tauri::command]
fn update_project_status(state: State<'_, AppState>, project_id: String, status: String) -> Result<ProjectBundle, String> {
    if !["ready", "paused"].contains(&status.as_str()) { return Err("不支持的项目状态".into()); }
    let settings = db::read_settings(&state.settings_path)?;
    let connection = state.db.lock().map_err(|_| locked())?;
    db::update_project(&connection, &project_id, None, Some(&status), None, None)?;
    db::get_bundle(&connection, &project_id, db::engine_info(&settings))
}

#[tauri::command]
async fn generate_next_step(state: State<'_, AppState>, project_id: String) -> Result<ProjectBundle, String> {
    engine::execute(state, project_id).await
}

#[tauri::command]
async fn assist_premise(state: State<'_, AppState>, input: PremiseAssistInput) -> Result<PremiseAssistResponse, String> {
    engine::assist_premise(state, input).await
}

#[tauri::command]
fn list_free_sessions(state: State<'_, AppState>) -> Result<Vec<FreeSession>, String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::list_free_sessions(&connection)
}

#[tauri::command]
fn create_free_session(state: State<'_, AppState>, input: CreateFreeSessionInput) -> Result<FreeSessionBundle, String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::create_free_session(&connection, input)
}

#[tauri::command]
fn get_free_session(state: State<'_, AppState>, session_id: String) -> Result<FreeSessionBundle, String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::get_free_session(&connection, &session_id)
}

#[tauri::command]
fn update_free_session(state: State<'_, AppState>, session_id: String, input: UpdateFreeSessionInput) -> Result<FreeSession, String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::update_free_session(&connection, &session_id, input)
}

#[tauri::command]
async fn send_free_message(state: State<'_, AppState>, input: FreeChatInput) -> Result<FreeSessionBundle, String> {
    engine::free_chat(state, input).await
}

#[tauri::command]
async fn create_project_from_free_session(state: State<'_, AppState>, session_id: String, kind: String) -> Result<ProjectBundle, String> {
    engine::create_project_from_free_session(state, session_id, kind).await
}

#[tauri::command]
fn delete_free_session(state: State<'_, AppState>, session_id: String) -> Result<(), String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::delete_free_session(&connection, &session_id)
}

#[tauri::command]
fn delete_free_message(state: State<'_, AppState>, message_id: String) -> Result<(), String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::delete_free_message(&connection, &message_id)
}

#[tauri::command]
fn save_free_message_as_artifact(state: State<'_, AppState>, input: SaveFreeMessageInput) -> Result<(), String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::save_free_message_as_artifact(&connection, input)
}

#[tauri::command]
fn update_chapter(state: State<'_, AppState>, chapter_id: String, input: UpdateChapterInput) -> Result<ProjectBundle, String> {
    let settings = db::read_settings(&state.settings_path)?;
    let mut connection = state.db.lock().map_err(|_| locked())?;
    let project_id = db::update_chapter(&mut connection, &chapter_id, input)?;
    db::get_bundle(&connection, &project_id, db::engine_info(&settings))
}

#[tauri::command]
fn list_chapter_revisions(state: State<'_, AppState>, chapter_id: String) -> Result<Vec<ChapterRevision>, String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::list_chapter_revisions(&connection, &chapter_id)
}

#[tauri::command]
fn restore_chapter_revision(state: State<'_, AppState>, chapter_id: String, revision_id: String) -> Result<ProjectBundle, String> {
    let settings = db::read_settings(&state.settings_path)?;
    let mut connection = state.db.lock().map_err(|_| locked())?;
    let project_id = db::restore_chapter_revision(&mut connection, &chapter_id, &revision_id)?;
    db::get_bundle(&connection, &project_id, db::engine_info(&settings))
}

#[tauri::command]
async fn reanalyze_chapter(state: State<'_, AppState>, chapter_id: String) -> Result<ProjectBundle, String> {
    engine::reanalyze_chapter(state, chapter_id).await
}

#[tauri::command]
async fn deslop_chapter(state: State<'_, AppState>, input: DeslopChapterInput) -> Result<ProjectBundle, String> {
    engine::deslop_chapter(state, input).await
}

#[tauri::command]
async fn assist_chapter(state: State<'_, AppState>, input: ChapterAssistInput) -> Result<ChapterAssistResponse, String> {
    engine::assist_chapter(state, input).await
}

#[tauri::command]
fn delete_entity(state: State<'_, AppState>, entity_type: String, entity_id: String) -> Result<(), String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::soft_delete(&connection, &entity_type, &entity_id)
}

#[tauri::command]
fn list_trash(state: State<'_, AppState>) -> Result<Vec<TrashItem>, String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::list_trash(&connection)
}

#[tauri::command]
fn restore_trash_item(state: State<'_, AppState>, trash_id: String) -> Result<(), String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::restore_trash(&connection, &trash_id)
}

#[tauri::command]
fn permanently_delete_trash_item(state: State<'_, AppState>, trash_id: String) -> Result<(), String> {
    let project_id = {
        let mut connection = state.db.lock().map_err(|_| locked())?;
        let target = db::trash_target(&connection, &trash_id)?;
        db::permanent_delete_trash(&mut connection, &trash_id)?;
        target.and_then(|(entity_type, entity_id)| (entity_type == "project").then_some(entity_id))
    };
    if let Some(project_id) = project_id {
        media::delete_project_media_files(&state, &project_id)?;
    }
    Ok(())
}

#[tauri::command]
fn empty_trash(state: State<'_, AppState>) -> Result<(), String> {
    let project_ids = {
        let mut connection = state.db.lock().map_err(|_| locked())?;
        let project_ids = db::list_trash(&connection)?
            .into_iter()
            .filter(|item| item.entity_type == "project")
            .map(|item| item.entity_id)
            .collect::<Vec<_>>();
        db::empty_trash(&mut connection)?;
        project_ids
    };
    for project_id in project_ids {
        media::delete_project_media_files(&state, &project_id)?;
    }
    Ok(())
}

#[tauri::command]
fn list_model_profiles(state: State<'_, AppState>) -> Result<Vec<ModelProfile>, String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::list_model_profiles(&connection)
}

#[tauri::command]
fn save_model_profile(state: State<'_, AppState>, input: SaveModelProfileInput) -> Result<ModelProfile, String> {
    let mut connection = state.db.lock().map_err(|_| locked())?;
    db::save_model_profile(&mut connection, input)
}

#[tauri::command]
fn open_official_url(url: String) -> Result<(), String> {
    let url = url.trim();
    if !matches!(
        url,
        "https://chat.deepseek.com/"
            | "https://chatglm.cn/main/alltoolsdetail?lang=zh"
    ) {
        return Err("不允许打开未登记的外部地址".into());
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|error| format!("无法打开系统浏览器：{error}"))?;
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map_err(|error| format!("无法打开系统浏览器：{error}"))?;
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|error| format!("无法打开系统浏览器：{error}"))?;
        return Ok(());
    }
    #[allow(unreachable_code)]
    Err("当前系统暂不支持打开外部链接".into())
}

#[tauri::command]
fn list_model_conversations(state: State<'_, AppState>) -> Result<Vec<ModelConversation>, String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::list_model_conversations(&connection, 500)
}

#[tauri::command]
fn delete_model_conversation(state: State<'_, AppState>, conversation_id: String) -> Result<(), String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::delete_model_conversation(&connection, &conversation_id)
}

#[tauri::command]
fn clear_model_conversations(state: State<'_, AppState>) -> Result<(), String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::clear_model_conversations(&connection)
}

#[tauri::command]
fn get_model_settings(state: State<'_, AppState>) -> Result<ModelSettings, String> {
    let settings = db::read_settings(&state.settings_path)?;
    let has_api_key = !settings.api_key.is_empty();
    Ok(ModelSettings {
          base_url: settings.base_url,
          model: settings.model,
          provider_name: settings.provider_name,
          adapter_mode: settings.adapter_mode,
          has_api_key,
          api_key: None,
          request_interval_ms: settings.request_interval_ms,
    })
}

#[tauri::command]
fn save_model_settings(state: State<'_, AppState>, settings: ModelSettings) -> Result<EngineInfo, String> {
    let current = db::read_settings(&state.settings_path)?;
    let adapter_mode = if settings.adapter_mode.trim().eq_ignore_ascii_case("deepseek_web") {
        "deepseek_web"
    } else if settings.adapter_mode.trim().eq_ignore_ascii_case("zhipu_web") {
        "zhipu_web"
    } else {
        "openai"
    };
    let stored = StoredModelSettings {
          profile_id: current.profile_id,
          base_url: if adapter_mode == "deepseek_web" { "https://chat.deepseek.com/api/v0".into() } else if adapter_mode == "zhipu_web" { "https://chatglm.cn/chatglm/backend-api".into() } else if settings.base_url.trim().is_empty() { "https://api.openai.com/v1".into() } else { settings.base_url.trim().trim_end_matches('/').to_string() },
          model: if adapter_mode == "deepseek_web" && settings.model.trim().is_empty() { "deepseek-web".into() } else if adapter_mode == "zhipu_web" && settings.model.trim().is_empty() { "chatglm".into() } else { settings.model.trim().to_string() },
          provider_name: if adapter_mode == "deepseek_web" && settings.provider_name.trim().is_empty() { "DeepSeek 网页反代".into() } else if adapter_mode == "zhipu_web" && settings.provider_name.trim().is_empty() { "智谱清言网页反代".into() } else { settings.provider_name.trim().to_string() },
          adapter_mode: adapter_mode.into(),
          request_interval_ms: settings.request_interval_ms.clamp(0, 300_000),
          conversation_db_path: current.conversation_db_path.clone(),
        api_key: settings.api_key.filter(|value| !value.trim().is_empty()).map(|value| db::normalize_bearer_token(&value)).unwrap_or(current.api_key),
    };
    db::write_settings(&state.settings_path, &stored)?;
    Ok(db::engine_info(&stored))
}

#[tauri::command]
fn list_skills(state: State<'_, AppState>) -> Result<Vec<SkillDefinition>, String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::list_skills(&connection)
}

#[tauri::command]
fn list_skill_versions(state: State<'_, AppState>, skill_id: String) -> Result<Vec<SkillVersion>, String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::list_skill_versions(&connection, &skill_id)
}

#[tauri::command]
fn save_skill_draft(state: State<'_, AppState>, input: SaveSkillDraftInput) -> Result<SkillVersion, String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::save_skill_draft(&connection, input)
}

#[tauri::command]
fn publish_skill_version(state: State<'_, AppState>, version_id: String, new_version: String) -> Result<SkillVersion, String> {
    let mut connection = state.db.lock().map_err(|_| locked())?;
    db::publish_skill_version(&mut connection, &version_id, &new_version)
}

#[tauri::command]
fn activate_skill_version(state: State<'_, AppState>, skill_id: String, version_id: String) -> Result<(), String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::activate_skill_version(&connection, &skill_id, &version_id)
}

#[tauri::command]
fn set_skill_enabled(state: State<'_, AppState>, skill_id: String, enabled: bool) -> Result<(), String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::set_skill_enabled(&connection, &skill_id, enabled)
}

fn frontmatter_version(markdown: &str) -> String {
    markdown.lines().find_map(|line| line.strip_prefix("version:").map(|value| value.trim().trim_matches(['\'', '"']).to_string())).filter(|value| !value.is_empty()).unwrap_or_else(|| "upstream".into())
}

async fn fetch_skill_markdown(client: &reqwest::Client, url: &str) -> Result<String, String> {
    let primary_error = match client.get(url).send().await {
        Ok(response) if response.status().is_success() => {
            return response.text().await.map_err(|error| error.to_string());
        }
        Ok(response) => format!("HTTP {}", response.status()),
        Err(error) => error.to_string(),
    };

    // reqwest does not automatically inherit every Windows system-proxy setup.
    // Invoke-WebRequest does, so use it as a transport fallback while retaining
    // normal TLS validation. CREATE_NO_WINDOW prevents a console flash.
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let url = url.to_string();
        let output = tauri::async_runtime::spawn_blocking(move || {
            std::process::Command::new("powershell.exe")
                .args([
                    "-NoLogo",
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false); $ProgressPreference='SilentlyContinue'; (Invoke-WebRequest -UseBasicParsing -Uri $env:QINGLONG_SKILL_URL -TimeoutSec 20).Content",
                ])
                .env("QINGLONG_SKILL_URL", &url)
                .creation_flags(CREATE_NO_WINDOW)
                .output()
        })
        .await
        .map_err(|error| format!("主请求失败：{primary_error}；系统网络回退任务失败：{error}"))?
        .map_err(|error| format!("主请求失败：{primary_error}；无法启动系统网络请求：{error}"))?;
        if output.status.success() {
            return String::from_utf8(output.stdout)
                .map_err(|error| format!("上游 Skill 不是有效 UTF-8：{error}"));
        }
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(format!("主请求失败：{primary_error}；系统网络回退失败：{detail}"));
    }

    #[cfg(not(target_os = "windows"))]
    Err(primary_error)
}

#[tauri::command]
async fn check_skill_updates(state: State<'_, AppState>) -> Result<SkillUpdateResult, String> {
    let skills = { let connection = state.db.lock().map_err(|_| locked())?; db::list_skills(&connection)? };
    let client = reqwest::Client::builder().timeout(Duration::from_secs(20)).user_agent("Qinglong-Story-Studio/0.2").build().map_err(|error| error.to_string())?;
    let mut created = 0_i64;
    let mut failures = Vec::new();
    for skill in &skills {
        let url = format!("https://raw.githubusercontent.com/worldwonderer/oh-story-claudecode/main/skills/{}/SKILL.md", skill.slug);
        let markdown = match fetch_skill_markdown(&client, &url).await {
            Ok(markdown) => markdown,
            Err(error) => {
                failures.push(format!("{}：{}", skill.slug, error));
                continue;
            }
        };
        let version = frontmatter_version(&markdown);
        let connection = state.db.lock().map_err(|_| locked())?;
        if db::import_upstream_skill_version(&connection, &skill.id, &markdown, &version, "github-main")? { created += 1; }
    }
    let message = if failures.is_empty() {
        if created > 0 {
            format!("发现 {created} 个上游版本，已保存为待审核草稿")
        } else {
            "未发现新的上游内容".into()
        }
    } else {
        let succeeded = skills.len().saturating_sub(failures.len());
        let first = failures.first().cloned().unwrap_or_default();
        format!("已检查 {succeeded} 个，失败 {} 个，新增 {created} 个草稿。首个错误：{first}", failures.len())
    };
    Ok(SkillUpdateResult { checked: skills.len() as i64, created, message })
}

#[tauri::command]
fn create_scan_job(state: State<'_, AppState>, input: CreateScanJobInput) -> Result<ScanJob, String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::create_scan_job(&connection, input)
}

#[tauri::command]
fn list_scan_jobs(state: State<'_, AppState>) -> Result<Vec<ScanJob>, String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::list_scan_jobs(&connection)
}

#[tauri::command]
fn get_scan_bundle(state: State<'_, AppState>, job_id: String) -> Result<ScanBundle, String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::get_scan_bundle(&connection, &job_id)
}

#[tauri::command]
fn attach_scan_report(state: State<'_, AppState>, project_id: String, report_id: String) -> Result<(), String> {
    let connection = state.db.lock().map_err(|_| locked())?;
    db::attach_scan_report(&connection, &project_id, &report_id)
}

fn safe_file_name(value: &str) -> String {
    value.chars().map(|character| if r#"<>:"/\|?*"#.contains(character) { '_' } else { character }).collect()
}

#[tauri::command]
fn export_novel(state: State<'_, AppState>, project_id: String) -> Result<Option<String>, String> {
    let (title, content) = { let connection = state.db.lock().map_err(|_| locked())?; db::export_text(&connection, &project_id)? };
    let file_name = format!("{}.txt", safe_file_name(&title));
    let Some(path) = rfd::FileDialog::new().set_title("导出小说正文").set_file_name(&file_name).add_filter("文本文件", &["txt"]).save_file() else { return Ok(None); };
    fs::write(&path, content).map_err(|error| format!("写入导出文件失败：{}", error))?;
    Ok(Some(path.to_string_lossy().to_string()))
}

#[tauri::command]
fn export_free_session(state: State<'_, AppState>, session_id: String) -> Result<Option<String>, String> {
    let (title, content) = {
        let connection = state.db.lock().map_err(|_| locked())?;
        db::free_session_export(&connection, &session_id)?
    };
    let file_name = format!("{}.md", safe_file_name(&title));
    let Some(path) = rfd::FileDialog::new().set_title("导出自由创作会话").set_file_name(&file_name).add_filter("Markdown 文件", &["md"]).save_file() else {
        return Ok(None);
    };
    fs::write(&path, content).map_err(|error| format!("写入导出文件失败：{}", error))?;
    Ok(Some(path.to_string_lossy().to_string()))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let app_data = app.path().app_data_dir()?;
            let state = db::initialize(app_data.join("qinglong-story.db"), app_data.join("model-settings.json")).map_err(std::io::Error::other)?;
            app.manage(state);
            media::start_video_job_monitor(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
        list_projects, get_project_bundle, create_project, update_project_status, generate_next_step,
            assist_premise,
            list_free_sessions, create_free_session, get_free_session, update_free_session, send_free_message,
            create_project_from_free_session,
            delete_free_session, delete_free_message, save_free_message_as_artifact,
            update_chapter, list_chapter_revisions, restore_chapter_revision, reanalyze_chapter, deslop_chapter, assist_chapter,
            delete_entity, list_trash, restore_trash_item, permanently_delete_trash_item, empty_trash,
            list_model_profiles, save_model_profile, list_model_conversations, delete_model_conversation, clear_model_conversations,
            open_official_url,
            get_model_settings, save_model_settings,
            list_skills, list_skill_versions, save_skill_draft, publish_skill_version, activate_skill_version, set_skill_enabled, check_skill_updates,
            create_scan_job, list_scan_jobs, get_scan_bundle, scan::run_scan_job, scan::cancel_scan_job, attach_scan_report,
            browser::get_browser_status, browser::launch_scan_browser,
            video_plan::get_video_workbench,
            media::get_video_production, media::list_media_profiles, media::save_media_profile, media::delete_media_profile,
            media::save_video_project_settings, media::generate_character_reference,
            media::import_character_reference, media::generate_storyboard_image,
            media::start_shot_video, media::refresh_video_jobs,
            media::abandon_video_job,
            media::get_video_asset_preview_path, media::export_video_asset,
            media::compose_scene_video, media::compose_project_video,
            export_novel, export_free_session
        ])
        .run(tauri::generate_context!())
        .expect("青龙小说助手启动失败");
}
