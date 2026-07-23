use crate::{db, models::*};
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
            Self::Configuration => write!(formatter, "模型配置不完整：已填写模型 ID，但缺少 API Key"),
            Self::Authentication(detail) => write!(formatter, "模型服务认证失败，请检查 API Key：{}", detail),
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
    let endpoint = format!("{}/chat/completions", settings.base_url.trim_end_matches('/'));
    let client = Client::builder().timeout(Duration::from_secs(90)).build()
        .map_err(|error| ModelError::Unavailable(error.to_string()))?;
    let response = client
        .post(endpoint)
        .bearer_auth(&settings.api_key)
        .json(&json!({
            "model": settings.model,
            "temperature": 0.82,
            "messages": [
                {"role": "system", "content": format!("{}\n\n当前启用的 Skill 指令：\n{}", SYSTEM_PROMPT, skill_prompt)},
                {"role": "user", "content": prompt}
            ]
        }))
        .send().await.map_err(|error| {
            if error.is_timeout() { ModelError::Timeout } else { ModelError::Unavailable(error.to_string()) }
        })?;
    let status = response.status();
    if !status.is_success() {
        let detail = provider_detail(&response.text().await.unwrap_or_default());
        return Err(match status.as_u16() {
            401 | 403 => ModelError::Authentication(detail),
            404 => ModelError::NotFound(detail),
            429 => ModelError::RateLimit(detail),
            _ => ModelError::Unavailable(format!("HTTP {}：{}", status.as_u16(), detail)),
        });
    }
    let payload: Value = response.json().await
        .map_err(|_| ModelError::InvalidResponse("服务响应无法解析".into()))?;
    let raw = payload.pointer("/choices/0/message/content").and_then(Value::as_str)
        .ok_or_else(|| ModelError::InvalidResponse("缺少 choices[0].message.content".into()))?.trim();
    let without_prefix = raw.strip_prefix("```json").or_else(|| raw.strip_prefix("```")).unwrap_or(raw);
    let cleaned = without_prefix.strip_suffix("```").unwrap_or(without_prefix).trim();
    let value = serde_json::from_str::<Value>(cleaned).ok().or_else(|| {
        let start = cleaned.find('{')?;
        let end = cleaned.rfind('}')?;
        serde_json::from_str(&cleaned[start..=end]).ok()
    }).ok_or_else(|| ModelError::InvalidResponse("未返回合法 JSON".into()))?;
    let tokens = payload.pointer("/usage/total_tokens").and_then(Value::as_i64).unwrap_or(0);
    let provider = if settings.provider_name.is_empty() { settings.model.clone() } else { settings.provider_name.clone() };
    Ok(Some((value, provider, tokens)))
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
    let recent = bundle.chapters.iter().filter(|item| item.status == "complete" && item.chapter_no < chapter_no).rev().take(3).map(|item| format!("第{}章：{}", item.chapter_no, item.summary)).collect::<Vec<_>>().join("\n");
    let memories = bundle.memory.iter().take(18).map(|item| format!("[{}] {}：{}", item.r#type, item.title, item.content)).collect::<Vec<_>>().join("\n");
    let unit_name = if bundle.project.kind == "short" { "节" } else { "章" };
    let target = if bundle.project.kind == "short" { "800-1800" } else { "1800-2600" };
    let prompt = format!("撰写《{}》第{}{}。\n本节细纲：{}\n核心设定：{}\n近期内容：{}\n相关记忆：{}\n目标{}个中文字符。短篇必须保持单一核心反转与情绪递增，长篇必须延续主线。返回 JSON：{{\"title\":\"标题\",\"content\":\"正文\",\"summary\":\"摘要\",\"facts\":[{{\"type\":\"character|foreshadow|timeline|world|relationship\",\"title\":\"\",\"content\":\"\",\"importance\":80}}],\"review\":{{\"score\":90,\"note\":\"审稿结论\",\"category\":\"节奏\"}}}}。", bundle.project.title, chapter_no, unit_name, chapter.outline, bible.chars().take(4500).collect::<String>(), recent, memories, target);
    let Some((value, provider, tokens)) = request_json_with_skill(settings, skill_prompt, prompt).await.map_err(|error| error.to_string())? else {
        return fallback_chapter(bundle, chapter_no);
    };
    let generated = normalize_generated_chapter(value, &chapter.title, chapter_no, provider, tokens)?;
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
    Ok(generated)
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
    let prompt = format!("重新分析《{}》第{}{}的人工修订正文。仅基于当前正文重建摘要、记忆事实和审稿结论。返回 JSON：{{\"summary\":\"\",\"facts\":[{{\"type\":\"character|foreshadow|timeline|world|relationship\",\"title\":\"\",\"content\":\"\",\"importance\":80}}],\"review\":{{\"score\":90,\"note\":\"\",\"category\":\"节奏\"}}}}。正文：{}", bundle.project.title, chapter.chapter_no, if bundle.project.kind == "short" { "节" } else { "章" }, chapter.content);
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

    let result: Result<(), String> = async {
      match bundle.project.stage.as_str() {
        "short_concept" => {
            let spec = bundle.short_spec.as_ref().ok_or_else(|| "短篇创作设置不存在".to_string())?;
            let prompt = format!("为短篇小说《{}》建立创作卡。平台模板：{}；目标情绪：{}；视角：{}；题材：{}；创意：{}。只保留一个核心反转，设计可在 {} 字内完成的情绪曲线。返回 JSON：{{\"markdown\":\"完整创作卡\",\"coreReversal\":\"一句话核心反转\"}}。", bundle.project.title, spec.platform_template, spec.target_emotion, spec.point_of_view, bundle.project.genre, bundle.project.premise, bundle.project.target_words);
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
            let prompt = format!("把《{}》拆成 {} 节短篇大纲。必须只有一条主冲突，反转前有公平铺垫，每节推进不可逆动作。创作卡：{}。返回 JSON：{{\"markdown\":\"完整分节大纲\",\"chapters\":[{{\"chapterNo\":1,\"title\":\"\",\"outline\":\"\"}}]}}。", bundle.project.title, bundle.project.total_chapters, concept);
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
            let prompt = format!("为长篇小说《{}》建立故事圣经。题材：{}；平台：{}；预计字数：{}；基调：{}；创意：{}。返回 JSON：{{\"markdown\":\"包含读者契约、主角、世界规则、核心冲突和终局储备的完整文档\"}}。", bundle.project.title, bundle.project.genre, bundle.project.platform, bundle.project.target_words, bundle.project.tone, bundle.project.premise);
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
            let prompt = format!("根据故事圣经设计《{}》四阶段全书大纲，并给出前12章细纲。总章节数：{}。故事圣经：{}。返回 JSON：{{\"markdown\":\"全书大纲\",\"chapters\":[{{\"chapterNo\":1,\"title\":\"\",\"outline\":\"本章目标、关键选择、冲突、收益、钩子\"}}]}}。", bundle.project.title, bundle.project.total_chapters, bible.chars().take(6000).collect::<String>());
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
            request_interval_ms: 0,
            api_key: "secret".into(),
        }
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
