use crate::models::*;
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, Row};
use std::{fs, path::PathBuf, sync::Mutex};
use uuid::Uuid;

pub struct AppState {
    pub db: Mutex<Connection>,
    pub settings_path: PathBuf,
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
    let connection = Connection::open(database_path).map_err(|error| error.to_string())?;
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
            CREATE TABLE IF NOT EXISTS review_issues (
              id TEXT PRIMARY KEY, project_id TEXT NOT NULL, chapter_no INTEGER NOT NULL,
              severity TEXT NOT NULL, category TEXT NOT NULL, message TEXT NOT NULL,
              status TEXT NOT NULL DEFAULT 'resolved', created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS memory_project_idx ON memory_items(project_id, chapter_no);
            CREATE INDEX IF NOT EXISTS runs_project_idx ON generation_runs(project_id, created_at);
            "#,
        )
        .map_err(|error| error.to_string())?;
    seed_demo(&connection)?;
    Ok(AppState {
        db: Mutex::new(connection),
        settings_path,
    })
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

pub fn read_settings(path: &PathBuf) -> StoredModelSettings {
    fs::read_to_string(path)
        .ok()
        .and_then(|content| serde_json::from_str(&content).ok())
        .unwrap_or_else(|| StoredModelSettings {
            base_url: "https://api.openai.com/v1".to_string(),
            ..Default::default()
        })
}

pub fn write_settings(path: &PathBuf, settings: &StoredModelSettings) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let content = serde_json::to_string_pretty(settings).map_err(|error| error.to_string())?;
    fs::write(path, content).map_err(|error| error.to_string())
}

pub fn engine_info(settings: &StoredModelSettings) -> EngineInfo {
    let connected = !settings.api_key.is_empty() && !settings.model.is_empty();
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
    })
}

pub fn list_projects(connection: &Connection) -> Result<Vec<StoryProject>, String> {
    let mut statement = connection.prepare("SELECT * FROM projects ORDER BY updated_at DESC").map_err(|error| error.to_string())?;
    let mapped = statement.query_map([], project_from_row).map_err(|error| error.to_string())?;
    let collected = mapped.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?;
    Ok(collected)
}

pub fn get_project(connection: &Connection, project_id: &str) -> Result<StoryProject, String> {
    connection.query_row("SELECT * FROM projects WHERE id = ?", [project_id], project_from_row)
        .optional().map_err(|error| error.to_string())?
        .ok_or_else(|| "小说项目不存在".to_string())
}

pub fn get_bundle(connection: &Connection, project_id: &str, engine: EngineInfo) -> Result<ProjectBundle, String> {
    let project = get_project(connection, project_id)?;
    let artifacts = {
        let mut statement = connection.prepare("SELECT * FROM artifacts WHERE project_id = ? ORDER BY updated_at DESC").map_err(|error| error.to_string())?;
        let mapped = statement.query_map([project_id], |row| Ok(StoryArtifact {
            id: row.get(0)?, project_id: row.get(1)?, kind: row.get(2)?, title: row.get(3)?, content: row.get(4)?,
            version: row.get(5)?, locked: row.get::<_, i64>(6)? != 0, created_at: row.get(7)?, updated_at: row.get(8)?,
        })).map_err(|error| error.to_string())?;
        mapped.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?
    };
    let chapters = {
        let mut statement = connection.prepare("SELECT * FROM chapters WHERE project_id = ? ORDER BY chapter_no").map_err(|error| error.to_string())?;
        let mapped = statement.query_map([project_id], |row| Ok(Chapter {
            id: row.get(0)?, project_id: row.get(1)?, chapter_no: row.get(2)?, title: row.get(3)?, outline: row.get(4)?,
            content: row.get(5)?, summary: row.get(6)?, status: row.get(7)?, word_count: row.get(8)?, review_score: row.get(9)?,
            created_at: row.get(10)?, updated_at: row.get(11)?,
        })).map_err(|error| error.to_string())?;
        mapped.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?
    };
    let memory = {
        let mut statement = connection.prepare("SELECT * FROM memory_items WHERE project_id = ? ORDER BY importance DESC, chapter_no DESC LIMIT 60").map_err(|error| error.to_string())?;
        let mapped = statement.query_map([project_id], |row| Ok(MemoryItem {
            id: row.get(0)?, project_id: row.get(1)?, chapter_no: row.get(2)?, r#type: row.get(3)?, title: row.get(4)?,
            content: row.get(5)?, state: row.get(6)?, importance: row.get(7)?, created_at: row.get(8)?,
        })).map_err(|error| error.to_string())?;
        mapped.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?
    };
    let runs = {
        let mut statement = connection.prepare("SELECT * FROM generation_runs WHERE project_id = ? ORDER BY created_at DESC LIMIT 20").map_err(|error| error.to_string())?;
        let mapped = statement.query_map([project_id], |row| Ok(GenerationRun {
            id: row.get(0)?, project_id: row.get(1)?, stage: row.get(2)?, status: row.get(3)?, provider: row.get(4)?,
            message: row.get(5)?, tokens: row.get(6)?, created_at: row.get(7)?, finished_at: row.get(8)?,
        })).map_err(|error| error.to_string())?;
        mapped.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?
    };
    let issues = {
        let mut statement = connection.prepare("SELECT * FROM review_issues WHERE project_id = ? ORDER BY created_at DESC LIMIT 20").map_err(|error| error.to_string())?;
        let mapped = statement.query_map([project_id], |row| Ok(ReviewIssue {
            id: row.get(0)?, project_id: row.get(1)?, chapter_no: row.get(2)?, severity: row.get(3)?, category: row.get(4)?,
            message: row.get(5)?, status: row.get(6)?, created_at: row.get(7)?,
        })).map_err(|error| error.to_string())?;
        mapped.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?
    };
    Ok(ProjectBundle { project, artifacts, chapters, memory, runs, issues, engine })
}

pub fn create_project(connection: &Connection, input: CreateProjectInput) -> Result<String, String> {
    if input.title.trim().chars().count() < 2 { return Err("书名至少需要 2 个字".to_string()); }
    if input.premise.trim().chars().count() < 12 { return Err("请用至少 12 个字描述故事创意".to_string()); }
    let project_id = new_id("project");
    let timestamp = now();
    let target_words = input.target_words.clamp(60_000, 2_000_000);
    let total_chapters = (target_words / 2500).max(24);
    connection.execute(
        "INSERT INTO projects VALUES (?, ?, ?, ?, ?, ?, ?, ?, 0, 'setup', 'ready', 4, ?, ?)",
        params![project_id, input.title, input.genre, input.platform, input.premise, input.tone, target_words, total_chapters, timestamp, timestamp],
    ).map_err(|error| error.to_string())?;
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

pub fn save_generated_chapter(connection: &Connection, project_id: &str, chapter_no: i64, generated: &GeneratedChapter) -> Result<(), String> {
    let word_count = generated.content.chars().filter(|character| !character.is_whitespace()).count() as i64;
    connection.execute(
        "UPDATE chapters SET title = ?, content = ?, summary = ?, status = 'complete', word_count = ?, review_score = ?, updated_at = ? WHERE project_id = ? AND chapter_no = ?",
        params![generated.title, generated.content, generated.summary, word_count, generated.review.score, now(), project_id, chapter_no],
    ).map_err(|error| error.to_string())?;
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
    let mut statement = connection.prepare("SELECT chapter_no, title, content FROM chapters WHERE project_id = ? AND status = 'complete' ORDER BY chapter_no").map_err(|error| error.to_string())?;
    let chapters = statement.query_map([project_id], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?)))
        .map_err(|error| error.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|error| error.to_string())?;
    let body = chapters.into_iter().map(|(number, title, content)| format!("第{}章 {}\n\n{}", number, title, content)).collect::<Vec<_>>().join("\n\n\n");
    Ok((project.title.clone(), format!("《{}》\n\n{}", project.title, body)))
}
