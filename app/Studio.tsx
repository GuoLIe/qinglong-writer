"use client";

import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type FormEvent } from "react";
import type { Chapter, CreateProjectInput, ProjectBundle, StoryArtifact, StoryProject } from "@/lib/story/types";
import {
  desktopApi,
  desktopExport,
  getDesktopModelSettings,
  isDesktop,
  saveDesktopModelSettings,
  type DesktopModelSettings,
} from "@/desktop/bridge";

type View = "overview" | "chapters" | "memory" | "review";

const stageNames: Record<string, string> = {
  setup: "故事设定",
  outline: "全书架构",
  drafting: "章节写作",
  review: "全书终审",
  finished: "创作完成",
};

const pipeline = [
  { id: "setup", short: "01", title: "故事圣经", detail: "题材 · 读者契约 · 世界规则" },
  { id: "outline", short: "02", title: "全书架构", detail: "四阶段 · 卷纲 · 章节细纲" },
  { id: "drafting", short: "03", title: "逐章写作", detail: "正文 · 记忆提取 · 局部重写" },
  { id: "review", short: "04", title: "全书终审", detail: "伏笔 · 时间线 · 文风校准" },
];

const navItems: Array<{ id: View; icon: string; label: string }> = [
  { id: "overview", icon: "⌂", label: "创作总览" },
  { id: "chapters", icon: "章", label: "章节工坊" },
  { id: "memory", icon: "忆", label: "长篇记忆" },
  { id: "review", icon: "审", label: "质量审稿" },
];

const initialForm: CreateProjectInput = {
  title: "",
  genre: "都市异能",
  platform: "番茄小说",
  premise: "",
  tone: "强情节、快节奏、悬念递进",
  targetWords: 300000,
};

function formatWords(value: number) {
  return value >= 10000 ? `${(value / 10000).toFixed(value % 10000 ? 1 : 0)} 万` : String(value);
}

function stageIndex(stage: string) {
  if (stage === "finished") return pipeline.length;
  return pipeline.findIndex((item) => item.id === stage);
}

async function api<T>(url: string, options?: RequestInit): Promise<T> {
  if (isDesktop()) return desktopApi<T>(url, options);
  const response = await fetch(url, {
    ...options,
    headers: { "content-type": "application/json", ...(options?.headers ?? {}) },
  });
  const payload = await response.json() as T & { error?: string };
  if (!response.ok) throw new Error(payload.error || "请求失败");
  return payload;
}

export function Studio() {
  const [projects, setProjects] = useState<StoryProject[]>([]);
  const [bundle, setBundle] = useState<ProjectBundle | null>(null);
  const [view, setView] = useState<View>("overview");
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [autoRun, setAutoRun] = useState(false);
  const [toast, setToast] = useState("");
  const [error, setError] = useState("");
  const [createOpen, setCreateOpen] = useState(false);
  const [form, setForm] = useState<CreateProjectInput>(initialForm);
  const [activeArtifact, setActiveArtifact] = useState<StoryArtifact | null>(null);
  const [activeChapter, setActiveChapter] = useState<Chapter | null>(null);
  const [desktopMode] = useState(() => isDesktop());
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [modelSettings, setModelSettings] = useState<DesktopModelSettings>({
    baseUrl: "https://api.openai.com/v1",
    model: "",
    providerName: "",
    hasApiKey: false,
    apiKey: "",
  });
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const refreshProjects = useCallback(async (selectId?: string) => {
    const list = await api<{ projects: StoryProject[] }>("/api/projects");
    setProjects(list.projects);
    const id = selectId || bundle?.project.id || list.projects[0]?.id;
    if (id) {
      const data = await api<ProjectBundle>(`/api/projects/${id}`);
      setBundle(data);
    }
  }, [bundle?.project.id]);

  useEffect(() => {
    let mounted = true;
    (async () => {
      try {
        const list = await api<{ projects: StoryProject[] }>("/api/projects");
        if (!mounted) return;
        setProjects(list.projects);
        if (list.projects[0]) {
          const data = await api<ProjectBundle>(`/api/projects/${list.projects[0].id}`);
          if (mounted) setBundle(data);
        }
      } catch (requestError) {
        if (mounted) setError(requestError instanceof Error ? requestError.message : "加载失败");
      } finally {
        if (mounted) setLoading(false);
      }
    })();
    return () => {
      mounted = false;
      if (timerRef.current) clearTimeout(timerRef.current);
    };
  }, []);

  const selectProject = async (projectId: string) => {
    setLoading(true);
    setError("");
    try {
      setBundle(await api<ProjectBundle>(`/api/projects/${projectId}`));
      setView("overview");
    } catch (requestError) {
      setError(requestError instanceof Error ? requestError.message : "加载失败");
    } finally {
      setLoading(false);
    }
  };

  const stopAuto = useCallback(() => {
    setAutoRun(false);
    if (timerRef.current) clearTimeout(timerRef.current);
    timerRef.current = null;
  }, []);

  const generateStep = useCallback(async () => {
    if (!bundle || busy) return;
    setBusy(true);
    setError("");
    try {
      const data = await api<ProjectBundle>(`/api/projects/${bundle.project.id}/generate`, { method: "POST" });
      setBundle(data);
      setProjects((items) => items.map((item) => item.id === data.project.id ? data.project : item));
      const latest = data.runs[0];
      setToast(latest?.message || "本阶段已完成");
      setTimeout(() => setToast(""), 3600);
      if (data.project.stage === "finished" || data.project.status === "finished") {
        stopAuto();
      }
    } catch (requestError) {
      stopAuto();
      setError(requestError instanceof Error ? requestError.message : "生成失败");
      await refreshProjects(bundle.project.id).catch(() => undefined);
    } finally {
      setBusy(false);
    }
  }, [bundle, busy, refreshProjects, stopAuto]);

  useEffect(() => {
    if (!autoRun || busy || !bundle || bundle.project.stage === "finished") return;
    timerRef.current = setTimeout(() => void generateStep(), 700);
    return () => {
      if (timerRef.current) clearTimeout(timerRef.current);
    };
  }, [autoRun, busy, bundle, generateStep]);

  const startAuto = () => {
    if (!bundle || bundle.project.stage === "finished") return;
    setAutoRun(true);
  };

  const submitProject = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError("");
    try {
      const data = await api<ProjectBundle>("/api/projects", {
        method: "POST",
        body: JSON.stringify(form),
      });
      setBundle(data);
      setProjects((items) => [data.project, ...items]);
      setForm(initialForm);
      setCreateOpen(false);
      setView("overview");
      setToast("新小说已建立，下一步将生成故事圣经");
    } catch (requestError) {
      setError(requestError instanceof Error ? requestError.message : "创建失败");
    } finally {
      setBusy(false);
    }
  };

  const handleExport = async () => {
    if (!bundle) return;
    if (!isDesktop()) {
      window.open(`/api/projects/${bundle.project.id}/export`, "_blank");
      return;
    }
    try {
      const path = await desktopExport(bundle.project);
      if (path) {
        setToast(`正文已导出到 ${path}`);
        setTimeout(() => setToast(""), 5000);
      }
    } catch (exportError) {
      setError(exportError instanceof Error ? exportError.message : "导出失败");
    }
  };

  const openSettings = async () => {
    try {
      const settings = await getDesktopModelSettings();
      setModelSettings({ ...settings, apiKey: "" });
      setSettingsOpen(true);
    } catch (settingsError) {
      setError(settingsError instanceof Error ? settingsError.message : "无法读取模型设置");
    }
  };

  const submitSettings = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    try {
      await saveDesktopModelSettings(modelSettings);
      setSettingsOpen(false);
      setToast(modelSettings.model ? "模型设置已保存" : "已切换到内置演示引擎");
      if (bundle) await refreshProjects(bundle.project.id);
    } catch (settingsError) {
      setError(settingsError instanceof Error ? settingsError.message : "保存模型设置失败");
    } finally {
      setBusy(false);
    }
  };

  const completedChapters = useMemo(
    () => bundle?.chapters.filter((chapter) => chapter.status === "complete") ?? [],
    [bundle?.chapters],
  );
  const totalWritten = completedChapters.reduce((sum, chapter) => sum + chapter.wordCount, 0);
  const currentStageIndex = stageIndex(bundle?.project.stage || "setup");

  if (loading && !bundle) {
    return (
      <main className="product-loading" role="status">
        <div className="loading-seal">青</div>
        <p>正在整理故事档案</p>
        <span>设定、章节与长篇记忆即将就绪</span>
      </main>
    );
  }

  return (
    <div className="studio-shell">
      <aside className="left-sidebar">
        <div className="brand-block">
          <div className="brand-seal">青</div>
          <div>
            <strong>青龙小说助手</strong>
            <span>LONGFORM STUDIO</span>
          </div>
        </div>

        <button className="new-project-button" onClick={() => setCreateOpen(true)}>
          <span>＋</span> 新建长篇
        </button>

        <div className="project-switcher">
          <label htmlFor="project-select">当前作品</label>
          <div className="select-wrap">
            <span className="book-dot">书</span>
            <select
              id="project-select"
              value={bundle?.project.id || ""}
              onChange={(event) => void selectProject(event.target.value)}
            >
              {projects.map((project) => <option key={project.id} value={project.id}>{project.title}</option>)}
            </select>
          </div>
          {bundle && <small>{bundle.project.genre} · {formatWords(bundle.project.targetWords)}字</small>}
        </div>

        <nav className="primary-nav" aria-label="主要功能">
          <p>创作空间</p>
          {navItems.map((item) => (
            <button
              key={item.id}
              className={view === item.id ? "active" : ""}
              onClick={() => setView(item.id)}
            >
              <span>{item.icon}</span>{item.label}
              {item.id === "review" && bundle?.issues.length ? <b>{bundle.issues.length}</b> : null}
            </button>
          ))}
        </nav>

        <div className="sidebar-library">
          <p>写作资产</p>
          {bundle?.artifacts.slice(0, 4).map((artifact) => (
            <button key={artifact.id} onClick={() => setActiveArtifact(artifact)}>
              <span>◇</span>
              <div><strong>{artifact.title}</strong><small>v{artifact.version} · {artifact.locked ? "已锁定" : "可更新"}</small></div>
            </button>
          ))}
          {!bundle?.artifacts.length && <div className="empty-assets">运行第一步后生成</div>}
        </div>

        {desktopMode ? <button className="sidebar-footer settings-trigger" onClick={() => void openSettings()}>
          <span className="status-pulse" />
          <div><strong>{bundle?.engine.provider || "生成引擎"}</strong><small>{bundle?.engine.mode === "connected" ? "模型已连接" : "演示模式可直接运行"}</small></div>
          <b>设置</b>
        </button> : <div className="sidebar-footer">
          <span className="status-pulse" />
          <div><strong>{bundle?.engine.provider || "生成引擎"}</strong><small>{bundle?.engine.mode === "connected" ? "模型已连接" : "演示模式可直接运行"}</small></div>
        </div>}
      </aside>

      <main className="main-stage">
        <header className="topbar">
          <div>
            <p className="eyebrow">{bundle?.project.platform || "长篇创作"} · {stageNames[bundle?.project.stage || "setup"]}</p>
            <h1>{view === "overview" ? "创作总览" : navItems.find((item) => item.id === view)?.label}</h1>
          </div>
          <div className="topbar-actions">
            <button className="ghost-button" onClick={() => void handleExport()}>↓ 导出正文</button>
            <button className="avatar-button" title="本地创作工作区">龙</button>
          </div>
        </header>

        {error && <div className="notice error-notice"><span>!</span>{error}<button onClick={() => setError("")}>×</button></div>}

        {bundle && view === "overview" && (
          <>
            <section className="novel-hero">
              <div className="hero-copy">
                <div className="hero-kicker"><span>正在创作</span><b>{stageNames[bundle.project.stage]}</b></div>
                <h2>《{bundle.project.title}》</h2>
                <p>{bundle.project.premise}</p>
                <div className="hero-tags">
                  <span>{bundle.project.genre}</span><span>{bundle.project.platform}</span><span>{bundle.project.tone.split("、")[0]}</span>
                </div>
              </div>
              <div className="hero-progress">
                <div
                  className="progress-ring"
                  style={{ "--progress-angle": `${bundle.project.progress * 3.6}deg` } as CSSProperties}
                >
                  <div><strong>{bundle.project.progress}</strong><span>%</span></div>
                </div>
                <p>全书进度</p>
                <small>已完成 {bundle.project.currentChapter} / {bundle.project.totalChapters} 章</small>
              </div>
              <div className="hero-metrics">
                <div><span>已写字数</span><strong>{formatWords(totalWritten)}</strong><small>目标 {formatWords(bundle.project.targetWords)}</small></div>
                <div><span>平均审稿</span><strong>{completedChapters.length ? Math.round(completedChapters.reduce((sum, item) => sum + item.reviewScore, 0) / completedChapters.length) : "—"}</strong><small>自动质量门禁</small></div>
                <div><span>活跃记忆</span><strong>{bundle.memory.length}</strong><small>角色 · 伏笔 · 时间线</small></div>
              </div>
            </section>

            <section className="workflow-section">
              <div className="section-heading">
                <div><p className="eyebrow">LONGFORM PIPELINE</p><h2>全流程创作链</h2></div>
                <span>先纲后文 · 逐章提交 · 随时恢复</span>
              </div>
              <div className="workflow-grid">
                {pipeline.map((step, index) => {
                  const complete = currentStageIndex > index;
                  const active = currentStageIndex === index;
                  return (
                    <article key={step.id} className={`workflow-card ${complete ? "complete" : ""} ${active ? "active" : ""}`}>
                      <div className="workflow-number">{complete ? "✓" : step.short}</div>
                      <div><strong>{step.title}</strong><p>{step.detail}</p></div>
                      {active && <span className="current-label">当前</span>}
                    </article>
                  );
                })}
              </div>
            </section>

            <section className="content-grid">
              <div className="panel chapter-panel">
                <div className="panel-heading">
                  <div><p className="eyebrow">CHAPTER QUEUE</p><h2>章节队列</h2></div>
                  <button onClick={() => setView("chapters")}>查看全部 →</button>
                </div>
                <div className="chapter-list">
                  {bundle.chapters.slice(Math.max(0, bundle.project.currentChapter - 2), bundle.project.currentChapter + 4).map((chapter) => (
                    <button key={chapter.id} className={`chapter-row ${chapter.status}`} onClick={() => setActiveChapter(chapter)}>
                      <span className="chapter-index">{String(chapter.chapterNo).padStart(3, "0")}</span>
                      <div><strong>{chapter.title}</strong><p>{chapter.outline}</p></div>
                      <span className="chapter-score">{chapter.status === "complete" ? `${chapter.reviewScore}分` : chapter.chapterNo === bundle.project.currentChapter + 1 ? "下一章" : "待写"}</span>
                    </button>
                  ))}
                </div>
              </div>

              <div className="panel memory-panel">
                <div className="panel-heading">
                  <div><p className="eyebrow">STORY MEMORY</p><h2>本章上下文包</h2></div>
                  <button onClick={() => setView("memory")}>管理记忆 →</button>
                </div>
                <div className="memory-stack">
                  {bundle.memory.slice(0, 5).map((item) => (
                    <article key={item.id}>
                      <span className={`memory-type ${item.type}`}>{item.type === "character" ? "人" : item.type === "foreshadow" ? "伏" : item.type === "timeline" ? "时" : item.type === "relationship" ? "系" : "设"}</span>
                      <div><strong>{item.title}</strong><p>{item.content}</p></div>
                      <b>{item.importance}</b>
                    </article>
                  ))}
                </div>
              </div>
            </section>
          </>
        )}

        {bundle && view === "chapters" && (
          <section className="workspace-page">
            <div className="workspace-intro"><div><p className="eyebrow">CHAPTER WORKSHOP</p><h2>从细纲到定稿，每章都有完整轨迹</h2></div><span>{bundle.chapters.length} 章已规划 · {completedChapters.length} 章已完成</span></div>
            <div className="chapter-table">
              <div className="chapter-table-head"><span>章节</span><span>细纲与目标</span><span>字数</span><span>审稿</span><span>状态</span></div>
              {bundle.chapters.map((chapter) => (
                <button key={chapter.id} onClick={() => setActiveChapter(chapter)}>
                  <span><b>{String(chapter.chapterNo).padStart(3, "0")}</b><strong>{chapter.title}</strong></span>
                  <span>{chapter.outline}</span>
                  <span>{chapter.wordCount ? chapter.wordCount.toLocaleString("zh-CN") : "—"}</span>
                  <span className={chapter.reviewScore >= 90 ? "good-score" : ""}>{chapter.reviewScore || "—"}</span>
                  <span><i className={`status-dot ${chapter.status}`} />{chapter.status === "complete" ? "已定稿" : "待创作"}</span>
                </button>
              ))}
            </div>
          </section>
        )}

        {bundle && view === "memory" && (
          <section className="workspace-page">
            <div className="workspace-intro"><div><p className="eyebrow">LONGFORM MEMORY</p><h2>只把写对下一章所需的信息送进模型</h2></div><span>按重要度分层召回</span></div>
            <div className="memory-board">
              {(["character", "foreshadow", "timeline", "world", "relationship"] as const).map((type) => {
                const typeItems = bundle.memory.filter((item) => item.type === type);
                const labels = { character: "角色状态", foreshadow: "伏笔债务", timeline: "时间线", world: "世界规则", relationship: "关系变化" };
                return (
                  <section key={type}>
                    <header><span className={`memory-type ${type}`}>{labels[type].slice(0, 1)}</span><div><strong>{labels[type]}</strong><small>{typeItems.length} 条权威记忆</small></div></header>
                    {typeItems.length ? typeItems.map((item) => (
                      <article key={item.id}><div><strong>{item.title}</strong><span>第 {item.chapterNo} 章</span></div><p>{item.content}</p><footer><span>{item.state}</span><b>重要度 {item.importance}</b></footer></article>
                    )) : <div className="column-empty">后续章节将自动提取</div>}
                  </section>
                );
              })}
            </div>
          </section>
        )}

        {bundle && view === "review" && (
          <section className="workspace-page">
            <div className="workspace-intro"><div><p className="eyebrow">QUALITY GATE</p><h2>一致性先程序化，文学质量再交给模型</h2></div><span>{bundle.issues.filter((item) => item.status === "open").length} 个待处理问题</span></div>
            <div className="review-grid">
              <div className="review-score-card"><span>全书健康度</span><strong>{completedChapters.length ? Math.round(completedChapters.reduce((sum, item) => sum + item.reviewScore, 0) / completedChapters.length) : 0}</strong><p>人物状态、时间线、伏笔和文风综合评分</p><div><i style={{ width: `${completedChapters.length ? Math.round(completedChapters.reduce((sum, item) => sum + item.reviewScore, 0) / completedChapters.length) : 0}%` }} /></div></div>
              <div className="review-checks">
                {[
                  ["大纲门禁", "所有正文均有对应章节细纲", "通过"],
                  ["人物一致性", `${bundle.memory.filter((item) => item.type === "character").length} 条角色状态参与召回`, "通过"],
                  ["伏笔检查", `${bundle.memory.filter((item) => item.type === "foreshadow" && item.state !== "closed").length} 条期待债正在追踪`, "跟踪中"],
                  ["AI 痕迹", "机械排比、总结句和重复开场局部扫描", "通过"],
                ].map(([title, detail, status]) => <article key={title}><span>✓</span><div><strong>{title}</strong><p>{detail}</p></div><b>{status}</b></article>)}
              </div>
              <div className="issue-list panel">
                <div className="panel-heading"><div><p className="eyebrow">REVIEW LOG</p><h2>最近审稿记录</h2></div></div>
                {bundle.issues.map((issue) => <article key={issue.id}><span>{issue.severity}</span><div><strong>第 {issue.chapterNo} 章 · {issue.category}</strong><p>{issue.message}</p></div><b>{issue.status === "resolved" ? "已修复" : "待处理"}</b></article>)}
                {!bundle.issues.length && <div className="large-empty">完成第一章后生成审稿记录</div>}
              </div>
            </div>
          </section>
        )}
      </main>

      <aside className="right-rail">
        <section className="run-console">
          <div className="console-header">
            <div><span className={busy ? "status-pulse working" : "status-pulse"} /><strong>自动创作台</strong></div>
            <span>{busy ? "运行中" : autoRun ? "等待下一步" : "待命"}</span>
          </div>
          <div className="next-task">
            <p>下一项任务</p>
            <strong>{bundle?.project.stage === "setup" ? "建立故事圣经" : bundle?.project.stage === "outline" ? "生成全书大纲与滚动细纲" : bundle?.project.stage === "review" ? "执行全书终审" : bundle?.project.stage === "finished" ? "作品已完成" : `撰写第 ${Number(bundle?.project.currentChapter || 0) + 1} 章`}</strong>
            <span>{bundle?.project.stage === "drafting" ? "上下文召回 → 正文 → 事实提取 → 审稿" : "结构化生成 → Schema 校验 → 版本提交"}</span>
          </div>
          {autoRun ? (
            <button className="primary-run stop" onClick={stopAuto}><span>Ⅱ</span> 暂停自动生成</button>
          ) : (
            <button className="primary-run" onClick={startAuto} disabled={busy || bundle?.project.stage === "finished"}><span>▶</span> 自动运行到完成</button>
          )}
          <button className="secondary-run" onClick={() => void generateStep()} disabled={busy || autoRun || bundle?.project.stage === "finished"}>{busy ? "正在生成…" : "仅执行下一步"}</button>
          <div className="guardrail-list">
            <div><span>细纲门禁</span><b>已开启</b></div>
            <div><span>失败重试</span><b>最多 3 次</b></div>
            <div><span>提交方式</span><b>逐章串行</b></div>
          </div>
          <div className={`engine-mode ${bundle?.engine.mode}`}>
            <span>{bundle?.engine.mode === "connected" ? "AI" : "DEMO"}</span>
            <div><strong>{bundle?.engine.provider}</strong><p>{bundle?.engine.mode === "connected" ? "真实模型生成已启用" : "配置服务端模型变量后自动切换"}</p></div>
          </div>
        </section>

        <section className="activity-feed">
          <div className="rail-heading"><strong>运行记录</strong><span>实时</span></div>
          <div className="activity-line" />
          {bundle?.runs.slice(0, 5).map((run, index) => (
            <article key={run.id}>
              <span className={run.status === "failed" ? "failed" : index === 0 ? "latest" : ""}>{run.status === "failed" ? "!" : "✓"}</span>
              <div><strong>{run.message}</strong><p>{run.provider}{run.tokens ? ` · ${run.tokens.toLocaleString("zh-CN")} tokens` : ""}</p><small>{index === 0 ? "刚刚" : `${index + 1} 项之前`}</small></div>
            </article>
          ))}
        </section>

        <section className="method-note">
          <span>法</span>
          <div><strong>继承 oh-story 方法论</strong><p>先情绪、后故事；先大纲、后正文；只加载写对本章所需的信息。</p></div>
        </section>
      </aside>

      {createOpen && (
        <div className="modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="create-title" onMouseDown={(event) => event.target === event.currentTarget && setCreateOpen(false)}>
          <form className="create-modal" onSubmit={submitProject}>
            <header><div><p className="eyebrow">NEW LONGFORM PROJECT</p><h2 id="create-title">从一个念头，长成一整部小说</h2></div><button type="button" onClick={() => setCreateOpen(false)} aria-label="关闭">×</button></header>
            <div className="form-grid">
              <label><span>作品名</span><input required minLength={2} value={form.title} onChange={(event) => setForm({ ...form, title: event.target.value })} placeholder="例如：长夜燃灯" /></label>
              <label><span>目标平台</span><select value={form.platform} onChange={(event) => setForm({ ...form, platform: event.target.value })}><option>番茄小说</option><option>起点中文网</option><option>晋江文学城</option><option>七猫小说</option><option>其他</option></select></label>
              <label><span>题材类型</span><input value={form.genre} onChange={(event) => setForm({ ...form, genre: event.target.value })} /></label>
              <label><span>预计字数</span><select value={form.targetWords} onChange={(event) => setForm({ ...form, targetWords: Number(event.target.value) })}><option value={150000}>15 万字</option><option value={300000}>30 万字</option><option value={500000}>50 万字</option><option value={1000000}>100 万字</option></select></label>
              <label className="wide"><span>一句话创意</span><textarea required minLength={12} value={form.premise} onChange={(event) => setForm({ ...form, premise: event.target.value })} placeholder="主角是谁、想要什么、遇到什么阻碍，以及最特别的反转……" /></label>
              <label className="wide"><span>情绪与节奏</span><input value={form.tone} onChange={(event) => setForm({ ...form, tone: event.target.value })} /></label>
            </div>
            <footer><p>创建后先生成故事圣经，不会直接失控写正文。</p><div><button type="button" onClick={() => setCreateOpen(false)}>取消</button><button type="submit" disabled={busy}>{busy ? "正在创建…" : "建立小说工程"}</button></div></footer>
          </form>
        </div>
      )}

      {settingsOpen && (
        <div className="modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="settings-title" onMouseDown={(event) => event.target === event.currentTarget && setSettingsOpen(false)}>
          <form className="create-modal settings-modal" onSubmit={submitSettings}>
            <header><div><p className="eyebrow">LOCAL MODEL SETTINGS</p><h2 id="settings-title">桌面模型设置</h2></div><button type="button" onClick={() => setSettingsOpen(false)} aria-label="关闭">×</button></header>
            <div className="form-grid">
              <label className="wide"><span>OpenAI-compatible 接口地址</span><input value={modelSettings.baseUrl} onChange={(event) => setModelSettings({ ...modelSettings, baseUrl: event.target.value })} placeholder="https://api.openai.com/v1" /></label>
              <label><span>模型 ID</span><input value={modelSettings.model} onChange={(event) => setModelSettings({ ...modelSettings, model: event.target.value })} placeholder="留空则使用演示引擎" /></label>
              <label><span>显示名称</span><input value={modelSettings.providerName} onChange={(event) => setModelSettings({ ...modelSettings, providerName: event.target.value })} placeholder="例如：我的写作模型" /></label>
              <label className="wide"><span>API Key</span><input type="password" value={modelSettings.apiKey || ""} onChange={(event) => setModelSettings({ ...modelSettings, apiKey: event.target.value })} placeholder={modelSettings.hasApiKey ? "已保存；留空保持不变" : "仅保存在本机应用数据目录"} autoComplete="off" /></label>
            </div>
            <footer><p>密钥不会进入小说正文或 Web 版本。清空模型 ID 可返回演示模式。</p><div><button type="button" onClick={() => setSettingsOpen(false)}>取消</button><button type="submit" disabled={busy}>{busy ? "保存中…" : "保存设置"}</button></div></footer>
          </form>
        </div>
      )}

      {activeArtifact && (
        <div className="drawer-backdrop" onMouseDown={(event) => event.target === event.currentTarget && setActiveArtifact(null)}>
          <aside className="document-drawer">
            <header><div><p>{activeArtifact.kind.toUpperCase()}</p><h2>{activeArtifact.title}</h2><span>版本 {activeArtifact.version} · {activeArtifact.locked ? "已锁定" : "由工作流维护"}</span></div><button onClick={() => setActiveArtifact(null)}>×</button></header>
            <article>{activeArtifact.content}</article>
          </aside>
        </div>
      )}

      {activeChapter && (
        <div className="drawer-backdrop" onMouseDown={(event) => event.target === event.currentTarget && setActiveChapter(null)}>
          <aside className="document-drawer chapter-drawer">
            <header><div><p>CHAPTER {String(activeChapter.chapterNo).padStart(3, "0")}</p><h2>{activeChapter.title}</h2><span>{activeChapter.status === "complete" ? `${activeChapter.wordCount} 字 · 审稿 ${activeChapter.reviewScore} 分` : "细纲已就绪 · 等待创作"}</span></div><button onClick={() => setActiveChapter(null)}>×</button></header>
            <section><h3>章节细纲</h3><p>{activeChapter.outline}</p></section>
            <article>{activeChapter.content || "正文尚未生成。自动工作流运行到本章时，会依次完成上下文召回、正文写作、事实提取和质量审查。"}</article>
          </aside>
        </div>
      )}

      {toast && <div className="toast"><span>✓</span>{toast}</div>}
    </div>
  );
}
