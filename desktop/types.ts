export type StoryStage = "setup" | "outline" | "drafting" | "review" | "short_concept" | "short_outline" | "short_drafting" | "short_review" | "finished";
export type ProjectStatus = "ready" | "running" | "paused" | "failed" | "finished";
export type ProjectKind = "long" | "short";
export type ModelAdapterMode = "openai" | "deepseek_web" | "zhipu_web";

export interface StoryProject {
  id: string; title: string; genre: string; platform: string; premise: string; tone: string;
  targetWords: number; totalChapters: number; currentChapter: number; stage: StoryStage;
  status: ProjectStatus; progress: number; createdAt: string; updatedAt: string; kind: ProjectKind;
}

export interface StoryArtifact { id: string; projectId: string; kind: string; title: string; content: string; version: number; locked: boolean; createdAt: string; updatedAt: string; }
export interface Chapter { id: string; projectId: string; chapterNo: number; title: string; outline: string; content: string; summary: string; status: "planned" | "writing" | "reviewing" | "complete"; wordCount: number; reviewScore: number; createdAt: string; updatedAt: string; analysisStatus: "current" | "stale"; }
export interface MemoryItem { id: string; projectId: string; chapterNo: number; type: "character" | "foreshadow" | "timeline" | "world" | "relationship"; title: string; content: string; state: string; importance: number; createdAt: string; }
export interface GenerationRun { id: string; projectId: string; stage: string; status: string; provider: string; message: string; tokens: number; createdAt: string; finishedAt: string | null; }
export interface ReviewIssue { id: string; projectId: string; chapterNo: number; severity: string; category: string; message: string; status: string; createdAt: string; }
export interface ShortStorySpec { projectId: string; targetEmotion: string; pointOfView: string; platformTemplate: string; workflowMode: string; sectionCount: number; coreReversal: string; currentSection: number; }
export interface ProjectBundle { project: StoryProject; artifacts: StoryArtifact[]; chapters: Chapter[]; memory: MemoryItem[]; runs: GenerationRun[]; issues: ReviewIssue[]; engine: EngineInfo; shortSpec: ShortStorySpec | null; }
export interface EngineInfo { mode: "connected" | "demo"; provider: string; }

export interface CreateProjectInput {
  title: string; genre: string; platform: string; premise: string; tone: string; targetWords: number; kind: ProjectKind;
  shortSpec?: { targetEmotion: string; pointOfView: string; platformTemplate: string; workflowMode: string; sectionCount: number };
}
export interface PremiseChatMessage { role: "user" | "assistant"; content: string; }
export interface PremiseAssistInput {
  kind: ProjectKind; title: string; genre: string; platform: string; tone: string; targetWords: number;
  currentPremise: string; instruction: string; history: PremiseChatMessage[];
}
export interface PremiseAssistResponse { premise: string; alternatives: string[]; reply: string; }
export interface UpdateChapterInput { title: string; outline: string; content: string; summary: string; }
export interface DeslopChapterInput { chapterId: string; instruction?: string; }
export interface ChapterAssistMessage { role: "user" | "assistant"; content: string; }
export interface ChapterAssistInput { chapterId: string; instruction: string; action: "consult" | "rewrite"; title: string; outline: string; content: string; summary: string; history: ChapterAssistMessage[]; modelProfileId?: string | null; }
export interface ChapterAssistResponse { reply: string; proposedTitle: string | null; proposedOutline: string | null; proposedContent: string | null; proposedSummary: string | null; changes: string[]; provider: string; tokens: number; }
export interface ChapterRevision { id: string; chapterId: string; version: number; title: string; outline: string; content: string; summary: string; wordCount: number; reviewScore: number; source: string; createdAt: string; }

export interface TrashItem { id: string; entityType: string; entityId: string; parentId: string | null; displayName: string; deletedAt: string; }
export interface ModelConversation { id: string; profileId: string; providerName: string; model: string; adapterMode: string; requestText: string; responseText: string; status: string; errorMessage: string; tokens: number; durationMs: number; createdAt: string; }
export type FreeMode = "inspiration" | "editor" | "structure";
export type FreeContextType = "none" | "project" | "story_bible" | "master_outline" | "latest_chapter" | "custom";
export interface FreeSession { id: string; title: string; mode: FreeMode; contextType: FreeContextType; projectId: string | null; customContext: string; modelProfileId: string | null; pinned: boolean; createdAt: string; updatedAt: string; lastMessagePreview: string; }
export interface FreeMessage { id: string; sessionId: string; role: "user" | "assistant"; content: string; providerName: string; modelProfileId: string | null; tokens: number; createdAt: string; }
export interface FreeSessionBundle { session: FreeSession; messages: FreeMessage[]; }
export interface CreateFreeSessionInput { title: string; mode: FreeMode; contextType: FreeContextType; projectId?: string | null; customContext: string; modelProfileId?: string | null; }
export interface UpdateFreeSessionInput { title: string; mode: FreeMode; contextType: FreeContextType; projectId?: string | null; customContext: string; modelProfileId?: string | null; pinned: boolean; }
export interface ModelProfile { id: string; name: string; baseUrl: string; model: string; providerName: string; adapterMode: ModelAdapterMode; hasApiKey: boolean; isDefault: boolean; requestIntervalMs: number; createdAt: string; updatedAt: string; }
export interface SaveModelProfileInput { id?: string; name: string; baseUrl: string; model: string; providerName: string; adapterMode: ModelAdapterMode; apiKey?: string; isDefault: boolean; requestIntervalMs: number; }

export interface SkillDefinition { id: string; slug: string; name: string; description: string; category: string; enabled: boolean; executable: boolean; activeVersionId: string; upstreamVersion: string; upstreamCommit: string; }
export interface SkillVersion { id: string; skillId: string; version: string; status: "draft" | "published"; source: "builtin" | "user" | "upstream"; markdown: string; referencesJson: string; parametersJson: string; modelProfileId: string | null; parentVersionId: string | null; changelog: string; checksum: string; createdAt: string; publishedAt: string | null; }
export interface SaveSkillDraftInput { skillId: string; versionId?: string; markdown: string; referencesJson: string; parametersJson: string; modelProfileId?: string | null; changelog: string; }
export interface SkillUpdateResult { checked: number; created: number; message: string; }

export type ScanPlatform = "qidian" | "fanqie" | "qimao" | "jjwxc" | "ciweimao";
export interface CreateScanJobInput { platform: ScanPlatform; rankType: string; channel: string; sampleLimit: number; detailDepth: string; }
export interface ScanJob { id: string; platform: ScanPlatform; rankType: string; channel: string; sampleLimit: number; detailDepth: string; status: "queued" | "running" | "needs_user" | "complete" | "failed" | "cancelled"; progress: number; message: string; error: string; createdAt: string; startedAt: string | null; finishedAt: string | null; }
export interface ScanEntry { id: string; jobId: string; rank: number; bookId: string; title: string; author: string; genre: string; status: string; wordCount: number; metricName: string; metricValue: string; tags: string[]; intro: string; url: string; }
export interface ScanReport { id: string; jobId: string; title: string; content: string; qualityStatus: string; validCount: number; createdAt: string; }
export interface ScanBundle { job: ScanJob; entries: ScanEntry[]; report: ScanReport | null; }
export interface BrowserSessionStatus { status: "running" | "stopped" | "unavailable"; chromePath: string; profilePath: string; port: number; message: string; }

export interface VideoCharacter {
  id: string;
  name: string;
  aliases: string[];
  description: string;
  chapterNo: number;
  importance: number;
  consistencyKey: string;
  locked: boolean;
  conflicts: string[];
}
export interface VideoShot {
  id: string;
  index: number;
  summary: string;
  camera: string;
  imagePrompt: string;
  videoPrompt: string;
  characters: string[];
  consistencyKeys: string[];
  durationSeconds: number;
}
export interface VideoScene {
  id: string;
  sourceChapterId: string;
  chapterNo: number;
  title: string;
  summary: string;
  characters: string[];
  shotCount: number;
  status: "ready" | "draft";
  shots: VideoShot[];
}
export interface VideoWorkbenchStats {
  characters: number;
  scenes: number;
  storyboards: number;
  tasks: number;
  completedChapters: number;
  totalChapters: number;
}
export interface VideoWorkbench {
  projectId: string;
  title: string;
  formatVersion: string;
  aspectRatio: string;
  characters: VideoCharacter[];
  scenes: VideoScene[];
  stats: VideoWorkbenchStats;
  warnings: string[];
  ready: boolean;
}
export type MediaCapability = "image" | "video";
export interface MediaProfile {
  id: string;
  name: string;
  capability: MediaCapability;
  providerName: string;
  adapterMode: "openai";
  baseUrl: string;
  model: string;
  size: string;
  hasApiKey: boolean;
  isDefault: boolean;
  createdAt: string;
  updatedAt: string;
}
export interface SaveMediaProfileInput {
  id?: string;
  name: string;
  capability: MediaCapability;
  providerName: string;
  adapterMode: "openai";
  baseUrl: string;
  model: string;
  size: string;
  apiKey?: string;
  isDefault: boolean;
}
export interface VideoProjectSettings {
  projectId: string;
  imageProfileId: string | null;
  videoProfileId: string | null;
  aspectRatio: string;
  updatedAt: string;
}
export interface VideoAsset {
  id: string;
  projectId: string;
  assetType: "character_reference" | "storyboard_image" | "shot_video" | "scene_video" | "project_video";
  entityId: string;
  consistencyKey: string;
  prompt: string;
  providerProfileId: string | null;
  status: "missing" | "queued" | "in_progress" | "complete" | "stale" | "failed";
  progress: number;
  mimeType: string;
  hasFile: boolean;
  error: string;
  createdAt: string;
  updatedAt: string;
}
export interface VideoJob {
  id: string;
  projectId: string;
  assetId: string;
  providerProfileId: string | null;
  jobType: string;
  remoteJobId: string;
  status: "queued" | "in_progress" | "submission_unknown" | "complete" | "failed" | "cancelled";
  progress: number;
  prompt: string;
  error: string;
  createdAt: string;
  updatedAt: string;
  finishedAt: string | null;
}
export interface RenderEngineStatus { available: boolean; message: string; }
export interface VideoProductionState {
  workbench: VideoWorkbench;
  profiles: MediaProfile[];
  settings: VideoProjectSettings;
  assets: VideoAsset[];
  jobs: VideoJob[];
  characterReferencesReady: boolean;
  renderEngine: RenderEngineStatus;
}
