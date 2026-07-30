use crate::{browser, db, engine, models::*};
use serde_json::Value;
use std::{collections::HashMap, sync::OnceLock};
use tauri::State;

// 番茄榜单会把部分汉字、英文和数字替换为私有区字符，再通过页面自定义字体显示。
// 这里保存当前字体版本的反向表；普通文本不包含这些字符时不会发生任何变化。
const FANQIE_FONT_MAP_DATA: &str = "E3E8:0044|E3E9:5728|E3EA:4E3B|E3EB:7279|E3EC:5BB6|E3ED:519B|E3EE:7136|E3EF:8868|E3F0:573A|E3F1:0034|E3F2:8981|E3F3:53EA|E3F4:0076|E3F5:548C|E3F7:0036|E3F8:522B|E3F9:8FD8|E3FA:0067|E3FB:73B0|E3FC:513F|E3FD:5C81|E400:6B64|E401:8C61|E402:6708|E403:0033|E404:51FA|E405:6218|E406:5DE5|E407:76F8|E408:006F|E409:7537|E40A:76F4|E40B:5931|E40C:4E16|E40D:0046|E40E:90FD|E40F:5E73|E410:6587|E411:4EC0|E412:0056|E413:004F|E414:5C06|E415:771F|E416:0054|E417:90A3|E418:5F53|E41A:4F1A|E41B:7ACB|E41C:4E9B|E41D:0075|E41E:662F|E41F:5341|E420:5F20|E421:5B66|E422:6C14|E423:5927|E424:7231|E425:4E24|E426:547D|E427:5168|E428:540E|E429:4E1C|E42A:6027|E42B:901A|E42C:88AB|E42D:0031|E42E:5B83|E42F:4E50|E430:63A5|E431:800C|E432:611F|E433:8F66|E434:5C71|E435:516C|E436:4E86|E437:5E38|E438:4EE5|E439:4F55|E43A:53EF|E43B:8BDD|E43C:5148|E43D:0070|E43E:0069|E43F:53EB|E440:8F7B|E441:004D|E442:58EB|E443:0077|E444:7740|E445:53D8|E446:5C14|E447:5FEB|E448:006C|E449:4E2A|E44A:8BF4|E44B:5C11|E44C:8272|E44D:91CC|E44E:5B89|E44F:82B1|E450:8FDC|E451:0037|E452:96BE|E453:5E08|E454:653E|E455:0074|E456:62A5|E457:8BA4|E458:9762|E459:9053|E45A:0053|E45C:514B|E45D:5730|E45E:5EA6|E45F:0049|E460:597D|E461:673A|E462:0055|E463:6C11|E464:5199|E465:628A|E466:4E07|E467:540C|E468:6C34|E469:65B0|E46A:6CA1|E46B:4E66|E46C:7535|E46D:5403|E46E:50CF|E46F:65AF|E470:0035|E471:4E3A|E472:0079|E473:767D|E474:51E0|E475:65E5|E476:6559|E477:770B|E478:4F46|E479:7B2C|E47A:52A0|E47B:5019|E47C:4F5C|E47D:4E0A|E47E:62C9|E47F:4F4F|E480:6709|E481:6CD5|E482:0072|E483:4E8B|E484:5E94|E485:4F4D|E486:5229|E487:4F60|E488:58F0|E489:8EAB|E48A:56FD|E48B:95EE|E48C:9A6C|E48D:5973|E48E:4ED6|E48F:0059|E490:6BD4|E491:7236|E492:0078|E493:0041|E494:0048|E495:004E|E496:0073|E497:0058|E498:8FB9|E499:7F8E|E49A:5BF9|E49B:6240|E49C:91D1|E49D:6D3B|E49E:56DE|E49F:610F|E4A0:5230|E4A1:007A|E4A2:4ECE|E4A3:006A|E4A4:77E5|E4A5:53C8|E4A6:5185|E4A7:56E0|E4A8:70B9|E4A9:0051|E4AA:4E09|E4AB:5B9A|E4AC:0038|E4AD:0052|E4AE:0062|E4AF:6B63|E4B0:6216|E4B1:592B|E4B2:5411|E4B3:5FB7|E4B4:542C|E4B5:66F4|E4B7:5F97|E4B8:544A|E4B9:5E76|E4BA:672C|E4BB:0071|E4BC:8FC7|E4BD:8BB0|E4BE:004C|E4BF:8BA9|E4C0:6253|E4C1:0066|E4C2:4EBA|E4C3:5C31|E4C4:8005|E4C5:53BB|E4C6:539F|E4C7:6EE1|E4C8:4F53|E4C9:505A|E4CA:7ECF|E4CB:004B|E4CC:8D70|E4CD:5982|E4CE:5B69|E4CF:0063|E4D0:0047|E4D1:7ED9|E4D2:4F7F|E4D3:7269|E4D5:6700|E4D6:7B11|E4D7:90E8|E4D9:5458|E4DA:7B49|E4DB:53D7|E4DC:006B|E4DD:884C|E4DE:4E00|E4DF:6761|E4E0:679C|E4E1:52A8|E4E2:5149|E4E3:95E8|E4E4:5934|E4E5:89C1|E4E6:5F80|E4E7:81EA|E4E8:89E3|E4E9:6210|E4EA:5904|E4EB:5929|E4EC:80FD|E4ED:4E8E|E4EE:540D|E4EF:5176|E4F0:53D1|E4F1:603B|E4F2:6BCD|E4F3:7684|E4F4:6B7B|E4F5:624B|E4F6:5165|E4F7:8DEF|E4F8:8FDB|E4F9:5FC3|E4FA:6765|E4FB:0068|E4FC:65F6|E4FD:529B|E4FE:591A|E4FF:5F00|E500:5DF2|E501:8BB8|E502:0064|E503:81F3|E504:7531|E505:5F88|E506:754C|E507:006E|E508:5C0F|E509:4E0E|E50A:005A|E50B:60F3|E50C:4EE3|E50D:4E48|E50E:5206|E50F:751F|E510:53E3|E511:518D|E512:5988|E513:671B|E514:6B21|E515:897F|E516:98CE|E517:79CD|E518:5E26|E519:004A|E51B:5B9E|E51C:60C5|E51D:624D|E51E:8FD9|E520:0045|E521:6211|E522:795E|E523:683C|E524:957F|E525:89C9|E526:95F4|E527:5E74|E528:773C|E529:65E0|E52A:4E0D|E52B:4EB2|E52C:5173|E52D:7ED3|E52E:0030|E52F:53CB|E530:4FE1|E531:4E0B|E532:5374|E533:91CD|E534:5DF1|E535:8001|E536:FF12|E537:97F3|E538:5B57|E539:006D|E53A:5462|E53B:660E|E53C:4E4B|E53D:524D|E53E:9AD8|E53F:0050|E540:0042|E541:76EE|E542:592A|E543:0065|E544:0039|E545:8D77|E546:7A1C|E547:5979|E548:4E5F|E549:0057|E54A:7528|E54B:65B9|E54C:5B50|E54D:82F1|E54E:6BCF|E54F:7406|E550:4FBF|E551:56DB|E552:6570|E553:671F|E554:4E2D|E555:0043|E556:5916|E557:6837|E558:0061|E559:6D77|E55A:4EEC|E55B:4EFB";

static FANQIE_FONT_MAP: OnceLock<HashMap<char, char>> = OnceLock::new();

pub(crate) fn decode_fanqie_text(value: &str) -> String {
    let map = FANQIE_FONT_MAP.get_or_init(|| {
        FANQIE_FONT_MAP_DATA
            .split('|')
            .filter_map(|pair| {
                let (from, to) = pair.split_once(':')?;
                let from = u32::from_str_radix(from, 16).ok()?;
                let to = u32::from_str_radix(to, 16).ok()?;
                Some((char::from_u32(from)?, char::from_u32(to)?))
            })
            .collect()
    });
    if !value.chars().any(|character| map.contains_key(&character)) {
        return value.to_string();
    }
    value.chars().map(|character| map.get(&character).copied().unwrap_or(character)).collect()
}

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
        let title = decode_fanqie_text(item.get("title")?.as_str()?.trim());
        let title = title.trim();
        if title.is_empty() { return None; }
        let author = decode_fanqie_text(item.get("author").and_then(Value::as_str).unwrap_or("").trim());
        let genre = decode_fanqie_text(item.get("genre").and_then(Value::as_str).unwrap_or("").trim());
        let status = decode_fanqie_text(item.get("status").and_then(Value::as_str).unwrap_or("").trim());
        let word_text = decode_fanqie_text(item.get("wordText").and_then(Value::as_str).unwrap_or("").trim());
        let metric = decode_fanqie_text(item.get("metric").and_then(Value::as_str).unwrap_or("").trim());
        let intro = decode_fanqie_text(item.get("intro").and_then(Value::as_str).unwrap_or("").trim());
        Some(ScanEntry {
            id: db::new_id("entry"), job_id: job.id.clone(), rank: item.get("rank").and_then(Value::as_i64).unwrap_or(index as i64 + 1),
            book_id: item.get("bookId").and_then(Value::as_str).unwrap_or("").into(), title: title.into(),
            author, genre,
            status, word_count: parse_number(&word_text),
            metric_name: if metric.contains("月票") { "月票" } else if metric.contains("收藏") { "收藏" } else if metric.contains("热度") { "热度" } else if metric.contains("在读") { "在读" } else { "榜单指标" }.into(),
            metric_value: metric, tags: Vec::new(), intro, url: item.get("url").and_then(Value::as_str).unwrap_or("").into(),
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
    fn fanqie_font_obfuscation_is_decoded_without_touching_regular_text() {
        assert_eq!(
            decode_fanqie_text("领\u{e3ea}：\u{e521}\u{e3e9}苦痛\u{e40c}\u{e506}，养\u{e4e9}\u{e44b}\u{e48d}"),
            "领主：我在苦痛世界，养成少女"
        );
        assert_eq!(
            decode_fanqie_text("【类\u{e3e8}\u{e495}\u{e3e8}+冒险\u{e4c4}+\u{e405}\u{e442}+奇幻】"),
            "【类DND+冒险者+战士+奇幻】"
        );
        assert_eq!(decode_fanqie_text("普通文本 123"), "普通文本 123");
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
        assert_eq!(entries[0].title, "领主：我在苦痛世界，养成少女");
    }
}
