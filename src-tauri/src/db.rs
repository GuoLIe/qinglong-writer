use crate::models::*;
use chrono::Utc;
use keyring::{Entry, Error as KeyringError};
use rusqlite::{params, Connection, OptionalExtension, Row};
use std::{collections::HashSet, fs, io::ErrorKind, path::{Path, PathBuf}, sync::Mutex};
use uuid::Uuid;

const CREDENTIAL_SERVICE: &str = "com.qinglong.storyassistant";
const CREDENTIAL_USER: &str = "llm-api-key";

pub struct AppState {
    pub db: Mutex<Connection>,
    pub settings_path: PathBuf,
    pub app_data_dir: PathBuf,
    pub cancelled_scan_jobs: Mutex<HashSet<String>>,
}

pub fn now() -> String {
    Utc::now().to_rfc3339()
}

pub fn new_id(prefix: &str) -> String {
    format!("{}_{}", prefix, Uuid::new_v4())
}

pub fn initialize(database_path: PathBuf, settings_path: PathBuf) -> Result<AppState, String> {
    if let Some(parent) = database_path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let app_data_dir = database_path.parent().map(PathBuf::from).ok_or_else(|| "应用数据目录无效".to_string())?;
    let mut connection = Connection::open(database_path).map_err(|error| error.to_string())?;
    connection
        .execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;
            CREATE TABLE IF NOT EXISTS projects (
              id TEXT PRIMARY KEY, title TEXT NOT NULL, genre TEXT NOT NULL, platform TEXT NOT NULL,
              premise TEXT NOT NULL, tone TEXT NOT NULL, target_words INTEGER NOT NULL,
              total_chapters INTEGER NOT NULL, current_chapter INTEGER NOT NULL DEFAULT 0,
              stage TEXT NOT NULL DEFAULT 'setup', status TEXT NOT NULL DEFAULT 'ready',
              progress INTEGER NOT NULL DEFAULT 4, created_at TEXT NOT NULL, updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS artifacts (
              id TEXT PRIMARY KEY, project_id TEXT NOT NULL, kind TEXT NOT NULL, title TEXT NOT NULL,
              content TEXT NOT NULL, version INTEGER NOT NULL DEFAULT 1, locked INTEGER NOT NULL DEFAULT 0,
              created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
              UNIQUE(project_id, kind)
            );
            CREATE TABLE IF NOT EXISTS chapters (
              id TEXT PRIMARY KEY, project_id TEXT NOT NULL, chapter_no INTEGER NOT NULL,
              title TEXT NOT NULL, outline TEXT NOT NULL, content TEXT NOT NULL DEFAULT '',
              summary TEXT NOT NULL DEFAULT '', status TEXT NOT NULL DEFAULT 'planned',
              word_count INTEGER NOT NULL DEFAULT 0, review_score INTEGER NOT NULL DEFAULT 0,
              created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
              UNIQUE(project_id, chapter_no)
            );
            CREATE TABLE IF NOT EXISTS memory_items (
              id TEXT PRIMARY KEY, project_id TEXT NOT NULL, chapter_no INTEGER NOT NULL DEFAULT 0,
              type TEXT NOT NULL, title TEXT NOT NULL, content TEXT NOT NULL, state TEXT NOT NULL DEFAULT 'active',
              importance INTEGER NOT NULL DEFAULT 50, created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS generation_runs (
              id TEXT PRIMARY KEY, project_id TEXT NOT NULL, stage TEXT NOT NULL, status TEXT NOT NULL,
              provider TEXT NOT NULL, message TEXT NOT NULL, tokens INTEGER NOT NULL DEFAULT 0,
              created_at TEXT NOT NULL, finished_at TEXT
            );
            CREATE TABLE IF NOT EXISTS model_conversations (
              id TEXT PRIMARY KEY, profile_id TEXT NOT NULL DEFAULT '', provider_name TEXT NOT NULL,
              model TEXT NOT NULL, adapter_mode TEXT NOT NULL DEFAULT 'openai',
              request_text TEXT NOT NULL, response_text TEXT NOT NULL DEFAULT '',
              status TEXT NOT NULL, error_message TEXT NOT NULL DEFAULT '',
              tokens INTEGER NOT NULL DEFAULT 0, duration_ms INTEGER NOT NULL DEFAULT 0,
              created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS free_sessions (
              id TEXT PRIMARY KEY, title TEXT NOT NULL, mode TEXT NOT NULL DEFAULT 'inspiration',
              context_type TEXT NOT NULL DEFAULT 'none', project_id TEXT, custom_context TEXT NOT NULL DEFAULT '',
              model_profile_id TEXT, pinned INTEGER NOT NULL DEFAULT 0,
              created_at TEXT NOT NULL, updated_at TEXT NOT NULL, last_message_preview TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE IF NOT EXISTS free_messages (
              id TEXT PRIMARY KEY, session_id TEXT NOT NULL, role TEXT NOT NULL,
              content TEXT NOT NULL, provider_name TEXT NOT NULL DEFAULT '',
              model_profile_id TEXT, tokens INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS review_issues (
              id TEXT PRIMARY KEY, project_id TEXT NOT NULL, chapter_no INTEGER NOT NULL,
              severity TEXT NOT NULL, category TEXT NOT NULL, message TEXT NOT NULL,
              status TEXT NOT NULL DEFAULT 'resolved', created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS memory_project_idx ON memory_items(project_id, chapter_no);
            CREATE INDEX IF NOT EXISTS runs_project_idx ON generation_runs(project_id, created_at);
            CREATE INDEX IF NOT EXISTS model_conversations_created_idx ON model_conversations(created_at DESC);
            CREATE INDEX IF NOT EXISTS free_sessions_updated_idx ON free_sessions(pinned DESC, updated_at DESC);
            CREATE INDEX IF NOT EXISTS free_messages_session_idx ON free_messages(session_id, created_at);
            "#,
        )
        .map_err(|error| error.to_string())?;
    apply_migrations(&mut connection)?;
    seed_demo(&connection)?;
    seed_skill_catalog(&connection)?;
    migrate_default_model_profile(&connection, &settings_path)?;
    repair_usable_default(&connection)?;
    read_settings(&settings_path)?;
    Ok(AppState {
        db: Mutex::new(connection),
        settings_path,
        app_data_dir,
        cancelled_scan_jobs: Mutex::new(HashSet::new()),
    })
}

fn apply_migrations(connection: &mut Connection) -> Result<(), String> {
    let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0)).map_err(|error| error.to_string())?;
    if version < 2 {
        let transaction = connection.transaction().map_err(|error| error.to_string())?;
        transaction.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS project_extensions (
          project_id TEXT PRIMARY KEY, kind TEXT NOT NULL DEFAULT 'long',
          missing_dependency INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS short_story_specs (
          project_id TEXT PRIMARY KEY, target_emotion TEXT NOT NULL, point_of_view TEXT NOT NULL,
          platform_template TEXT NOT NULL, workflow_mode TEXT NOT NULL, section_count INTEGER NOT NULL,
          core_reversal TEXT NOT NULL DEFAULT '', current_section INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS chapter_analysis (
          chapter_id TEXT PRIMARY KEY, analysis_status TEXT NOT NULL DEFAULT 'current'
        );
        CREATE TABLE IF NOT EXISTS chapter_revisions (
          id TEXT PRIMARY KEY, chapter_id TEXT NOT NULL, version INTEGER NOT NULL,
          title TEXT NOT NULL, outline TEXT NOT NULL, content TEXT NOT NULL, summary TEXT NOT NULL,
          word_count INTEGER NOT NULL, review_score INTEGER NOT NULL, source TEXT NOT NULL,
          created_at TEXT NOT NULL, UNIQUE(chapter_id, version)
        );
        CREATE TABLE IF NOT EXISTS trash_items (
          id TEXT PRIMARY KEY, entity_type TEXT NOT NULL, entity_id TEXT NOT NULL,
          parent_id TEXT, display_name TEXT NOT NULL, deleted_at TEXT NOT NULL,
          UNIQUE(entity_type, entity_id)
        );
        CREATE TABLE IF NOT EXISTS model_profiles (
          id TEXT PRIMARY KEY, name TEXT NOT NULL, base_url TEXT NOT NULL, model TEXT NOT NULL,
          provider_name TEXT NOT NULL, is_default INTEGER NOT NULL DEFAULT 0,
          created_at TEXT NOT NULL, updated_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS skills (
          id TEXT PRIMARY KEY, slug TEXT NOT NULL UNIQUE, name TEXT NOT NULL, description TEXT NOT NULL,
          category TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 1, executable INTEGER NOT NULL DEFAULT 0,
          active_version_id TEXT NOT NULL DEFAULT '', upstream_version TEXT NOT NULL,
          upstream_commit TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS skill_versions (
          id TEXT PRIMARY KEY, skill_id TEXT NOT NULL, version TEXT NOT NULL, status TEXT NOT NULL,
          source TEXT NOT NULL, markdown TEXT NOT NULL, references_json TEXT NOT NULL DEFAULT '{}',
          parameters_json TEXT NOT NULL DEFAULT '{}', model_profile_id TEXT, parent_version_id TEXT,
          changelog TEXT NOT NULL DEFAULT '', checksum TEXT NOT NULL, created_at TEXT NOT NULL,
          published_at TEXT
        );
        CREATE TABLE IF NOT EXISTS scan_jobs (
          id TEXT PRIMARY KEY, platform TEXT NOT NULL, rank_type TEXT NOT NULL, channel TEXT NOT NULL,
          sample_limit INTEGER NOT NULL, detail_depth TEXT NOT NULL, status TEXT NOT NULL,
          progress INTEGER NOT NULL DEFAULT 0, message TEXT NOT NULL DEFAULT '', error TEXT NOT NULL DEFAULT '',
          cursor_json TEXT NOT NULL DEFAULT '{}', created_at TEXT NOT NULL, started_at TEXT, finished_at TEXT
        );
        CREATE TABLE IF NOT EXISTS scan_entries (
          id TEXT PRIMARY KEY, job_id TEXT NOT NULL, rank INTEGER NOT NULL, book_id TEXT NOT NULL DEFAULT '',
          title TEXT NOT NULL, author TEXT NOT NULL DEFAULT '', genre TEXT NOT NULL DEFAULT '',
          status TEXT NOT NULL DEFAULT '', word_count INTEGER NOT NULL DEFAULT 0,
          metric_name TEXT NOT NULL DEFAULT '', metric_value TEXT NOT NULL DEFAULT '',
          tags_json TEXT NOT NULL DEFAULT '[]', intro TEXT NOT NULL DEFAULT '', url TEXT NOT NULL DEFAULT '',
          raw_json TEXT NOT NULL DEFAULT '{}'
        );
        CREATE TABLE IF NOT EXISTS scan_reports (
          id TEXT PRIMARY KEY, job_id TEXT NOT NULL UNIQUE, title TEXT NOT NULL, content TEXT NOT NULL,
          quality_status TEXT NOT NULL, valid_count INTEGER NOT NULL, skill_version_id TEXT,
          model_profile_id TEXT, created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS project_research_links (
          project_id TEXT NOT NULL, report_id TEXT NOT NULL, created_at TEXT NOT NULL,
          PRIMARY KEY(project_id, report_id)
        );
        CREATE INDEX IF NOT EXISTS revisions_chapter_idx ON chapter_revisions(chapter_id, version DESC);
        CREATE INDEX IF NOT EXISTS trash_deleted_idx ON trash_items(deleted_at DESC);
        CREATE INDEX IF NOT EXISTS scan_entries_job_idx ON scan_entries(job_id, rank);
        CREATE INDEX IF NOT EXISTS skill_versions_skill_idx ON skill_versions(skill_id, created_at DESC);
        INSERT OR IGNORE INTO project_extensions(project_id, kind)
          SELECT id, 'long' FROM projects;
        INSERT OR IGNORE INTO chapter_analysis(chapter_id, analysis_status)
          SELECT id, 'current' FROM chapters;
        PRAGMA user_version = 2;
        "#,
        ).map_err(|error| error.to_string())?;
        transaction.commit().map_err(|error| error.to_string())?;
    }
    if version < 3 {
        let transaction = connection.transaction().map_err(|error| error.to_string())?;
        transaction.execute_batch(
            r#"
            ALTER TABLE model_profiles ADD COLUMN request_interval_ms INTEGER NOT NULL DEFAULT 0;
            PRAGMA user_version = 3;
            "#,
        ).map_err(|error| error.to_string())?;
        transaction.commit().map_err(|error| error.to_string())?;
    }
    if version < 5 {
        let transaction = connection.transaction().map_err(|error| error.to_string())?;
        transaction.execute_batch(
            r#"
            ALTER TABLE model_profiles ADD COLUMN adapter_mode TEXT NOT NULL DEFAULT 'openai';
            PRAGMA user_version = 5;
            "#,
        ).map_err(|error| error.to_string())?;
        transaction.commit().map_err(|error| error.to_string())?;
    }
    if version < 6 {
        let transaction = connection.transaction().map_err(|error| error.to_string())?;
        transaction.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS free_sessions (
              id TEXT PRIMARY KEY, title TEXT NOT NULL, mode TEXT NOT NULL DEFAULT 'inspiration',
              context_type TEXT NOT NULL DEFAULT 'none', project_id TEXT, custom_context TEXT NOT NULL DEFAULT '',
              model_profile_id TEXT, pinned INTEGER NOT NULL DEFAULT 0,
              created_at TEXT NOT NULL, updated_at TEXT NOT NULL, last_message_preview TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE IF NOT EXISTS free_messages (
              id TEXT PRIMARY KEY, session_id TEXT NOT NULL, role TEXT NOT NULL,
              content TEXT NOT NULL, provider_name TEXT NOT NULL DEFAULT '',
              model_profile_id TEXT, tokens INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS free_sessions_updated_idx ON free_sessions(pinned DESC, updated_at DESC);
            CREATE INDEX IF NOT EXISTS free_messages_session_idx ON free_messages(session_id, created_at);
            PRAGMA user_version = 6;
            "#,
        ).map_err(|error| error.to_string())?;
        transaction.commit().map_err(|error| error.to_string())?;
    }
    Ok(())
}

const UPSTREAM_COMMIT: &str = "b1e9ddb1c24dc62bda477daa606baf2967ec6922";

fn seed_skill_catalog(connection: &Connection) -> Result<(), String> {
    let definitions = [
        ("browser-cdp", "浏览器 CDP", "浏览器自动化与独立登录态管理", "automation", true, "0.0.0"),
        ("story", "网文工具箱", "根据意图路由到合适的写作 Skill", "router", false, "0.0.0"),
        ("story-cover", "小说封面", "根据题材与书名生成封面方案", "media", false, "1.0.0"),
        ("story-deslop", "去 AI 味", "检测并修正机械表达与模型退化", "quality", false, "1.0.0"),
        ("story-import", "导入小说", "把已有小说解析为标准项目结构", "utility", false, "1.0.0"),
        ("story-long-analyze", "长篇拆文", "拆解黄金三章、爽点与节奏", "analysis", false, "1.0.0"),
        ("story-long-scan", "长篇扫榜", "分析五个平台榜单并输出选题建议", "market", true, "1.0.0"),
        ("story-long-write", "长篇写作", "故事圣经、大纲、逐章正文与记忆", "writing", true, "1.0.0"),
        ("story-review", "多视角审稿", "一致性、节奏、人物与平台适配审查", "quality", false, "1.1.0"),
        ("story-setup", "项目准备", "准备小说项目与运行环境", "utility", false, "1.2.7"),
        ("story-short-analyze", "短篇拆文", "拆解故事核、情绪线与反转", "analysis", false, "3.0.0"),
        ("story-short-scan", "短篇扫榜", "分析短篇平台风口", "market", false, "1.0.0"),
        ("story-short-write", "短篇写作", "从情绪目标、核心反转到完整成稿", "writing", true, "1.0.0"),
    ];
    for (slug, name, description, category, executable, version) in definitions {
        let skill_id = format!("skill_{}", slug.replace('-', "_"));
        let version_id = format!("{}_builtin_{}", skill_id, version.replace('.', "_"));
        let markdown = baseline_skill_markdown(slug, name, description);
        let checksum = format!("builtin:{}:{}", UPSTREAM_COMMIT, slug);
        connection.execute(
            "INSERT OR IGNORE INTO skills(id,slug,name,description,category,enabled,executable,active_version_id,upstream_version,upstream_commit) VALUES(?,?,?,?,?,1,?,?,?,?)",
            params![skill_id, slug, name, description, category, if executable { 1 } else { 0 }, version_id, version, UPSTREAM_COMMIT],
        ).map_err(|error| error.to_string())?;
        connection.execute(
            "INSERT OR IGNORE INTO skill_versions(id,skill_id,version,status,source,markdown,references_json,parameters_json,model_profile_id,parent_version_id,changelog,checksum,created_at,published_at) VALUES(?,?,?,'published','builtin',?,'{}','{}',NULL,NULL,'上游内置基线',?,?,?)",
            params![version_id, skill_id, version, markdown, checksum, now(), now()],
        ).map_err(|error| error.to_string())?;
        connection.execute("UPDATE skills SET active_version_id = CASE WHEN active_version_id = '' THEN ? ELSE active_version_id END WHERE id = ?", params![version_id, skill_id]).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn baseline_skill_markdown(slug: &str, name: &str, description: &str) -> String {
    let rules = match slug {
        "story-long-write" => "先故事圣经后全书大纲，再逐章生成。每章必须有主动选择、收益结算、代价与章尾钩子；写后提取人物、伏笔、时间线和世界规则。",
        "story-short-write" => "先确定目标情绪和一个核心反转，再设计8至16个小节。默认第一人称；开头三句必须有事件钩子；逐节写作并保持情绪递增，完成后检查反转铺垫与AI腔。",
        "story-long-scan" => "单本排名只提供线索，跨榜单重复模式才算趋势。采集真实榜单，检查数据质量，分析题材、标签、书名、开篇卖点与读者画像，最后输出2至3个含风险和验证动作的选题。",
        "browser-cdp" => "只使用独立Chrome用户目录；不关闭日常浏览器，不提取默认档案凭据，不绕过验证码。遇到登录或验证时暂停并等待用户处理。",
        _ => "保持输入、输出和风险边界清晰；所有结构化任务返回可验证结果，未经确认不覆盖用户内容。",
    };
    format!("# {}\n\n{}\n\n## 执行原则\n\n{}\n\n来源：worldwonderer/oh-story-claudecode@{}", name, description, rules, UPSTREAM_COMMIT)
}

fn migrate_default_model_profile(connection: &Connection, settings_path: &PathBuf) -> Result<(), String> {
    let count: i64 = connection.query_row("SELECT COUNT(*) FROM model_profiles", [], |row| row.get(0)).map_err(|error| error.to_string())?;
    if count > 0 { return Ok(()); }
    let settings = read_settings(settings_path)?;
    let timestamp = now();
    connection.execute(
        "INSERT INTO model_profiles(id,name,base_url,model,provider_name,is_default,created_at,updated_at,adapter_mode) VALUES('model_default','默认模型',?,?,?,1,?,?,?)",
        params![settings.base_url, settings.model, settings.provider_name, timestamp, timestamp, settings.adapter_mode],
    ).map_err(|error| error.to_string())?;
    Ok(())
}

fn seed_demo(connection: &Connection) -> Result<(), String> {
    let count: i64 = connection
        .query_row("SELECT COUNT(*) FROM projects", [], |row| row.get(0))
        .map_err(|error| error.to_string())?;
    if count > 0 {
        return Ok(());
    }

    let timestamp = now();
    let project_id = "demo_shanhai";
    connection.execute(
        "INSERT INTO projects VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            project_id,
            "山海夜航",
            "都市异能 · 山海神话",
            "番茄小说",
            "能听见城市旧物低语的修复师，在每个午夜替遗失的神明寻找名字，却发现自己的记忆也是一件赝品。",
            "克制、悬疑、快节奏",
            300000,
            120,
            17,
            "drafting",
            "ready",
            58,
            timestamp,
            timestamp
        ],
    ).map_err(|error| error.to_string())?;

    let bible = "# 《山海夜航》故事圣经\n\n## 读者契约\n每个都市怪谈解决一个具体遗憾，同时推进主角被篡改的身世谜团。\n\n## 主角\n顾临川，旧物修复师，能听见承载强烈执念之物的低语。\n\n## 世界规则\n被遗忘的山海异兽会失去名字，化作城市异常。能力每次使用都会使顾临川遗失一段私人记忆。\n\n## 终局储备\n顾临川是被从山海录中抹去的守录人。该真相分四卷揭示。";
    let outline = "# 全书四阶段\n\n1. 夜航启程（1—24章）：建立旧物低语规则。\n2. 名字失窃（25—72章）：异常升级为有组织的猎名行动。\n3. 守录人归位（73—108章）：主角身份与城市记忆系统正面冲突。\n4. 天亮之前（109—120章）：回收伏笔并完成最终选择。";
    for (artifact_id, kind, title, content, version) in [
        ("artifact_demo_bible", "story_bible", "故事圣经", bible, 2),
        ("artifact_demo_outline", "master_outline", "全书大纲", outline, 3),
    ] {
        connection.execute(
            "INSERT INTO artifacts VALUES (?, ?, ?, ?, ?, ?, 0, ?, ?)",
            params![artifact_id, project_id, kind, title, content, version, timestamp, timestamp],
        ).map_err(|error| error.to_string())?;
    }

    let hooks = ["会说谎的铜镜", "没有影子的乘客", "雨夜第十三站", "被涂掉的门牌", "纸鸢飞过高架桥", "凌晨四点的潮声"];
    for chapter_no in 1..=24 {
        let complete = chapter_no <= 17;
        let title = if chapter_no == 18 { "旧影院的最后一场" } else { hooks[((chapter_no - 1) as usize) % hooks.len()] };
        let content = if complete {
            format!("夜色压在城市的玻璃幕墙上。顾临川把修复灯调暗了一格，旧物的低语便从裂纹里浮出来。他知道，每一次听清，都意味着自己会忘掉什么。第{}次记录里，他仍选择把陌生人的名字写回纸上。", chapter_no)
        } else { String::new() };
        let summary = if complete { format!("顾临川完成一次旧物修复，并获得猎名组织的阶段性线索。第{}章末，新的异常进入视野。", chapter_no) } else { String::new() };
        connection.execute(
            "INSERT INTO chapters VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                format!("demo_chapter_{}", chapter_no), project_id, chapter_no, title,
                format!("顾临川追查《{}》背后的名字异常；通过主动选择推进主线，并在章尾留下失落记忆的钩子。", title),
                content, summary, if complete { "complete" } else { "planned" },
                if complete { 2350 + chapter_no * 11 } else { 0 },
                if complete { 88 + chapter_no % 5 } else { 0 }, timestamp, timestamp
            ],
        ).map_err(|error| error.to_string())?;
    }

    let memories = [
        ("character", "顾临川", "左手虎口有修复刀旧伤；使用能力后会遗失私人记忆。", "active", 95, 1),
        ("character", "姜照", "都市新闻记者，已经开始怀疑顾临川隐瞒能力代价。", "active", 88, 3),
        ("foreshadow", "空白车票", "背面水印与猎名组织图案一致，尚未解释来源。", "open", 92, 7),
        ("timeline", "旧影院停电", "发生在周五23:40，距离满月还有两天。", "active", 76, 17),
        ("relationship", "顾临川—姜照", "从互相利用进入有限信任，仍未坦白能力代价。", "developing", 84, 16),
        ("world", "归名规则", "只有真正记得异兽的人才能归还名字，录音和档案无效。", "locked", 100, 2),
    ];
    for (item_type, title, content, state, importance, chapter_no) in memories {
        connection.execute(
            "INSERT INTO memory_items VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![new_id("memory"), project_id, chapter_no, item_type, title, content, state, importance, timestamp],
        ).map_err(|error| error.to_string())?;
    }
    for (stage, message, tokens) in [
        ("outline", "全书大纲完成，终局储备检查通过", 3842),
        ("drafting", "第17章正文已通过一致性审查", 7216),
        ("memory", "角色状态、时间线与伏笔表已更新", 944),
    ] {
        connection.execute(
            "INSERT INTO generation_runs VALUES (?, ?, ?, 'complete', '桌面演示引擎', ?, ?, ?, ?)",
            params![new_id("run"), project_id, stage, message, tokens, timestamp, timestamp],
        ).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn credential_entry() -> Result<Entry, String> {
    Entry::new(CREDENTIAL_SERVICE, CREDENTIAL_USER)
        .map_err(|error| format!("无法访问系统凭据库：{}", error))
}

pub fn normalize_bearer_token(value: &str) -> String {
    let trimmed = value.trim();
    trimmed
        .strip_prefix("Bearer ")
        .or_else(|| trimmed.strip_prefix("bearer "))
        .unwrap_or(trimmed)
        .trim()
        .to_string()
}

pub fn read_settings(path: &PathBuf) -> Result<StoredModelSettings, String> {
    let mut settings = match fs::read_to_string(path) {
        Ok(content) => serde_json::from_str(&content)
            .map_err(|error| format!("模型设置文件损坏：{}", error))?,
        Err(error) if error.kind() == ErrorKind::NotFound => StoredModelSettings {
            base_url: "https://api.openai.com/v1".to_string(),
            ..Default::default()
        },
        Err(error) => return Err(format!("无法读取模型设置：{}", error)),
    };
    settings.conversation_db_path = path.parent().map(|parent| parent.join("qinglong-story.db"));

    let legacy_api_key = normalize_bearer_token(&settings.api_key);
    settings.api_key = legacy_api_key.clone();
    match credential_entry()?.get_password() {
        Ok(api_key) => settings.api_key = api_key,
        Err(KeyringError::NoEntry) if !legacy_api_key.is_empty() => {
            credential_entry()?.set_password(&legacy_api_key)
                .map_err(|error| format!("迁移 API Key 到系统凭据库失败：{}", error))?;
            settings.api_key = legacy_api_key;
            write_settings_file(path, &settings)?;
        }
        Err(KeyringError::NoEntry) => settings.api_key.clear(),
        Err(error) => return Err(format!("无法从系统凭据库读取 API Key：{}", error)),
    }
    Ok(settings)
}

fn write_settings_file(path: &PathBuf, settings: &StoredModelSettings) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let content = serde_json::to_string_pretty(settings).map_err(|error| error.to_string())?;
    fs::write(path, content).map_err(|error| error.to_string())
}

pub fn write_settings(path: &PathBuf, settings: &StoredModelSettings) -> Result<(), String> {
    let mut sanitized = settings.clone();
    sanitized.api_key = normalize_bearer_token(&sanitized.api_key);
    if !sanitized.api_key.is_empty() {
        credential_entry()?.set_password(&sanitized.api_key)
            .map_err(|error| format!("保存 API Key 到系统凭据库失败：{}", error))?;
    }
    write_settings_file(path, &sanitized)
}

pub fn engine_info(settings: &StoredModelSettings) -> EngineInfo {
    let connected = !settings.model.is_empty() && !settings.api_key.is_empty();
    EngineInfo {
        mode: if connected { "connected" } else { "demo" }.to_string(),
        provider: if connected {
            if settings.provider_name.is_empty() { settings.model.clone() } else { settings.provider_name.clone() }
        } else {
            "桌面演示引擎".to_string()
        },
    }
}

fn project_from_row(row: &Row<'_>) -> rusqlite::Result<StoryProject> {
    Ok(StoryProject {
        id: row.get(0)?, title: row.get(1)?, genre: row.get(2)?, platform: row.get(3)?,
        premise: row.get(4)?, tone: row.get(5)?, target_words: row.get(6)?, total_chapters: row.get(7)?,
        current_chapter: row.get(8)?, stage: row.get(9)?, status: row.get(10)?, progress: row.get(11)?,
        created_at: row.get(12)?, updated_at: row.get(13)?,
        kind: row.get(14)?,
    })
}

pub fn list_projects(connection: &Connection) -> Result<Vec<StoryProject>, String> {
    let mut statement = connection.prepare("SELECT p.*, COALESCE(e.kind,'long') FROM projects p LEFT JOIN project_extensions e ON e.project_id=p.id WHERE NOT EXISTS (SELECT 1 FROM trash_items t WHERE t.entity_type='project' AND t.entity_id=p.id) ORDER BY p.updated_at DESC").map_err(|error| error.to_string())?;
    let mapped = statement.query_map([], project_from_row).map_err(|error| error.to_string())?;
    let collected = mapped.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?;
    Ok(collected)
}

pub fn get_project(connection: &Connection, project_id: &str) -> Result<StoryProject, String> {
    connection.query_row("SELECT p.*, COALESCE(e.kind,'long') FROM projects p LEFT JOIN project_extensions e ON e.project_id=p.id WHERE p.id = ? AND NOT EXISTS (SELECT 1 FROM trash_items t WHERE t.entity_type='project' AND t.entity_id=p.id)", [project_id], project_from_row)
        .optional().map_err(|error| error.to_string())?
        .ok_or_else(|| "小说项目不存在".to_string())
}

pub fn get_bundle(connection: &Connection, project_id: &str, engine: EngineInfo) -> Result<ProjectBundle, String> {
    let project = get_project(connection, project_id)?;
    let artifacts = {
        let mut statement = connection.prepare("SELECT * FROM artifacts a WHERE project_id = ? AND NOT EXISTS (SELECT 1 FROM trash_items t WHERE t.entity_type='artifact' AND t.entity_id=a.id) ORDER BY updated_at DESC").map_err(|error| error.to_string())?;
        let mapped = statement.query_map([project_id], |row| Ok(StoryArtifact {
            id: row.get(0)?, project_id: row.get(1)?, kind: row.get(2)?, title: row.get(3)?, content: row.get(4)?,
            version: row.get(5)?, locked: row.get::<_, i64>(6)? != 0, created_at: row.get(7)?, updated_at: row.get(8)?,
        })).map_err(|error| error.to_string())?;
        mapped.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?
    };
    let chapters = {
        let mut statement = connection.prepare("SELECT c.*, COALESCE(a.analysis_status,'current') FROM chapters c LEFT JOIN chapter_analysis a ON a.chapter_id=c.id WHERE c.project_id = ? AND NOT EXISTS (SELECT 1 FROM trash_items t WHERE t.entity_type='chapter' AND t.entity_id=c.id) ORDER BY c.chapter_no").map_err(|error| error.to_string())?;
        let mapped = statement.query_map([project_id], |row| Ok(Chapter {
            id: row.get(0)?, project_id: row.get(1)?, chapter_no: row.get(2)?, title: row.get(3)?, outline: row.get(4)?,
            content: row.get(5)?, summary: row.get(6)?, status: row.get(7)?, word_count: row.get(8)?, review_score: row.get(9)?,
            created_at: row.get(10)?, updated_at: row.get(11)?,
            analysis_status: row.get(12)?,
        })).map_err(|error| error.to_string())?;
        mapped.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?
    };
    let memory = {
        let mut statement = connection.prepare("SELECT * FROM memory_items m WHERE project_id = ? AND NOT EXISTS (SELECT 1 FROM trash_items t WHERE t.entity_type='memory' AND t.entity_id=m.id) ORDER BY importance DESC, chapter_no DESC LIMIT 60").map_err(|error| error.to_string())?;
        let mapped = statement.query_map([project_id], |row| Ok(MemoryItem {
            id: row.get(0)?, project_id: row.get(1)?, chapter_no: row.get(2)?, r#type: row.get(3)?, title: row.get(4)?,
            content: row.get(5)?, state: row.get(6)?, importance: row.get(7)?, created_at: row.get(8)?,
        })).map_err(|error| error.to_string())?;
        mapped.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?
    };
    let runs = {
        let mut statement = connection.prepare("SELECT * FROM generation_runs r WHERE project_id = ? AND NOT EXISTS (SELECT 1 FROM trash_items t WHERE t.entity_type='run' AND t.entity_id=r.id) ORDER BY created_at DESC LIMIT 20").map_err(|error| error.to_string())?;
        let mapped = statement.query_map([project_id], |row| Ok(GenerationRun {
            id: row.get(0)?, project_id: row.get(1)?, stage: row.get(2)?, status: row.get(3)?, provider: row.get(4)?,
            message: row.get(5)?, tokens: row.get(6)?, created_at: row.get(7)?, finished_at: row.get(8)?,
        })).map_err(|error| error.to_string())?;
        mapped.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?
    };
    let issues = {
        let mut statement = connection.prepare("SELECT * FROM review_issues i WHERE project_id = ? AND NOT EXISTS (SELECT 1 FROM trash_items t WHERE t.entity_type='issue' AND t.entity_id=i.id) ORDER BY created_at DESC LIMIT 20").map_err(|error| error.to_string())?;
        let mapped = statement.query_map([project_id], |row| Ok(ReviewIssue {
            id: row.get(0)?, project_id: row.get(1)?, chapter_no: row.get(2)?, severity: row.get(3)?, category: row.get(4)?,
            message: row.get(5)?, status: row.get(6)?, created_at: row.get(7)?,
        })).map_err(|error| error.to_string())?;
        mapped.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?
    };
    let short_spec = if project.kind == "short" {
        connection.query_row(
            "SELECT project_id,target_emotion,point_of_view,platform_template,workflow_mode,section_count,core_reversal,current_section FROM short_story_specs WHERE project_id=?",
            [project_id],
            |row| Ok(ShortStorySpec { project_id: row.get(0)?, target_emotion: row.get(1)?, point_of_view: row.get(2)?, platform_template: row.get(3)?, workflow_mode: row.get(4)?, section_count: row.get(5)?, core_reversal: row.get(6)?, current_section: row.get(7)? })
        ).optional().map_err(|error| error.to_string())?
    } else { None };
    Ok(ProjectBundle { project, artifacts, chapters, memory, runs, issues, engine, short_spec })
}

pub fn create_project(connection: &Connection, input: CreateProjectInput) -> Result<String, String> {
    if input.title.trim().chars().count() < 2 { return Err("书名至少需要 2 个字".to_string()); }
    if input.premise.trim().chars().count() < 12 { return Err("请用至少 12 个字描述故事创意".to_string()); }
    let project_id = new_id("project");
    let timestamp = now();
    let kind = if input.kind == "short" { "short" } else { "long" };
    let target_words = if kind == "short" { input.target_words.clamp(8_000, 30_000) } else { input.target_words.clamp(60_000, 2_000_000) };
    let total_chapters = if kind == "short" { input.short_spec.as_ref().map(|item| item.section_count.clamp(8, 20)).unwrap_or(10) } else { (target_words / 2500).max(24) };
    let stage = if kind == "short" { "short_concept" } else { "setup" };
    connection.execute(
        "INSERT INTO projects(id,title,genre,platform,premise,tone,target_words,total_chapters,current_chapter,stage,status,progress,created_at,updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, 0, ?, 'ready', 4, ?, ?)",
        params![project_id, input.title, input.genre, input.platform, input.premise, input.tone, target_words, total_chapters, stage, timestamp, timestamp],
    ).map_err(|error| error.to_string())?;
    connection.execute("INSERT INTO project_extensions(project_id,kind,missing_dependency) VALUES(?,?,0)", params![project_id, kind]).map_err(|error| error.to_string())?;
    if kind == "short" {
        let spec = input.short_spec.ok_or_else(|| "短篇项目缺少创作设置".to_string())?;
        connection.execute(
            "INSERT INTO short_story_specs(project_id,target_emotion,point_of_view,platform_template,workflow_mode,section_count,core_reversal,current_section) VALUES(?,?,?,?,?,?,'',0)",
            params![project_id, spec.target_emotion, spec.point_of_view, spec.platform_template, spec.workflow_mode, total_chapters],
        ).map_err(|error| error.to_string())?;
    }
    Ok(project_id)
}

pub fn update_project(connection: &Connection, project_id: &str, stage: Option<&str>, status: Option<&str>, progress: Option<i64>, current_chapter: Option<i64>) -> Result<(), String> {
    let current = get_project(connection, project_id)?;
    connection.execute(
        "UPDATE projects SET stage = ?, status = ?, progress = ?, current_chapter = ?, updated_at = ? WHERE id = ?",
        params![stage.unwrap_or(&current.stage), status.unwrap_or(&current.status), progress.unwrap_or(current.progress), current_chapter.unwrap_or(current.current_chapter), now(), project_id],
    ).map_err(|error| error.to_string())?;
    Ok(())
}

pub fn upsert_artifact(connection: &Connection, project_id: &str, kind: &str, title: &str, content: &str) -> Result<(), String> {
    connection.execute(
        "INSERT INTO artifacts VALUES (?, ?, ?, ?, ?, 1, 0, ?, ?) ON CONFLICT(project_id, kind) DO UPDATE SET title = excluded.title, content = CASE WHEN artifacts.locked = 0 THEN excluded.content ELSE artifacts.content END, version = CASE WHEN artifacts.locked = 0 THEN artifacts.version + 1 ELSE artifacts.version END, updated_at = excluded.updated_at",
        params![new_id("artifact"), project_id, kind, title, content, now(), now()],
    ).map_err(|error| error.to_string())?;
    Ok(())
}

pub fn upsert_chapter_plan(connection: &Connection, project_id: &str, chapter_no: i64, title: &str, outline: &str) -> Result<(), String> {
    connection.execute(
        "INSERT INTO chapters VALUES (?, ?, ?, ?, ?, '', '', 'planned', 0, 0, ?, ?) ON CONFLICT(project_id, chapter_no) DO UPDATE SET title = CASE WHEN chapters.status = 'planned' THEN excluded.title ELSE chapters.title END, outline = CASE WHEN chapters.status = 'planned' THEN excluded.outline ELSE chapters.outline END, updated_at = excluded.updated_at",
        params![new_id("chapter"), project_id, chapter_no, title, outline, now(), now()],
    ).map_err(|error| error.to_string())?;
    Ok(())
}

pub fn update_short_story_progress(connection: &Connection, project_id: &str, core_reversal: Option<&str>, current_section: Option<i64>) -> Result<(), String> {
    let spec = connection.query_row("SELECT core_reversal,current_section FROM short_story_specs WHERE project_id=?", [project_id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))).optional().map_err(|error| error.to_string())?.ok_or_else(|| "短篇设置不存在".to_string())?;
    connection.execute("UPDATE short_story_specs SET core_reversal=?,current_section=? WHERE project_id=?", params![core_reversal.unwrap_or(&spec.0), current_section.unwrap_or(spec.1), project_id]).map_err(|error| error.to_string())?;
    Ok(())
}

pub fn save_generated_chapter(connection: &Connection, project_id: &str, chapter_no: i64, generated: &GeneratedChapter) -> Result<(), String> {
    let word_count = generated.content.chars().filter(|character| !character.is_whitespace()).count() as i64;
    connection.execute(
        "UPDATE chapters SET title = ?, content = ?, summary = ?, status = 'complete', word_count = ?, review_score = ?, updated_at = ? WHERE project_id = ? AND chapter_no = ?",
        params![generated.title, generated.content, generated.summary, word_count, generated.review.score, now(), project_id, chapter_no],
    ).map_err(|error| error.to_string())?;
    let saved = chapter_from_id(connection, &connection.query_row("SELECT id FROM chapters WHERE project_id=? AND chapter_no=?", params![project_id, chapter_no], |row| row.get::<_, String>(0)).map_err(|error| error.to_string())?)?;
    snapshot_chapter(connection, &saved, "generated")?;
    for fact in &generated.facts {
        connection.execute(
            "INSERT INTO memory_items VALUES (?, ?, ?, ?, ?, ?, 'active', ?, ?)",
            params![new_id("memory"), project_id, chapter_no, fact.r#type, fact.title, fact.content, fact.importance, now()],
        ).map_err(|error| error.to_string())?;
    }
    let severity = if generated.review.score >= 90 { "提示" } else if generated.review.score >= 80 { "低" } else { "中" };
    connection.execute(
        "INSERT INTO review_issues VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        params![new_id("issue"), project_id, chapter_no, severity, generated.review.category, generated.review.note, if generated.review.score >= 80 { "resolved" } else { "open" }, now()],
    ).map_err(|error| error.to_string())?;
    Ok(())
}

pub fn start_run(connection: &Connection, project_id: &str, stage: &str, provider: &str) -> Result<String, String> {
    let run_id = new_id("run");
    connection.execute(
        "INSERT INTO generation_runs VALUES (?, ?, ?, 'running', ?, '正在构建本阶段上下文…', 0, ?, NULL)",
        params![run_id, project_id, stage, provider, now()],
    ).map_err(|error| error.to_string())?;
    Ok(run_id)
}

pub fn finish_run(connection: &Connection, run_id: &str, message: &str, tokens: i64, status: &str) -> Result<(), String> {
    connection.execute(
        "UPDATE generation_runs SET status = ?, message = ?, tokens = ?, finished_at = ? WHERE id = ?",
        params![status, message, tokens, now(), run_id],
    ).map_err(|error| error.to_string())?;
    Ok(())
}

pub fn export_text(connection: &Connection, project_id: &str) -> Result<(String, String), String> {
    let project = get_project(connection, project_id)?;
    let mut statement = connection.prepare("SELECT chapter_no, title, content FROM chapters c WHERE project_id = ? AND status = 'complete' AND NOT EXISTS (SELECT 1 FROM trash_items t WHERE t.entity_type='chapter' AND t.entity_id=c.id) ORDER BY chapter_no").map_err(|error| error.to_string())?;
    let chapters = statement.query_map([project_id], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?)))
        .map_err(|error| error.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?;
    let unit = if project.kind == "short" { "节" } else { "章" };
    let body = chapters.into_iter().map(|(number, title, content)| format!("第{}{} {}\n\n{}", number, unit, title, content)).collect::<Vec<_>>().join("\n\n\n");
    Ok((project.title.clone(), format!("《{}》\n\n{}", project.title, body)))
}

fn chapter_from_id(connection: &Connection, chapter_id: &str) -> Result<Chapter, String> {
    connection.query_row(
        "SELECT c.*, COALESCE(a.analysis_status,'current') FROM chapters c LEFT JOIN chapter_analysis a ON a.chapter_id=c.id WHERE c.id=?",
        [chapter_id],
        |row| Ok(Chapter { id: row.get(0)?, project_id: row.get(1)?, chapter_no: row.get(2)?, title: row.get(3)?, outline: row.get(4)?, content: row.get(5)?, summary: row.get(6)?, status: row.get(7)?, word_count: row.get(8)?, review_score: row.get(9)?, created_at: row.get(10)?, updated_at: row.get(11)?, analysis_status: row.get(12)? })
    ).optional().map_err(|error| error.to_string())?.ok_or_else(|| "章节不存在".to_string())
}

pub fn get_chapter(connection: &Connection, chapter_id: &str) -> Result<Chapter, String> {
    chapter_from_id(connection, chapter_id)
}

fn snapshot_chapter(connection: &Connection, chapter: &Chapter, source: &str) -> Result<(), String> {
    let version: i64 = connection.query_row("SELECT COALESCE(MAX(version),0)+1 FROM chapter_revisions WHERE chapter_id=?", [chapter.id.as_str()], |row| row.get(0)).map_err(|error| error.to_string())?;
    connection.execute(
        "INSERT INTO chapter_revisions(id,chapter_id,version,title,outline,content,summary,word_count,review_score,source,created_at) VALUES(?,?,?,?,?,?,?,?,?,?,?)",
        params![new_id("revision"), chapter.id, version, chapter.title, chapter.outline, chapter.content, chapter.summary, chapter.word_count, chapter.review_score, source, now()],
    ).map_err(|error| error.to_string())?;
    Ok(())
}

pub fn update_chapter(connection: &mut Connection, chapter_id: &str, input: UpdateChapterInput) -> Result<String, String> {
    update_chapter_with_source(connection, chapter_id, input, "manual_edit")
}

pub fn update_chapter_with_source(connection: &mut Connection, chapter_id: &str, input: UpdateChapterInput, source: &str) -> Result<String, String> {
    if input.title.trim().is_empty() { return Err("章节标题不能为空".into()); }
    let transaction = connection.transaction().map_err(|error| error.to_string())?;
    let current = chapter_from_id(&transaction, chapter_id)?;
    let word_count = input.content.chars().filter(|character| !character.is_whitespace()).count() as i64;
    let content_changed = input.content != current.content;
    transaction.execute(
        "UPDATE chapters SET title=?,outline=?,content=?,summary=?,word_count=?,updated_at=? WHERE id=?",
        params![input.title.trim(), input.outline.trim(), input.content, input.summary, word_count, now(), chapter_id],
    ).map_err(|error| error.to_string())?;
    let saved = chapter_from_id(&transaction, chapter_id)?;
    snapshot_chapter(&transaction, &saved, source)?;
    transaction.execute(
        "INSERT INTO chapter_analysis(chapter_id,analysis_status) VALUES(?,?) ON CONFLICT(chapter_id) DO UPDATE SET analysis_status=excluded.analysis_status",
        params![chapter_id, if content_changed { "stale" } else { current.analysis_status.as_str() }],
    ).map_err(|error| error.to_string())?;
    transaction.commit().map_err(|error| error.to_string())?;
    Ok(current.project_id)
}

pub fn list_chapter_revisions(connection: &Connection, chapter_id: &str) -> Result<Vec<ChapterRevision>, String> {
    let mut statement = connection.prepare("SELECT id,chapter_id,version,title,outline,content,summary,word_count,review_score,source,created_at FROM chapter_revisions WHERE chapter_id=? ORDER BY version DESC").map_err(|error| error.to_string())?;
    let mapped = statement.query_map([chapter_id], |row| Ok(ChapterRevision { id: row.get(0)?, chapter_id: row.get(1)?, version: row.get(2)?, title: row.get(3)?, outline: row.get(4)?, content: row.get(5)?, summary: row.get(6)?, word_count: row.get(7)?, review_score: row.get(8)?, source: row.get(9)?, created_at: row.get(10)? })).map_err(|error| error.to_string())?;
    mapped.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())
}

pub fn restore_chapter_revision(connection: &mut Connection, chapter_id: &str, revision_id: &str) -> Result<String, String> {
    let transaction = connection.transaction().map_err(|error| error.to_string())?;
    let current = chapter_from_id(&transaction, chapter_id)?;
    let revision = transaction.query_row(
        "SELECT title,outline,content,summary,word_count,review_score FROM chapter_revisions WHERE id=? AND chapter_id=?",
        params![revision_id, chapter_id],
        |row| Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?,row.get::<_,i64>(4)?,row.get::<_,i64>(5)?))
    ).optional().map_err(|error| error.to_string())?.ok_or_else(|| "章节版本不存在".to_string())?;
    transaction.execute("UPDATE chapters SET title=?,outline=?,content=?,summary=?,word_count=?,review_score=?,updated_at=? WHERE id=?", params![revision.0,revision.1,revision.2,revision.3,revision.4,revision.5,now(),chapter_id]).map_err(|error| error.to_string())?;
    let restored = chapter_from_id(&transaction, chapter_id)?;
    snapshot_chapter(&transaction, &restored, "restored")?;
    transaction.execute("INSERT INTO chapter_analysis(chapter_id,analysis_status) VALUES(?,'stale') ON CONFLICT(chapter_id) DO UPDATE SET analysis_status='stale'", [chapter_id]).map_err(|error| error.to_string())?;
    transaction.commit().map_err(|error| error.to_string())?;
    Ok(current.project_id)
}

pub fn save_chapter_analysis(connection: &mut Connection, chapter_id: &str, analysis: &GeneratedAnalysis) -> Result<String, String> {
    let transaction = connection.transaction().map_err(|error| error.to_string())?;
    let chapter = chapter_from_id(&transaction, chapter_id)?;
    transaction.execute("DELETE FROM memory_items WHERE project_id=? AND chapter_no=?", params![chapter.project_id, chapter.chapter_no]).map_err(|error| error.to_string())?;
    transaction.execute("DELETE FROM review_issues WHERE project_id=? AND chapter_no=?", params![chapter.project_id, chapter.chapter_no]).map_err(|error| error.to_string())?;
    for fact in &analysis.facts {
        transaction.execute(
            "INSERT INTO memory_items VALUES (?, ?, ?, ?, ?, ?, 'active', ?, ?)",
            params![new_id("memory"), chapter.project_id, chapter.chapter_no, fact.r#type, fact.title, fact.content, fact.importance, now()],
        ).map_err(|error| error.to_string())?;
    }
    let severity = if analysis.review.score >= 90 { "提示" } else if analysis.review.score >= 80 { "低" } else { "中" };
    transaction.execute(
        "INSERT INTO review_issues VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        params![new_id("issue"), chapter.project_id, chapter.chapter_no, severity, analysis.review.category, analysis.review.note, if analysis.review.score >= 80 { "resolved" } else { "open" }, now()],
    ).map_err(|error| error.to_string())?;
    transaction.execute("UPDATE chapters SET summary=?,review_score=?,updated_at=? WHERE id=?", params![analysis.summary, analysis.review.score, now(), chapter_id]).map_err(|error| error.to_string())?;
    transaction.execute("INSERT INTO chapter_analysis(chapter_id,analysis_status) VALUES(?,'current') ON CONFLICT(chapter_id) DO UPDATE SET analysis_status='current'", [chapter_id]).map_err(|error| error.to_string())?;
    let saved = chapter_from_id(&transaction, chapter_id)?;
    snapshot_chapter(&transaction, &saved, "reanalyzed")?;
    transaction.commit().map_err(|error| error.to_string())?;
    Ok(chapter.project_id)
}

fn entity_info(connection: &Connection, entity_type: &str, entity_id: &str) -> Result<(String, Option<String>), String> {
    match entity_type {
        "project" => connection.query_row("SELECT title,NULL FROM projects WHERE id=?", [entity_id], |row| Ok((row.get(0)?, row.get(1)?))),
        "chapter" => connection.query_row("SELECT '第'||chapter_no||'章 '||title,project_id FROM chapters WHERE id=?", [entity_id], |row| Ok((row.get(0)?, row.get(1)?))),
        "artifact" => connection.query_row("SELECT title,project_id FROM artifacts WHERE id=?", [entity_id], |row| Ok((row.get(0)?, row.get(1)?))),
        "memory" => connection.query_row("SELECT title,project_id FROM memory_items WHERE id=?", [entity_id], |row| Ok((row.get(0)?, row.get(1)?))),
        "issue" => connection.query_row("SELECT category||'：'||message,project_id FROM review_issues WHERE id=?", [entity_id], |row| Ok((row.get(0)?, row.get(1)?))),
        "run" => connection.query_row("SELECT stage||'：'||message,project_id FROM generation_runs WHERE id=?", [entity_id], |row| Ok((row.get(0)?, row.get(1)?))),
        "scan_job" => connection.query_row("SELECT platform||' '||rank_type,NULL FROM scan_jobs WHERE id=?", [entity_id], |row| Ok((row.get(0)?, row.get(1)?))),
        "scan_report" => connection.query_row("SELECT title,job_id FROM scan_reports WHERE id=?", [entity_id], |row| Ok((row.get(0)?, row.get(1)?))),
        "skill_version" => connection.query_row("SELECT version,skill_id FROM skill_versions WHERE id=?", [entity_id], |row| Ok((row.get(0)?, row.get(1)?))),
        "model_profile" => connection.query_row("SELECT name,NULL FROM model_profiles WHERE id=?", [entity_id], |row| Ok((row.get(0)?, row.get(1)?))),
        _ => return Err("不支持删除该类型".into()),
    }.optional().map_err(|error| error.to_string())?.ok_or_else(|| "要删除的对象不存在".to_string())
}

pub fn soft_delete(connection: &Connection, entity_type: &str, entity_id: &str) -> Result<(), String> {
    if entity_type == "skill_version" {
        let source: String = connection.query_row("SELECT source FROM skill_versions WHERE id=?", [entity_id], |row| row.get(0)).map_err(|error| error.to_string())?;
        if source == "builtin" { return Err("内置 Skill 基线不能删除，可以停用该 Skill".into()); }
        let active: i64 = connection.query_row("SELECT COUNT(*) FROM skills WHERE active_version_id=?", [entity_id], |row| row.get(0)).map_err(|error| error.to_string())?;
        if active > 0 { return Err("当前版本正在使用，请先激活其他版本".into()); }
    }
    if entity_type == "scan_job" {
        let status: String = connection.query_row("SELECT status FROM scan_jobs WHERE id=?", [entity_id], |row| row.get(0)).map_err(|error| error.to_string())?;
        if status == "running" { return Err("请先取消正在运行的扫榜任务".into()); }
    }
    if entity_type == "model_profile" {
        let refs: i64 = connection.query_row("SELECT COUNT(*) FROM skill_versions WHERE model_profile_id=?", [entity_id], |row| row.get(0)).map_err(|error| error.to_string())?;
        if refs > 0 { return Err("模型档案仍被 Skill 版本引用，请先重新绑定".into()); }
    }
    let (display_name, parent_id) = entity_info(connection, entity_type, entity_id)?;
    connection.execute("INSERT INTO trash_items(id,entity_type,entity_id,parent_id,display_name,deleted_at) VALUES(?,?,?,?,?,?) ON CONFLICT(entity_type,entity_id) DO UPDATE SET deleted_at=excluded.deleted_at", params![new_id("trash"),entity_type,entity_id,parent_id,display_name,now()]).map_err(|error| error.to_string())?;
    Ok(())
}

pub fn list_trash(connection: &Connection) -> Result<Vec<TrashItem>, String> {
    let mut statement = connection.prepare("SELECT id,entity_type,entity_id,parent_id,display_name,deleted_at FROM trash_items ORDER BY deleted_at DESC").map_err(|error| error.to_string())?;
    let mapped = statement.query_map([], |row| Ok(TrashItem { id: row.get(0)?, entity_type: row.get(1)?, entity_id: row.get(2)?, parent_id: row.get(3)?, display_name: row.get(4)?, deleted_at: row.get(5)? })).map_err(|error| error.to_string())?;
    mapped.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())
}

pub fn restore_trash(connection: &Connection, trash_id: &str) -> Result<(), String> {
    let affected = connection.execute("DELETE FROM trash_items WHERE id=?", [trash_id]).map_err(|error| error.to_string())?;
    if affected == 0 { return Err("回收站项目不存在".into()); }
    Ok(())
}

fn permanent_delete_entity(connection: &Connection, entity_type: &str, entity_id: &str) -> Result<(), String> {
    match entity_type {
        "project" => {
            connection.execute("DELETE FROM chapter_revisions WHERE chapter_id IN (SELECT id FROM chapters WHERE project_id=?)", [entity_id]).map_err(|error| error.to_string())?;
            for table in ["chapter_analysis","chapters","artifacts","memory_items","generation_runs","review_issues","short_story_specs","project_extensions","project_research_links"] {
                let sql = if table == "chapter_analysis" { "DELETE FROM chapter_analysis WHERE chapter_id IN (SELECT id FROM chapters WHERE project_id=?)".to_string() } else { format!("DELETE FROM {} WHERE project_id=?", table) };
                connection.execute(&sql, [entity_id]).map_err(|error| error.to_string())?;
            }
            connection.execute("DELETE FROM projects WHERE id=?", [entity_id]).map_err(|error| error.to_string())?;
        }
        "chapter" => {
            connection.execute("DELETE FROM chapter_revisions WHERE chapter_id=?", [entity_id]).map_err(|error| error.to_string())?;
            connection.execute("DELETE FROM chapter_analysis WHERE chapter_id=?", [entity_id]).map_err(|error| error.to_string())?;
            connection.execute("DELETE FROM chapters WHERE id=?", [entity_id]).map_err(|error| error.to_string())?;
        }
        "artifact" => { connection.execute("DELETE FROM artifacts WHERE id=?", [entity_id]).map_err(|error| error.to_string())?; }
        "memory" => { connection.execute("DELETE FROM memory_items WHERE id=?", [entity_id]).map_err(|error| error.to_string())?; }
        "issue" => { connection.execute("DELETE FROM review_issues WHERE id=?", [entity_id]).map_err(|error| error.to_string())?; }
        "run" => { connection.execute("DELETE FROM generation_runs WHERE id=?", [entity_id]).map_err(|error| error.to_string())?; }
        "scan_job" => {
            connection.execute("DELETE FROM project_research_links WHERE report_id IN (SELECT id FROM scan_reports WHERE job_id=?)", [entity_id]).map_err(|error| error.to_string())?;
            connection.execute("DELETE FROM scan_entries WHERE job_id=?", [entity_id]).map_err(|error| error.to_string())?;
            connection.execute("DELETE FROM scan_reports WHERE job_id=?", [entity_id]).map_err(|error| error.to_string())?;
            connection.execute("DELETE FROM scan_jobs WHERE id=?", [entity_id]).map_err(|error| error.to_string())?;
        }
        "scan_report" => { connection.execute("DELETE FROM project_research_links WHERE report_id=?", [entity_id]).map_err(|error| error.to_string())?; connection.execute("DELETE FROM scan_reports WHERE id=?", [entity_id]).map_err(|error| error.to_string())?; }
        "skill_version" => { connection.execute("DELETE FROM skill_versions WHERE id=? AND source!='builtin'", [entity_id]).map_err(|error| error.to_string())?; }
        "model_profile" => { connection.execute("DELETE FROM model_profiles WHERE id=?", [entity_id]).map_err(|error| error.to_string())?; }
        _ => return Err("不支持永久删除该类型".into()),
    }
    Ok(())
}

pub fn permanent_delete_trash(connection: &mut Connection, trash_id: &str) -> Result<(), String> {
    let transaction = connection.transaction().map_err(|error| error.to_string())?;
    let (entity_type, entity_id): (String,String) = transaction.query_row("SELECT entity_type,entity_id FROM trash_items WHERE id=?", [trash_id], |row| Ok((row.get(0)?,row.get(1)?))).optional().map_err(|error| error.to_string())?.ok_or_else(|| "回收站项目不存在".to_string())?;
    permanent_delete_entity(&transaction, &entity_type, &entity_id)?;
    transaction.execute("DELETE FROM trash_items WHERE entity_type=? AND entity_id=?", params![entity_type,entity_id]).map_err(|error| error.to_string())?;
    transaction.commit().map_err(|error| error.to_string())?;
    if entity_type == "model_profile" {
        let _ = clear_model_profile_credentials(&entity_id);
    }
    Ok(())
}

pub fn empty_trash(connection: &mut Connection) -> Result<(), String> {
    let items = list_trash(connection)?;
    for item in items { permanent_delete_trash(connection, &item.id)?; }
    Ok(())
}

fn profile_credential_entry(profile_id: &str) -> Result<Entry, String> {
    Entry::new(CREDENTIAL_SERVICE, &format!("model-profile:{}", profile_id)).map_err(|error| format!("无法访问系统凭据库：{}", error))
}

fn entry_has_password(entry: Entry, description: &str) -> Result<bool, String> {
    match entry.get_password() {
        Ok(value) => Ok(!normalize_bearer_token(&value).is_empty()),
        Err(KeyringError::NoEntry) => Ok(false),
        Err(error) => Err(format!("读取{}失败：{}", description, error)),
    }
}

fn model_profile_has_key_checked(profile_id: &str) -> Result<bool, String> {
    if entry_has_password(profile_credential_entry(profile_id)?, "模型凭据")? {
        return Ok(true);
    }
    if profile_id == "model_default" {
        return entry_has_password(credential_entry()?, "旧版默认模型凭据");
    }
    Ok(false)
}

fn delete_credential_if_present(entry: Entry, description: &str) -> Result<(), String> {
    match entry.delete_credential() {
        Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
        Err(error) => Err(format!("清除{}失败：{}", description, error)),
    }
}

fn clear_model_profile_credentials(profile_id: &str) -> Result<(), String> {
    delete_credential_if_present(profile_credential_entry(profile_id)?, "旧模型凭据")?;
    if profile_id == "model_default" {
        delete_credential_if_present(credential_entry()?, "旧版默认模型凭据")?;
    }
    Ok(())
}

fn adapter_change_requires_credential_clear(
    previous_adapter: Option<&str>,
    next_adapter: &str,
    reused_profile_id: bool,
) -> bool {
    previous_adapter.map_or(reused_profile_id, |previous| previous != next_adapter)
}

fn should_activate_default(requested: bool, credential_ready: bool) -> bool {
    requested && credential_ready
}

fn apply_profile_default(connection: &Connection, profile_id: &str, activate: bool) -> Result<(), String> {
    if activate {
        connection.execute(
            "UPDATE model_profiles SET is_default=CASE WHEN id=? THEN 1 ELSE 0 END WHERE is_default=1 OR id=?",
            params![profile_id, profile_id],
        ).map_err(|error| error.to_string())?;
    } else {
        connection.execute("UPDATE model_profiles SET is_default=0 WHERE id=?", [profile_id]).map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Store a captured web token only after the caller has obtained explicit user
/// confirmation.  The adapter check prevents a token captured for one allowed
/// website from being attached to an unrelated model profile.
pub fn save_confirmed_web_login_token(connection: &Connection, profile_id: &str, adapter: &str, token: &str) -> Result<(), String> {
    let configured_adapter: Option<String> = connection
        .query_row("SELECT adapter_mode FROM model_profiles WHERE id=?", [profile_id], |row| row.get(0))
        .optional()
        .map_err(|error| error.to_string())?;
    if configured_adapter.as_deref() != Some(adapter) {
        return Err("模型档案不存在，或不是与当前网页登录匹配的反代类型".into());
    }
    let token = normalize_bearer_token(token);
    if !(12..=8192).contains(&token.len())
        || !token.is_ascii()
        || token.chars().any(char::is_whitespace)
    {
        return Err("捕获到的令牌格式无效".into());
    }
    profile_credential_entry(profile_id)?
        .set_password(&token)
        .map_err(|error| format!("保存网页令牌失败：{error}"))?;
    ensure_usable_default(connection, profile_id)?;
    Ok(())
}

fn profile_has_key(profile_id: &str) -> bool {
    model_profile_has_key_checked(profile_id).unwrap_or(false)
}

fn repair_usable_default(connection: &Connection) -> Result<(), String> {
    let mut statement = connection
        .prepare(
            "SELECT id FROM model_profiles p
             WHERE trim(model)<>'' AND NOT EXISTS (
                 SELECT 1 FROM trash_items t
                 WHERE t.entity_type='model_profile' AND t.entity_id=p.id
             )
             ORDER BY is_default DESC, created_at DESC",
        )
        .map_err(|error| error.to_string())?;
    let ids = statement
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    drop(statement);
    for id in ids {
        if profile_has_key(&id) {
            ensure_usable_default(connection, &id)?;
            break;
        }
    }
    Ok(())
}

/// Keep the first usable profile selectable as the default.  Older installs
/// can contain a placeholder `model_default` row marked as default even though
/// it has no model or credential; without this repair the newly bound web
/// profile is never selected by the engine.
fn ensure_usable_default(connection: &Connection, preferred_id: &str) -> Result<(), String> {
    let default_id: Option<String> = connection
        .query_row(
            "SELECT id FROM model_profiles WHERE is_default=1 AND trim(model)<>'' AND NOT EXISTS (SELECT 1 FROM trash_items t WHERE t.entity_type='model_profile' AND t.entity_id=model_profiles.id) ORDER BY created_at DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let has_usable_default = default_id
        .as_deref()
        .map(profile_has_key)
        .unwrap_or(false);
    if has_usable_default {
        return Ok(());
    }
    let preferred_exists: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM model_profiles WHERE id=? AND trim(model)<>'' AND NOT EXISTS (SELECT 1 FROM trash_items t WHERE t.entity_type='model_profile' AND t.entity_id=model_profiles.id)",
            [preferred_id],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    if preferred_exists == 0 {
        return Ok(());
    }
    apply_profile_default(connection, preferred_id, true)
}

pub fn list_model_profiles(connection: &Connection) -> Result<Vec<ModelProfile>, String> {
    let mut statement = connection.prepare("SELECT id,name,base_url,model,provider_name,adapter_mode,is_default,request_interval_ms,created_at,updated_at FROM model_profiles p WHERE NOT EXISTS (SELECT 1 FROM trash_items t WHERE t.entity_type='model_profile' AND t.entity_id=p.id) ORDER BY is_default DESC,name").map_err(|error| error.to_string())?;
    let rows = statement.query_map([], |row| Ok((
        row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?,
        row.get::<_, String>(3)?, row.get::<_, String>(4)?, row.get::<_, String>(5)?,
        row.get::<_, i64>(6)?, row.get::<_, i64>(7)?, row.get::<_, String>(8)?,
        row.get::<_, String>(9)?,
    ))).map_err(|error| error.to_string())?;
    rows.map(|row| row.map(|value| {
        let has_api_key = profile_has_key(&value.0);
        ModelProfile {
            id: value.0.clone(), name: value.1, base_url: value.2, model: value.3,
            provider_name: value.4, adapter_mode: value.5, has_api_key,
            is_default: value.6 != 0, request_interval_ms: value.7, created_at: value.8, updated_at: value.9,
        }
    })).collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())
}

pub fn record_model_conversation(
    database_path: Option<&Path>,
    profile_id: &str,
    provider_name: &str,
    model: &str,
    adapter_mode: &str,
    request_text: &str,
    response_text: &str,
    status: &str,
    error_message: &str,
    tokens: i64,
    duration_ms: i64,
) {
    let Some(database_path) = database_path else { return };
    let Ok(connection) = Connection::open(database_path) else { return };
    let _ = connection.execute(
        "INSERT INTO model_conversations(
          id,profile_id,provider_name,model,adapter_mode,request_text,response_text,
          status,error_message,tokens,duration_ms,created_at
        ) VALUES(?,?,?,?,?,?,?,?,?,?,?,?)",
        params![
            new_id("conversation"),
            profile_id,
            provider_name,
            model,
            adapter_mode,
            request_text,
            response_text,
            status,
            error_message,
            tokens.max(0),
            duration_ms.max(0),
            now(),
        ],
    );
}

pub fn list_model_conversations(connection: &Connection, limit: i64) -> Result<Vec<ModelConversation>, String> {
    let limit = limit.clamp(1, 500);
    let mut statement = connection.prepare(
        "SELECT id,profile_id,provider_name,model,adapter_mode,request_text,response_text,
                status,error_message,tokens,duration_ms,created_at
         FROM model_conversations ORDER BY created_at DESC LIMIT ?",
    ).map_err(|error| error.to_string())?;
    let rows = statement.query_map([limit], |row| Ok(ModelConversation {
        id: row.get(0)?,
        profile_id: row.get(1)?,
        provider_name: row.get(2)?,
        model: row.get(3)?,
        adapter_mode: row.get(4)?,
        request_text: row.get(5)?,
        response_text: row.get(6)?,
        status: row.get(7)?,
        error_message: row.get(8)?,
        tokens: row.get(9)?,
        duration_ms: row.get(10)?,
        created_at: row.get(11)?,
    })).map_err(|error| error.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())
}

pub fn delete_model_conversation(connection: &Connection, conversation_id: &str) -> Result<(), String> {
    let affected = connection.execute("DELETE FROM model_conversations WHERE id=?", [conversation_id])
        .map_err(|error| error.to_string())?;
    if affected == 0 {
        return Err("对话记录不存在或已经删除".into());
    }
    Ok(())
}

pub fn clear_model_conversations(connection: &Connection) -> Result<(), String> {
    connection.execute("DELETE FROM model_conversations", [])
        .map_err(|error| error.to_string())?;
    Ok(())
}

fn normalize_free_mode(value: &str) -> &str {
    match value {
        "editor" | "structure" => value,
        _ => "inspiration",
    }
}

fn normalize_context_type(value: &str) -> &str {
    match value {
        "project" | "story_bible" | "master_outline" | "latest_chapter" | "custom" => value,
        _ => "none",
    }
}

fn free_session_from_row(row: &Row<'_>) -> rusqlite::Result<FreeSession> {
    Ok(FreeSession {
        id: row.get(0)?,
        title: row.get(1)?,
        mode: row.get(2)?,
        context_type: row.get(3)?,
        project_id: row.get(4)?,
        custom_context: row.get(5)?,
        model_profile_id: row.get(6)?,
        pinned: row.get::<_, i64>(7)? != 0,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
        last_message_preview: row.get(10)?,
    })
}

fn free_message_from_row(row: &Row<'_>) -> rusqlite::Result<FreeMessage> {
    Ok(FreeMessage {
        id: row.get(0)?,
        session_id: row.get(1)?,
        role: row.get(2)?,
        content: row.get(3)?,
        provider_name: row.get(4)?,
        model_profile_id: row.get(5)?,
        tokens: row.get(6)?,
        created_at: row.get(7)?,
    })
}

fn get_free_session_without_messages(connection: &Connection, session_id: &str) -> Result<FreeSession, String> {
    connection
        .query_row(
            "SELECT id,title,mode,context_type,project_id,custom_context,model_profile_id,pinned,created_at,updated_at,last_message_preview
             FROM free_sessions WHERE id=?",
            [session_id],
            free_session_from_row,
        )
        .optional()
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "自由创作会话不存在".into())
}

pub fn list_free_sessions(connection: &Connection) -> Result<Vec<FreeSession>, String> {
    let mut statement = connection.prepare(
        "SELECT id,title,mode,context_type,project_id,custom_context,model_profile_id,pinned,created_at,updated_at,last_message_preview
         FROM free_sessions ORDER BY pinned DESC, updated_at DESC",
    ).map_err(|error| error.to_string())?;
    let rows = statement.query_map([], free_session_from_row)
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string());
    rows
}

pub fn get_free_session(connection: &Connection, session_id: &str) -> Result<FreeSessionBundle, String> {
    let session = get_free_session_without_messages(connection, session_id)?;
    let mut statement = connection.prepare(
        "SELECT id,session_id,role,content,provider_name,model_profile_id,tokens,created_at
         FROM free_messages WHERE session_id=? ORDER BY created_at ASC",
    ).map_err(|error| error.to_string())?;
    let messages = statement.query_map([session_id], free_message_from_row)
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    Ok(FreeSessionBundle { session, messages })
}

pub fn create_free_session(connection: &Connection, input: CreateFreeSessionInput) -> Result<FreeSessionBundle, String> {
    let id = new_id("free");
    let title = if input.title.trim().is_empty() { "未命名自由创作".to_string() } else { input.title.trim().chars().take(80).collect() };
    let timestamp = now();
    connection.execute(
        "INSERT INTO free_sessions(id,title,mode,context_type,project_id,custom_context,model_profile_id,pinned,created_at,updated_at,last_message_preview)
         VALUES(?,?,?,?,?,?,?,0,?,?, '')",
        params![
            id,
            title,
            normalize_free_mode(input.mode.trim()),
            normalize_context_type(input.context_type.trim()),
            input.project_id.filter(|value| !value.trim().is_empty()),
            input.custom_context.trim(),
            input.model_profile_id.filter(|value| !value.trim().is_empty()),
            timestamp,
            timestamp,
        ],
    ).map_err(|error| error.to_string())?;
    get_free_session(connection, &id)
}

pub fn update_free_session(connection: &Connection, session_id: &str, input: UpdateFreeSessionInput) -> Result<FreeSession, String> {
    get_free_session_without_messages(connection, session_id)?;
    let title = if input.title.trim().is_empty() { "未命名自由创作".to_string() } else { input.title.trim().chars().take(80).collect() };
    connection.execute(
        "UPDATE free_sessions SET title=?,mode=?,context_type=?,project_id=?,custom_context=?,model_profile_id=?,pinned=?,updated_at=? WHERE id=?",
        params![
            title,
            normalize_free_mode(input.mode.trim()),
            normalize_context_type(input.context_type.trim()),
            input.project_id.filter(|value| !value.trim().is_empty()),
            input.custom_context.trim(),
            input.model_profile_id.filter(|value| !value.trim().is_empty()),
            if input.pinned { 1 } else { 0 },
            now(),
            session_id,
        ],
    ).map_err(|error| error.to_string())?;
    get_free_session_without_messages(connection, session_id)
}

pub fn append_free_message(
    connection: &Connection,
    session_id: &str,
    role: &str,
    content: &str,
    provider_name: &str,
    model_profile_id: Option<&str>,
    tokens: i64,
) -> Result<FreeMessage, String> {
    get_free_session_without_messages(connection, session_id)?;
    if content.trim().is_empty() { return Err("自由创作消息不能为空".into()); }
    let id = new_id("freemsg");
    let timestamp = now();
    connection.execute(
        "INSERT INTO free_messages(id,session_id,role,content,provider_name,model_profile_id,tokens,created_at)
         VALUES(?,?,?,?,?,?,?,?)",
        params![id, session_id, role, content.trim(), provider_name, model_profile_id, tokens.max(0), timestamp],
    ).map_err(|error| error.to_string())?;
    connection.execute(
        "UPDATE free_sessions SET updated_at=?,last_message_preview=? WHERE id=?",
        params![timestamp, content.trim().chars().take(120).collect::<String>(), session_id],
    ).map_err(|error| error.to_string())?;
    connection.query_row(
        "SELECT id,session_id,role,content,provider_name,model_profile_id,tokens,created_at FROM free_messages WHERE id=?",
        [id.as_str()],
        free_message_from_row,
    ).map_err(|error| error.to_string())
}

pub fn delete_free_session(connection: &Connection, session_id: &str) -> Result<(), String> {
    get_free_session_without_messages(connection, session_id)?;
    connection.execute("DELETE FROM free_messages WHERE session_id=?", [session_id]).map_err(|error| error.to_string())?;
    connection.execute("DELETE FROM free_sessions WHERE id=?", [session_id]).map_err(|error| error.to_string())?;
    Ok(())
}

pub fn delete_free_message(connection: &Connection, message_id: &str) -> Result<(), String> {
    let affected = connection.execute("DELETE FROM free_messages WHERE id=?", [message_id]).map_err(|error| error.to_string())?;
    if affected == 0 { return Err("自由创作消息不存在或已删除".into()); }
    Ok(())
}

pub fn save_free_message_as_artifact(connection: &Connection, input: SaveFreeMessageInput) -> Result<(), String> {
    get_project(connection, &input.project_id)?;
    let content: String = connection.query_row("SELECT content FROM free_messages WHERE id=? AND role='assistant'", [input.message_id.as_str()], |row| row.get(0))
        .optional().map_err(|error| error.to_string())?
        .ok_or_else(|| "只能保存助手回复，或消息已经不存在".to_string())?;
    let title = if input.title.trim().is_empty() { "自由创作片段" } else { input.title.trim() };
    let kind = if input.kind.trim().is_empty() { format!("free_note_{}", input.message_id) } else { input.kind.trim().to_string() };
    upsert_artifact(connection, &input.project_id, &kind, title, &content)
}

pub fn free_session_export(connection: &Connection, session_id: &str) -> Result<(String, String), String> {
    let bundle = get_free_session(connection, session_id)?;
    let mut markdown = format!("# {}\n\n", bundle.session.title);
    markdown.push_str(&format!("- 创作模式：{}\n- 上下文：{}\n\n", bundle.session.mode, bundle.session.context_type));
    for message in bundle.messages {
        markdown.push_str(&format!("## {}\n\n{}\n\n", if message.role == "user" { "用户" } else { "助手" }, message.content));
    }
    Ok((bundle.session.title, markdown))
}

pub fn save_model_profile(connection: &mut Connection, input: SaveModelProfileInput) -> Result<ModelProfile, String> {
    if input.name.trim().is_empty() { return Err("模型档案名称不能为空".into()); }
    let reused_profile_id = input.id.is_some();
    let id = input.id.clone().unwrap_or_else(|| new_id("model"));
    let adapter_mode = if input.adapter_mode.trim().eq_ignore_ascii_case("deepseek_web") {
        "deepseek_web"
    } else if input.adapter_mode.trim().eq_ignore_ascii_case("zhipu_web") {
        "zhipu_web"
    } else {
        "openai"
    };
    let is_deepseek_web = adapter_mode == "deepseek_web";
    let is_zhipu_web = adapter_mode == "zhipu_web";
    let base_url = if is_deepseek_web {
        "https://chat.deepseek.com/api/v0".to_string()
    } else if is_zhipu_web {
        "https://chatglm.cn/chatglm/backend-api".to_string()
    } else if input.base_url.trim().is_empty() {
        "https://api.openai.com/v1".to_string()
    } else {
        input.base_url.trim().trim_end_matches('/').to_string()
    };
    let model = if is_deepseek_web && input.model.trim().is_empty() {
        "deepseek-web".to_string()
    } else if is_zhipu_web && input.model.trim().is_empty() {
        "chatglm".to_string()
    } else {
        input.model.trim().to_string()
    };
    let provider_name = if is_deepseek_web && input.provider_name.trim().is_empty() {
        "DeepSeek 网页反代".to_string()
    } else if is_zhipu_web && input.provider_name.trim().is_empty() {
        "智谱清言网页反代".to_string()
    } else {
        input.provider_name.trim().to_string()
    };
    let previous_adapter: Option<String> = connection
        .query_row("SELECT adapter_mode FROM model_profiles WHERE id=?", [id.as_str()], |row| row.get(0))
        .optional()
        .map_err(|error| error.to_string())?;
    let clear_credentials = adapter_change_requires_credential_clear(
        previous_adapter.as_deref(),
        adapter_mode,
        reused_profile_id,
    );
    let supplied_api_key = input
        .api_key
        .as_deref()
        .map(normalize_bearer_token)
        .filter(|value| !value.is_empty());
    let credential_ready_before_write = if input.is_default && supplied_api_key.is_none() && !clear_credentials {
        model_profile_has_key_checked(&id)?
    } else {
        false
    };

    // The Tauri command holds the database mutex for this whole function. Clear
    // the old service secret before changing adapter_mode, and abort on any
    // keyring error. A later SQLite failure can therefore only lose access; it
    // can never expose the old token to the new adapter.
    if clear_credentials {
        clear_model_profile_credentials(&id)?;
    }

    let timestamp = now();
    let transaction = connection.transaction().map_err(|error| error.to_string())?;
    transaction.execute(
        "INSERT INTO model_profiles(id,name,base_url,model,provider_name,adapter_mode,is_default,request_interval_ms,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET name=excluded.name,base_url=excluded.base_url,model=excluded.model,provider_name=excluded.provider_name,adapter_mode=excluded.adapter_mode,is_default=excluded.is_default,request_interval_ms=excluded.request_interval_ms,updated_at=excluded.updated_at",
        params![id,input.name.trim(),base_url,model,provider_name,adapter_mode,0,input.request_interval_ms.clamp(0,300_000),timestamp,timestamp]
    ).map_err(|error| error.to_string())?;
    apply_profile_default(
        &transaction,
        &id,
        should_activate_default(input.is_default, credential_ready_before_write),
    )?;
    transaction.execute("DELETE FROM trash_items WHERE entity_type='model_profile' AND entity_id=?", [id.as_str()]).map_err(|error| error.to_string())?;
    transaction.commit().map_err(|error| error.to_string())?;

    if let Some(api_key) = supplied_api_key {
        profile_credential_entry(&id)?.set_password(&api_key).map_err(|error| format!("保存 API Key 失败：{}",error))?;
        if input.is_default {
            apply_profile_default(connection, &id, true)?;
        } else {
            ensure_usable_default(connection, &id)?;
        }
    } else if clear_credentials {
        repair_usable_default(connection)?;
    }
    list_model_profiles(connection)?.into_iter().find(|profile| profile.id == id).ok_or_else(|| "模型档案保存失败".to_string())
}

pub fn settings_for_profile(connection: &Connection, profile_id: Option<&str>, settings_path: &PathBuf) -> Result<StoredModelSettings, String> {
    let profile = if let Some(id) = profile_id {
        connection.query_row("SELECT id,base_url,model,provider_name,adapter_mode,request_interval_ms FROM model_profiles WHERE id=?", [id], |row| Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?,row.get::<_,String>(4)?,row.get::<_,i64>(5)?))).optional().map_err(|error| error.to_string())?
    } else {
        connection.query_row("SELECT id,base_url,model,provider_name,adapter_mode,request_interval_ms FROM model_profiles p WHERE trim(model)<>'' AND NOT EXISTS (SELECT 1 FROM trash_items t WHERE t.entity_type='model_profile' AND t.entity_id=p.id) ORDER BY is_default DESC,created_at DESC LIMIT 1", [], |row| Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?,row.get::<_,String>(4)?,row.get::<_,i64>(5)?))).optional().map_err(|error| error.to_string())?
    };
    let Some((id,base_url,model,provider_name,adapter_mode,request_interval_ms)) = profile else { return read_settings(settings_path); };
    let api_key = {
        match profile_credential_entry(&id)?.get_password() {
            Ok(value) => normalize_bearer_token(&value),
            Err(KeyringError::NoEntry) if id == "model_default" => read_settings(settings_path)?.api_key,
            Err(KeyringError::NoEntry) => String::new(),
            Err(error) => return Err(format!("读取模型凭据失败：{}",error)),
        }
    };
    Ok(StoredModelSettings {
        profile_id: id,
        base_url,
        model,
        provider_name,
        adapter_mode,
        request_interval_ms,
        api_key,
        conversation_db_path: settings_path.parent().map(|parent| parent.join("qinglong-story.db")),
    })
}

pub fn settings_for_skill(connection: &Connection, slug: &str, settings_path: &PathBuf) -> Result<(StoredModelSettings, String, String), String> {
    let data = connection.query_row(
        "SELECT v.model_profile_id,v.markdown,v.parameters_json FROM skills s JOIN skill_versions v ON v.id=s.active_version_id WHERE s.slug=? AND s.enabled=1",
        [slug], |row| Ok((row.get::<_,Option<String>>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?))
    ).optional().map_err(|error| error.to_string())?.ok_or_else(|| format!("Skill {} 未启用或没有活动版本",slug))?;
    Ok((settings_for_profile(connection,data.0.as_deref(),settings_path)?,data.1,data.2))
}

fn version_from_row(row: &Row<'_>) -> rusqlite::Result<SkillVersion> {
    Ok(SkillVersion { id: row.get(0)?, skill_id: row.get(1)?, version: row.get(2)?, status: row.get(3)?, source: row.get(4)?, markdown: row.get(5)?, references_json: row.get(6)?, parameters_json: row.get(7)?, model_profile_id: row.get(8)?, parent_version_id: row.get(9)?, changelog: row.get(10)?, checksum: row.get(11)?, created_at: row.get(12)?, published_at: row.get(13)? })
}

pub fn list_skills(connection: &Connection) -> Result<Vec<SkillDefinition>, String> {
    let mut statement = connection.prepare("SELECT id,slug,name,description,category,enabled,executable,active_version_id,upstream_version,upstream_commit FROM skills ORDER BY category,name").map_err(|error| error.to_string())?;
    let mapped = statement.query_map([], |row| Ok(SkillDefinition { id: row.get(0)?, slug: row.get(1)?, name: row.get(2)?, description: row.get(3)?, category: row.get(4)?, enabled: row.get::<_,i64>(5)? != 0, executable: row.get::<_,i64>(6)? != 0, active_version_id: row.get(7)?, upstream_version: row.get(8)?, upstream_commit: row.get(9)? })).map_err(|error| error.to_string())?;
    mapped.collect::<Result<Vec<_>,_>>().map_err(|error| error.to_string())
}

pub fn list_skill_versions(connection: &Connection, skill_id: &str) -> Result<Vec<SkillVersion>, String> {
    let mut statement = connection.prepare("SELECT id,skill_id,version,status,source,markdown,references_json,parameters_json,model_profile_id,parent_version_id,changelog,checksum,created_at,published_at FROM skill_versions v WHERE skill_id=? AND NOT EXISTS (SELECT 1 FROM trash_items t WHERE t.entity_type='skill_version' AND t.entity_id=v.id) ORDER BY created_at DESC").map_err(|error| error.to_string())?;
    let mapped = statement.query_map([skill_id], version_from_row).map_err(|error| error.to_string())?;
    mapped.collect::<Result<Vec<_>,_>>().map_err(|error| error.to_string())
}

fn content_checksum(markdown: &str, references_json: &str, parameters_json: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    markdown.hash(&mut hasher); references_json.hash(&mut hasher); parameters_json.hash(&mut hasher);
    format!("{:016x}",hasher.finish())
}

pub fn save_skill_draft(connection: &Connection, input: SaveSkillDraftInput) -> Result<SkillVersion, String> {
    serde_json::from_str::<serde_json::Value>(&input.references_json).map_err(|_| "参考资料必须是合法 JSON".to_string())?;
    serde_json::from_str::<serde_json::Value>(&input.parameters_json).map_err(|_| "参数必须是合法 JSON".to_string())?;
    if input.markdown.trim().is_empty() { return Err("Skill 指令不能为空".into()); }
    let id = input.version_id.unwrap_or_else(|| new_id("skillver"));
    let existing_source: Option<String> = connection.query_row("SELECT source FROM skill_versions WHERE id=?", [id.as_str()], |row| row.get(0)).optional().map_err(|error| error.to_string())?;
    if existing_source.as_deref() == Some("builtin") { return Err("内置版本只读，请创建草稿后编辑".into()); }
    let parent = connection.query_row("SELECT active_version_id FROM skills WHERE id=?", [input.skill_id.as_str()], |row| row.get::<_,String>(0)).optional().map_err(|error| error.to_string())?.ok_or_else(|| "Skill 不存在".to_string())?;
    let checksum = content_checksum(&input.markdown,&input.references_json,&input.parameters_json);
    connection.execute(
        "INSERT INTO skill_versions(id,skill_id,version,status,source,markdown,references_json,parameters_json,model_profile_id,parent_version_id,changelog,checksum,created_at,published_at) VALUES(?,?,'draft','draft','user',?,?,?,?,?,?,?, ?,NULL) ON CONFLICT(id) DO UPDATE SET markdown=excluded.markdown,references_json=excluded.references_json,parameters_json=excluded.parameters_json,model_profile_id=excluded.model_profile_id,changelog=excluded.changelog,checksum=excluded.checksum",
        params![id,input.skill_id,input.markdown,input.references_json,input.parameters_json,input.model_profile_id,parent,input.changelog,checksum,now()]
    ).map_err(|error| error.to_string())?;
    connection.query_row("SELECT id,skill_id,version,status,source,markdown,references_json,parameters_json,model_profile_id,parent_version_id,changelog,checksum,created_at,published_at FROM skill_versions WHERE id=?", [id.as_str()], version_from_row).map_err(|error| error.to_string())
}

pub fn publish_skill_version(connection: &mut Connection, version_id: &str, new_version: &str) -> Result<SkillVersion, String> {
    if new_version.split('.').count() != 3 || !new_version.chars().all(|c| c.is_ascii_digit() || c=='.') { return Err("版本号必须使用 x.y.z 格式".into()); }
    let transaction = connection.transaction().map_err(|error| error.to_string())?;
    let skill_id: String = transaction.query_row("SELECT skill_id FROM skill_versions WHERE id=? AND status='draft'", [version_id], |row| row.get(0)).optional().map_err(|error| error.to_string())?.ok_or_else(|| "只能发布草稿版本".to_string())?;
    transaction.execute("UPDATE skill_versions SET version=?,status='published',published_at=? WHERE id=?", params![new_version,now(),version_id]).map_err(|error| error.to_string())?;
    transaction.execute("UPDATE skills SET active_version_id=? WHERE id=?", params![version_id,skill_id]).map_err(|error| error.to_string())?;
    transaction.commit().map_err(|error| error.to_string())?;
    connection.query_row("SELECT id,skill_id,version,status,source,markdown,references_json,parameters_json,model_profile_id,parent_version_id,changelog,checksum,created_at,published_at FROM skill_versions WHERE id=?", [version_id], version_from_row).map_err(|error| error.to_string())
}

pub fn activate_skill_version(connection: &Connection, skill_id: &str, version_id: &str) -> Result<(), String> {
    let valid: i64 = connection.query_row("SELECT COUNT(*) FROM skill_versions v WHERE id=? AND skill_id=? AND status='published' AND NOT EXISTS(SELECT 1 FROM trash_items t WHERE t.entity_type='skill_version' AND t.entity_id=v.id)",params![version_id,skill_id],|row|row.get(0)).map_err(|error|error.to_string())?;
    if valid == 0 { return Err("只能激活该 Skill 的已发布版本".into()); }
    connection.execute("UPDATE skills SET active_version_id=? WHERE id=?",params![version_id,skill_id]).map_err(|error|error.to_string())?;
    Ok(())
}

pub fn set_skill_enabled(connection: &Connection, skill_id: &str, enabled: bool) -> Result<(), String> {
    connection.execute("UPDATE skills SET enabled=? WHERE id=?",params![if enabled{1}else{0},skill_id]).map_err(|error|error.to_string())?;
    Ok(())
}

pub fn import_upstream_skill_version(connection: &Connection, skill_id: &str, markdown: &str, upstream_version: &str, upstream_commit: &str) -> Result<bool, String> {
    let active: (String, String) = connection.query_row(
        "SELECT v.markdown,s.active_version_id FROM skills s JOIN skill_versions v ON v.id=s.active_version_id WHERE s.id=?",
        [skill_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ).map_err(|error| error.to_string())?;
    if active.0.trim() == markdown.trim() { return Ok(false); }
    let exists: i64 = connection.query_row(
        "SELECT COUNT(*) FROM skill_versions WHERE skill_id=? AND source='upstream' AND checksum=?",
        params![skill_id, content_checksum(markdown, "{}", "{}")],
        |row| row.get(0),
    ).map_err(|error| error.to_string())?;
    if exists > 0 { return Ok(false); }
    let id = new_id("skillver");
    let checksum = content_checksum(markdown, "{}", "{}");
    connection.execute(
        "INSERT INTO skill_versions(id,skill_id,version,status,source,markdown,references_json,parameters_json,model_profile_id,parent_version_id,changelog,checksum,created_at,published_at) VALUES(?,?,?,'draft','upstream',?,'{}','{}',NULL,?,'检测到上游更新',?,?,NULL)",
        params![id, skill_id, upstream_version, markdown, active.1, checksum, now()],
    ).map_err(|error| error.to_string())?;
    connection.execute("UPDATE skills SET upstream_version=?,upstream_commit=? WHERE id=?", params![upstream_version, upstream_commit, skill_id]).map_err(|error| error.to_string())?;
    Ok(true)
}

fn scan_job_from_row(row: &Row<'_>) -> rusqlite::Result<ScanJob> {
    Ok(ScanJob { id: row.get(0)?, platform: row.get(1)?, rank_type: row.get(2)?, channel: row.get(3)?, sample_limit: row.get(4)?, detail_depth: row.get(5)?, status: row.get(6)?, progress: row.get(7)?, message: row.get(8)?, error: row.get(9)?, created_at: row.get(11)?, started_at: row.get(12)?, finished_at: row.get(13)? })
}

pub fn create_scan_job(connection: &Connection, input: CreateScanJobInput) -> Result<ScanJob, String> {
    if !["qidian","fanqie","qimao","jjwxc","ciweimao"].contains(&input.platform.as_str()) { return Err("不支持的扫榜平台".into()); }
    let id = new_id("scan");
    connection.execute("INSERT INTO scan_jobs(id,platform,rank_type,channel,sample_limit,detail_depth,status,progress,message,error,cursor_json,created_at,started_at,finished_at) VALUES(?,?,?,?,?,?,'queued',0,'等待启动','','{}',?,NULL,NULL)",params![id,input.platform,input.rank_type,input.channel,input.sample_limit.clamp(10,100),input.detail_depth,now()]).map_err(|error|error.to_string())?;
    get_scan_job(connection,&id)
}

pub fn get_scan_job(connection: &Connection, job_id: &str) -> Result<ScanJob, String> {
    connection.query_row("SELECT id,platform,rank_type,channel,sample_limit,detail_depth,status,progress,message,error,cursor_json,created_at,started_at,finished_at FROM scan_jobs WHERE id=? AND NOT EXISTS(SELECT 1 FROM trash_items t WHERE t.entity_type='scan_job' AND t.entity_id=scan_jobs.id)",[job_id],scan_job_from_row).optional().map_err(|error|error.to_string())?.ok_or_else(||"扫榜任务不存在".to_string())
}

pub fn list_scan_jobs(connection: &Connection) -> Result<Vec<ScanJob>, String> {
    let mut statement=connection.prepare("SELECT id,platform,rank_type,channel,sample_limit,detail_depth,status,progress,message,error,cursor_json,created_at,started_at,finished_at FROM scan_jobs j WHERE NOT EXISTS(SELECT 1 FROM trash_items t WHERE t.entity_type='scan_job' AND t.entity_id=j.id) ORDER BY created_at DESC").map_err(|error|error.to_string())?;
    let mapped=statement.query_map([],scan_job_from_row).map_err(|error|error.to_string())?;
    mapped.collect::<Result<Vec<_>,_>>().map_err(|error|error.to_string())
}

pub fn update_scan_job(connection:&Connection,job_id:&str,status:&str,progress:i64,message:&str,error:&str)->Result<(),String>{
    connection.execute("UPDATE scan_jobs SET status=?,progress=?,message=?,error=?,started_at=CASE WHEN started_at IS NULL AND ?='running' THEN ? ELSE started_at END,finished_at=CASE WHEN ? IN ('complete','failed','cancelled','interrupted') THEN ? ELSE finished_at END WHERE id=?",params![status,progress.clamp(0,100),message,error,status,now(),status,now(),job_id]).map_err(|error|error.to_string())?;
    Ok(())
}

pub fn replace_scan_entries(connection:&mut Connection,job_id:&str,entries:&[ScanEntry])->Result<(),String>{
    let transaction=connection.transaction().map_err(|error|error.to_string())?;
    transaction.execute("DELETE FROM scan_entries WHERE job_id=?",[job_id]).map_err(|error|error.to_string())?;
    for entry in entries {
        transaction.execute("INSERT INTO scan_entries(id,job_id,rank,book_id,title,author,genre,status,word_count,metric_name,metric_value,tags_json,intro,url,raw_json) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?, '{}')",params![entry.id,job_id,entry.rank,entry.book_id,entry.title,entry.author,entry.genre,entry.status,entry.word_count,entry.metric_name,entry.metric_value,serde_json::to_string(&entry.tags).unwrap_or_else(|_|"[]".into()),entry.intro,entry.url]).map_err(|error|error.to_string())?;
    }
    transaction.commit().map_err(|error|error.to_string())
}

pub fn save_scan_report(connection:&Connection,job_id:&str,title:&str,content:&str,quality_status:&str,valid_count:i64,skill_version_id:Option<&str>,model_profile_id:Option<&str>)->Result<ScanReport,String>{
    let id=connection.query_row("SELECT id FROM scan_reports WHERE job_id=?",[job_id],|row|row.get::<_,String>(0)).optional().map_err(|error|error.to_string())?.unwrap_or_else(||new_id("report"));
    connection.execute("INSERT INTO scan_reports(id,job_id,title,content,quality_status,valid_count,skill_version_id,model_profile_id,created_at) VALUES(?,?,?,?,?,?,?,?,?) ON CONFLICT(job_id) DO UPDATE SET title=excluded.title,content=excluded.content,quality_status=excluded.quality_status,valid_count=excluded.valid_count,skill_version_id=excluded.skill_version_id,model_profile_id=excluded.model_profile_id,created_at=excluded.created_at",params![id,job_id,title,content,quality_status,valid_count,skill_version_id,model_profile_id,now()]).map_err(|error|error.to_string())?;
    get_scan_report(connection,job_id)?.ok_or_else(||"扫榜报告保存失败".to_string())
}

fn get_scan_report(connection:&Connection,job_id:&str)->Result<Option<ScanReport>,String>{
    connection.query_row("SELECT id,job_id,title,content,quality_status,valid_count,created_at FROM scan_reports r WHERE job_id=? AND NOT EXISTS(SELECT 1 FROM trash_items t WHERE t.entity_type='scan_report' AND t.entity_id=r.id)",[job_id],|row|Ok(ScanReport{id:row.get(0)?,job_id:row.get(1)?,title:row.get(2)?,content:row.get(3)?,quality_status:row.get(4)?,valid_count:row.get(5)?,created_at:row.get(6)?})).optional().map_err(|error|error.to_string())
}

pub fn get_scan_bundle(connection:&Connection,job_id:&str)->Result<ScanBundle,String>{
    let job=get_scan_job(connection,job_id)?;
    let decode_scan_text = |value: String| if job.platform == "fanqie" { crate::scan::decode_fanqie_text(&value) } else { value };
    let mut statement=connection.prepare("SELECT id,job_id,rank,book_id,title,author,genre,status,word_count,metric_name,metric_value,tags_json,intro,url FROM scan_entries WHERE job_id=? ORDER BY rank").map_err(|error|error.to_string())?;
    let mapped=statement.query_map([job_id],|row|{let raw:String=row.get(11)?;Ok(ScanEntry{id:row.get(0)?,job_id:row.get(1)?,rank:row.get(2)?,book_id:row.get(3)?,title:decode_scan_text(row.get(4)?),author:decode_scan_text(row.get(5)?),genre:decode_scan_text(row.get(6)?),status:decode_scan_text(row.get(7)?),word_count:row.get(8)?,metric_name:decode_scan_text(row.get(9)?),metric_value:decode_scan_text(row.get(10)?),tags:serde_json::from_str(&raw).unwrap_or_default(),intro:decode_scan_text(row.get(12)?),url:row.get(13)?})}).map_err(|error|error.to_string())?;
    let entries=mapped.collect::<Result<Vec<_>,_>>().map_err(|error|error.to_string())?;
    let report = get_scan_report(connection,job_id)?.map(|mut report| {
        if job.platform == "fanqie" {
            report.title = decode_scan_text(report.title);
            report.content = decode_scan_text(report.content);
        }
        report
    });
    Ok(ScanBundle{job,entries,report})
}

pub fn attach_scan_report(connection:&Connection,project_id:&str,report_id:&str)->Result<(),String>{
    get_project(connection,project_id)?;
    let exists:i64=connection.query_row("SELECT COUNT(*) FROM scan_reports WHERE id=?",[report_id],|row|row.get(0)).map_err(|error|error.to_string())?;
    if exists==0{return Err("扫榜报告不存在".into());}
    connection.execute("INSERT OR IGNORE INTO project_research_links(project_id,report_id,created_at) VALUES(?,?,?)",params![project_id,report_id,now()]).map_err(|error|error.to_string())?;
    Ok(())
}

#[cfg(test)]
mod model_profile_security_tests {
    use super::{
        adapter_change_requires_credential_clear, apply_profile_default,
        should_activate_default,
    };
    use rusqlite::Connection;

    #[test]
    fn adapter_changes_and_reused_ids_require_clearing_credentials() {
        assert!(!adapter_change_requires_credential_clear(Some("openai"), "openai", true));
        assert!(adapter_change_requires_credential_clear(Some("openai"), "deepseek_web", true));
        assert!(adapter_change_requires_credential_clear(Some("deepseek_web"), "zhipu_web", true));
        assert!(adapter_change_requires_credential_clear(None, "openai", true));
        assert!(!adapter_change_requires_credential_clear(None, "openai", false));
    }

    #[test]
    fn default_requires_a_confirmed_credential() {
        assert!(!should_activate_default(true, false));
        assert!(!should_activate_default(false, true));
        assert!(should_activate_default(true, true));
    }

    #[test]
    fn uncredentialed_profile_cannot_displace_existing_default() {
        let connection = Connection::open_in_memory().expect("open in-memory database");
        connection.execute_batch(
            "CREATE TABLE model_profiles (id TEXT PRIMARY KEY, is_default INTEGER NOT NULL);
             INSERT INTO model_profiles(id,is_default) VALUES ('usable',1),('pending',0);",
        ).expect("create model profile fixture");

        apply_profile_default(
            &connection,
            "pending",
            should_activate_default(true, false),
        ).expect("keep pending profile non-default");
        let before_confirmation: (i64, i64) = connection.query_row(
            "SELECT
               MAX(CASE WHEN id='usable' THEN is_default END),
               MAX(CASE WHEN id='pending' THEN is_default END)
             FROM model_profiles",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).expect("read defaults before confirmation");
        assert_eq!(before_confirmation, (1, 0));

        apply_profile_default(
            &connection,
            "pending",
            should_activate_default(true, true),
        ).expect("activate confirmed profile");
        let after_confirmation: (i64, i64) = connection.query_row(
            "SELECT
               MAX(CASE WHEN id='usable' THEN is_default END),
               MAX(CASE WHEN id='pending' THEN is_default END)
             FROM model_profiles",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).expect("read defaults after confirmation");
        assert_eq!(after_confirmation, (0, 1));

        let default_count: i64 = connection.query_row(
            "SELECT COUNT(*) FROM model_profiles WHERE is_default=1",
            [],
            |row| row.get(0),
        ).expect("count defaults");
        assert_eq!(default_count, 1);
    }
}
