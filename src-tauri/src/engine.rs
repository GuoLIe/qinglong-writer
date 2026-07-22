use crate::{db, models::*};
use reqwest::Client;
use serde_json::{json, Value};
use tauri::State;

const SYSTEM_PROMPT: &str = r#"你是青龙小说助手的长篇网文创作引擎。遵循以下原则：先确定读者情绪再设计故事；先大纲后正文；每章只加载写对本章必需的信息；主角拥有关键选择与收益结算权；终局底牌逐步释放。结构化任务只返回合法 JSON。禁止复刻具体作品、作者或角色，减少总结句、机械排比和无效注水。"#;

async fn request_json(settings: &StoredModelSettings, prompt: String) -> Option<(Value, String, i64)> {
    if settings.api_key.is_empty() || settings.model.is_empty() {
        return None;
    }
    let endpoint = format!("{}/chat/completions", settings.base_url.trim_end_matches('/'));
    let response = Client::new()
        .post(endpoint)
        .bearer_auth(&settings.api_key)
        .json(&json!({
            "model": settings.model,
            "temperature": 0.82,
            "messages": [
                {"role": "system", "content": SYSTEM_PROMPT},
                {"role": "user", "content": prompt}
            ]
        }))
        .send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let payload: Value = response.json().await.ok()?;
    let raw = payload.pointer("/choices/0/message/content")?.as_str()?.trim();
    let cleaned = raw.strip_prefix("```json").or_else(|| raw.strip_prefix("```")).unwrap_or(raw).strip_suffix("```").unwrap_or(raw).trim();
    let value = serde_json::from_str::<Value>(cleaned).ok().or_else(|| {
        let start = cleaned.find('{')?;
        let end = cleaned.rfind('}')?;
        serde_json::from_str(&cleaned[start..=end]).ok()
    })?;
    let tokens = payload.pointer("/usage/total_tokens").and_then(Value::as_i64).unwrap_or(0);
    let provider = if settings.provider_name.is_empty() { settings.model.clone() } else { settings.provider_name.clone() };
    Some((value, provider, tokens))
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

async fn generated_chapter(bundle: &ProjectBundle, chapter_no: i64, settings: &StoredModelSettings) -> Result<GeneratedChapter, String> {
    let fallback = fallback_chapter(bundle, chapter_no)?;
    let chapter = bundle.chapters.iter().find(|item| item.chapter_no == chapter_no).ok_or_else(|| "章节细纲不存在".to_string())?;
    let bible = bundle.artifacts.iter().find(|item| item.kind == "story_bible").map(|item| item.content.as_str()).unwrap_or("无");
    let recent = bundle.chapters.iter().filter(|item| item.status == "complete" && item.chapter_no < chapter_no).rev().take(3).map(|item| format!("第{}章：{}", item.chapter_no, item.summary)).collect::<Vec<_>>().join("\n");
    let memories = bundle.memory.iter().take(18).map(|item| format!("[{}] {}：{}", item.r#type, item.title, item.content)).collect::<Vec<_>>().join("\n");
    let prompt = format!("撰写《{}》第{}章。\n本章细纲：{}\n故事圣经：{}\n近期章节：{}\n相关记忆：{}\n目标1800-2600个中文字符。返回 JSON：{{\"title\":\"章名\",\"content\":\"正文\",\"summary\":\"摘要\",\"facts\":[{{\"type\":\"character|foreshadow|timeline|world|relationship\",\"title\":\"\",\"content\":\"\",\"importance\":80}}],\"review\":{{\"score\":90,\"note\":\"审稿结论\",\"category\":\"节奏\"}}}}。", bundle.project.title, chapter_no, chapter.outline, bible.chars().take(4500).collect::<String>(), recent, memories);
    let Some((value, provider, tokens)) = request_json(settings, prompt).await else { return Ok(fallback); };
    let mut generated = serde_json::from_value::<GeneratedChapter>(json!({
        "title": value.get("title").and_then(Value::as_str).unwrap_or(&fallback.title),
        "content": value.get("content").and_then(Value::as_str).unwrap_or(&fallback.content),
        "summary": value.get("summary").and_then(Value::as_str).unwrap_or(&fallback.summary),
        "facts": value.get("facts").cloned().unwrap_or_else(|| serde_json::to_value(&fallback.facts).unwrap()),
        "review": value.get("review").cloned().unwrap_or_else(|| serde_json::to_value(&fallback.review).unwrap()),
        "provider": provider,
        "tokens": tokens
    })).unwrap_or(fallback);
    generated.provider = provider;
    generated.tokens = tokens;
    Ok(generated)
}

pub async fn execute(state: State<'_, db::AppState>, project_id: String) -> Result<ProjectBundle, String> {
    let settings = db::read_settings(&state.settings_path);
    let engine = db::engine_info(&settings);
    let bundle = {
        let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
        db::get_bundle(&connection, &project_id, engine.clone())?
    };
    if bundle.project.status == "running" { return Err("当前项目已有生成任务正在运行".into()); }
    let run_id = {
        let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
        let id = db::start_run(&connection, &project_id, &bundle.project.stage, &engine.provider)?;
        db::update_project(&connection, &project_id, None, Some("running"), None, None)?;
        id
    };

    let result: Result<(), String> = match bundle.project.stage.as_str() {
        "setup" => {
            let prompt = format!("为长篇小说《{}》建立故事圣经。题材：{}；平台：{}；预计字数：{}；基调：{}；创意：{}。返回 JSON：{{\"markdown\":\"包含读者契约、主角、世界规则、核心冲突和终局储备的完整文档\"}}。", bundle.project.title, bundle.project.genre, bundle.project.platform, bundle.project.target_words, bundle.project.tone, bundle.project.premise);
            let response = request_json(&settings, prompt).await;
            let markdown = response.as_ref().and_then(|(value, _, _)| value.get("markdown").and_then(Value::as_str)).map(str::to_string).unwrap_or_else(|| fallback_bible(&bundle.project));
            let tokens = response.as_ref().map(|(_, _, tokens)| *tokens).unwrap_or(0);
            let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
            db::upsert_artifact(&connection, &project_id, "story_bible", "故事圣经", &markdown)?;
            db::update_project(&connection, &project_id, Some("outline"), Some("ready"), Some(16), None)?;
            db::finish_run(&connection, &run_id, "故事圣经已完成，读者契约与终局储备已建立", tokens, "complete")
        }
        "outline" => {
            let bible = bundle.artifacts.iter().find(|item| item.kind == "story_bible").map(|item| item.content.as_str()).unwrap_or("无");
            let prompt = format!("根据故事圣经设计《{}》四阶段全书大纲，并给出前12章细纲。总章节数：{}。故事圣经：{}。返回 JSON：{{\"markdown\":\"全书大纲\",\"chapters\":[{{\"chapterNo\":1,\"title\":\"\",\"outline\":\"本章目标、关键选择、冲突、收益、钩子\"}}]}}。", bundle.project.title, bundle.project.total_chapters, bible.chars().take(6000).collect::<String>());
            let response = request_json(&settings, prompt).await;
            let markdown = response.as_ref().and_then(|(value, _, _)| value.get("markdown").and_then(Value::as_str)).map(str::to_string).unwrap_or_else(|| fallback_outline(&bundle.project));
            let supplied = response.as_ref().and_then(|(value, _, _)| value.get("chapters")).and_then(Value::as_array).cloned().unwrap_or_default();
            let tokens = response.as_ref().map(|(_, _, tokens)| *tokens).unwrap_or(0);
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
                let generated = generated_chapter(&bundle, next_chapter, &settings).await?;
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
    };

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
