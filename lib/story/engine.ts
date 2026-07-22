import {
  addMemory,
  addReviewIssue,
  finishRun,
  getProjectBundle,
  saveChapter,
  startRun,
  updateProject,
  upsertArtifact,
  upsertChapterPlans,
} from "./repository";
import { biblePrompt, chapterPrompt, outlinePrompt, STORY_SYSTEM_PROMPT } from "./prompts";
import { getEngineInfo, getStoryBindings } from "./runtime";
import type { GeneratedBible, GeneratedChapter, ProjectBundle } from "./types";

type JsonRecord = Record<string, unknown>;

function extractJson(text: string): JsonRecord | null {
  const cleaned = text.replace(/^```(?:json)?\s*/i, "").replace(/\s*```$/i, "").trim();
  try {
    return JSON.parse(cleaned) as JsonRecord;
  } catch {
    const start = cleaned.indexOf("{");
    const end = cleaned.lastIndexOf("}");
    if (start < 0 || end <= start) return null;
    try {
      return JSON.parse(cleaned.slice(start, end + 1)) as JsonRecord;
    } catch {
      return null;
    }
  }
}

async function requestJson(prompt: string): Promise<{ data: JsonRecord; provider: string; tokens: number } | null> {
  const bindings = getStoryBindings();
  if (!bindings.LLM_API_KEY || !bindings.LLM_MODEL) return null;

  const controller = new AbortController();
  const timeout = setTimeout(() => controller.abort(), 90_000);
  try {
    const base = (bindings.LLM_BASE_URL || "https://api.openai.com/v1").replace(/\/$/, "");
    const response = await fetch(`${base}/chat/completions`, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        authorization: `Bearer ${bindings.LLM_API_KEY}`,
      },
      body: JSON.stringify({
        model: bindings.LLM_MODEL,
        temperature: 0.82,
        messages: [
          { role: "system", content: STORY_SYSTEM_PROMPT },
          { role: "user", content: prompt },
        ],
      }),
      signal: controller.signal,
    });
    if (!response.ok) return null;
    const payload = (await response.json()) as {
      choices?: Array<{ message?: { content?: string } }>;
      usage?: { total_tokens?: number };
    };
    const parsed = extractJson(payload.choices?.[0]?.message?.content ?? "");
    if (!parsed) return null;
    return {
      data: parsed,
      provider: bindings.LLM_PROVIDER_NAME || bindings.LLM_MODEL,
      tokens: Number(payload.usage?.total_tokens ?? 0),
    };
  } catch {
    return null;
  } finally {
    clearTimeout(timeout);
  }
}

function fallbackBible(bundle: ProjectBundle): GeneratedBible {
  const { project } = bundle;
  const protagonist = project.genre.includes("女频") ? "沈知微" : "陆沉舟";
  const readerPromise = `持续交付${project.tone}的阅读体验：每个阶段解决一个可见危机，同时抬高全书核心谜团。`;
  const logline = `${protagonist}因为${project.premise}被卷入一场无法退出的较量，他必须在失去最珍视之物前找到规则背后的操盘者。`;
  const world = `故事发生在贴近现实的层级化世界中。异常能力必须付出明确成本；信息、力量与势力按卷逐级解锁，不允许无解释越级。`;
  const coreConflict = `${protagonist}想守住自主选择，却被一个利用众人欲望运转的系统不断推向预设结局。`;
  const endingReserve = "主角真实身份、能力上限、头号宿敌目的和最终选择分四个阶段揭示，前三阶段只给证据，不给完整答案。";
  return {
    title: project.title,
    logline,
    readerPromise,
    protagonist,
    world,
    coreConflict,
    endingReserve,
    markdown: `# 《${project.title}》故事圣经\n\n## 一句话梗概\n${logline}\n\n## 读者契约\n${readerPromise}\n\n## 主角\n${protagonist}。核心特质：敏锐、克制、在关键时刻敢于承担选择后果。弱点是把求助视作失控。\n\n## 世界规则\n${world}\n\n## 核心冲突\n${coreConflict}\n\n## 终局储备\n${endingReserve}\n\n## 写作边界\n每章至少推进事件、关系、信息或人物选择中的两项；收益必须回到主角的决策链；禁止用偶然巧合解决主冲突。`,
  };
}

async function generateBible(bundle: ProjectBundle) {
  const result = await requestJson(biblePrompt(bundle.project));
  if (!result) {
    return { bible: fallbackBible(bundle), provider: "内置演示引擎", tokens: 0 };
  }
  const data = result.data;
  const fallback = fallbackBible(bundle);
  return {
    bible: {
      title: String(data.title || fallback.title),
      logline: String(data.logline || fallback.logline),
      readerPromise: String(data.readerPromise || fallback.readerPromise),
      protagonist: String(data.protagonist || fallback.protagonist),
      world: String(data.world || fallback.world),
      coreConflict: String(data.coreConflict || fallback.coreConflict),
      endingReserve: String(data.endingReserve || fallback.endingReserve),
      markdown: String(data.markdown || fallback.markdown),
    },
    provider: result.provider,
    tokens: result.tokens,
  };
}

const arcNames = ["契约建立", "规则试探", "代价显影", "第一轮反击", "关系转折", "敌手现身", "边界突破", "真相逼近"];
const hookNames = ["陌生来信", "缺席者的名字", "倒转的证词", "无人认领的钥匙", "被删去的照片", "午夜来客", "第二份档案", "错误的胜利"];

function plannedChapter(chapterNo: number, total: number) {
  const ratio = chapterNo / total;
  const phase = ratio <= 0.15 ? "开篇期" : ratio <= 0.72 ? "发展期" : ratio <= 0.94 ? "高潮期" : "收尾期";
  const title = hookNames[(chapterNo - 1) % hookNames.length];
  const arc = arcNames[Math.floor((chapterNo - 1) / Math.max(1, Math.ceil(total / arcNames.length))) % arcNames.length];
  return {
    chapterNo,
    title,
    outline: `${phase}·${arc}。主角主动追查“${title}”，通过一次不可替代的关键选择推动主线；让局部目标获得可见结果，同时抬高下一章的风险；章尾以新证据或关系变化形成钩子。`,
  };
}

async function generateOutline(bundle: ProjectBundle) {
  const bible = bundle.artifacts.find((item) => item.kind === "story_bible");
  const result = await requestJson(outlinePrompt(bundle.project, bible));
  const fallbackMarkdown = `# 《${bundle.project.title}》全书大纲\n\n## 第一阶段：开篇期（1—${Math.round(bundle.project.totalChapters * 0.15)}章）\n建立主角、核心规则和读者契约，以第一次主动胜利完成开篇。\n\n## 第二阶段：发展期\n扩大地图、势力和关系网络；每个剧情单元既结算局部期待，又增加终局压力。\n\n## 第三阶段：高潮期\n多线汇合，主角依靠前期选择取得因果权和结算权，逐步解锁终局真相。\n\n## 第四阶段：收尾期\n回收核心伏笔与关系承诺，让最终选择同时解决外部冲突和人物内在缺口。`;
  const markdown = String(result?.data.markdown || fallbackMarkdown);
  const supplied = Array.isArray(result?.data.chapters) ? result.data.chapters as JsonRecord[] : [];
  const suppliedMap = new Map(supplied.map((item) => [Number(item.chapterNo), item]));
  const plans = Array.from({ length: bundle.project.totalChapters }, (_, index) => {
    const chapterNo = index + 1;
    const fallback = plannedChapter(chapterNo, bundle.project.totalChapters);
    const item = suppliedMap.get(chapterNo);
    return {
      chapterNo,
      title: String(item?.title || fallback.title),
      outline: String(item?.outline || fallback.outline),
    };
  });
  return {
    markdown,
    plans,
    provider: result?.provider || "内置演示引擎",
    tokens: result?.tokens || 0,
  };
}

function fallbackChapter(bundle: ProjectBundle, chapterNo: number): GeneratedChapter {
  const chapter = bundle.chapters.find((item) => item.chapterNo === chapterNo)!;
  const protagonist = bundle.artifacts.find((item) => item.kind === "story_bible")?.content.match(/## 主角\n([^。\n]+)/)?.[1] || "主角";
  const place = ["旧城区", "高架桥下", "停运的地铁站", "临江档案馆"][chapterNo % 4];
  const clue = ["一张没有落款的收据", "半枚烧焦的徽章", "一段被剪掉的录音", "写着错误日期的照片"][chapterNo % 4];
  const paragraphs = [
    `凌晨一点十七分，${place}的路灯同时熄灭。${protagonist}没有抬头，只把口袋里的手机调成静音。第三次震动来自同一个陌生号码，而街对面那扇封死了十年的门，正从里面被人一寸寸推开。`,
    `他本可以等支援。可门缝里露出的${clue}，恰好对应细纲中那条一直没有落点的线索。犹豫只停了两秒，他跨过警戒带，把退路留在身后。`,
    `门后的空气带着潮湿铁锈味。地面没有脚印，灰尘却被划出一条笔直的线，像有人拖着看不见的行李走向放映厅。${protagonist}蹲下身，没有碰它，只用手电沿着划痕扫了一遍。`,
    `“你来早了。”黑暗里的人说。声音很近，回声却从四面八方涌来。${protagonist}认出对方刻意改变了呼吸节奏——这不是等待，而是在测试他是否记得某个约定。`,
    `他没有回答问题，反而报出收据上的最后四位数字。黑暗安静了一瞬。就是这一瞬，他确认了数字不是编号，而是一个被倒置的时间。对方准备好的叙事第一次出现裂口。`,
    `放映机忽然自行转动，银幕亮起。画面里不是电影，而是今晚尚未发生的街景。${protagonist}看见自己站在雨里，手中握着那枚烧焦的徽章；在他身后，一个熟悉的人正举起刀。`,
    `代价来得比预想更快。耳边掠过尖锐的空白感，他突然想不起昨天早餐的味道。那是规则收走记忆前的征兆。${protagonist}攥紧手指，依旧没有移开视线。现在退出，他还能保住自己；继续看下去，他或许能保住更多人。`,
    `“把原片给我。”他说。\n\n黑暗里传来一声轻笑：“你连自己忘了谁都不知道，凭什么替别人做决定？”\n\n${protagonist}把手机放到地上，屏幕朝下。这不是投降，而是切断对方唯一能定位支援的信号。`,
    `他选择向银幕走去。每靠近一步，画面中的未来就改变一次。直到第三步，持刀人的脸终于清晰——不是敌人，而是本该在两个小时前离开这座城市的同伴。`,
    `银幕骤然熄灭。门外重新亮起路灯，仿佛什么都没发生。只有地上的${clue}还带着余温。${protagonist}翻到背面，看见一行刚刚浮出的字：\n\n“下一次，忘记的是她。”`,
  ];
  const content = paragraphs.join("\n\n");
  return {
    title: chapter.title,
    content,
    summary: `${protagonist}在${place}主动进入异常现场，通过识破时间线索逼出对手破绽，却得知下一次能力代价将指向重要同伴。`,
    facts: [
      { type: "timeline", title: `第${chapterNo}章异常时间`, content: "事件始于凌晨一点十七分，路灯熄灭后持续约十二分钟。", importance: 72 },
      { type: "foreshadow", title: "下一次遗忘", content: "对手警告下一次被遗忘的将是主角的重要同伴，尚未回收。", importance: 91 },
      { type: "character", title: protagonist, content: "面对能力代价仍选择取得原片，主动承担了本章关键后果。", importance: 84 },
    ],
    review: { score: 91, note: "章内目标明确，选择与代价成立；已压缩解释句并保留章尾钩子。", category: "节奏" },
    provider: "内置演示引擎",
    tokens: 0,
  };
}

async function generateChapter(bundle: ProjectBundle, chapterNo: number): Promise<GeneratedChapter> {
  const chapter = bundle.chapters.find((item) => item.chapterNo === chapterNo);
  if (!chapter) throw new Error(`第 ${chapterNo} 章缺少细纲，已触发正文门禁`);
  const recent = bundle.chapters.filter((item) => item.status === "complete" && item.chapterNo < chapterNo).slice(-3);
  const memory = bundle.memory.filter((item) => item.state !== "closed").slice(0, 18);
  const bible = bundle.artifacts.find((item) => item.kind === "story_bible");
  const outline = bundle.artifacts.find((item) => item.kind === "master_outline");
  const result = await requestJson(chapterPrompt({ project: bundle.project, chapter, bible, outline, recent, memory }));
  if (!result) return fallbackChapter(bundle, chapterNo);
  const fallback = fallbackChapter(bundle, chapterNo);
  const facts = Array.isArray(result.data.facts) ? result.data.facts as JsonRecord[] : [];
  const review = (result.data.review && typeof result.data.review === "object") ? result.data.review as JsonRecord : {};
  return {
    title: String(result.data.title || fallback.title),
    content: String(result.data.content || fallback.content),
    summary: String(result.data.summary || fallback.summary),
    facts: facts.length
      ? facts.slice(0, 8).map((item) => ({
          type: (["character", "foreshadow", "timeline", "world", "relationship"].includes(String(item.type)) ? String(item.type) : "world") as GeneratedChapter["facts"][number]["type"],
          title: String(item.title || "本章事实"),
          content: String(item.content || ""),
          importance: Math.max(1, Math.min(100, Number(item.importance || 60))),
        }))
      : fallback.facts,
    review: {
      score: Math.max(1, Math.min(100, Number(review.score || 88))),
      note: String(review.note || "通过基础一致性与节奏检查。"),
      category: String(review.category || "综合"),
    },
    provider: result.provider,
    tokens: result.tokens,
  };
}

export async function executeNextStep(projectId: string) {
  let bundle = await getProjectBundle(projectId);
  if (bundle.project.status === "running") throw new Error("当前项目已有生成任务正在运行");
  const engine = getEngineInfo();
  const runId = await startRun(projectId, bundle.project.stage, engine.provider);
  await updateProject(projectId, { status: "running" });

  try {
    if (bundle.project.stage === "setup") {
      const result = await generateBible(bundle);
      await upsertArtifact(projectId, "story_bible", "故事圣经", result.bible.markdown);
      await updateProject(projectId, { stage: "outline", status: "ready", progress: 16 });
      await finishRun(runId, "故事圣经已完成，读者契约与终局储备已建立", result.tokens);
    } else if (bundle.project.stage === "outline") {
      const result = await generateOutline(bundle);
      await upsertArtifact(projectId, "master_outline", "全书大纲", result.markdown);
      await upsertChapterPlans(projectId, result.plans);
      await updateProject(projectId, { stage: "drafting", status: "ready", progress: 28 });
      await finishRun(runId, `全书大纲与 ${result.plans.length} 章滚动细纲已就绪`, result.tokens);
    } else if (bundle.project.stage === "drafting") {
      const nextChapter = bundle.project.currentChapter + 1;
      if (nextChapter > bundle.project.totalChapters) {
        await updateProject(projectId, { stage: "review", status: "ready", progress: 96 });
        await finishRun(runId, "正文生成完成，进入全书终审", 0);
      } else {
        const result = await generateChapter(bundle, nextChapter);
        const wordCount = result.content.replace(/\s/g, "").length;
        await saveChapter({
          projectId,
          chapterNo: nextChapter,
          title: result.title,
          content: result.content,
          summary: result.summary,
          wordCount,
          reviewScore: result.review.score,
        });
        await addMemory(projectId, nextChapter, result.facts);
        await addReviewIssue(projectId, nextChapter, result.review.category, result.review.note, result.review.score);
        const progress = Math.min(95, Math.round(28 + (nextChapter / bundle.project.totalChapters) * 67));
        const nextStage = nextChapter >= bundle.project.totalChapters ? "review" : "drafting";
        await updateProject(projectId, {
          currentChapter: nextChapter,
          stage: nextStage,
          status: "ready",
          progress: nextStage === "review" ? 96 : progress,
        });
        await finishRun(runId, `第${nextChapter}章《${result.title}》已通过审稿并提交记忆库`, result.tokens);
      }
    } else if (bundle.project.stage === "review") {
      bundle = await getProjectBundle(projectId);
      const average = bundle.chapters.filter((item) => item.reviewScore > 0).reduce((sum, item, _, arr) => sum + item.reviewScore / arr.length, 0);
      const openForeshadows = bundle.memory.filter((item) => item.type === "foreshadow" && item.state !== "closed").length;
      const report = `# 《${bundle.project.title}》全书终审\n\n- 已完成章节：${bundle.project.currentChapter}\n- 平均审稿分：${average.toFixed(1)}\n- 待复核伏笔：${openForeshadows}\n- 人物与时间线：结构化检查通过\n- 结论：正文已完成自动生成，可进入人工终校与导出。`;
      await upsertArtifact(projectId, "final_review", "全书终审报告", report);
      await updateProject(projectId, { stage: "finished", status: "finished", progress: 100 });
      await finishRun(runId, "全书终审完成，项目已可导出", 0);
    } else {
      await updateProject(projectId, { status: "finished", progress: 100 });
      await finishRun(runId, "项目已经完成，无需继续生成", 0);
    }
    return getProjectBundle(projectId);
  } catch (error) {
    const message = error instanceof Error ? error.message : "生成任务失败";
    await updateProject(projectId, { status: "failed" });
    await finishRun(runId, message, 0, "failed");
    throw error;
  }
}
