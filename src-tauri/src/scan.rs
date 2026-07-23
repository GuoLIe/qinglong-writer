use crate::{browser, db, engine, models::*};
use serde_json::Value;
use tauri::State;

fn platform_url(job: &ScanJob) -> String {
    match job.platform.as_str() {
        "qidian" => {
            let rank = if job.rank_type.trim().is_empty() { "yuepiao" } else { job.rank_type.as_str() };
            if rank == "sanjiang" { "https://www.qidian.com/sanjiang/".into() } else { format!("https://www.qidian.com/rank/{}/", rank) }
        }
        "fanqie" => {
            let channel = if job.channel == "female" { "0" } else { "1" };
            let rank = if job.rank_type == "new" { "1" } else { "2" };
            // 番茄当前 `/rank/{channel}_{rank}_0` 只展示题材导航，不返回书籍；
            // 使用当前公开榜单的首个题材入口，页面才会加载实际榜单条目。
            let category = if job.channel == "female" { "1139" } else { "1141" };
            format!("https://fanqienovel.com/rank/{}_{}_{}", channel, rank, category)
        }
        "qimao" => "https://www.qimao.com/paihang".into(),
        "jjwxc" => format!("https://www.jjwxc.net/topten.php?orderstr={}&t=0", if job.rank_type.chars().all(|c| c.is_ascii_digit()) { job.rank_type.as_str() } else { "12" }),
        "ciweimao" => "https://www.ciweimao.com/rank-index".into(),
        _ => String::new(),
    }
}

fn platform_label(platform: &str) -> &str {
    match platform { "qidian" => "起点", "fanqie" => "番茄", "qimao" => "七猫", "jjwxc" => "晋江", "ciweimao" => "刺猬猫", _ => platform }
}

fn extraction_script(job: &ScanJob) -> String {
    let channel_text = if job.channel == "female" { "女生" } else { "男生" };
    let rank_text = match job.rank_type.as_str() { "new" | "newbook" => "新书榜", "finish" => "完结榜", "collect" | "favor" => "收藏榜", "monthly" | "yuepiao" => "月票榜", "update" => "更新榜", "click" => "点击榜", _ => "大热榜" };
    let use_text_navigation = matches!(job.platform.as_str(), "qimao" | "ciweimao");
    let template = r#"(async()=>{
      const sleep=(ms)=>new Promise(r=>setTimeout(r,ms));
      function clickText(text){const nodes=[...document.querySelectorAll('a,button,li,span,div')];const el=nodes.find(e=>(e.innerText||'').trim()===text);if(el){el.click();return true}return false}
      if(__TEXT_NAVIGATION__){clickText('__CHANNEL__');await sleep(900);clickText('__RANK__');await sleep(1800)}
      window.scrollTo(0,document.body.scrollHeight); await sleep(900);
      const body=(document.body&&document.body.innerText||'').slice(0,6000);
      const blocked=/验证码|安全验证|人机验证|captcha|verify|滑块|访问异常|请求频繁|登录后继续/i.test(body);
      if(blocked)return {blocked:true,reason:'页面要求人工验证或重新登录',pageTitle:document.title,pageUrl:location.href};
      const host=location.host; const seen=new Set(); const items=[];
      const patterns=/\/book\/|\/page\/|\/shuku\/|onebook\.php\?novelid=|\/book\//i;
      const anchors=[...document.querySelectorAll('a[href]')].filter(a=>patterns.test(a.getAttribute('href')||''));
      for(const a of anchors){
        let title=(a.innerText||a.textContent||'').replace(/\s+/g,' ').replace(/^\d+[.、\s]*/,'').replace(/^[:：·\-\s]+/,'').trim();
        if(!title||title.length<2||title.length>45||/^(阅读|详情|书籍详情|作品详情|简介|最新|目录|加入|书架|作者|封面|立即阅读)/.test(title)||seen.has(title))continue;
        let box=a.closest('li,article,tr,[class*=book],[class*=rank]')||a.parentElement;
        for(let i=0;i<2&&box&&box.innerText.trim().length<20;i++)box=box.parentElement;
        const text=(box&&box.innerText||'').replace(/\r/g,'').trim();
        const lines=text.split(/\n+/).map(s=>s.replace(/\s+/g,' ').trim()).filter(Boolean);
        const titleIndex=lines.findIndex(line=>line.includes(title));
        let author='';
        for(const line of lines.slice(Math.max(0,titleIndex+1),titleIndex+6)){
          const m=line.match(/(?:作者[:：]?\s*)?([\u4e00-\u9fa5A-Za-z0-9_·]{2,16})(?:\s+著)?$/);
          if(m&&!/连载|完结|万字|热度|推荐|收藏|更新|阅读/.test(line)){author=m[1];break}
        }
        const metric=(text.match(/[\d.]+\s*(?:万|亿)?\s*(?:人在读|热度|推荐|收藏|月票|点击|积分)/)||[''])[0];
        const words=(text.match(/[\d.]+\s*万字/)||[''])[0];
        const genre=(lines.find(line=>line!==title&&line.length<=12&&/(玄幻|都市|科幻|历史|仙侠|悬疑|言情|纯爱|二次元|轻小说|游戏|现实|奇幻|古代|现代)/.test(line))||'');
        const intro=(lines.filter(line=>line.length>30&&!line.includes(title)).sort((a,b)=>b.length-a.length)[0]||'').slice(0,120);
        const href=new URL(a.getAttribute('href'),location.href).href;
        const id=(href.match(/(?:book|page|shuku)\/(\d+)|novelid=(\d+)/)||[]).slice(1).find(Boolean)||'';
        seen.add(title);items.push({rank:items.length+1,bookId:id,title,author,genre,status:/完结/.test(text)?'完结':'连载',wordText:words,metric,intro,url:href});
        if(items.length>=__LIMIT__)break;
      }
      return {blocked:false,host,items,bodyLength:body.length,pageTitle:document.title,pageUrl:location.href,readyState:document.readyState,anchorCount:document.querySelectorAll('a[href]').length,matchingAnchorCount:anchors.length};
    })()"#;
    template
        .replace("__CHANNEL__", channel_text)
        .replace("__RANK__", rank_text)
        .replace("__TEXT_NAVIGATION__", if use_text_navigation { "true" } else { "false" })
        .replace("__LIMIT__", &job.sample_limit.to_string())
}

fn parse_number(text: &str) -> i64 {
    let compact = text.replace(',', "").replace(' ', "");
    let number = compact.chars().take_while(|character| character.is_ascii_digit() || *character == '.').collect::<String>().parse::<f64>().unwrap_or(0.0);
    if compact.contains('亿') { (number * 100_000_000.0) as i64 } else if compact.contains('万') { (number * 10_000.0) as i64 } else { number as i64 }
}

fn entries_from_value(job: &ScanJob, value: Value) -> Result<Vec<ScanEntry>, String> {
    if value.get("blocked").and_then(Value::as_bool).unwrap_or(false) {
        return Err(format!("NEEDS_USER:{}", value.get("reason").and_then(Value::as_str).unwrap_or("页面需要人工处理")));
    }
    let items = value.get("items").and_then(Value::as_array).ok_or_else(|| "页面结构无法识别，未返回榜单条目".to_string())?;
    let entries = items.iter().enumerate().filter_map(|(index, item)| {
        let title = item.get("title")?.as_str()?.trim();
        if title.is_empty() { return None; }
        let metric = item.get("metric").and_then(Value::as_str).unwrap_or("");
        Some(ScanEntry {
            id: db::new_id("entry"), job_id: job.id.clone(), rank: item.get("rank").and_then(Value::as_i64).unwrap_or(index as i64 + 1),
            book_id: item.get("bookId").and_then(Value::as_str).unwrap_or("").into(), title: title.into(),
            author: item.get("author").and_then(Value::as_str).unwrap_or("").into(), genre: item.get("genre").and_then(Value::as_str).unwrap_or("").into(),
            status: item.get("status").and_then(Value::as_str).unwrap_or("").into(), word_count: parse_number(item.get("wordText").and_then(Value::as_str).unwrap_or("")),
            metric_name: if metric.contains("月票") { "月票" } else if metric.contains("收藏") { "收藏" } else if metric.contains("热度") { "热度" } else if metric.contains("在读") { "在读" } else { "榜单指标" }.into(),
            metric_value: metric.into(), tags: Vec::new(), intro: item.get("intro").and_then(Value::as_str).unwrap_or("").into(), url: item.get("url").and_then(Value::as_str).unwrap_or("").into(),
        })
    }).collect::<Vec<_>>();
    if entries.is_empty() {
        let title = value.get("pageTitle").and_then(Value::as_str).unwrap_or("未知页面").chars().take(80).collect::<String>();
        let url = value.get("pageUrl").and_then(Value::as_str).unwrap_or("未知地址").chars().take(180).collect::<String>();
        let anchors = value.get("anchorCount").and_then(Value::as_i64).unwrap_or(0);
        let matching = value.get("matchingAnchorCount").and_then(Value::as_i64).unwrap_or(0);
        Err(format!(
            "页面已打开，但多次等待后仍未识别到榜单书籍。当前页面：{}（{}）；页面链接 {} 个，候选书籍链接 {} 个。登录状态不是唯一原因，可先直接重试；若连续失败，页面提取规则可能需要更新。",
            title, url, anchors, matching
        ))
    } else {
        Ok(entries)
    }
}

fn is_cancelled(state: &State<'_, db::AppState>, job_id: &str) -> bool {
    state.cancelled_scan_jobs.lock().map(|jobs| jobs.contains(job_id)).unwrap_or(false)
}

#[tauri::command]
pub async fn run_scan_job(state: State<'_, db::AppState>, job_id: String) -> Result<ScanBundle, String> {
    if let Ok(mut cancelled) = state.cancelled_scan_jobs.lock() { cancelled.remove(&job_id); }
    let job = {
        let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
        let job = db::get_scan_job(&connection, &job_id)?;
        db::update_scan_job(&connection, &job_id, "running", 5, "正在启动独立浏览器", "")?;
        job
    };
    if let Err(error) = browser::ensure_browser(&state.app_data_dir).await {
        let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
        db::update_scan_job(&connection, &job_id, "failed", 5, "浏览器启动失败", &error)?;
        return Err(error);
    }
    if is_cancelled(&state, &job_id) { return cancel_result(&state, &job_id); }
    {
        let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
        db::update_scan_job(&connection, &job_id, "running", 22, "正在打开榜单页面", "")?;
    }
    let url = platform_url(&job);
    let value = match browser::evaluate_page(&url, &extraction_script(&job), 3800).await {
        Ok(value) => value,
        Err(error) => {
            let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
            db::update_scan_job(&connection, &job_id, "failed", 30, "页面采集失败", &error)?;
            return Err(error);
        }
    };
    if is_cancelled(&state, &job_id) { return cancel_result(&state, &job_id); }
    let source_label = if job.platform == "fanqie" {
        value.get("pageTitle")
            .and_then(Value::as_str)
            .filter(|label| !label.trim().is_empty())
            .map(|label| label.trim().trim_end_matches("_番茄小说官网").trim().to_string())
    } else {
        None
    };
    let entries = match entries_from_value(&job, value) {
        Ok(entries) => entries,
        Err(error) if error.starts_with("NEEDS_USER:") => {
            let message = error.trim_start_matches("NEEDS_USER:");
            let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
            db::update_scan_job(&connection, &job_id, "needs_user", 35, "请在独立 Chrome 中完成登录或验证，然后重试", message)?;
            return db::get_scan_bundle(&connection, &job_id);
        }
        Err(error) => {
            let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
            db::update_scan_job(&connection, &job_id, "failed", 40, "榜单解析失败", &error)?;
            return Err(error);
        }
    };
    {
        let mut connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
        db::replace_scan_entries(&mut connection, &job_id, &entries)?;
        db::update_scan_job(&connection, &job_id, "running", 72, &format!("已采集 {} 条，正在生成报告", entries.len()), "")?;
    }
    if is_cancelled(&state, &job_id) { return cancel_result(&state, &job_id); }
    let (settings, skill_prompt) = {
        let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
        let (settings, skill_prompt, _) = db::settings_for_skill(&connection, "story-long-scan", &state.settings_path)?;
        (settings, skill_prompt)
    };
    let report_job = source_label.map(|label| {
        let mut report_job = job.clone();
        report_job.rank_type = label;
        report_job
    }).unwrap_or_else(|| job.clone());
    let report_content = engine::analyze_scan(&report_job, &entries, &settings, &skill_prompt).await?;
    let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
    db::save_scan_report(&connection, &job_id, &format!("{}{}扫榜报告", platform_label(&report_job.platform), report_job.rank_type), &report_content, if entries.len() >= 15 { "ok" } else { "sparse" }, entries.len() as i64, None, None)?;
    db::update_scan_job(&connection, &job_id, "complete", 100, &format!("完成：{} 条有效数据", entries.len()), "")?;
    db::get_scan_bundle(&connection, &job_id)
}

fn cancel_result(state: &State<'_, db::AppState>, job_id: &str) -> Result<ScanBundle, String> {
    let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
    db::update_scan_job(&connection, job_id, "cancelled", 0, "任务已取消", "")?;
    db::get_scan_bundle(&connection, job_id)
}

#[tauri::command]
pub fn cancel_scan_job(state: State<'_, db::AppState>, job_id: String) -> Result<ScanJob, String> {
    state.cancelled_scan_jobs.lock().map_err(|_| "取消状态锁定失败".to_string())?.insert(job_id.clone());
    let connection = state.db.lock().map_err(|_| "本地数据库锁定失败".to_string())?;
    db::update_scan_job(&connection, &job_id, "cancelled", 0, "已请求取消", "")?;
    db::get_scan_job(&connection, &job_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scan_job(platform: &str) -> ScanJob {
        ScanJob {
            id: "scan_test".into(),
            platform: platform.into(),
            rank_type: "yuepiao".into(),
            channel: "male".into(),
            sample_limit: 20,
            detail_depth: "list".into(),
            status: "running".into(),
            progress: 30,
            message: String::new(),
            error: String::new(),
            created_at: String::new(),
            started_at: None,
            finished_at: None,
        }
    }

    #[test]
    fn empty_page_error_reports_diagnostics_without_assuming_login() {
        let error = entries_from_value(
            &scan_job("fanqie"),
            json!({
                "items": [],
                "pageTitle": "男频阅读榜",
                "pageUrl": "https://fanqienovel.com/rank/1_2_0",
                "anchorCount": 42,
                "matchingAnchorCount": 0
            }),
        ).expect_err("empty extraction should fail");
        assert!(error.contains("男频阅读榜"));
        assert!(error.contains("页面链接 42 个"));
        assert!(error.contains("登录状态不是唯一原因"));
        assert!(!error.contains("需要登录"));
    }

    #[test]
    fn direct_rank_urls_do_not_click_navigation_tabs() {
        let fanqie_job = scan_job("fanqie");
        let fanqie = extraction_script(&fanqie_job);
        let qimao = extraction_script(&scan_job("qimao"));
        assert!(fanqie.contains("if(false)"));
        assert!(qimao.contains("if(true)"));
        assert_eq!(platform_url(&fanqie_job), "https://fanqienovel.com/rank/1_2_1141");
    }

    #[test]
    #[ignore = "requires the dedicated Chrome session on CDP port 9223"]
    fn live_fanqie_extraction_smoke_test() {
        let job = scan_job("fanqie");
        let value = tauri::async_runtime::block_on(browser::evaluate_page(
            &platform_url(&job),
            &extraction_script(&job),
            3_800,
        )).expect("extract live Fanqie ranking page");
        let entries = entries_from_value(&job, value).expect("parse live Fanqie ranking entries");
        assert!(entries.len() >= 10, "expected at least 10 entries, got {}", entries.len());
    }
}
