import { getRawDb } from "@/db";
import { ensureSchema } from "@/db/bootstrap";
import type {
  Chapter,
  CreateProjectInput,
  GenerationRun,
  MemoryItem,
  ProjectBundle,
  ReviewIssue,
  StoryArtifact,
  StoryProject,
} from "./types";
import { getEngineInfo } from "./runtime";

type Row = Record<string, unknown>;

const now = () => new Date().toISOString();
const id = (prefix: string) => `${prefix}_${crypto.randomUUID()}`;

function asProject(row: Row): StoryProject {
  return {
    id: String(row.id),
    title: String(row.title),
    genre: String(row.genre),
    platform: String(row.platform),
    premise: String(row.premise),
    tone: String(row.tone),
    targetWords: Number(row.target_words),
    totalChapters: Number(row.total_chapters),
    currentChapter: Number(row.current_chapter),
    stage: String(row.stage) as StoryProject["stage"],
    status: String(row.status) as StoryProject["status"],
    progress: Number(row.progress),
    createdAt: String(row.created_at),
    updatedAt: String(row.updated_at),
  };
}

function asArtifact(row: Row): StoryArtifact {
  return {
    id: String(row.id),
    projectId: String(row.project_id),
    kind: String(row.kind),
    title: String(row.title),
    content: String(row.content),
    version: Number(row.version),
    locked: Boolean(row.locked),
    createdAt: String(row.created_at),
    updatedAt: String(row.updated_at),
  };
}

function asChapter(row: Row): Chapter {
  return {
    id: String(row.id),
    projectId: String(row.project_id),
    chapterNo: Number(row.chapter_no),
    title: String(row.title),
    outline: String(row.outline),
    content: String(row.content),
    summary: String(row.summary),
    status: String(row.status) as Chapter["status"],
    wordCount: Number(row.word_count),
    reviewScore: Number(row.review_score),
    createdAt: String(row.created_at),
    updatedAt: String(row.updated_at),
  };
}

function asMemory(row: Row): MemoryItem {
  return {
    id: String(row.id),
    projectId: String(row.project_id),
    chapterNo: Number(row.chapter_no),
    type: String(row.type) as MemoryItem["type"],
    title: String(row.title),
    content: String(row.content),
    state: String(row.state),
    importance: Number(row.importance),
    createdAt: String(row.created_at),
  };
}

function asRun(row: Row): GenerationRun {
  return {
    id: String(row.id),
    projectId: String(row.project_id),
    stage: String(row.stage),
    status: String(row.status),
    provider: String(row.provider),
    message: String(row.message),
    tokens: Number(row.tokens),
    createdAt: String(row.created_at),
    finishedAt: row.finished_at ? String(row.finished_at) : null,
  };
}

function asIssue(row: Row): ReviewIssue {
  return {
    id: String(row.id),
    projectId: String(row.project_id),
    chapterNo: Number(row.chapter_no),
    severity: String(row.severity),
    category: String(row.category),
    message: String(row.message),
    status: String(row.status),
    createdAt: String(row.created_at),
  };
}

async function rows(sql: string, ...values: unknown[]) {
  const result = await getRawDb().prepare(sql).bind(...values).all<Row>();
  return result.results ?? [];
}

export async function seedDemoIfEmpty() {
  await ensureSchema();
  const countResult = await getRawDb().prepare("SELECT COUNT(*) AS count FROM projects").first<{ count: number }>();
  if (Number(countResult?.count ?? 0) > 0) return;

  const db = getRawDb();
  const projectId = "demo_shanhai";
  const timestamp = now();
  const statements: D1PreparedStatement[] = [];

  statements.push(
    db.prepare(`INSERT INTO projects
      (id, title, genre, platform, premise, tone, target_words, total_chapters, current_chapter, stage, status, progress, created_at, updated_at)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`).bind(
      projectId,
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
      timestamp,
    ),
    db.prepare(`INSERT INTO artifacts
      (id, project_id, kind, title, content, version, locked, created_at, updated_at)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)`).bind(
      "artifact_demo_bible",
      projectId,
      "story_bible",
      "故事圣经",
      "# 《山海夜航》故事圣经\n\n## 读者契约\n每个都市怪谈解决一个具体遗憾，同时推进主角被篡改的身世谜团。\n\n## 主角\n顾临川，旧物修复师，能听见承载强烈执念之物的低语。理性克制，害怕失去，因此拒绝建立长期关系。\n\n## 世界规则\n被遗忘的山海异兽会失去名字，化作城市异常。名字只能由真正记得它的人归还。能力每次使用都会使顾临川遗失一段私人记忆。\n\n## 终局储备\n顾临川不是能力的继承者，而是被从山海录中抹去的守录人。该真相分四卷揭示，不得提前耗尽。",
      2,
      0,
      timestamp,
      timestamp,
    ),
    db.prepare(`INSERT INTO artifacts
      (id, project_id, kind, title, content, version, locked, created_at, updated_at)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)`).bind(
      "artifact_demo_outline",
      projectId,
      "master_outline",
      "全书大纲",
      "# 全书四阶段\n\n1. 夜航启程（1—24章）：建立旧物低语规则，顾临川与记者姜照组队。\n2. 名字失窃（25—72章）：异常从个案升级为有组织的猎名行动。\n3. 守录人归位（73—108章）：主角身份与城市记忆系统发生正面冲突。\n4. 天亮之前（109—120章）：回收核心伏笔，主角在自我记忆与众生名字间作出选择。",
      3,
      0,
      timestamp,
      timestamp,
    ),
  );

  const hooks = [
    "会说谎的铜镜",
    "没有影子的乘客",
    "雨夜第十三站",
    "被涂掉的门牌",
    "纸鸢飞过高架桥",
    "凌晨四点的潮声",
  ];
  for (let chapterNo = 1; chapterNo <= 24; chapterNo += 1) {
    const complete = chapterNo <= 17;
    const chapterTitle = chapterNo === 18 ? "旧影院的最后一场" : hooks[(chapterNo - 1) % hooks.length];
    statements.push(
      db.prepare(`INSERT INTO chapters
        (id, project_id, chapter_no, title, outline, content, summary, status, word_count, review_score, created_at, updated_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`).bind(
        `demo_chapter_${chapterNo}`,
        projectId,
        chapterNo,
        chapterTitle,
        `顾临川追查${chapterTitle}背后的名字异常；在解决眼前事件时发现猎名人的新线索；章尾留下与失落记忆有关的钩子。`,
        complete
          ? `夜色压在城市的玻璃幕墙上。顾临川把修复灯调暗了一格，旧物的低语便从裂纹里浮出来。他知道，每一次听清，都意味着自己会忘掉什么。第${chapterNo}次记录里，他仍选择把陌生人的名字写回纸上。`
          : "",
        complete ? `顾临川完成一次旧物修复，并获得猎名组织的阶段性线索。第${chapterNo}章末，新的异常进入视野。` : "",
        complete ? "complete" : "planned",
        complete ? 2350 + chapterNo * 11 : 0,
        complete ? 88 + (chapterNo % 5) : 0,
        timestamp,
        timestamp,
      ),
    );
  }

  const demoMemory = [
    ["character", "顾临川", "左手虎口有修复刀旧伤；使用能力后会遗失私人记忆。", "active", 95, 1],
    ["character", "姜照", "都市新闻记者，已开始怀疑顾临川隐瞒能力代价。", "active", 88, 3],
    ["foreshadow", "空白车票", "背面水印与猎名组织图案一致，尚未解释来源。", "open", 92, 7],
    ["timeline", "旧影院停电", "发生在周五23:40，距离满月还有两天。", "active", 76, 17],
    ["relationship", "顾临川—姜照", "从互相利用进入有限信任，仍未坦白能力代价。", "developing", 84, 16],
    ["world", "归名规则", "只有真正记得异兽的人才能归还名字，录音和档案无效。", "locked", 100, 2],
  ] as const;
  for (const [type, title, content, state, importance, chapterNo] of demoMemory) {
    statements.push(
      db.prepare(`INSERT INTO memory_items
        (id, project_id, chapter_no, type, title, content, state, importance, created_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)`).bind(
        id("memory"), projectId, chapterNo, type, title, content, state, importance, timestamp,
      ),
    );
  }

  const runMessages = [
    ["outline", "全书大纲完成，终局储备检查通过", 3842],
    ["drafting", "第17章正文已通过一致性审查", 7216],
    ["memory", "角色状态、时间线与伏笔表已更新", 944],
  ];
  for (const [stage, message, tokens] of runMessages) {
    statements.push(
      db.prepare(`INSERT INTO generation_runs
        (id, project_id, stage, status, provider, message, tokens, created_at, finished_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)`).bind(
        id("run"), projectId, stage, "complete", "示例引擎", message, tokens, timestamp, timestamp,
      ),
    );
  }

  statements.push(
    db.prepare(`INSERT INTO review_issues
      (id, project_id, chapter_no, severity, category, message, status, created_at)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?)`).bind(
      id("issue"), projectId, 17, "低", "文风", "连续两段以环境描写开场，已局部改写。", "resolved", timestamp,
    ),
  );

  await db.batch(statements);
}

export async function listProjects() {
  await seedDemoIfEmpty();
  const result = await rows("SELECT * FROM projects ORDER BY updated_at DESC");
  return result.map(asProject);
}

export async function createProject(input: CreateProjectInput) {
  await ensureSchema();
  const projectId = id("project");
  const timestamp = now();
  const totalChapters = Math.max(24, Math.round(input.targetWords / 2500));
  await getRawDb().prepare(`INSERT INTO projects
    (id, title, genre, platform, premise, tone, target_words, total_chapters, current_chapter, stage, status, progress, created_at, updated_at)
    VALUES (?, ?, ?, ?, ?, ?, ?, ?, 0, 'setup', 'ready', 4, ?, ?)`)
    .bind(
      projectId,
      input.title,
      input.genre,
      input.platform,
      input.premise,
      input.tone,
      input.targetWords,
      totalChapters,
      timestamp,
      timestamp,
    )
    .run();
  return getProjectBundle(projectId);
}

export async function getProject(projectId: string) {
  await ensureSchema();
  const result = await rows("SELECT * FROM projects WHERE id = ? LIMIT 1", projectId);
  return result[0] ? asProject(result[0]) : null;
}

export async function getProjectBundle(projectId: string): Promise<ProjectBundle> {
  await ensureSchema();
  const [projectRows, artifactRows, chapterRows, memoryRows, runRows, issueRows] = await Promise.all([
    rows("SELECT * FROM projects WHERE id = ? LIMIT 1", projectId),
    rows("SELECT * FROM artifacts WHERE project_id = ? ORDER BY updated_at DESC", projectId),
    rows("SELECT * FROM chapters WHERE project_id = ? ORDER BY chapter_no ASC", projectId),
    rows("SELECT * FROM memory_items WHERE project_id = ? ORDER BY importance DESC, chapter_no DESC LIMIT 60", projectId),
    rows("SELECT * FROM generation_runs WHERE project_id = ? ORDER BY created_at DESC LIMIT 20", projectId),
    rows("SELECT * FROM review_issues WHERE project_id = ? ORDER BY created_at DESC LIMIT 20", projectId),
  ]);
  if (!projectRows[0]) throw new Error("小说项目不存在");
  return {
    project: asProject(projectRows[0]),
    artifacts: artifactRows.map(asArtifact),
    chapters: chapterRows.map(asChapter),
    memory: memoryRows.map(asMemory),
    runs: runRows.map(asRun),
    issues: issueRows.map(asIssue),
    engine: getEngineInfo(),
  };
}

export async function updateProject(
  projectId: string,
  values: Partial<Pick<StoryProject, "stage" | "status" | "progress" | "currentChapter">>,
) {
  const clauses: string[] = [];
  const bindings: unknown[] = [];
  const columns: Record<string, string> = {
    stage: "stage",
    status: "status",
    progress: "progress",
    currentChapter: "current_chapter",
  };
  for (const [key, value] of Object.entries(values)) {
    clauses.push(`${columns[key]} = ?`);
    bindings.push(value);
  }
  clauses.push("updated_at = ?");
  bindings.push(now(), projectId);
  await getRawDb().prepare(`UPDATE projects SET ${clauses.join(", ")} WHERE id = ?`).bind(...bindings).run();
}

export async function upsertArtifact(projectId: string, kind: string, title: string, content: string) {
  const existing = await rows("SELECT * FROM artifacts WHERE project_id = ? AND kind = ? LIMIT 1", projectId, kind);
  const timestamp = now();
  if (existing[0]) {
    if (Boolean(existing[0].locked)) return asArtifact(existing[0]);
    await getRawDb().prepare(`UPDATE artifacts
      SET title = ?, content = ?, version = version + 1, updated_at = ?
      WHERE project_id = ? AND kind = ?`)
      .bind(title, content, timestamp, projectId, kind)
      .run();
  } else {
    await getRawDb().prepare(`INSERT INTO artifacts
      (id, project_id, kind, title, content, version, locked, created_at, updated_at)
      VALUES (?, ?, ?, ?, ?, 1, 0, ?, ?)`)
      .bind(id("artifact"), projectId, kind, title, content, timestamp, timestamp)
      .run();
  }
  const updated = await rows("SELECT * FROM artifacts WHERE project_id = ? AND kind = ? LIMIT 1", projectId, kind);
  return asArtifact(updated[0]);
}

export async function upsertChapterPlan(projectId: string, chapterNo: number, title: string, outline: string) {
  const timestamp = now();
  await getRawDb().prepare(`INSERT INTO chapters
    (id, project_id, chapter_no, title, outline, content, summary, status, word_count, review_score, created_at, updated_at)
    VALUES (?, ?, ?, ?, ?, '', '', 'planned', 0, 0, ?, ?)
    ON CONFLICT(project_id, chapter_no) DO UPDATE SET
      title = CASE WHEN chapters.status = 'planned' THEN excluded.title ELSE chapters.title END,
      outline = CASE WHEN chapters.status = 'planned' THEN excluded.outline ELSE chapters.outline END,
      updated_at = excluded.updated_at`)
    .bind(id("chapter"), projectId, chapterNo, title, outline, timestamp, timestamp)
    .run();
}

export async function upsertChapterPlans(
  projectId: string,
  plans: Array<{ chapterNo: number; title: string; outline: string }>,
) {
  const db = getRawDb();
  const timestamp = now();
  for (let offset = 0; offset < plans.length; offset += 50) {
    const chunk = plans.slice(offset, offset + 50);
    await db.batch(
      chunk.map((plan) =>
        db.prepare(`INSERT INTO chapters
          (id, project_id, chapter_no, title, outline, content, summary, status, word_count, review_score, created_at, updated_at)
          VALUES (?, ?, ?, ?, ?, '', '', 'planned', 0, 0, ?, ?)
          ON CONFLICT(project_id, chapter_no) DO UPDATE SET
            title = CASE WHEN chapters.status = 'planned' THEN excluded.title ELSE chapters.title END,
            outline = CASE WHEN chapters.status = 'planned' THEN excluded.outline ELSE chapters.outline END,
            updated_at = excluded.updated_at`).bind(
          id("chapter"), projectId, plan.chapterNo, plan.title, plan.outline, timestamp, timestamp,
        ),
      ),
    );
  }
}

export async function saveChapter(args: {
  projectId: string;
  chapterNo: number;
  title: string;
  content: string;
  summary: string;
  wordCount: number;
  reviewScore: number;
}) {
  await getRawDb().prepare(`UPDATE chapters SET
    title = ?, content = ?, summary = ?, status = 'complete', word_count = ?, review_score = ?, updated_at = ?
    WHERE project_id = ? AND chapter_no = ?`)
    .bind(
      args.title,
      args.content,
      args.summary,
      args.wordCount,
      args.reviewScore,
      now(),
      args.projectId,
      args.chapterNo,
    )
    .run();
}

export async function addMemory(
  projectId: string,
  chapterNo: number,
  items: Array<{ type: string; title: string; content: string; importance: number }>,
) {
  if (!items.length) return;
  const db = getRawDb();
  const timestamp = now();
  await db.batch(
    items.map((item) =>
      db.prepare(`INSERT INTO memory_items
        (id, project_id, chapter_no, type, title, content, state, importance, created_at)
        VALUES (?, ?, ?, ?, ?, ?, 'active', ?, ?)`).bind(
        id("memory"), projectId, chapterNo, item.type, item.title, item.content, item.importance, timestamp,
      ),
    ),
  );
}

export async function addReviewIssue(
  projectId: string,
  chapterNo: number,
  category: string,
  message: string,
  score: number,
) {
  const severity = score >= 90 ? "提示" : score >= 80 ? "低" : "中";
  await getRawDb().prepare(`INSERT INTO review_issues
    (id, project_id, chapter_no, severity, category, message, status, created_at)
    VALUES (?, ?, ?, ?, ?, ?, ?, ?)`)
    .bind(
      id("issue"), projectId, chapterNo, severity, category, message, score >= 80 ? "resolved" : "open", now(),
    )
    .run();
}

export async function startRun(projectId: string, stage: string, provider: string) {
  const runId = id("run");
  await getRawDb().prepare(`INSERT INTO generation_runs
    (id, project_id, stage, status, provider, message, tokens, created_at, finished_at)
    VALUES (?, ?, ?, 'running', ?, '正在构建本阶段上下文…', 0, ?, NULL)`)
    .bind(runId, projectId, stage, provider, now())
    .run();
  return runId;
}

export async function finishRun(runId: string, message: string, tokens: number, status = "complete") {
  await getRawDb().prepare(`UPDATE generation_runs
    SET status = ?, message = ?, tokens = ?, finished_at = ? WHERE id = ?`)
    .bind(status, message, tokens, now(), runId)
    .run();
}

export async function exportNovel(projectId: string) {
  const bundle = await getProjectBundle(projectId);
  const completed = bundle.chapters.filter((chapter) => chapter.status === "complete");
  const body = completed
    .map((chapter) => `第${chapter.chapterNo}章 ${chapter.title}\n\n${chapter.content}`)
    .join("\n\n\n");
  return `《${bundle.project.title}》\n\n${body}`;
}
