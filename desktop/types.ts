/** 桌面界面与 Tauri 命令共享的数据契约。 */
export type StoryStage = "setup" | "outline" | "drafting" | "review" | "finished";
export type ProjectStatus = "ready" | "running" | "paused" | "failed" | "finished";

export interface StoryProject {
  id: string;
  title: string;
  genre: string;
  platform: string;
  premise: string;
  tone: string;
  targetWords: number;
  totalChapters: number;
  currentChapter: number;
  stage: StoryStage;
  status: ProjectStatus;
  progress: number;
  createdAt: string;
  updatedAt: string;
}

export interface StoryArtifact {
  id: string;
  projectId: string;
  kind: string;
  title: string;
  content: string;
  version: number;
  locked: boolean;
  createdAt: string;
  updatedAt: string;
}

export interface Chapter {
  id: string;
  projectId: string;
  chapterNo: number;
  title: string;
  outline: string;
  content: string;
  summary: string;
  status: "planned" | "writing" | "reviewing" | "complete";
  wordCount: number;
  reviewScore: number;
  createdAt: string;
  updatedAt: string;
}

export interface MemoryItem {
  id: string;
  projectId: string;
  chapterNo: number;
  type: "character" | "foreshadow" | "timeline" | "world" | "relationship";
  title: string;
  content: string;
  state: string;
  importance: number;
  createdAt: string;
}

export interface GenerationRun {
  id: string;
  projectId: string;
  stage: string;
  status: string;
  provider: string;
  message: string;
  tokens: number;
  createdAt: string;
  finishedAt: string | null;
}

export interface ReviewIssue {
  id: string;
  projectId: string;
  chapterNo: number;
  severity: string;
  category: string;
  message: string;
  status: string;
  createdAt: string;
}

export interface ProjectBundle {
  project: StoryProject;
  artifacts: StoryArtifact[];
  chapters: Chapter[];
  memory: MemoryItem[];
  runs: GenerationRun[];
  issues: ReviewIssue[];
  engine: {
    mode: "connected" | "demo";
    provider: string;
  };
}

export interface CreateProjectInput {
  title: string;
  genre: string;
  platform: string;
  premise: string;
  tone: string;
  targetWords: number;
}

export interface GeneratedBible {
  title: string;
  logline: string;
  readerPromise: string;
  protagonist: string;
  world: string;
  coreConflict: string;
  endingReserve: string;
  markdown: string;
}

export interface GeneratedChapter {
  title: string;
  content: string;
  summary: string;
  facts: Array<{ type: MemoryItem["type"]; title: string; content: string; importance: number }>;
  review: { score: number; note: string; category: string };
  provider: string;
  tokens: number;
}
