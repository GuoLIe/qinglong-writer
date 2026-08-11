import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { api } from "./bridge";
import type {
  BrowserSessionStatus, Chapter, ChapterRevision, ChapterAssistMessage, ChapterAssistResponse, CreateProjectInput, CreateScanJobInput, ModelConversation, ModelProfile,
  PremiseChatMessage, ProjectBundle, ProjectKind, SaveModelProfileInput, ScanBundle, ScanJob, SkillDefinition, SkillVersion,
  StoryProject, TrashItem, UpdateChapterInput, FreeContextType, FreeMessage, FreeMode, FreeSession, FreeSessionBundle,
  MediaProfile, SaveMediaProfileInput, VideoAsset, VideoProductionState, VideoScene,
} from "./types";

type Workspace = "project" | "free" | "scan" | "skills" | "trash" | "models" | "conversations";
type ProjectView = "overview" | "chapters" | "memory" | "review" | "video";

const stageNames: Record<string, string> = {
  setup: "故事圣经", outline: "全书架构", drafting: "逐章写作", review: "全书终审",
  short_concept: "短篇创作卡", short_outline: "分节大纲", short_drafting: "分节写作", short_review: "短篇终审", finished: "创作完成",
};
const platformNames: Record<string, string> = { qidian: "起点", fanqie: "番茄", qimao: "七猫", jjwxc: "晋江", ciweimao: "刺猬猫" };
const entityNames: Record<string, string> = { project: "项目", chapter: "章节", artifact: "文档", memory: "记忆", issue: "审稿记录", run: "运行记录", scan_job: "扫榜任务", scan_report: "扫榜报告", skill_version: "Skill 版本", model_profile: "模型档案" };

const longForm: CreateProjectInput = { title: "", genre: "都市异能", platform: "番茄小说", premise: "", tone: "强情节、快节奏、悬念递进", targetWords: 300000, kind: "long" };
const shortForm: CreateProjectInput = { title: "", genre: "情感反转", platform: "知乎盐选", premise: "", tone: "高情绪密度、单线推进、反转克制", targetWords: 12000, kind: "short", shortSpec: { targetEmotion: "压抑后的释然", pointOfView: "第一人称", platformTemplate: "知乎盐选", workflowMode: "guided", sectionCount: 10 } };
const shortGenreGroups = [
  { label: "现实情感", options: ["情感反转", "现实婚姻", "家庭伦理", "亲情治愈", "女性成长", "职场成长"] },
  { label: "言情爽文", options: ["现代言情", "古代言情", "甜宠", "追妻火葬场", "豪门恩怨", "重生复仇", "先婚后爱"] },
  { label: "悬疑惊悚", options: ["悬疑推理", "刑侦探案", "惊悚恐怖", "规则怪谈", "民间奇闻", "脑洞悬疑"] },
  { label: "都市脑洞", options: ["都市脑洞", "系统爽文", "直播文", "娱乐圈", "无限流"] },
  { label: "古风幻想", options: ["宫斗宅斗", "古代权谋", "仙侠奇缘", "历史传奇"] },
  { label: "科幻末世", options: ["科幻脑洞", "末世求生", "未来世界"] },
  { label: "轻松其他", options: ["校园青春", "轻松日常", "无CP成长", "其他题材"] },
] as const;
const initialScan: CreateScanJobInput = { platform: "qidian", rankType: "yuepiao", channel: "male", sampleLimit: 20, detailDepth: "list" };
const initialProfile: SaveModelProfileInput = { name: "新模型档案", baseUrl: "https://api.openai.com/v1", model: "", providerName: "OpenAI 兼容服务", adapterMode: "openai", apiKey: "", isDefault: false, requestIntervalMs: 3000 };
const initialMediaProfile: SaveMediaProfileInput = { name: "OpenAI 图像生成", capability: "image", providerName: "OpenAI 兼容媒体服务", adapterMode: "openai", baseUrl: "https://api.openai.com/v1", model: "gpt-image-1.5", size: "1024x1536", apiKey: "", isDefault: true };

function wordLabel(value: number) { return value >= 10000 ? `${(value / 10000).toFixed(value % 10000 ? 1 : 0)} 万` : String(value); }
function dateLabel(value: string | null) { return value ? new Date(value).toLocaleString("zh-CN", { month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" }) : "—"; }
function errorText(error: unknown) { return error instanceof Error ? error.message : String(error || "操作失败"); }
export function Studio() {
  const [workspace, setWorkspace] = useState<Workspace>("project");
  const [projectView, setProjectView] = useState<ProjectView>("overview");
  const [projects, setProjects] = useState<StoryProject[]>([]);
  const [bundle, setBundle] = useState<ProjectBundle | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [autoRun, setAutoRun] = useState(false);
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  const [createKind, setCreateKind] = useState<ProjectKind | null>(null);
  const [projectForm, setProjectForm] = useState<CreateProjectInput>(longForm);
  const [premiseHistory, setPremiseHistory] = useState<PremiseChatMessage[]>([]);
  const [premiseChatInput, setPremiseChatInput] = useState("");
  const [premiseReply, setPremiseReply] = useState("");
  const [premiseAlternatives, setPremiseAlternatives] = useState<string[]>([]);
  const [premiseBusy, setPremiseBusy] = useState(false);
  const [activeArtifact, setActiveArtifact] = useState<ProjectBundle["artifacts"][number] | null>(null);
  const [editingChapter, setEditingChapter] = useState<Chapter | null>(null);
  const [chapterForm, setChapterForm] = useState<UpdateChapterInput>({ title: "", outline: "", content: "", summary: "" });
  const [revisions, setRevisions] = useState<ChapterRevision[]>([]);
  const [chapterAiHistory, setChapterAiHistory] = useState<ChapterAssistMessage[]>([]);
  const [chapterAiInput, setChapterAiInput] = useState("");
  const [chapterAiBusy, setChapterAiBusy] = useState(false);
  const [chapterAiProposal, setChapterAiProposal] = useState<ChapterAssistResponse | null>(null);
  const [deslopBusyChapterId, setDeslopBusyChapterId] = useState<string | null>(null);
  const autoTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const [scanJobs, setScanJobs] = useState<ScanJob[]>([]);
  const [scanForm, setScanForm] = useState<CreateScanJobInput>(initialScan);
  const [scanBundle, setScanBundle] = useState<ScanBundle | null>(null);
  const [browserStatus, setBrowserStatus] = useState<BrowserSessionStatus | null>(null);

  const [skills, setSkills] = useState<SkillDefinition[]>([]);
  const [selectedSkill, setSelectedSkill] = useState<SkillDefinition | null>(null);
  const [skillVersions, setSkillVersions] = useState<SkillVersion[]>([]);
  const [editingVersion, setEditingVersion] = useState<SkillVersion | null>(null);
  const [profiles, setProfiles] = useState<ModelProfile[]>([]);
  const [modelTab, setModelTab] = useState<"writing" | "media">("writing");
  const [mediaProfiles, setMediaProfiles] = useState<MediaProfile[]>([]);
  const [profileForm, setProfileForm] = useState<SaveModelProfileInput>(initialProfile);
  const [trash, setTrash] = useState<TrashItem[]>([]);
  const [conversations, setConversations] = useState<ModelConversation[]>([]);
  const [freeSessions, setFreeSessions] = useState<FreeSession[]>([]);
  const [freeBundle, setFreeBundle] = useState<FreeSessionBundle | null>(null);
  const [freeInput, setFreeInput] = useState("");
  const [freeBusy, setFreeBusy] = useState(false);
  const [freeConvertBusy, setFreeConvertBusy] = useState(false);
  const [freeDraftTitle, setFreeDraftTitle] = useState("未命名自由创作");
  const [videoProduction, setVideoProduction] = useState<VideoProductionState | null>(null);
  const [videoBusy, setVideoBusy] = useState(false);
  const [videoActionKey, setVideoActionKey] = useState<string | null>(null);
  const [mediaProfileForm, setMediaProfileForm] = useState<SaveMediaProfileInput>(initialMediaProfile);
  const [mediaProfileBusy, setMediaProfileBusy] = useState(false);
  const [videoPreview, setVideoPreview] = useState<{ title: string; url: string; mimeType: string; assetId: string } | null>(null);
  const [pendingComposeSceneIds, setPendingComposeSceneIds] = useState<string[]>([]);
  const activeProjectIdRef = useRef<string | null>(null);
  const videoActionTokenRef = useRef(0);
  const videoLoadTokenRef = useRef(0);

  const notify = (value: string) => { setMessage(value); window.setTimeout(() => setMessage(""), 4000); };
  const fail = (reason: unknown) => setError(errorText(reason));

  const loadProjects = useCallback(async (selectId?: string) => {
    const result = await api.listProjects();
    setProjects(result.projects);
    const target = selectId || bundle?.project.id || result.projects[0]?.id;
    if (target && result.projects.some((project) => project.id === target)) setBundle(await api.getProject(target));
    else setBundle(null);
  }, [bundle?.project.id]);

  useEffect(() => {
    void loadProjects().catch(fail).finally(() => setLoading(false));
    return () => { if (autoTimer.current) clearTimeout(autoTimer.current); };
  }, []);

  useEffect(() => {
    activeProjectIdRef.current = bundle?.project.id || null;
  }, [bundle?.project.id]);

  useEffect(() => {
    const handleOfficialLink = (event: MouseEvent) => {
      const anchor = (event.target as HTMLElement | null)?.closest<HTMLAnchorElement>("a.official-link");
      if (!anchor) return;
      const url = anchor.href;
      if (!["https://chat.deepseek.com/", "https://chatglm.cn/main/alltoolsdetail?lang=zh"].includes(url)) return;
      event.preventDefault();
      void api.openOfficialUrl(url).catch(fail);
    };
    document.addEventListener("click", handleOfficialLink);
    return () => document.removeEventListener("click", handleOfficialLink);
  }, []);

  const selectProject = async (projectId: string) => {
    activeProjectIdRef.current = projectId;
    videoActionTokenRef.current += 1;
    videoLoadTokenRef.current += 1;
    setLoading(true); setError(""); setWorkspace("project"); setProjectView("overview");
    setVideoProduction(null); setVideoPreview(null); setPendingComposeSceneIds([]); setVideoActionKey(null);
    try { setBundle(await api.getProject(projectId)); } catch (reason) { fail(reason); } finally { setLoading(false); }
  };

  const generate = useCallback(async () => {
    if (!bundle || busy || bundle.project.stage === "finished") return;
    setBusy(true); setError("");
    try {
      const result = await api.generate(bundle.project.id); setBundle(result);
      setProjects((items) => items.map((item) => item.id === result.project.id ? result.project : item));
      notify(result.runs[0]?.message || "本阶段已完成");
      if (result.project.stage === "finished" || result.project.status === "finished") setAutoRun(false);
    } catch (reason) { setAutoRun(false); fail(reason); await loadProjects(bundle.project.id).catch(() => undefined); }
    finally { setBusy(false); }
  }, [bundle, busy, loadProjects]);

  useEffect(() => {
    if (!autoRun || busy || !bundle || bundle.project.stage === "finished") return;
    autoTimer.current = setTimeout(() => void generate(), 600);
    return () => { if (autoTimer.current) clearTimeout(autoTimer.current); };
  }, [autoRun, busy, bundle, generate]);

  const openCreate = (kind: ProjectKind) => {
    setCreateKind(kind);
    setProjectForm(kind === "short" ? structuredClone(shortForm) : { ...longForm });
    setPremiseHistory([]);
    setPremiseChatInput("");
    setPremiseReply("");
    setPremiseAlternatives([]);
  };
  const assistPremise = async (instruction: string) => {
    const trimmed = instruction.trim();
    if (!trimmed || premiseBusy) return;
    setPremiseBusy(true); setError("");
    try {
      const result = await api.assistPremise({
        kind: projectForm.kind,
        title: projectForm.title,
        genre: projectForm.genre,
        platform: projectForm.platform,
        tone: projectForm.tone,
        targetWords: projectForm.targetWords,
        currentPremise: projectForm.premise,
        instruction: trimmed,
        history: premiseHistory,
      });
      setProjectForm((current) => ({ ...current, premise: result.premise }));
      setPremiseAlternatives(result.alternatives);
      setPremiseReply(result.reply);
      setPremiseHistory((items) => [...items, { role: "user" as const, content: trimmed }, { role: "assistant" as const, content: result.reply }].slice(-12));
      setPremiseChatInput("");
    } catch (reason) { fail(reason); } finally { setPremiseBusy(false); }
  };
  const generatePremise = () => void assistPremise("请自动生成 3 个差异化的一句话创意候选，优先选择最适合当前题材、平台和篇幅的一条。");
  const submitPremiseChat = () => {
    if (!premiseChatInput.trim()) return;
    void assistPremise(premiseChatInput);
  };
  const submitProject = async (event: FormEvent) => {
    event.preventDefault(); setBusy(true); setError("");
    try {
      const result = await api.createProject(projectForm); setBundle(result); setProjects((items) => [result.project, ...items]);
      setCreateKind(null); setWorkspace("project"); setProjectView("overview"); notify(`${result.project.kind === "short" ? "短篇" : "长篇"}项目已建立`);
      if (result.project.kind === "short" && result.shortSpec?.workflowMode === "one_click") setAutoRun(true);
    } catch (reason) { fail(reason); } finally { setBusy(false); }
  };

  const removeEntity = async (entityType: string, entityId: string, name: string) => {
    if (!confirm(`将“${name}”移入回收站？可以随时恢复。`)) return;
    try {
      await api.remove(entityType, entityId); notify("已移入回收站");
      if (entityType === "project") await loadProjects(projects.find((project) => project.id !== entityId)?.id);
      else if (bundle && ["chapter", "artifact", "memory", "issue", "run"].includes(entityType)) setBundle(await api.getProject(bundle.project.id));
      if (workspace === "scan") await loadScans();
      if (workspace === "skills" && selectedSkill) await selectSkill(selectedSkill);
      if (workspace === "models") {
        setProfiles(await api.modelProfiles());
        setMediaProfiles(await api.mediaProfiles());
      }
    } catch (reason) { fail(reason); }
  };

  const openChapter = async (chapter: Chapter) => {
    setEditingChapter(chapter); setChapterForm({ title: chapter.title, outline: chapter.outline, content: chapter.content, summary: chapter.summary });
    setChapterAiHistory([]); setChapterAiInput(""); setChapterAiProposal(null);
    try { setRevisions(await api.chapterRevisions(chapter.id)); } catch (reason) { fail(reason); }
  };
  const saveChapter = async (event: FormEvent) => {
    event.preventDefault(); if (!editingChapter) return; setBusy(true);
    try {
      const result = await api.updateChapter(editingChapter.id, chapterForm); setBundle(result);
      const current = result.chapters.find((item) => item.id === editingChapter.id) || null; setEditingChapter(current);
      setRevisions(await api.chapterRevisions(editingChapter.id)); notify("章节已保存，新版本已记录；摘要和记忆已标记为待重分析");
    } catch (reason) { fail(reason); } finally { setBusy(false); }
  };
  const restoreRevision = async (revisionId: string) => {
    if (!editingChapter || !confirm("恢复此版本？当前内容也会保留为一个历史版本。")) return;
    try {
      const result = await api.restoreChapterRevision(editingChapter.id, revisionId); setBundle(result);
      const current = result.chapters.find((item) => item.id === editingChapter.id)!; setEditingChapter(current);
      setChapterForm({ title: current.title, outline: current.outline, content: current.content, summary: current.summary }); setRevisions(await api.chapterRevisions(current.id)); notify("历史版本已恢复");
    } catch (reason) { fail(reason); }
  };
  const reanalyze = async (chapterId: string) => {
    setBusy(true); try { const result = await api.reanalyzeChapter(chapterId); setBundle(result); const current = result.chapters.find((item) => item.id === chapterId) || null; setEditingChapter(current); if (current) setChapterForm({ title: current.title, outline: current.outline, content: current.content, summary: current.summary }); notify("摘要、记忆与审稿结果已重建"); } catch (reason) { fail(reason); } finally { setBusy(false); }
  };

  const deslopChapter = async (chapter: Chapter) => {
    if (!chapter.content.trim() || deslopBusyChapterId) return;
    setDeslopBusyChapterId(chapter.id); setError("");
    try {
      const result = await api.deslopChapter({ chapterId: chapter.id });
      setBundle(result);
      setProjects((items) => items.map((item) => item.id === result.project.id ? result.project : item));
      const current = result.chapters.find((item) => item.id === chapter.id) || null;
      if (editingChapter?.id === chapter.id && current) {
        setEditingChapter(current);
        setChapterForm({ title: current.title, outline: current.outline, content: current.content, summary: current.summary });
        setRevisions(await api.chapterRevisions(current.id));
      }
      notify("已调用当前激活的去 AI Skill，正文已生成新版本");
    } catch (reason) { fail(reason); } finally { setDeslopBusyChapterId(null); }
  };
  const askChapterAi = async (action: "consult" | "rewrite", overrideInstruction?: string) => {
    if (!editingChapter || chapterAiBusy) return;
    const instruction = (overrideInstruction ?? chapterAiInput).trim();
    if (!instruction) return;
    setChapterAiBusy(true); setError("");
    try {
      const result = await api.assistChapter({
        chapterId: editingChapter.id,
        instruction,
        action,
        ...chapterForm,
        history: chapterAiHistory,
        modelProfileId: null,
      });
      setChapterAiHistory((items) => [...items, { role: "user" as const, content: instruction }, { role: "assistant" as const, content: result.reply }].slice(-16));
      setChapterAiProposal(result);
      setChapterAiInput("");
    } catch (reason) { fail(reason); } finally { setChapterAiBusy(false); }
  };
  const applyChapterAiProposal = () => {
    if (!chapterAiProposal) return;
    setChapterForm((current) => ({
      title: chapterAiProposal.proposedTitle || current.title,
      outline: chapterAiProposal.proposedOutline || current.outline,
      content: chapterAiProposal.proposedContent || current.content,
      summary: chapterAiProposal.proposedSummary || current.summary,
    }));
    notify("AI 修改稿已应用到编辑器，请检查后点击“保存新版本”");
  };

  const loadScans = async (selectedId?: string) => {
    const jobs = await api.scans(); setScanJobs(jobs); const id = selectedId || scanBundle?.job.id || jobs[0]?.id; if (id && jobs.some((job) => job.id === id)) setScanBundle(await api.scan(id)); else setScanBundle(null);
  };
  const loadFree = async (selectedId?: string) => {
    const sessions = await api.freeSessions();
    setFreeSessions(sessions);
    const id = selectedId || freeBundle?.session.id || sessions[0]?.id;
    if (id && sessions.some((session) => session.id === id)) setFreeBundle(await api.freeSession(id));
    else setFreeBundle(null);
  };
  const createFree = async () => {
    try {
      const created = await api.createFreeSession({
        title: freeDraftTitle,
        mode: "inspiration",
        contextType: bundle ? "project" : "none",
        projectId: bundle?.project.id || null,
        customContext: "",
        modelProfileId: profiles.find((profile) => profile.isDefault)?.id || profiles[0]?.id || null,
      });
      setFreeSessions((items) => [created.session, ...items]);
      setFreeBundle(created);
      setFreeDraftTitle("未命名自由创作");
      notify("自由创作会话已创建");
    } catch (reason) { fail(reason); }
  };
  const updateFree = async (patch: Partial<FreeSession>) => {
    if (!freeBundle) return;
    try {
      const session = await api.updateFreeSession(freeBundle.session.id, {
        title: patch.title ?? freeBundle.session.title,
        mode: (patch.mode ?? freeBundle.session.mode) as FreeMode,
        contextType: (patch.contextType ?? freeBundle.session.contextType) as FreeContextType,
        projectId: patch.projectId === undefined ? freeBundle.session.projectId : patch.projectId,
        customContext: patch.customContext ?? freeBundle.session.customContext,
        modelProfileId: patch.modelProfileId === undefined ? freeBundle.session.modelProfileId : patch.modelProfileId,
        pinned: patch.pinned ?? freeBundle.session.pinned,
      });
      setFreeBundle((current) => current ? { ...current, session } : current);
      setFreeSessions((items) => items.map((item) => item.id === session.id ? session : item));
    } catch (reason) { fail(reason); }
  };
  const sendFree = async () => {
    const content = freeInput.trim();
    if (!content || !freeBundle || freeBusy) return;
    setFreeBusy(true); setError("");
    try {
      setFreeInput("");
      const result = await api.sendFreeMessage(freeBundle.session.id, content);
      setFreeBundle(result);
      setFreeSessions((items) => items.map((item) => item.id === result.session.id ? result.session : item));
    } catch (reason) { setFreeInput(content); fail(reason); } finally { setFreeBusy(false); }
  };
  const deleteFreeSession = async (session: FreeSession) => {
    if (!confirm(`删除“${session.title}”及其中的全部消息？此操作无法撤销。`)) return;
    try {
      await api.deleteFreeSession(session.id);
      const remaining = freeSessions.filter((item) => item.id !== session.id);
      setFreeSessions(remaining);
      if (freeBundle?.session.id === session.id) setFreeBundle(remaining[0] ? await api.freeSession(remaining[0].id) : null);
      notify("自由创作会话已删除");
    } catch (reason) { fail(reason); }
  };
  const deleteFreeMessage = async (message: FreeMessage) => {
    if (!freeBundle || !confirm("删除这条消息？")) return;
    try {
      await api.deleteFreeMessage(message.id);
      setFreeBundle((current) => current ? { ...current, messages: current.messages.filter((item) => item.id !== message.id) } : current);
      notify("消息已删除");
    } catch (reason) { fail(reason); }
  };
  const saveFreeReply = async (message: FreeMessage) => {
    if (!bundle) { notify("请先打开一个项目，再保存到项目文档"); return; }
    const title = prompt("文档标题", `${freeBundle?.session.title || "自由创作"}片段`);
    if (title === null) return;
    try {
      await api.saveFreeMessageAsArtifact({ messageId: message.id, projectId: bundle.project.id, title, kind: `free_note_${message.id}` });
      setBundle(await api.getProject(bundle.project.id));
      notify("回复已保存到项目核心文档");
    } catch (reason) { fail(reason); }
  };
  const convertFreeToProject = async (kind: ProjectKind) => {
    if (!freeBundle || freeConvertBusy) return;
    const label = kind === "short" ? "短篇" : "长篇";
    if (!confirm(`将“${freeBundle.session.title}”自动解析为${label}小说项目？\n系统会新建项目，不会覆盖现有项目。`)) return;
    setFreeConvertBusy(true); setError("");
    try {
      const result = await api.createProjectFromFreeSession(freeBundle.session.id, kind);
      setBundle(result);
      setProjects((items) => [result.project, ...items.filter((item) => item.id !== result.project.id)]);
      setWorkspace("project"); setProjectView("overview");
      notify(`已从自由会话创建${label}项目：${result.project.title}`);
    } catch (reason) { fail(reason); } finally { setFreeConvertBusy(false); }
  };
  const loadVideoProduction = async (projectId: string) => {
    const token = ++videoLoadTokenRef.current;
    setVideoBusy(true); setError("");
    try {
      const hasActiveRemoteJobs = videoProduction?.workbench.projectId === projectId
        && videoProduction.jobs.some((job) => ["queued", "in_progress"].includes(job.status) && job.remoteJobId);
      const result = hasActiveRemoteJobs ? await api.refreshVideoJobs(projectId) : await api.videoProduction(projectId);
      if (token === videoLoadTokenRef.current && result.workbench.projectId === activeProjectIdRef.current) setVideoProduction(result);
    } catch (reason) { if (token === videoLoadTokenRef.current) fail(reason); }
    finally { if (token === videoLoadTokenRef.current) setVideoBusy(false); }
  };
  const openProjectView = async (view: ProjectView) => {
    setProjectView(view);
    if (view === "video" && bundle) {
      await loadVideoProduction(bundle.project.id);
    }
  };
  const runVideoAction = async (key: string, action: () => Promise<VideoProductionState>, success: string) => {
    if (videoActionKey) return null;
    const token = ++videoActionTokenRef.current;
    setVideoActionKey(key); setError("");
    try {
      const result = await action();
      if (token !== videoActionTokenRef.current || result.workbench.projectId !== activeProjectIdRef.current) return null;
      setVideoProduction(result);
      if (success) notify(success);
      return result;
    } catch (reason) {
      if (token === videoActionTokenRef.current) fail(reason);
      return null;
    } finally {
      if (token === videoActionTokenRef.current) setVideoActionKey(null);
    }
  };
  const saveMediaProfile = async (event: FormEvent) => {
    event.preventDefault();
    if (mediaProfileBusy || videoActionKey) return;
    setMediaProfileBusy(true); setError("");
    try {
      const saved = await api.saveMediaProfile(mediaProfileForm);
      setMediaProfiles(await api.mediaProfiles());
      if (bundle) {
        const result = await api.videoProduction(bundle.project.id);
        if (result.workbench.projectId === activeProjectIdRef.current) setVideoProduction(result);
      }
      setMediaProfileForm(saved.capability === "image" ? initialMediaProfile : { ...initialMediaProfile, name: "OpenAI 视频生成", capability: "video", model: "sora-2", size: "720x1280" });
      notify(saved.hasApiKey ? "媒体模型已保存，API Key 已安全保留在系统凭据库" : "媒体模型已保存；生成前还需要补充 API Key");
    } catch (reason) { fail(reason); }
    finally { setMediaProfileBusy(false); }
  };
  const chooseMediaProfile = async (capability: "image" | "video", profileId: string) => {
    if (!bundle || !videoProduction) return;
    await runVideoAction("video-settings", () => api.saveVideoSettings(
      bundle.project.id,
      capability === "image" ? (profileId || null) : videoProduction.settings.imageProfileId,
      capability === "video" ? (profileId || null) : videoProduction.settings.videoProfileId,
    ), "视频模型选择已保存");
  };
  const openMediaModels = () => {
    setModelTab("media");
    void openWorkspace("models");
  };
  const editMediaProfile = (profile: MediaProfile) => {
    setMediaProfileForm({
      id: profile.id,
      name: profile.name,
      capability: profile.capability,
      providerName: profile.providerName,
      adapterMode: profile.adapterMode,
      baseUrl: profile.baseUrl,
      model: profile.model,
      size: profile.size,
      apiKey: "",
      isDefault: profile.isDefault,
    });
  };
  const deleteMediaProfile = async (profile: MediaProfile) => {
    if (mediaProfileBusy || videoActionKey || !confirm(`删除媒体模型档案“${profile.name}”？已生成的素材会保留。`)) return;
    setMediaProfileBusy(true); setError("");
    try {
      await api.deleteMediaProfile(profile.id);
      setMediaProfiles(await api.mediaProfiles());
      if (bundle) {
        const result = await api.videoProduction(bundle.project.id);
        if (result.workbench.projectId === activeProjectIdRef.current) setVideoProduction(result);
      }
      if (mediaProfileForm.id === profile.id) setMediaProfileForm(initialMediaProfile);
      notify("媒体模型档案已删除");
    } catch (reason) { fail(reason); }
    finally { setMediaProfileBusy(false); }
  };
  const importCharacterReference = async (projectId: string, characterId: string, characterName: string) => {
    if (videoActionKey) return;
    const token = ++videoActionTokenRef.current;
    setVideoActionKey(`import-${characterId}`); setError("");
    try {
      const result = await api.importCharacterReference(projectId, characterId);
      if (!result || token !== videoActionTokenRef.current || result.workbench.projectId !== activeProjectIdRef.current) return;
      setVideoProduction(result);
      notify(`“${characterName}”参考图已导入`);
    } catch (reason) { if (token === videoActionTokenRef.current) fail(reason); }
    finally { if (token === videoActionTokenRef.current) setVideoActionKey(null); }
  };
  const previewVideoAsset = async (asset: VideoAsset, title: string) => {
    if (videoActionKey) return;
    const token = ++videoActionTokenRef.current;
    setVideoActionKey(`preview-${asset.id}`); setError("");
    try {
      const url = convertFileSrc(await api.videoAssetPreviewPath(asset.id));
      if (token === videoActionTokenRef.current && asset.projectId === activeProjectIdRef.current) setVideoPreview({ title, url, mimeType: asset.mimeType, assetId: asset.id });
    } catch (reason) { if (token === videoActionTokenRef.current) fail(reason); }
    finally { if (token === videoActionTokenRef.current) setVideoActionKey(null); }
  };
  const exportVideoAsset = async (asset: VideoAsset) => {
    if (videoActionKey) return;
    const token = ++videoActionTokenRef.current;
    setVideoActionKey(`export-${asset.id}`); setError("");
    try {
      const path = await api.exportVideoAsset(asset.id);
      if (token === videoActionTokenRef.current && path) notify(`素材已导出到 ${path}`);
    } catch (reason) { if (token === videoActionTokenRef.current) fail(reason); }
    finally { if (token === videoActionTokenRef.current) setVideoActionKey(null); }
  };
  const runScenePipeline = async (scene: VideoScene) => {
    if (!bundle || !videoProduction || videoActionKey) return;
    const projectId = bundle.project.id;
    const imageProfileId = videoProduction.settings.imageProfileId;
    const videoProfileId = videoProduction.settings.videoProfileId;
    if (!imageProfileId || !videoProfileId) { setError("请先选择图像模型和视频模型"); return; }
    if (!confirm(`将为“第 ${scene.chapterNo} 章 · ${scene.title}”自动生成缺失的人物定妆图、分镜图和镜头视频。\n这会调用外部模型并产生费用，是否继续？`)) return;
    const token = ++videoActionTokenRef.current;
    setVideoActionKey(`pipeline-${scene.id}`); setError("");
    try {
      let current = videoProduction;
      const stillCurrent = () => token === videoActionTokenRef.current && activeProjectIdRef.current === projectId;
      const assetFor = (state: VideoProductionState, type: VideoAsset["assetType"], entityId: string) => state.assets.find((asset) => asset.assetType === type && asset.entityId === entityId);
      const consistencyKeys = new Set(scene.shots.flatMap((shot) => shot.consistencyKeys));
      const sceneCharacters = current.workbench.characters.filter((character) => consistencyKeys.has(character.consistencyKey));
      for (const character of sceneCharacters) {
        const asset = assetFor(current, "character_reference", character.id);
        if (!(asset?.status === "complete" && asset.hasFile)) {
          if (asset && ["queued", "in_progress"].includes(asset.status)) throw new Error(`人物“${character.name}”已有任务正在进行，请稍后重试`);
          current = await api.generateCharacterReference(projectId, character.id, imageProfileId);
          if (!stillCurrent()) return;
          setVideoProduction(current);
        }
      }
      for (const shot of scene.shots) {
        const asset = assetFor(current, "storyboard_image", shot.id);
        if (!(asset?.status === "complete" && asset.hasFile)) {
          if (asset && ["queued", "in_progress"].includes(asset.status)) throw new Error(`镜头 ${shot.index} 的分镜任务正在进行，请稍后重试`);
          current = await api.generateStoryboardImage(projectId, shot.id, imageProfileId);
          if (!stillCurrent()) return;
          setVideoProduction(current);
        }
      }
      for (const shot of scene.shots) {
        const asset = assetFor(current, "shot_video", shot.id);
        if (!(asset?.status === "complete" && asset.hasFile)) {
          if (asset && ["queued", "in_progress"].includes(asset.status)) continue;
          current = await api.startShotVideo(projectId, shot.id, videoProfileId);
          if (!stillCurrent()) return;
          setVideoProduction(current);
        }
      }
      if (!stillCurrent()) return;
      setPendingComposeSceneIds((items) => items.includes(scene.id) ? items : [...items, scene.id]);
      notify("本场素材任务已提交；完成后青龙会自动合成场景视频");
    } catch (reason) { if (token === videoActionTokenRef.current) fail(reason); }
    finally { if (token === videoActionTokenRef.current) setVideoActionKey(null); }
  };
  const hasActiveVideoJobs = Boolean(videoProduction?.jobs.some((job) => ["queued", "in_progress"].includes(job.status)));
  useEffect(() => {
    const projectId = bundle?.project.id;
    if (projectView !== "video" || !projectId || !hasActiveVideoJobs) return;
    let cancelled = false;
    let timer: number | undefined;
    let failures = 0;
    const schedule = (delay: number) => {
      if (!cancelled) timer = window.setTimeout(() => void poll(), delay);
    };
    const poll = async () => {
      try {
        const result = await api.refreshVideoJobs(projectId);
        if (cancelled || result.workbench.projectId !== activeProjectIdRef.current) return;
        setVideoProduction(result);
        failures = 0;
        if (result.jobs.some((job) => ["queued", "in_progress"].includes(job.status))) schedule(5000);
      } catch (reason) {
        if (cancelled) return;
        failures += 1;
        setError(errorText(reason));
        schedule(Math.min(30000, 5000 * (2 ** Math.min(failures, 3))));
      }
    };
    schedule(1500);
    return () => { cancelled = true; if (timer !== undefined) window.clearTimeout(timer); };
  }, [projectView, bundle?.project.id, hasActiveVideoJobs]);
  useEffect(() => {
    if (!bundle || !videoProduction || videoActionKey || pendingComposeSceneIds.length === 0) return;
    const readySceneId = pendingComposeSceneIds.find((sceneId) => {
      const scene = videoProduction.workbench.scenes.find((item) => item.id === sceneId);
      return Boolean(scene?.shots.length) && scene!.shots.every((shot) => videoProduction.assets.some((asset) => asset.assetType === "shot_video" && asset.entityId === shot.id && asset.status === "complete" && asset.hasFile));
    });
    if (!readySceneId) return;
    setPendingComposeSceneIds((items) => items.filter((id) => id !== readySceneId));
    const token = ++videoActionTokenRef.current;
    const projectId = bundle.project.id;
    setVideoActionKey(`compose-${readySceneId}`);
    void api.composeSceneVideo(projectId, readySceneId)
      .then((result) => { if (token === videoActionTokenRef.current && result.workbench.projectId === activeProjectIdRef.current) { setVideoProduction(result); notify("本场镜头已自动合成为 MP4"); } })
      .catch((reason) => { if (token === videoActionTokenRef.current) fail(reason); })
      .finally(() => { if (token === videoActionTokenRef.current) setVideoActionKey(null); });
  }, [bundle?.project.id, videoProduction, videoActionKey, pendingComposeSceneIds.join("|")]);
  const openWorkspace = async (next: Workspace) => {
    setWorkspace(next); setError("");
    try {
      if (next === "scan") { await Promise.all([loadScans(), api.browserStatus().then(setBrowserStatus)]); }
      if (next === "skills") { const [items, modelItems] = await Promise.all([api.skills(), api.modelProfiles()]); setSkills(items); setProfiles(modelItems); if (items[0] && !selectedSkill) await selectSkill(items[0], items); }
      if (next === "trash") setTrash(await api.trash());
      if (next === "models") {
        const [modelItems, mediaItems] = await Promise.all([api.modelProfiles(), api.mediaProfiles()]);
        setProfiles(modelItems);
        setMediaProfiles(mediaItems);
      }
      if (next === "conversations") setConversations(await api.conversations());
      if (next === "free") {
        const [modelItems] = await Promise.all([api.modelProfiles(), loadFree()]);
        setProfiles(modelItems);
      }
    } catch (reason) { fail(reason); }
  };

  useEffect(() => {
    if (workspace !== "scan" || !scanJobs.some((job) => job.status === "running")) return;
    const timer = setInterval(() => void loadScans().catch(() => undefined), 1400);
    return () => clearInterval(timer);
  }, [workspace, scanJobs.some((job) => job.status === "running"), scanBundle?.job.id]);

  const submitScan = async (event: FormEvent) => {
    event.preventDefault(); setBusy(true);
    try {
      const job = await api.createScan(scanForm);
      const runningJob: ScanJob = { ...job, status: "running", progress: 5, message: "正在启动独立浏览器" };
      setScanJobs((items) => [runningJob, ...items.filter((item) => item.id !== job.id)]);
      setScanBundle({ job: runningJob, entries: [], report: null });
      notify("扫榜任务已创建，正在运行");
      void api.runScan(job.id).then((result) => { setScanBundle(result); void loadScans(job.id); }).catch((reason) => { fail(reason); void loadScans(job.id); });
    } catch (reason) { fail(reason); } finally { setBusy(false); }
  };

  const selectSkill = async (skill: SkillDefinition, available = skills) => {
    const actual = available.find((item) => item.id === skill.id) || skill; setSelectedSkill(actual);
    const versions = await api.skillVersions(actual.id); setSkillVersions(versions); setEditingVersion(versions.find((item) => item.id === actual.activeVersionId) || versions[0] || null);
  };
  const refreshSkills = async (skillId?: string) => {
    const items = await api.skills(); setSkills(items); const target = items.find((item) => item.id === (skillId || selectedSkill?.id)) || items[0]; if (target) await selectSkill(target, items);
  };
  const createSkillDraft = () => {
    if (!selectedSkill || !editingVersion) return;
    setEditingVersion({ ...editingVersion, id: "", version: "draft", status: "draft", source: "user", parentVersionId: editingVersion.id, changelog: "基于当前活动版本创建", createdAt: new Date().toISOString(), publishedAt: null });
  };
  const saveSkill = async () => {
    if (!selectedSkill || !editingVersion) return; setBusy(true);
    try {
      const saved = await api.saveSkillDraft({ skillId: selectedSkill.id, versionId: editingVersion.id || undefined, markdown: editingVersion.markdown, referencesJson: editingVersion.referencesJson, parametersJson: editingVersion.parametersJson, modelProfileId: editingVersion.modelProfileId, changelog: editingVersion.changelog });
      setEditingVersion(saved); setSkillVersions(await api.skillVersions(selectedSkill.id)); notify("Skill 草稿已保存");
    } catch (reason) { fail(reason); } finally { setBusy(false); }
  };
  const publishSkill = async () => {
    if (!selectedSkill || !editingVersion?.id) return; const version = prompt("发布版本号（x.y.z）", "1.0.1"); if (!version) return;
    try { const saved = await api.publishSkill(editingVersion.id, version); await refreshSkills(selectedSkill.id); setEditingVersion(saved); notify(`已发布并激活 ${version}`); } catch (reason) { fail(reason); }
  };

  const saveProfile = async (event: FormEvent) => {
    event.preventDefault(); setBusy(true); try { await api.saveModelProfile(profileForm); setProfiles(await api.modelProfiles()); setProfileForm(initialProfile); notify(["deepseek_web", "zhipu_web"].includes(profileForm.adapterMode) ? `${profileForm.adapterMode === "zhipu_web" ? "智谱清言" : "DeepSeek"} 网页反代档案已保存，Bearer 令牌已写入 Windows 凭据库` : "模型档案和调用间隔已保存，访问令牌已写入 Windows 凭据库"); } catch (reason) { fail(reason); } finally { setBusy(false); }
  };

  const completedWords = useMemo(() => bundle?.chapters.reduce((sum, item) => sum + item.wordCount, 0) || 0, [bundle]);

  return <div className="app-shell">
    <aside className="sidebar">
      <div className="brand"><div className="brand-mark">青</div><div><strong>青龙小说助手</strong><span>DESKTOP STUDIO</span></div></div>
      <div className="new-buttons"><button onClick={() => openCreate("long")}>＋ 新建长篇</button><button className="secondary" onClick={() => openCreate("short")}>＋ 新建短篇</button></div>
      <nav className="main-nav">
        <button className={workspace === "project" ? "active" : ""} onClick={() => bundle ? setWorkspace("project") : undefined}>◫ 创作工作台</button>
        <button className={workspace === "free" ? "active" : ""} onClick={() => void openWorkspace("free")}>✦ 自由创作</button>
        <button className={workspace === "scan" ? "active" : ""} onClick={() => void openWorkspace("scan")}>⌕ 扫榜研究</button>
        <button className={workspace === "skills" ? "active" : ""} onClick={() => void openWorkspace("skills")}>◇ Skill 管理</button>
        <button className={workspace === "models" ? "active" : ""} onClick={() => void openWorkspace("models")}>◎ 模型档案</button>
        <button className={workspace === "conversations" ? "active" : ""} onClick={() => void openWorkspace("conversations")}>▤ 对话记录</button>
        <button className={workspace === "trash" ? "active" : ""} onClick={() => void openWorkspace("trash")}>♲ 回收站</button>
      </nav>
      <div className="project-list-title">小说项目 <span>{projects.length}</span></div>
      <div className="project-list">{projects.map((project) => <button key={project.id} className={bundle?.project.id === project.id && workspace === "project" ? "selected" : ""} onClick={() => void selectProject(project.id)}><i className={project.kind}></i><span><b>{project.title}</b><small>{project.kind === "short" ? "短篇" : "长篇"} · {stageNames[project.stage]}</small></span><em>{project.progress}%</em></button>)}</div>
      <div className="sidebar-foot">本地优先 · SQLite · 可恢复删除</div>
    </aside>

    <main className="workspace">
      {error && <div className="alert error"><span>{error}</span><button onClick={() => setError("")}>×</button></div>}
      {message && <div className="toast">{message}</div>}
      {loading ? <div className="empty-state"><div className="spinner"></div><p>正在读取本地创作库…</p></div> : workspace === "project" ? renderProject() : workspace === "free" ? renderFree() : workspace === "scan" ? renderScans() : workspace === "skills" ? renderSkills() : workspace === "models" ? renderModels() : workspace === "conversations" ? renderConversations() : renderTrash()}
    </main>

    {createKind && <div className="modal-backdrop" onMouseDown={(event) => event.target === event.currentTarget && setCreateKind(null)}><form className="modal create-modal" onSubmit={submitProject}><header><div><span className="eyebrow">NEW {createKind === "short" ? "SHORT" : "LONG"} STORY</span><h2>建立{createKind === "short" ? "短篇" : "长篇"}小说项目</h2></div><button type="button" className="icon-button" onClick={() => setCreateKind(null)}>×</button></header><div className="form-grid">
      <label>书名<input required minLength={2} value={projectForm.title} onChange={(e) => setProjectForm({ ...projectForm, title: e.target.value })}/></label>
      <label>题材{createKind === "short" ? <select value={projectForm.genre} onChange={(e) => setProjectForm({ ...projectForm, genre: e.target.value })}>{shortGenreGroups.map((group) => <optgroup label={group.label} key={group.label}>{group.options.map((genre) => <option value={genre} key={genre}>{genre}</option>)}</optgroup>)}</select> : <input value={projectForm.genre} onChange={(e) => setProjectForm({ ...projectForm, genre: e.target.value })}/>}</label>
      <label>目标平台<select value={projectForm.platform} onChange={(e) => setProjectForm({ ...projectForm, platform: e.target.value })}>{(createKind === "short" ? ["知乎盐选", "番茄短故事", "小程序短篇", "七猫短篇", "通用短篇"] : ["番茄小说", "起点中文网", "七猫小说", "晋江文学城", "刺猬猫"]).map((item) => <option key={item}>{item}</option>)}</select></label>
      <label>目标字数<input type="number" min={createKind === "short" ? 8000 : 60000} max={createKind === "short" ? 30000 : 2000000} step={1000} value={projectForm.targetWords} onChange={(e) => setProjectForm({ ...projectForm, targetWords: Number(e.target.value) })}/></label>
      <div className="wide premise-assistant">
        <div className="premise-heading"><label>一句话创意</label><span>{premiseBusy ? "AI 正在思考…" : "可手动编辑，或让 AI 帮你发散和改写"}</span></div>
        <textarea required minLength={12} rows={3} value={projectForm.premise} onChange={(e) => setProjectForm({ ...projectForm, premise: e.target.value })}/>
        <div className="premise-toolbar"><button type="button" className="assistant-button" disabled={premiseBusy} onClick={generatePremise}>{premiseBusy ? "生成中…" : "✦ AI 自动生成"}</button><small>会结合题材、平台、篇幅和创作基调</small></div>
        {premiseAlternatives.length > 0 && <div className="premise-alternatives"><span>候选创意（点击回填）</span>{premiseAlternatives.map((item, index) => <button type="button" key={`${item}-${index}`} className={item === projectForm.premise ? "selected" : ""} onClick={() => setProjectForm({ ...projectForm, premise: item })}>{item}</button>)}</div>}
        <div className="premise-chat">
          <div className="premise-chat-title"><div><b>和 AI 对话修改创意</b><small>例如：把主角改成女记者，增加悬疑感，结尾要有反转</small></div>{premiseReply && <span>已更新创意</span>}</div>
          {premiseHistory.length > 0 && <div className="premise-chat-log">{premiseHistory.slice(-6).map((item, index) => <div className={`premise-message ${item.role}`} key={`${item.role}-${index}`}><i>{item.role === "user" ? "你" : "AI"}</i><p>{item.content}</p></div>)}</div>}
          <div className="premise-chat-input"><input placeholder="告诉 AI 你想怎么改…" value={premiseChatInput} onChange={(e) => setPremiseChatInput(e.target.value)} onKeyDown={(event) => { if (event.key === "Enter" && !event.shiftKey) { event.preventDefault(); submitPremiseChat(); } }}/><button type="button" className="ghost" disabled={premiseBusy || !premiseChatInput.trim()} onClick={submitPremiseChat}>发送</button></div>
        </div>
      </div>
      <label className="wide">创作基调<input value={projectForm.tone} onChange={(e) => setProjectForm({ ...projectForm, tone: e.target.value })}/></label>
      {createKind === "short" && projectForm.shortSpec && <><label>目标情绪<input value={projectForm.shortSpec.targetEmotion} onChange={(e) => setProjectForm({ ...projectForm, shortSpec: { ...projectForm.shortSpec!, targetEmotion: e.target.value } })}/></label><label>叙事视角<select value={projectForm.shortSpec.pointOfView} onChange={(e) => setProjectForm({ ...projectForm, shortSpec: { ...projectForm.shortSpec!, pointOfView: e.target.value } })}><option>第一人称</option><option>第三人称限知</option></select></label><label>分节数<input type="number" min={8} max={20} value={projectForm.shortSpec.sectionCount} onChange={(e) => setProjectForm({ ...projectForm, shortSpec: { ...projectForm.shortSpec!, sectionCount: Number(e.target.value) } })}/></label><label>工作流<select value={projectForm.shortSpec.workflowMode} onChange={(e) => setProjectForm({ ...projectForm, shortSpec: { ...projectForm.shortSpec!, workflowMode: e.target.value } })}><option value="guided">分步引导</option><option value="one_click">一键生成</option></select></label></>}
    </div><footer><button type="button" className="ghost" onClick={() => setCreateKind(null)}>取消</button><button className="primary" disabled={busy}>{busy ? "建立中…" : "建立项目"}</button></footer></form></div>}

    {editingChapter && <div className="drawer-backdrop"><form className="chapter-drawer chapter-collab-drawer" onSubmit={saveChapter}><header><div><span className="eyebrow">AI COLLABORATIVE EDITOR</span><h2>第 {editingChapter.chapterNo} {bundle?.project.kind === "short" ? "节" : "章"} · AI 协作工坊</h2></div><button type="button" className="icon-button" onClick={() => setEditingChapter(null)}>×</button></header><div className="drawer-body chapter-collab-layout"><section className="editor-fields"><label>标题<input value={chapterForm.title} onChange={(e) => setChapterForm({ ...chapterForm, title: e.target.value })}/></label><label>细纲<textarea rows={4} value={chapterForm.outline} onChange={(e) => setChapterForm({ ...chapterForm, outline: e.target.value })}/></label><label>正文<textarea className="manuscript-editor" rows={18} value={chapterForm.content} onChange={(e) => setChapterForm({ ...chapterForm, content: e.target.value })}/></label><label>摘要<textarea rows={3} value={chapterForm.summary} onChange={(e) => setChapterForm({ ...chapterForm, summary: e.target.value })}/></label></section><aside className="chapter-side-panel"><section className="chapter-ai-panel"><div className="chapter-ai-title"><div><span className="eyebrow">CHAPTER COPILOT</span><h3>和 AI 讨论这一章</h3></div><span>{chapterAiBusy ? "思考中…" : "默认模型"}</span></div><div className="chapter-ai-quick"><button type="button" onClick={() => void askChapterAi("consult", "请检查这一章的剧情因果、人物动机、节奏和章末钩子，指出最需要修改的三个问题。")}>检查问题</button><button type="button" onClick={() => void askChapterAi("consult", "请在不改变剧情事实的前提下，给出对白、动作和场景细节的具体润色建议。")}>润色建议</button><button type="button" onClick={() => void askChapterAi("rewrite", "请根据当前细纲和正文生成一版完整修改稿，强化冲突、节奏和章末钩子。")}>生成完整修改稿</button></div><div className="chapter-ai-chat">{chapterAiHistory.map((item, index) => <article className={item.role} key={`${item.role}-${index}`}><b>{item.role === "user" ? "你" : "AI"}</b><p>{item.content}</p></article>)}{!chapterAiHistory.length && <div className="chapter-ai-empty">AI 会自动读取当前编辑器内容和项目设定。可以先询问建议，再生成完整修改稿。</div>}{chapterAiBusy && <div className="chapter-ai-thinking"><i></i>正在分析当前章节…</div>}</div>{chapterAiProposal && <div className="chapter-ai-proposal"><div><b>本轮建议</b><small>{chapterAiProposal.provider}{chapterAiProposal.tokens ? ` · ${chapterAiProposal.tokens} tokens` : ""}</small></div>{chapterAiProposal.changes.length > 0 && <ul>{chapterAiProposal.changes.map((change, index) => <li key={`${change}-${index}`}>{change}</li>)}</ul>}{(chapterAiProposal.proposedTitle || chapterAiProposal.proposedOutline || chapterAiProposal.proposedContent || chapterAiProposal.proposedSummary) && <button type="button" className="primary" onClick={applyChapterAiProposal}>应用到编辑器</button>}</div>}<div className="chapter-ai-composer"><textarea rows={3} value={chapterAiInput} onChange={(event) => setChapterAiInput(event.target.value)} placeholder="例如：保留结尾，但让男女主这场争执更克制…" onKeyDown={(event) => { if (event.key === "Enter" && !event.shiftKey) { event.preventDefault(); void askChapterAi("consult"); } }}/><div><button type="button" className="ghost" disabled={chapterAiBusy || !chapterAiInput.trim()} onClick={() => void askChapterAi("consult")}>询问建议</button><button type="button" className="primary accent" disabled={chapterAiBusy || !chapterAiInput.trim()} onClick={() => void askChapterAi("rewrite")}>生成修改稿</button></div></div></section><section className="revision-panel"><h3>版本历史</h3><p>AI 修改只有应用并保存后才会生成新版本。</p>{revisions.map((revision) => <div className="revision-item" key={revision.id}><b>v{revision.version}</b><span>{dateLabel(revision.createdAt)}</span><small>{revision.source} · {revision.wordCount} 字</small><button type="button" onClick={() => void restoreRevision(revision.id)}>恢复</button></div>)}{!revisions.length && <div className="muted-card">保存后会出现版本记录</div>}</section></aside></div><footer><div><button type="button" className="deslop-button" disabled={!editingChapter.content.trim() || deslopBusyChapterId !== null} title={editingChapter.content.trim() ? "调用当前激活的去 AI Skill，生成一个新版本" : "章节暂无正文"} onClick={() => void deslopChapter(editingChapter)}>{deslopBusyChapterId === editingChapter.id ? "处理中…" : "去 AI"}</button></div><div>{editingChapter.analysisStatus === "stale" && <button type="button" className="warning" disabled={busy} onClick={() => void reanalyze(editingChapter.id)}>重新分析摘要与记忆</button>}</div><div><button type="button" className="ghost" onClick={() => setEditingChapter(null)}>关闭</button><button className="primary" disabled={busy}>保存新版本</button></div></footer></form></div>}

    {activeArtifact && <div className="drawer-backdrop" onMouseDown={(event) => event.target === event.currentTarget && setActiveArtifact(null)}><div className="document-drawer"><header><div><span className="eyebrow">DOCUMENT · V{activeArtifact.version}</span><h2>{activeArtifact.title}</h2></div><button className="icon-button" onClick={() => setActiveArtifact(null)}>×</button></header><pre>{activeArtifact.content}</pre></div></div>}
  </div>;

  function renderFree() {
    const session = freeBundle?.session;
    const modeLabels: Record<FreeMode, string> = { inspiration: "灵感陪练", editor: "编辑诊断", structure: "结构推演" };
    const contextLabels: Record<FreeContextType, string> = { none: "不绑定项目", project: "当前项目", story_bible: "故事圣经", master_outline: "全书大纲", latest_chapter: "最近章节", custom: "自定义资料" };
    return <><header className="topbar"><div><span className="eyebrow">FREE CREATION STUDIO</span><h1>自由创作</h1><p>先聊天、再整理；灵感可以随时沉淀为项目文档。</p></div><div className="top-actions"><input className="free-new-title" value={freeDraftTitle} onChange={(event) => setFreeDraftTitle(event.target.value)} onKeyDown={(event) => { if (event.key === "Enter") void createFree(); }} /><button className="primary" onClick={() => void createFree()}>＋ 新建会话</button>{session && <><button className="ghost" disabled={freeConvertBusy} onClick={() => void convertFreeToProject("long")}>{freeConvertBusy ? "解析中…" : "转为长篇项目"}</button><button className="primary accent" disabled={freeConvertBusy} onClick={() => void convertFreeToProject("short")}>{freeConvertBusy ? "解析中…" : "转为短篇项目"}</button><button className="ghost" onClick={() => void api.exportFreeSession(session.id).then((path) => path && notify(`已导出到 ${path}`)).catch(fail)}>导出 Markdown</button></>}</div></header><div className="content-area free-layout">
      <aside className="free-sessions"><div className="free-panel-head"><b>我的会话</b><span>{freeSessions.length}</span></div><div className="free-session-list">{freeSessions.map((item) => <article key={item.id} className={session?.id === item.id ? "selected" : ""}><button onClick={() => void api.freeSession(item.id).then(setFreeBundle).catch(fail)}><span>{item.pinned ? "📌 " : ""}{item.title}</span><small>{item.lastMessagePreview || "还没有消息"} · {dateLabel(item.updatedAt)}</small></button><button className="free-session-delete" aria-label="删除会话" onClick={() => void deleteFreeSession(item)}>×</button></article>)}{!freeSessions.length && <div className="muted-card">还没有自由创作会话，点击右上角开始。</div>}</div></aside>
      <section className="free-chat-panel">{session ? <><div className="free-chat-head"><div><input value={session.title} onChange={(event) => setFreeBundle((current) => current ? { ...current, session: { ...current.session, title: event.target.value } } : current)} onBlur={() => void updateFree({ title: session.title })}/><p>{modeLabels[session.mode]} · {contextLabels[session.contextType]}{session.projectId ? ` · ${projects.find((item) => item.id === session.projectId)?.title || "项目"}` : ""}</p></div><button className="danger-link" onClick={() => void deleteFreeSession(session)}>删除会话</button></div><div className="free-messages">{freeBundle?.messages.map((item) => <article className={`free-message ${item.role}`} key={item.id}><div className="free-avatar">{item.role === "user" ? "我" : "AI"}</div><div className="free-message-body"><div className="free-message-meta"><span>{item.role === "user" ? "你" : item.providerName || "助手"}</span><time>{dateLabel(item.createdAt)}</time></div><pre>{item.content}</pre><div className="free-message-actions"><button onClick={() => void navigator.clipboard?.writeText(item.content).then(() => notify("已复制消息"))}>复制</button>{item.role === "assistant" && <><button onClick={() => void saveFreeReply(item)}>保存到项目</button></>}<button className="danger-link" onClick={() => void deleteFreeMessage(item)}>删除</button></div></div></article>)}{!freeBundle?.messages.length && <div className="free-welcome"><span className="eyebrow">START WITH A QUESTION</span><h2>把还没成形的想法说出来</h2><p>可以让 AI 发散灵感、诊断一段文字，也可以把当前项目的大纲和人物设定带进来继续讨论。</p><div><button onClick={() => setFreeInput("帮我围绕当前设定提出三个有冲突的开篇场景")}>生成开篇场景</button><button onClick={() => setFreeInput("请检查当前故事最薄弱的因果链，并给出修补方案")}>检查故事结构</button></div></div>}</div><form className="free-composer" onSubmit={(event) => { event.preventDefault(); void sendFree(); }}><textarea rows={3} value={freeInput} onChange={(event) => setFreeInput(event.target.value)} placeholder="输入你的想法、问题或一段文字……（Enter 发送，Shift+Enter 换行）" onKeyDown={(event) => { if (event.key === "Enter" && !event.shiftKey) { event.preventDefault(); void sendFree(); } }} /><div><span>{freeBusy ? "AI 正在思考…" : "消息会保存到本地会话"}</span><button className="primary" disabled={freeBusy || !freeInput.trim()}>{freeBusy ? "生成中…" : "发送"}</button></div></form></> : <div className="empty-state"><h2>开始一场自由创作</h2><p>右上角新建会话，选择模型后即可开始。</p></div>}</section>
      {session && <aside className="free-context-panel"><div className="free-panel-head"><b>创作控制</b><span>实时保存</span></div><label>创作模式<select value={session.mode} onChange={(event) => void updateFree({ mode: event.target.value as FreeMode })}><option value="inspiration">灵感陪练</option><option value="editor">编辑诊断</option><option value="structure">结构推演</option></select></label><label>模型档案<select value={session.modelProfileId || ""} onChange={(event) => void updateFree({ modelProfileId: event.target.value || null })}><option value="">默认模型</option>{profiles.map((profile) => <option value={profile.id} key={profile.id}>{profile.name}{profile.isDefault ? "（默认）" : ""}</option>)}</select></label><label>上下文<select value={session.contextType} onChange={(event) => void updateFree({ contextType: event.target.value as FreeContextType })}><option value="none">不绑定项目</option><option value="project">当前项目资料</option><option value="story_bible">故事圣经</option><option value="master_outline">全书大纲</option><option value="latest_chapter">最近章节</option><option value="custom">自定义资料</option></select></label>{session.contextType !== "none" && <label>绑定项目<select value={session.projectId || ""} onChange={(event) => void updateFree({ projectId: event.target.value || null })}><option value="">请选择项目</option>{projects.map((project) => <option value={project.id} key={project.id}>{project.title}</option>)}</select></label>}{session.contextType === "custom" && <label>自定义资料<textarea rows={8} value={session.customContext} onChange={(event) => setFreeBundle((current) => current ? { ...current, session: { ...current.session, customContext: event.target.value } } : current)} onBlur={() => void updateFree({ customContext: session.customContext })} placeholder="粘贴人物卡、设定或参考资料" /></label>}<label className="check"><input type="checkbox" checked={session.pinned} onChange={(event) => void updateFree({ pinned: event.target.checked })}/>置顶会话</label><div className="free-context-note">提示：上下文只会作为本次会话的创作参考，不会自动覆盖项目原文。AI 回复可以手动保存为核心文档。</div></aside>}</div></>;
  }

  function renderVideoWorkbench(project: StoryProject, unit: string) {
    const workbench = videoProduction?.workbench;
    const assetFor = (assetType: VideoAsset["assetType"], entityId: string) => videoProduction?.assets.find((asset) => asset.assetType === assetType && asset.entityId === entityId);
    const imageProfiles = videoProduction?.profiles.filter((profile) => profile.capability === "image") || [];
    const videoProfiles = videoProduction?.profiles.filter((profile) => profile.capability === "video") || [];
    const imageProfileId = videoProduction?.settings.imageProfileId || "";
    const videoProfileId = videoProduction?.settings.videoProfileId || "";
    const imageProfileReady = Boolean(imageProfiles.find((profile) => profile.id === imageProfileId)?.hasApiKey);
    const videoProfileReady = Boolean(videoProfiles.find((profile) => profile.id === videoProfileId)?.hasApiKey);
    const readyScenes = workbench?.scenes.filter((scene) => scene.status === "ready" && scene.shots.length > 0) || [];
    const allShots = readyScenes.flatMap((scene) => scene.shots);
    const assetComplete = (asset?: VideoAsset) => asset?.status === "complete" && asset.hasFile;
    const storyboardsReady = allShots.length > 0 && allShots.every((shot) => assetComplete(assetFor("storyboard_image", shot.id)));
    const clipsReady = allShots.length > 0 && allShots.every((shot) => assetComplete(assetFor("shot_video", shot.id)));
    const sceneVideosReady = readyScenes.length > 0 && readyScenes.every((scene) => assetComplete(assetFor("scene_video", scene.id)));
    const projectVideo = assetFor("project_video", project.id);
    const statusLabel = (asset?: VideoAsset) => !asset ? "未生成" : asset.status === "complete" ? (asset.hasFile ? "已完成" : "文件缺失") : asset.status === "stale" ? "需更新" : asset.status === "failed" ? "失败" : asset.status === "queued" ? "排队中" : `生成中 ${asset.progress || 0}%`;
    return <section className="video-workbench">
      <div className="video-workbench-head">
        <div><span className="eyebrow">QINGLONG NATIVE VIDEO</span><h2>内置视频工坊</h2><p>人物定妆、分镜图、图生视频、任务追踪和 MP4 合成都在青龙中完成，不需要安装或启动 Toonflow。</p></div>
        <div><span className={`status-pill ${assetComplete(projectVideo) ? "complete" : ""}`}>{assetComplete(projectVideo) ? "成片完成" : workbench?.ready ? "可生产" : "准备中"}</span><button className="ghost" disabled={videoBusy || Boolean(videoActionKey)} onClick={() => void loadVideoProduction(project.id)}>刷新</button><button className="primary accent" disabled={Boolean(videoActionKey) || !sceneVideosReady || !videoProduction?.renderEngine.available} onClick={() => void runVideoAction("compose-project", () => api.composeProjectVideo(project.id), "整部视频已合成为 MP4")}>{videoActionKey === "compose-project" ? "合成中…" : "合成已完成章节"}</button>{assetComplete(projectVideo) && <><button className="ghost" onClick={() => void previewVideoAsset(projectVideo!, `${project.title} · 成片`)}>预览成片</button><button className="ghost" onClick={() => void exportVideoAsset(projectVideo!)}>导出 MP4</button></>}</div>
      </div>
      <div className="video-license-note"><b>青龙原生工作流</b><span>系统不会执行 Toonflow 的供应商脚本，也不会连接 Toonflow 服务。生成仍会调用你在下方配置的图片/视频 API，并可能产生供应商费用；密钥只保存到系统凭据库。</span></div>
      <div className="video-pipeline-steps"><span className={workbench?.ready ? "done" : ""}>1 内容准备</span><i>→</i><span className={videoProduction?.characterReferencesReady ? "done" : ""}>2 人物定妆</span><i>→</i><span className={storyboardsReady ? "done" : ""}>3 分镜图</span><i>→</i><span className={clipsReady ? "done" : ""}>4 动态镜头</span><i>→</i><span className={assetComplete(projectVideo) ? "done" : ""}>5 合成成片</span></div>
      <section className="video-provider-panel">
        <div className="section-title"><div><span className="eyebrow">MEDIA PROVIDERS</span><h3>项目媒体模型</h3></div><p>媒体模型统一在“模型档案 → 媒体模型”Tab 管理；这里仅选择当前项目使用的档案。</p></div>
        <div className="video-provider-layout">
          <div className="video-provider-selectors">
            <label>项目图像模型<select disabled={Boolean(videoActionKey)} value={imageProfileId} onChange={(event) => void chooseMediaProfile("image", event.target.value)}><option value="">请选择图像模型</option>{imageProfiles.map((profile) => <option value={profile.id} key={profile.id}>{profile.name} · {profile.model}{profile.hasApiKey ? "" : "（缺少 Key）"}</option>)}</select></label>
            <label>项目视频模型<select disabled={Boolean(videoActionKey)} value={videoProfileId} onChange={(event) => void chooseMediaProfile("video", event.target.value)}><option value="">请选择视频模型</option>{videoProfiles.map((profile) => <option value={profile.id} key={profile.id}>{profile.name} · {profile.model}{profile.hasApiKey ? "" : "（缺少 Key）"}</option>)}</select></label>
            {((imageProfileId && !imageProfileReady) || (videoProfileId && !videoProfileReady)) && <div className="video-profile-warning">所选档案缺少 API Key。请到模型档案的媒体模型 Tab 补充 Key。</div>}
            {videoProfiles.find((profile) => profile.id === videoProfileId)?.model.toLowerCase().startsWith("sora-2") && <div className="video-profile-warning">OpenAI 已公告 Videos API 与 Sora 2 将于 2026-09-24 停止服务。到期前请在本页改配仍提供相同契约的媒体服务和模型，并先做单镜头验证。</div>}
            <div className={`render-engine-state ${videoProduction?.renderEngine.available ? "ready" : ""}`}><b>{videoProduction?.renderEngine.available ? "合成引擎可用" : "合成引擎未就绪"}</b><span>{videoProduction?.renderEngine.message || "正在检测 FFmpeg…"}</span></div>
          </div>
           <div className="video-provider-manage-card"><b>统一管理媒体模型</b><p>新增、编辑、删除媒体档案及保存 API Key 都在同一个管理页面完成。</p><button className="primary" type="button" disabled={Boolean(videoActionKey)} onClick={openMediaModels}>打开模型档案 · 媒体模型</button></div>
        </div>
      </section>
      {videoBusy && !workbench ? <div className="muted-card">正在整理人物一致性卡、场景、分镜和本地素材状态…</div> : workbench && <>
        <section className="stats-row video-stats"><article><span>一致性人物卡</span><strong>{workbench.stats.characters}</strong></article><article><span>场景</span><strong>{workbench.stats.scenes}</strong></article><article><span>分镜</span><strong>{workbench.stats.storyboards}</strong></article><article><span>运行中任务</span><strong>{workbench.stats.tasks}</strong></article></section>
        <div className="video-meta-strip"><span>画幅 <b>{workbench.aspectRatio}</b></span><span>可生产章节 <b>{readyScenes.length} / {workbench.stats.totalChapters}</b></span><span>人物参考图 <b>{videoProduction?.assets.filter((asset) => asset.assetType === "character_reference" && assetComplete(asset)).length || 0}</b></span><span>镜头视频 <b>{videoProduction?.assets.filter((asset) => asset.assetType === "shot_video" && assetComplete(asset) && allShots.some((shot) => shot.id === asset.entityId)).length || 0} / {allShots.length}</b></span></div>
        {workbench.warnings.length > 0 && <div className="video-warnings"><b>生成前建议处理</b><ul>{workbench.warnings.map((warning, index) => <li key={`${warning}-${index}`}>{warning}</li>)}</ul></div>}
        <div className="video-data-grid">
          <section className="video-data-panel">
            <div className="section-title"><div><span className="eyebrow">CHARACTER CONSISTENCY</span><h3>人物定妆库</h3></div><p>同一参考图会自动传给所有相关分镜，分镜图再作为视频首帧，形成两层一致性约束。</p></div>
            <div className="video-character-list">{workbench.characters.map((character) => {
              const reference = assetFor("character_reference", character.id);
              const referenceActive = ["queued", "in_progress"].includes(reference?.status || "");
              const referenceComplete = assetComplete(reference);
              return <article key={character.id}>
                <header><b>{character.name}</b><span className={referenceComplete ? "locked" : ""}>{referenceComplete ? "定妆已锁定" : reference?.status === "stale" ? "定妆需更新" : character.locked ? "可定妆" : "待确认"}</span></header>
                <p>{character.description || "尚未提取到明确人物描述"}</p>
                {character.aliases.length > 0 && <small className="video-aliases">别名：{character.aliases.join("、")}</small>}
                {character.conflicts.length > 0 && <div className="video-character-conflict">可能冲突：{character.conflicts.join("、")}</div>}
                <footer><code>{character.consistencyKey}</code><small>{statusLabel(reference)} · 权重 {character.importance}</small></footer>
                {reference?.error && <div className="video-asset-error">{reference.error}</div>}
                <div className="video-asset-actions">
                  <button className="ghost" disabled={!character.locked || !imageProfileReady || referenceActive || hasActiveVideoJobs || Boolean(videoActionKey)} onClick={() => void runVideoAction(`character-${character.id}`, () => api.generateCharacterReference(project.id, character.id, imageProfileId), `“${character.name}”定妆图已生成`)}>{referenceActive ? statusLabel(reference) : videoActionKey === `character-${character.id}` ? "生成中…" : referenceComplete || reference?.status === "stale" ? "重新生成" : "生成定妆图"}</button>
                  <button className="ghost" disabled={referenceActive || hasActiveVideoJobs || Boolean(videoActionKey)} onClick={() => void importCharacterReference(project.id, character.id, character.name)}>导入参考图</button>
                  {referenceComplete && <><button className="text-button" disabled={Boolean(videoActionKey)} onClick={() => void previewVideoAsset(reference!, `${character.name} · 定妆图`)}>预览</button><button className="text-button" disabled={Boolean(videoActionKey)} onClick={() => void exportVideoAsset(reference!)}>导出</button></>}
                </div>
              </article>;
            })}{!workbench.characters.length && <div className="muted-card">故事记忆中还没有人物资料。先完成章节并重新分析，才能建立长篇人物定妆库。</div>}</div>
          </section>
          <section className="video-data-panel video-scenes-panel">
            <div className="section-title"><div><span className="eyebrow">SHOT PRODUCTION</span><h3>分镜与动态镜头</h3></div><p>可逐镜头确认，也可一键生成单场缺失素材；每次批量操作前都会提示费用。</p></div>
            <div className="video-scene-list">{workbench.scenes.map((scene) => {
              const sceneAsset = assetFor("scene_video", scene.id);
              const sceneClipsReady = scene.shots.length > 0 && scene.shots.every((shot) => assetComplete(assetFor("shot_video", shot.id)));
              return <article className="video-production-scene" key={scene.id}>
                <div className="video-scene-head">
                  <span className={`status-pill ${scene.status === "ready" ? "complete" : ""}`}>{scene.status === "ready" ? "可生成" : "草稿"}</span>
                  <div><h4>第 {scene.chapterNo} {unit} · {scene.title}</h4><p>{scene.summary}</p><small>{scene.characters.length ? `人物：${scene.characters.join("、")}` : "无明确人物"} · {scene.shotCount} 个分镜</small></div>
                  <div className="video-scene-actions">
                    <button className="primary" disabled={scene.status !== "ready" || !imageProfileReady || !videoProfileReady || hasActiveVideoJobs || Boolean(videoActionKey)} onClick={() => void runScenePipeline(scene)}>{videoActionKey === `pipeline-${scene.id}` ? "自动生产中…" : hasActiveVideoJobs ? "等待当前任务" : "一键生成本场"}</button>
                    <button className="ghost" disabled={!sceneClipsReady || !videoProduction?.renderEngine.available || Boolean(videoActionKey)} onClick={() => void runVideoAction(`compose-${scene.id}`, () => api.composeSceneVideo(project.id, scene.id), `第 ${scene.chapterNo} ${unit}已合成 MP4`)}>{videoActionKey === `compose-${scene.id}` ? "合成中…" : assetComplete(sceneAsset) || sceneAsset?.status === "stale" ? "重新合成" : "合成本场"}</button>
                    {assetComplete(sceneAsset) && <><button className="text-button" disabled={Boolean(videoActionKey)} onClick={() => void previewVideoAsset(sceneAsset!, `第 ${scene.chapterNo} ${unit} · ${scene.title}`)}>预览</button><button className="text-button" disabled={Boolean(videoActionKey)} onClick={() => void exportVideoAsset(sceneAsset!)}>导出</button></>}
                  </div>
                </div>
                <div className="video-production-shots">{scene.shots.map((shot) => {
                  const storyboard = assetFor("storyboard_image", shot.id);
                  const clip = assetFor("shot_video", shot.id);
                  const storyboardActive = ["queued", "in_progress"].includes(storyboard?.status || "");
                  const clipActive = ["queued", "in_progress"].includes(clip?.status || "");
                  const refsReady = shot.consistencyKeys.every((key) => {
                    const character = workbench.characters.find((item) => item.consistencyKey === key);
                    return Boolean(character && assetComplete(assetFor("character_reference", character.id)));
                  });
                  return <div className="video-production-shot" key={shot.id}>
                    <div className="video-shot-copy"><b>镜头 {shot.index}</b><span>{shot.camera} · {shot.durationSeconds}s</span><p>{shot.summary}</p><small>{shot.characters.length ? `人物：${shot.characters.join("、")}` : "环境镜头"}</small></div>
                    <div className="video-shot-stage">
                      <span className={assetComplete(storyboard) ? "complete" : storyboard?.status === "failed" ? "failed" : ""}>分镜图 · {statusLabel(storyboard)}</span>
                      <div><button disabled={!imageProfileReady || !refsReady || scene.status !== "ready" || storyboardActive || clipActive || Boolean(videoActionKey)} onClick={() => void runVideoAction(`storyboard-${shot.id}`, () => api.generateStoryboardImage(project.id, shot.id, imageProfileId), `镜头 ${shot.index} 分镜图已生成`)}>{storyboardActive ? statusLabel(storyboard) : videoActionKey === `storyboard-${shot.id}` ? "生成中…" : assetComplete(storyboard) || storyboard?.status === "stale" ? "重绘" : "生成"}</button>{assetComplete(storyboard) && <button disabled={Boolean(videoActionKey)} onClick={() => void previewVideoAsset(storyboard!, `镜头 ${shot.index} · 分镜图`)}>预览</button>}</div>
                      {!refsReady && shot.consistencyKeys.length > 0 && <small>需先完成相关人物定妆</small>}{storyboard?.error && <small className="error-copy">{storyboard.error}</small>}
                    </div>
                    <div className="video-shot-stage">
                      <span className={assetComplete(clip) ? "complete" : clip?.status === "failed" ? "failed" : ""}>镜头视频 · {statusLabel(clip)}</span>
                      <div><button disabled={!videoProfileReady || !assetComplete(storyboard) || scene.status !== "ready" || clipActive || Boolean(videoActionKey)} onClick={() => void runVideoAction(`clip-${shot.id}`, () => api.startShotVideo(project.id, shot.id, videoProfileId), `镜头 ${shot.index} 视频任务已提交`)}>{clipActive ? statusLabel(clip) : videoActionKey === `clip-${shot.id}` ? "提交中…" : assetComplete(clip) || clip?.status === "stale" ? "重做" : "生成"}</button>{assetComplete(clip) && <><button disabled={Boolean(videoActionKey)} onClick={() => void previewVideoAsset(clip!, `镜头 ${shot.index} · 视频`)}>预览</button><button disabled={Boolean(videoActionKey)} onClick={() => void exportVideoAsset(clip!)}>导出</button></>}</div>
                      {clip?.error && <small className="error-copy">{clip.error}</small>}
                    </div>
                  </div>;
                })}</div>
              </article>;
            })}{!workbench.scenes.length && <div className="muted-card">完成正文后会按章节形成可生产的场景和分镜。</div>}</div>
          </section>
        </div>
        <section className="video-jobs-panel"><div className="section-title"><div><span className="eyebrow">TASK LEDGER</span><h3>生成任务</h3></div><p>视频任务由青龙后台持续查询并及时下载；关闭应用后再次启动也会自动恢复。</p></div><div className="video-job-list">{videoProduction?.jobs.slice(0, 12).map((job) => <article key={job.id}><i className={job.status}></i><span><b>{job.jobType === "character_image" ? "人物定妆" : job.jobType === "storyboard_image" ? "分镜图" : job.jobType === "shot_video" ? "镜头视频" : job.jobType === "compose" ? "视频合成" : job.jobType}</b><small>{job.status === "complete" ? "完成" : job.status === "submission_unknown" ? job.error || "供应商是否受理尚未确认" : job.status === "failed" ? job.error || "失败" : job.status === "cancelled" ? job.error || "已停止跟踪" : `${job.status === "queued" ? "排队" : "处理中"} · ${job.progress}%`}</small></span><time>{dateLabel(job.createdAt)}</time>{job.jobType === "shot_video" && ["queued", "in_progress", "submission_unknown"].includes(job.status) && <button className="danger-ghost" disabled={Boolean(videoActionKey)} onClick={() => { if (!window.confirm("停止后青龙将不再查询此任务，但供应商端任务可能仍会继续并产生费用。确定停止本地跟踪吗？")) return; void runVideoAction(`abandon-${job.id}`, () => api.abandonVideoJob(project.id, job.id), "已停止跟踪该视频任务"); }}>停止跟踪</button>}</article>)}{!videoProduction?.jobs.length && <div className="muted-card">还没有生成任务。</div>}</div></section>
      </>}
      {videoPreview && <div className="video-preview-backdrop" onClick={() => setVideoPreview(null)}><article className="video-preview-dialog" onClick={(event) => event.stopPropagation()}><header><div><span className="eyebrow">MEDIA PREVIEW</span><h3>{videoPreview.title}</h3></div><button className="ghost" onClick={() => setVideoPreview(null)}>关闭</button></header>{videoPreview.mimeType.startsWith("video/") ? <video src={videoPreview.url} controls autoPlay playsInline/> : <img src={videoPreview.url} alt={videoPreview.title}/>}<footer><button className="primary" onClick={() => { const asset = videoProduction?.assets.find((item) => item.id === videoPreview.assetId); if (asset) void exportVideoAsset(asset); }}>导出素材</button></footer></article></div>}
    </section>;
  }

  function renderProject() {
    if (!bundle) return <div className="empty-state"><h2>建立你的第一部小说</h2><p>选择左侧“新建长篇”或“新建短篇”开始。</p></div>;
    const project = bundle.project; const unit = project.kind === "short" ? "节" : "章";
    return <><header className="topbar"><div><span className="eyebrow">{project.kind === "short" ? "SHORT STORY" : "LONG STORY"} · {project.platform}</span><h1>{project.title}</h1><p>{project.genre} · {stageNames[project.stage]} · {bundle.engine.provider}</p></div><div className="top-actions"><button className="ghost" onClick={() => void api.exportNovel(project.id).then((path) => path && notify(`已导出到 ${path}`)).catch(fail)}>导出正文</button><button className="danger-ghost" onClick={() => void removeEntity("project", project.id, project.title)}>删除项目</button><button className="primary" disabled={busy || project.stage === "finished"} onClick={() => autoRun ? setAutoRun(false) : setAutoRun(true)}>{autoRun ? "停止连续生成" : "连续生成"}</button><button className="primary accent" disabled={busy || project.stage === "finished"} onClick={() => void generate()}>{busy ? "生成中…" : "生成下一步"}</button></div></header>
      <div className="subnav">{(["overview", "chapters", "memory", "review", "video"] as ProjectView[]).map((id) => <button key={id} className={projectView === id ? "active" : ""} onClick={() => void openProjectView(id)}>{id === "overview" ? "创作总览" : id === "chapters" ? `${unit}工坊` : id === "memory" ? "故事记忆" : id === "review" ? "质量审稿" : "视频工坊"}</button>)}</div>
      <div className="content-area">{projectView === "overview" ? <>
        <section className="hero-card"><div><span className="eyebrow">CURRENT MISSION</span><h2>{stageNames[project.stage]}</h2><p>{project.premise}</p><div className="progress"><i style={{ width: `${project.progress}%` }}></i></div><small>{project.progress}% · 已完成 {project.currentChapter}/{project.totalChapters} {unit}</small></div><div className="hero-stat"><strong>{wordLabel(completedWords)}</strong><span>已生成字数</span></div></section>
        <section className="stats-row"><article><span>目标篇幅</span><strong>{wordLabel(project.targetWords)}</strong></article><article><span>完成内容</span><strong>{project.currentChapter} / {project.totalChapters}</strong></article><article><span>结构化记忆</span><strong>{bundle.memory.length}</strong></article><article><span>待重分析</span><strong>{bundle.chapters.filter((item) => item.analysisStatus === "stale").length}</strong></article></section>
        {project.kind === "short" && bundle.shortSpec && <section className="concept-strip"><div><span>目标情绪</span><b>{bundle.shortSpec.targetEmotion}</b></div><div><span>叙事视角</span><b>{bundle.shortSpec.pointOfView}</b></div><div><span>核心反转</span><b>{bundle.shortSpec.coreReversal || "等待生成"}</b></div></section>}
        <section className="section-block"><div className="section-title"><div><span className="eyebrow">CORE DOCUMENTS</span><h2>核心文档</h2></div></div><div className="card-grid">{bundle.artifacts.map((artifact) => <article className="document-card" key={artifact.id}><div><span>V{artifact.version}</span><button onClick={() => void removeEntity("artifact", artifact.id, artifact.title)}>删除</button></div><h3>{artifact.title}</h3><p>{artifact.content.replace(/[#*]/g, "").slice(0, 130)}…</p><button className="text-button" onClick={() => setActiveArtifact(artifact)}>打开文档 →</button></article>)}{!bundle.artifacts.length && <div className="muted-card">点击“生成下一步”创建首份核心文档。</div>}</div></section>
        <section className="section-block"><div className="section-title"><div><span className="eyebrow">RECENT RUNS</span><h2>生成记录</h2></div></div><div className="run-list">{bundle.runs.slice(0, 6).map((run) => <div key={run.id}><i className={run.status}></i><span><b>{stageNames[run.stage] || run.stage}</b><small>{run.message}</small></span><time>{dateLabel(run.createdAt)}</time><button onClick={() => void removeEntity("run", run.id, run.message)}>删除</button></div>)}</div></section>
           </> : projectView === "chapters" ? <section className="section-block"><div className="section-title"><div><span className="eyebrow">VERSIONED MANUSCRIPT</span><h2>{unit}节工坊</h2></div><p>可编辑正文与细纲；保存后不会自动覆盖记忆，需要手动重新分析。</p></div><div className="chapter-list">{bundle.chapters.map((chapter) => <article key={chapter.id} className={chapter.analysisStatus === "stale" ? "stale" : ""}><div className="chapter-number">{String(chapter.chapterNo).padStart(2, "0")}</div><div className="chapter-copy"><h3>{chapter.title || `未命名第${chapter.chapterNo}${unit}`}</h3><p>{chapter.outline}</p><small>{chapter.status === "complete" ? `${chapter.wordCount} 字 · 审稿 ${chapter.reviewScore}` : "等待生成"}{chapter.analysisStatus === "stale" && " · 摘要/记忆待重分析"}</small></div><div className="chapter-actions"><button onClick={() => void openChapter(chapter)}>编辑</button>{chapter.analysisStatus === "stale" && <button onClick={() => void reanalyze(chapter.id)}>重分析</button>}<button type="button" className="deslop-button" disabled={!chapter.content.trim() || deslopBusyChapterId !== null} title={chapter.content.trim() ? "调用当前激活的去 AI Skill，生成一个新版本" : "章节暂无正文"} onClick={() => void deslopChapter(chapter)}>{deslopBusyChapterId === chapter.id ? "处理中…" : "去 AI"}</button><button className="danger-link" onClick={() => void removeEntity("chapter", chapter.id, chapter.title)}>删除</button></div></article>)}</div></section> : projectView === "memory" ? <section className="section-block"><div className="section-title"><div><span className="eyebrow">STRUCTURED MEMORY</span><h2>故事记忆</h2></div></div><div className="memory-grid">{bundle.memory.map((item) => <article key={item.id}><div><span>{item.type}</span><em>{item.importance}</em></div><h3>{item.title}</h3><p>{item.content}</p><footer>第 {item.chapterNo} {unit}<button onClick={() => void removeEntity("memory", item.id, item.title)}>删除</button></footer></article>)}{!bundle.memory.length && <div className="muted-card">章节完成后会自动提取人物、伏笔、时间线与世界规则。</div>}</div></section> : projectView === "review" ? <section className="section-block"><div className="section-title"><div><span className="eyebrow">QUALITY REVIEW</span><h2>质量审稿</h2></div></div><div className="issue-list">{bundle.issues.map((issue) => <article key={issue.id}><span className={`severity ${issue.severity}`}>{issue.severity}</span><div><h3>第 {issue.chapterNo} {unit} · {issue.category}</h3><p>{issue.message}</p></div><em>{issue.status}</em><button onClick={() => void removeEntity("issue", issue.id, issue.message)}>删除</button></article>)}</div></section> : renderVideoWorkbench(project, unit)}</div>
    </>;
  }

  function renderScans() {
    return <><header className="topbar"><div><span className="eyebrow">MARKET RESEARCH</span><h1>长篇扫榜研究</h1><p>真实公开榜单 · 独立 Chrome 档案 · 不绕过登录或验证码</p></div><div className="top-actions"><span className={`status-pill ${browserStatus?.status}`}>{browserStatus?.message || "浏览器状态未知"}</span><button className="primary" onClick={() => void api.launchBrowser().then((value) => { setBrowserStatus(value); notify("独立扫榜浏览器已启动"); }).catch(fail)}>启动独立浏览器</button></div></header><div className="content-area split-page"><aside className="scan-sidebar"><form className="panel-form" onSubmit={submitScan}><h2>新建扫榜任务</h2><label>平台<select value={scanForm.platform} onChange={(e) => setScanForm({ ...scanForm, platform: e.target.value as CreateScanJobInput["platform"] })}>{Object.entries(platformNames).map(([value, label]) => <option value={value} key={value}>{label}</option>)}</select></label><label>榜单<select value={scanForm.rankType} onChange={(e) => setScanForm({ ...scanForm, rankType: e.target.value })}><option value="yuepiao">月票/收入榜</option><option value="hot">大热/阅读榜</option><option value="new">新书榜</option><option value="collect">收藏榜</option><option value="finish">完结榜</option><option value="click">点击榜</option></select></label><label>频道<select value={scanForm.channel} onChange={(e) => setScanForm({ ...scanForm, channel: e.target.value })}><option value="male">男频/全站</option><option value="female">女频</option></select></label><label>样本数<input type="number" min={10} max={100} value={scanForm.sampleLimit} onChange={(e) => setScanForm({ ...scanForm, sampleLimit: Number(e.target.value) })}/></label><button className="primary" disabled={busy}>创建并运行</button></form><h3 className="aside-heading">历史任务</h3><div className="scan-jobs">{scanJobs.map((job) => <button className={scanBundle?.job.id === job.id ? "selected" : ""} key={job.id} onClick={() => void api.scan(job.id).then(setScanBundle).catch(fail)}><span><b>{platformNames[job.platform]} · {job.rankType}</b><small>{job.message}</small></span><em className={job.status}>{job.progress}%</em></button>)}</div></aside><section className="scan-main">{scanBundle ? <><div className="scan-head"><div><span className={`status-pill ${scanBundle.job.status}`}>{scanBundle.job.status}</span><h2>{platformNames[scanBundle.job.platform]} · {scanBundle.job.rankType}</h2><p>{scanBundle.job.message}{scanBundle.job.error && ` · ${scanBundle.job.error}`}</p></div><div>{scanBundle.job.status === "running" && <button className="warning" onClick={() => void api.cancelScan(scanBundle.job.id).then(() => loadScans(scanBundle.job.id)).catch(fail)}>取消</button>}{["failed", "cancelled", "needs_user"].includes(scanBundle.job.status) && <button className="primary" onClick={() => { void api.runScan(scanBundle.job.id).then(setScanBundle).catch(fail); void loadScans(scanBundle.job.id); }}>重试</button>}<button className="danger-ghost" onClick={() => void removeEntity("scan_job", scanBundle.job.id, `${platformNames[scanBundle.job.platform]}扫榜`)}>删除</button></div></div><div className="scan-progress"><i style={{ width: `${scanBundle.job.progress}%` }}></i></div>{scanBundle.entries.length > 0 && <div className="table-wrap"><table><thead><tr><th>#</th><th>书名</th><th>作者</th><th>题材</th><th>字数</th><th>指标</th></tr></thead><tbody>{scanBundle.entries.map((entry) => <tr key={entry.id}><td>{entry.rank}</td><td>{entry.url ? <a href={entry.url} target="_blank">{entry.title}</a> : entry.title}</td><td>{entry.author || "待补"}</td><td>{entry.genre || "待补"}</td><td>{wordLabel(entry.wordCount)}</td><td>{entry.metricValue || "—"}</td></tr>)}</tbody></table></div>}{scanBundle.report && <article className="report"><div className="report-toolbar"><div><span className="eyebrow">GENERATED REPORT</span><h2>{scanBundle.report.title}</h2></div><label>关联到项目<select defaultValue="" onChange={(e) => e.target.value && api.attachReport(e.target.value, scanBundle.report!.id).then(() => notify("报告已关联到项目")).catch(fail)}><option value="">选择项目…</option>{projects.filter((project) => project.kind === "long").map((project) => <option value={project.id} key={project.id}>{project.title}</option>)}</select></label></div><pre>{scanBundle.report.content}</pre></article>}</> : <div className="empty-state"><h2>创建一次真实扫榜</h2><p>程序会打开隔离 Chrome，遇到登录或验证码时暂停等待你处理。</p></div>}</section></div></>;
  }

  function renderSkills() {
    return <><header className="topbar"><div><span className="eyebrow">SKILL REGISTRY</span><h1>Skill 管理</h1><p>13 个上游 Skill · 草稿/发布/激活 · 手动检查 GitHub 更新</p></div><div className="top-actions"><button className="ghost" onClick={() => void api.checkSkillUpdates().then((result) => { notify(result.message); return refreshSkills(); }).catch(fail)}>检查上游更新</button><button className="primary" disabled={!editingVersion} onClick={createSkillDraft}>基于当前版本新建草稿</button></div></header><div className="content-area skill-layout"><aside className="skill-catalog">{skills.map((skill) => <button className={selectedSkill?.id === skill.id ? "selected" : ""} key={skill.id} onClick={() => void selectSkill(skill)}><i className={skill.enabled ? "on" : "off"}></i><span><b>{skill.name}</b><small>{skill.slug} · {skill.category}</small></span>{skill.executable && <em>可执行</em>}</button>)}</aside><section className="skill-editor">{selectedSkill && editingVersion ? <><div className="skill-head"><div><span className="eyebrow">{selectedSkill.slug}</span><h2>{selectedSkill.name}</h2><p>{selectedSkill.description}</p></div><label className="switch"><input type="checkbox" checked={selectedSkill.enabled} onChange={(e) => void api.enableSkill(selectedSkill.id, e.target.checked).then(() => refreshSkills(selectedSkill.id)).catch(fail)}/><span></span>{selectedSkill.enabled ? "已启用" : "已停用"}</label></div><div className="version-strip">{skillVersions.map((version) => <button className={editingVersion.id === version.id ? "selected" : ""} key={version.id} onClick={() => setEditingVersion(version)}><b>{version.version}</b><small>{version.source} · {version.status}</small>{selectedSkill.activeVersionId === version.id && <em>活动</em>}</button>)}</div><div className="skill-meta"><label>绑定模型<select value={editingVersion.modelProfileId || ""} disabled={editingVersion.source === "builtin"} onChange={(e) => setEditingVersion({ ...editingVersion, modelProfileId: e.target.value || null })}><option value="">默认模型</option>{profiles.map((profile) => <option value={profile.id} key={profile.id}>{profile.name}</option>)}</select></label><label>变更说明<input value={editingVersion.changelog} disabled={editingVersion.source === "builtin" || editingVersion.status === "published"} onChange={(e) => setEditingVersion({ ...editingVersion, changelog: e.target.value })}/></label></div><label className="editor-label">Markdown 指令<textarea className="skill-markdown" value={editingVersion.markdown} readOnly={editingVersion.source === "builtin" || editingVersion.status === "published"} onChange={(e) => setEditingVersion({ ...editingVersion, markdown: e.target.value })}/></label><details><summary>高级参数（JSON）</summary><div className="form-grid"><label>参数 JSON<textarea rows={5} value={editingVersion.parametersJson} readOnly={editingVersion.source === "builtin" || editingVersion.status === "published"} onChange={(e) => setEditingVersion({ ...editingVersion, parametersJson: e.target.value })}/></label><label>参考资料 JSON<textarea rows={5} value={editingVersion.referencesJson} readOnly={editingVersion.source === "builtin" || editingVersion.status === "published"} onChange={(e) => setEditingVersion({ ...editingVersion, referencesJson: e.target.value })}/></label></div></details><footer className="editor-actions">{editingVersion.id && editingVersion.status === "published" && selectedSkill.activeVersionId !== editingVersion.id && <button onClick={() => void api.activateSkill(selectedSkill.id, editingVersion.id).then(() => refreshSkills(selectedSkill.id)).catch(fail)}>激活此版本</button>}{editingVersion.source !== "builtin" && editingVersion.id && selectedSkill.activeVersionId !== editingVersion.id && <button className="danger-ghost" onClick={() => void removeEntity("skill_version", editingVersion.id, `${selectedSkill.name} ${editingVersion.version}`)}>删除版本</button>}{editingVersion.status === "draft" && <><button className="primary" onClick={() => void saveSkill()}>保存草稿</button>{editingVersion.id && <button className="primary accent" onClick={() => void publishSkill()}>发布并激活</button>}</>}</footer></> : <div className="empty-state"><h2>选择一个 Skill</h2></div>}</section></div></>;
  }

  function renderTokenGuide(adapterMode: SaveModelProfileInput["adapterMode"]) {
    const isDeepSeek = adapterMode === "deepseek_web";
    const officialUrl = isDeepSeek ? "https://chat.deepseek.com/" : "https://chatglm.cn/main/alltoolsdetail?lang=zh";
    const requestKeyword = isDeepSeek ? "chat/completion" : "assistant/stream";
    const endpoint = isDeepSeek ? "/api/v0/chat/completion" : "/chatglm/backend-api/assistant/stream";
    return <details className="token-guide">
      <summary>如何获取 Bearer 令牌（操作手册）</summary>
      <div>
        <ol>
          <li>点击上方官网链接，在浏览器中登录你本人的账号。</li>
          <li>按 <kbd>F12</kbd>（部分电脑需要 <kbd>Fn</kbd> + <kbd>F12</kbd>）打开开发者工具，选择“网络 / Network”。</li>
          {adapterMode === "zhipu_web" && <li className="token-debug-warning">如果页面一打开就停在 <code>debugger</code>，这是智谱网页的反调试脚本：点击顶部“继续运行 / Resume”，或按 <kbd>F8</kbd>；再按 <kbd>Ctrl</kbd> + <kbd>F8</kbd> 关闭断点暂停，不要在 Console 中执行网页脚本。</li>}
          <li>在筛选框输入 <code>{requestKeyword}</code>，然后回到网页发送一条简短测试消息。</li>
          <li>选中地址包含 <code>{endpoint}</code> 的请求，打开“标头 / Headers”。</li>
          <li>在“请求标头 / Request Headers”中找到 <code>Authorization: Bearer …</code>，只复制 <code>Bearer</code> 后面的完整内容。</li>
          <li>回到本页面，把内容粘贴到“Bearer 令牌”，保存档案并设为默认模型。</li>
        </ol>
        <p>如果没有找到请求，请确认 Network 录制按钮为红色、清空筛选后重新发送消息，或刷新官网再试。智谱页面反复停在 debug 时，只需重复“F8 继续运行 + Ctrl+F8 关闭断点”，不需要修改网页代码。</p>
        <div className="token-security">令牌等同于登录凭据：仅使用本人账号，不要截图、发给他人或粘贴到聊天窗口。令牌过期后需要重新登录并按上述步骤获取。</div>
        <a className="official-link" href={officialUrl} target="_blank" rel="noreferrer">打开官网重新登录：{officialUrl} ↗</a>
      </div>
    </details>;
  }

  function renderMediaModels() {
    const hasSoraProfile = mediaProfiles.some((profile) => profile.capability === "video" && profile.model.toLowerCase().startsWith("sora-2"));
    return <div className="model-layout media-model-layout">
      <section className="profile-list"><div className="model-section-note"><b>媒体模型档案</b><span>图像模型用于人物定妆和分镜图，视频模型用于动态镜头。API Key 只保存到系统凭据库；已生成素材不会因删除档案而丢失。</span></div>{mediaProfiles.map((profile) => <article key={profile.id}><div><span className={`status-dot ${profile.hasApiKey ? "connected" : ""}`}></span><div><h3>{profile.name} {profile.isDefault && <em>默认</em>}</h3><p>{profile.capability === "image" ? "图像生成" : "视频生成"} · {profile.providerName} · {profile.model}</p><small>{profile.baseUrl} · {profile.size} · {profile.hasApiKey ? "Key 已保存" : "缺少 Key"}</small></div></div><div><button disabled={mediaProfileBusy} onClick={() => editMediaProfile(profile)}>编辑</button><button className="danger-link" disabled={mediaProfileBusy} onClick={() => void deleteMediaProfile(profile)}>删除</button></div></article>)}{!mediaProfiles.length && <div className="muted-card">还没有媒体模型档案，请在右侧新增图像或视频模型。</div>}</section>
      <form className="profile-form media-model-form" autoComplete="off" onSubmit={saveMediaProfile}><span className="eyebrow">{mediaProfileForm.id ? "EDIT MEDIA PROFILE" : "NEW MEDIA PROFILE"}</span><h2>{mediaProfileForm.id ? "编辑媒体模型" : "新增媒体模型"}</h2><p className="field-help">保存后可在任意项目的视频工坊中选择。媒体服务需要兼容青龙使用的图像/视频接口契约。</p><label>能力<select disabled={Boolean(mediaProfileForm.id) || mediaProfileBusy} value={mediaProfileForm.capability} onChange={(event) => { const capability = event.target.value as "image" | "video"; setMediaProfileForm({ ...initialMediaProfile, capability, name: capability === "image" ? "OpenAI 图像生成" : "OpenAI 视频生成", model: capability === "image" ? "gpt-image-1.5" : "sora-2", size: capability === "image" ? "1024x1536" : "720x1280" }); }}><option value="image">图像生成</option><option value="video">视频生成</option></select></label><label>档案名称<input required value={mediaProfileForm.name} disabled={mediaProfileBusy} onChange={(event) => setMediaProfileForm({ ...mediaProfileForm, name: event.target.value })}/></label><label>服务名称<input value={mediaProfileForm.providerName} disabled={mediaProfileBusy} onChange={(event) => setMediaProfileForm({ ...mediaProfileForm, providerName: event.target.value })}/></label><label>Base URL<input required value={mediaProfileForm.baseUrl} disabled={mediaProfileBusy} onChange={(event) => setMediaProfileForm({ ...mediaProfileForm, baseUrl: event.target.value })} spellCheck={false}/></label><label>模型 ID<input required value={mediaProfileForm.model} disabled={mediaProfileBusy} onChange={(event) => setMediaProfileForm({ ...mediaProfileForm, model: event.target.value })} spellCheck={false}/></label><label>输出尺寸<select disabled={mediaProfileBusy} value={mediaProfileForm.size} onChange={(event) => setMediaProfileForm({ ...mediaProfileForm, size: event.target.value })}>{mediaProfileForm.capability === "image" ? <><option value="1024x1536">1024×1536 竖图</option><option value="1024x1024">1024×1024 方图</option><option value="1536x1024">1536×1024 横图</option></> : <><option value="720x1280">720×1280 竖屏</option><option value="1280x720">1280×720 横屏</option><option value="1024x1792">1024×1792 高清竖屏</option><option value="1792x1024">1792×1024 高清横屏</option></>}</select></label><label>API Key<input type="password" value={mediaProfileForm.apiKey || ""} disabled={mediaProfileBusy} onChange={(event) => setMediaProfileForm({ ...mediaProfileForm, apiKey: event.target.value })} placeholder={mediaProfileForm.id ? "留空则保留原 Key" : "仅保存到系统凭据库"} autoComplete="off"/></label><label className="check"><input type="checkbox" checked={mediaProfileForm.isDefault} disabled={mediaProfileBusy} onChange={(event) => setMediaProfileForm({ ...mediaProfileForm, isDefault: event.target.checked })}/>设为该能力的默认模型</label>{hasSoraProfile && <div className="video-profile-warning">OpenAI 已公告 Videos API 与 Sora 2 将于 2026-09-24 停止服务。请提前准备兼容服务并验证单镜头。</div>}<div><button type="button" className="ghost" disabled={mediaProfileBusy} onClick={() => setMediaProfileForm(initialMediaProfile)}>清空</button>{mediaProfileForm.id && <button type="button" className="ghost" disabled={mediaProfileBusy} onClick={() => setMediaProfileForm(initialMediaProfile)}>取消编辑</button>}<button className="primary" disabled={mediaProfileBusy}>{mediaProfileBusy ? "保存中…" : mediaProfileForm.id ? "保存修改" : "保存媒体模型"}</button></div></form>
    </div>;
  }

  function renderModels() {
    return <><header className="topbar"><div><span className="eyebrow">MODEL PROFILES</span><h1>模型档案</h1><p>统一管理写作模型与视频工坊使用的媒体模型；密钥分别保存在系统凭据库。</p></div></header><div className="content-area"><div className="model-tabs"><button className={modelTab === "writing" ? "active" : ""} onClick={() => setModelTab("writing")}>写作模型</button><button className={modelTab === "media" ? "active" : ""} onClick={() => setModelTab("media")}>媒体模型</button></div>{modelTab === "writing" ? <div className="model-layout">
      <section className="profile-list">{profiles.map((profile) => { const isDeepSeekWeb = profile.adapterMode === "deepseek_web"; const isZhipuWeb = profile.adapterMode === "zhipu_web"; return <article key={profile.id}><div><span className={`status-dot ${profile.hasApiKey ? "connected" : ""}`}></span><div><h3>{profile.name} {profile.isDefault && <em>默认</em>}</h3><p>{profile.providerName} · {profile.model || "演示引擎"}</p><small>{isDeepSeekWeb ? "DeepSeek 网页反代 · Bearer 令牌" : isZhipuWeb ? "智谱清言网页反代 · Bearer 令牌" : profile.baseUrl}</small><small>调用间隔：{profile.requestIntervalMs ? `${profile.requestIntervalMs / 1000} 秒` : "不限制"}</small></div></div><div><button onClick={() => setProfileForm({ id: profile.id, name: profile.name, baseUrl: profile.baseUrl, model: profile.model, providerName: profile.providerName, adapterMode: profile.adapterMode || "openai", apiKey: "", isDefault: profile.isDefault, requestIntervalMs: profile.requestIntervalMs })}>编辑</button><button className="danger-link" onClick={() => void removeEntity("model_profile", profile.id, profile.name)}>删除</button></div></article>; })}</section>
      <form className="profile-form" onSubmit={saveProfile}><span className="eyebrow">{profileForm.id ? "EDIT PROFILE" : "NEW PROFILE"}</span><h2>{profileForm.id ? "编辑模型档案" : "添加模型档案"}</h2><label>档案名称<input value={profileForm.name} onChange={(e) => setProfileForm({ ...profileForm, name: e.target.value })}/></label><label>连接方式<select value={profileForm.adapterMode} onChange={(e) => { const adapterMode = e.target.value as SaveModelProfileInput["adapterMode"]; const isDeepSeekWeb = adapterMode === "deepseek_web"; const isZhipuWeb = adapterMode === "zhipu_web"; setProfileForm({ ...profileForm, adapterMode, baseUrl: isDeepSeekWeb ? "https://chat.deepseek.com/api/v0" : isZhipuWeb ? "https://chatglm.cn/chatglm/backend-api" : profileForm.baseUrl, model: isDeepSeekWeb ? "deepseek-web" : isZhipuWeb ? "chatglm" : profileForm.model, providerName: isDeepSeekWeb ? "DeepSeek 网页反代" : isZhipuWeb ? "智谱清言网页反代" : profileForm.providerName }); }}><option value="openai">OpenAI 兼容接口</option><option value="deepseek_web">DeepSeek 网页反代（Bearer）</option><option value="zhipu_web">智谱清言网页反代（Bearer）</option></select></label>{profileForm.adapterMode === "deepseek_web" ? <div className="field-help proxy-warning">只需填写你本人 DeepSeek 网页账号的 Bearer 令牌。系统会调用 DeepSeek 网页协议并保留其会话额度；不会绕过验证码、风控或账户限制。<a className="official-link" href="https://chat.deepseek.com/" target="_blank" rel="noreferrer">DeepSeek 官网：https://chat.deepseek.com/ ↗</a></div> : profileForm.adapterMode === "zhipu_web" ? <div className="field-help proxy-warning">只需填写你本人智谱清言网页账号的 chatglm_refresh_token（Bearer 令牌）。系统会调用网页流式接口；网页协议可能变化，请仅用于你本人账号并遵守服务协议。<a className="official-link" href="https://chatglm.cn/main/alltoolsdetail?lang=zh" target="_blank" rel="noreferrer">智谱清言官网：https://chatglm.cn/main/alltoolsdetail?lang=zh ↗</a></div> : <><label>服务名称<input value={profileForm.providerName} onChange={(e) => setProfileForm({ ...profileForm, providerName: e.target.value })}/></label><label>Base URL<input value={profileForm.baseUrl} onChange={(e) => setProfileForm({ ...profileForm, baseUrl: e.target.value })}/><small className="field-help">例如 https://api.openai.com/v1；接口需要兼容 /chat/completions。</small></label><label>模型 ID<input value={profileForm.model} onChange={(e) => setProfileForm({ ...profileForm, model: e.target.value })} placeholder="例如 gpt-4o-mini"/></label></>}{["deepseek_web", "zhipu_web"].includes(profileForm.adapterMode) && renderTokenGuide(profileForm.adapterMode)}<label>Bearer 令牌<input type="password" value={profileForm.apiKey || ""} onChange={(e) => setProfileForm({ ...profileForm, apiKey: e.target.value })} placeholder={profileForm.id ? "留空则保留原值" : "仅存入 Windows 凭据库"}/></label><label>调用间隔（秒）<input type="number" min={0} max={300} step={0.5} value={profileForm.requestIntervalMs / 1000} onChange={(e) => setProfileForm({ ...profileForm, requestIntervalMs: Math.min(300000, Math.max(0, Math.round(Number(e.target.value || 0) * 1000))) })}/><small className="field-help">0 表示不限制；网页端额度和服务限制仍然有效。</small></label><label className="check"><input type="checkbox" checked={profileForm.isDefault} onChange={(e) => setProfileForm({ ...profileForm, isDefault: e.target.checked })}/>设为默认模型</label><div><button type="button" className="ghost" onClick={() => setProfileForm(initialProfile)}>清空</button><button className="primary" disabled={busy}>保存档案</button></div></form>
    </div> : renderMediaModels()}</div></>;
  }

  function renderConversations() {
    const statusLabel: Record<string, string> = { success: "成功", error: "失败", skipped: "跳过" };
    return <><header className="topbar"><div><span className="eyebrow">MODEL CONVERSATIONS</span><h1>大模型对话记录</h1><p>所有模型请求和回复都保存在本机 SQLite 中，不会保存 Bearer 令牌。你可以查看或删除任意记录。</p></div><button className="danger-ghost" disabled={!conversations.length} onClick={() => confirm("永久删除全部对话记录？此操作无法撤销。") && api.clearConversations().then(() => { setConversations([]); notify("全部对话记录已删除"); }).catch(fail)}>清空全部</button></header><div className="content-area"><div className="conversation-list">{conversations.map((conversation) => <article className="conversation-card" key={conversation.id}><header><div><span className={`conversation-status ${conversation.status}`}>{statusLabel[conversation.status] || conversation.status}</span><h2>{conversation.providerName || conversation.model}</h2><p>{conversation.model} · {conversation.adapterMode} · {dateLabel(conversation.createdAt)}</p></div><div className="conversation-meta"><small>{conversation.tokens ? `${conversation.tokens} tokens` : "未提供 token 统计"} · {conversation.durationMs} ms</small><button className="danger-link" onClick={() => api.deleteConversation(conversation.id).then(() => { setConversations((items) => items.filter((item) => item.id !== conversation.id)); notify("对话记录已删除"); }).catch(fail)}>删除</button></div></header><details><summary>查看请求与回复</summary><div className="conversation-columns"><section><label>请求</label><pre>{conversation.requestText}</pre></section><section><label>回复</label><pre>{conversation.responseText || conversation.errorMessage || "无返回内容"}</pre></section></div></details></article>)}{!conversations.length && <div className="empty-state"><h2>还没有对话记录</h2><p>下一次调用模型后，请求和回复会自动出现在这里。</p></div>}</div></div></>;
  }

  function renderTrash() {
    return <><header className="topbar"><div><span className="eyebrow">RECYCLE BIN</span><h1>回收站</h1><p>删除内容不会自动清空，可以恢复或手动永久删除。</p></div><button className="danger-ghost" disabled={!trash.length} onClick={() => confirm("永久清空回收站？此操作无法撤销。") && api.emptyTrash().then(() => { setTrash([]); notify("回收站已清空"); void loadProjects(); }).catch(fail)}>永久清空</button></header><div className="content-area"><div className="trash-list">{trash.map((item) => <article key={item.id}><div className="trash-icon">♲</div><div><span>{entityNames[item.entityType] || item.entityType}</span><h3>{item.displayName}</h3><p>删除于 {dateLabel(item.deletedAt)}</p></div><div><button onClick={() => void api.restoreTrash(item.id).then(async () => { setTrash(await api.trash()); await loadProjects(); notify("已恢复"); }).catch(fail)}>恢复</button><button className="danger-link" onClick={() => confirm("永久删除后无法恢复，继续吗？") && api.permanentlyDelete(item.id).then(async () => { setTrash(await api.trash()); notify("已永久删除"); }).catch(fail)}>永久删除</button></div></article>)}{!trash.length && <div className="empty-state"><h2>回收站是空的</h2><p>这里的内容不会被自动清理。</p></div>}</div></div></>;
  }
}
