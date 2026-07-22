mod db;
mod engine;
mod models;

use db::AppState;
use models::*;
use std::fs;
use tauri::{Manager, State};

#[tauri::command]
fn list_projects(state: State<'_, AppState>) -> Result<ProjectListResponse, String> {
    let settings = db::read_settings(&state.settings_path);
    let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
    Ok(ProjectListResponse {
        projects: db::list_projects(&connection)?,
        engine: db::engine_info(&settings),
    })
}

#[tauri::command]
fn get_project_bundle(state: State<'_, AppState>, project_id: String) -> Result<ProjectBundle, String> {
    let settings = db::read_settings(&state.settings_path);
    let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
    db::get_bundle(&connection, &project_id, db::engine_info(&settings))
}

#[tauri::command]
fn create_project(state: State<'_, AppState>, input: CreateProjectInput) -> Result<ProjectBundle, String> {
    let settings = db::read_settings(&state.settings_path);
    let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
    let project_id = db::create_project(&connection, input)?;
    db::get_bundle(&connection, &project_id, db::engine_info(&settings))
}

#[tauri::command]
fn update_project_status(state: State<'_, AppState>, project_id: String, status: String) -> Result<ProjectBundle, String> {
    if status != "ready" && status != "paused" {
        return Err("不支持的项目状态".into());
    }
    let settings = db::read_settings(&state.settings_path);
    let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
    db::update_project(&connection, &project_id, None, Some(&status), None, None)?;
    db::get_bundle(&connection, &project_id, db::engine_info(&settings))
}

#[tauri::command]
async fn generate_next_step(state: State<'_, AppState>, project_id: String) -> Result<ProjectBundle, String> {
    engine::execute(state, project_id).await
}

#[tauri::command]
fn get_model_settings(state: State<'_, AppState>) -> ModelSettings {
    let settings = db::read_settings(&state.settings_path);
    ModelSettings {
        base_url: settings.base_url,
        model: settings.model,
        provider_name: settings.provider_name,
        has_api_key: !settings.api_key.is_empty(),
        api_key: None,
    }
}

#[tauri::command]
fn save_model_settings(state: State<'_, AppState>, settings: ModelSettings) -> Result<EngineInfo, String> {
    let current = db::read_settings(&state.settings_path);
    let stored = StoredModelSettings {
        base_url: if settings.base_url.trim().is_empty() { "https://api.openai.com/v1".into() } else { settings.base_url.trim().trim_end_matches('/').to_string() },
        model: settings.model.trim().to_string(),
        provider_name: settings.provider_name.trim().to_string(),
        api_key: settings.api_key.filter(|value| !value.trim().is_empty()).map(|value| value.trim().to_string()).unwrap_or(current.api_key),
    };
    db::write_settings(&state.settings_path, &stored)?;
    Ok(db::engine_info(&stored))
}

fn safe_file_name(value: &str) -> String {
    value.chars().map(|character| if r#"<>:"/\|?*"#.contains(character) { '_' } else { character }).collect()
}

#[tauri::command]
fn export_novel(state: State<'_, AppState>, project_id: String) -> Result<Option<String>, String> {
    let (title, content) = {
        let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
        db::export_text(&connection, &project_id)?
    };
    let file_name = format!("{}.txt", safe_file_name(&title));
    let Some(path) = rfd::FileDialog::new().set_title("导出小说正文").set_file_name(&file_name).add_filter("文本文件", &["txt"]).save_file() else {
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
            let state = db::initialize(app_data.join("qinglong-story.db"), app_data.join("model-settings.json"))
                .map_err(std::io::Error::other)?;
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_projects,
            get_project_bundle,
            create_project,
            update_project_status,
            generate_next_step,
            get_model_settings,
            save_model_settings,
            export_novel
        ])
        .run(tauri::generate_context!())
        .expect("青龙小说助手启动失败");
}
