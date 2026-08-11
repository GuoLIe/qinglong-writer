import type {
  BrowserSessionStatus, ChapterRevision, CreateProjectInput, CreateScanJobInput, EngineInfo, ModelConversation, ModelProfile,
  PremiseAssistInput, PremiseAssistResponse, ProjectBundle, SaveModelProfileInput, SaveSkillDraftInput, ScanBundle, ScanJob, SkillDefinition,
  DeslopChapterInput, SkillUpdateResult, SkillVersion, StoryProject, TrashItem, UpdateChapterInput, ChapterAssistInput, ChapterAssistResponse, FreeSession, FreeSessionBundle,
  CreateFreeSessionInput, UpdateFreeSessionInput, MediaProfile, SaveMediaProfileInput, VideoProductionState,
} from "./types";

export interface DesktopModelSettings { baseUrl: string; model: string; providerName: string; adapterMode: "openai" | "deepseek_web" | "zhipu_web"; hasApiKey: boolean; apiKey?: string; requestIntervalMs: number; }

async function invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke: tauriInvoke } = await import("@tauri-apps/api/core");
  return tauriInvoke<T>(command, args);
}

export const api = {
  listProjects: () => invoke<{ projects: StoryProject[]; engine: EngineInfo }>("list_projects"),
  getProject: (projectId: string) => invoke<ProjectBundle>("get_project_bundle", { projectId }),
  createProject: (input: CreateProjectInput) => invoke<ProjectBundle>("create_project", { input }),
  assistPremise: (input: PremiseAssistInput) => invoke<PremiseAssistResponse>("assist_premise", { input }),
  setProjectStatus: (projectId: string, status: string) => invoke<ProjectBundle>("update_project_status", { projectId, status }),
  generate: (projectId: string) => invoke<ProjectBundle>("generate_next_step", { projectId }),
  updateChapter: (chapterId: string, input: UpdateChapterInput) => invoke<ProjectBundle>("update_chapter", { chapterId, input }),
  chapterRevisions: (chapterId: string) => invoke<ChapterRevision[]>("list_chapter_revisions", { chapterId }),
  restoreChapterRevision: (chapterId: string, revisionId: string) => invoke<ProjectBundle>("restore_chapter_revision", { chapterId, revisionId }),
  reanalyzeChapter: (chapterId: string) => invoke<ProjectBundle>("reanalyze_chapter", { chapterId }),
  deslopChapter: (input: DeslopChapterInput) => invoke<ProjectBundle>("deslop_chapter", { input }),
  assistChapter: (input: ChapterAssistInput) => invoke<ChapterAssistResponse>("assist_chapter", { input }),
  remove: (entityType: string, entityId: string) => invoke<void>("delete_entity", { entityType, entityId }),
  trash: () => invoke<TrashItem[]>("list_trash"),
  restoreTrash: (trashId: string) => invoke<void>("restore_trash_item", { trashId }),
  permanentlyDelete: (trashId: string) => invoke<void>("permanently_delete_trash_item", { trashId }),
  emptyTrash: () => invoke<void>("empty_trash"),
  modelProfiles: () => invoke<ModelProfile[]>("list_model_profiles"),
  saveModelProfile: (input: SaveModelProfileInput) => invoke<ModelProfile>("save_model_profile", { input }),
  conversations: () => invoke<ModelConversation[]>("list_model_conversations"),
  deleteConversation: (conversationId: string) => invoke<void>("delete_model_conversation", { conversationId }),
  clearConversations: () => invoke<void>("clear_model_conversations"),
  freeSessions: () => invoke<FreeSession[]>("list_free_sessions"),
  createFreeSession: (input: CreateFreeSessionInput) => invoke<FreeSessionBundle>("create_free_session", { input }),
  freeSession: (sessionId: string) => invoke<FreeSessionBundle>("get_free_session", { sessionId }),
  updateFreeSession: (sessionId: string, input: UpdateFreeSessionInput) => invoke<FreeSession>("update_free_session", { sessionId, input }),
  sendFreeMessage: (sessionId: string, content: string) => invoke<FreeSessionBundle>("send_free_message", { input: { sessionId, content } }),
  createProjectFromFreeSession: (sessionId: string, kind: "long" | "short") => invoke<ProjectBundle>("create_project_from_free_session", { sessionId, kind }),
  deleteFreeSession: (sessionId: string) => invoke<void>("delete_free_session", { sessionId }),
  deleteFreeMessage: (messageId: string) => invoke<void>("delete_free_message", { messageId }),
  saveFreeMessageAsArtifact: (input: { messageId: string; projectId: string; title: string; kind: string }) => invoke<void>("save_free_message_as_artifact", { input }),
  exportFreeSession: (sessionId: string) => invoke<string | null>("export_free_session", { sessionId }),
  openOfficialUrl: (url: string) => invoke<void>("open_official_url", { url }),
  skills: () => invoke<SkillDefinition[]>("list_skills"),
  skillVersions: (skillId: string) => invoke<SkillVersion[]>("list_skill_versions", { skillId }),
  saveSkillDraft: (input: SaveSkillDraftInput) => invoke<SkillVersion>("save_skill_draft", { input }),
  publishSkill: (versionId: string, newVersion: string) => invoke<SkillVersion>("publish_skill_version", { versionId, newVersion }),
  activateSkill: (skillId: string, versionId: string) => invoke<void>("activate_skill_version", { skillId, versionId }),
  enableSkill: (skillId: string, enabled: boolean) => invoke<void>("set_skill_enabled", { skillId, enabled }),
  checkSkillUpdates: () => invoke<SkillUpdateResult>("check_skill_updates"),
  createScan: (input: CreateScanJobInput) => invoke<ScanJob>("create_scan_job", { input }),
  scans: () => invoke<ScanJob[]>("list_scan_jobs"),
  scan: (jobId: string) => invoke<ScanBundle>("get_scan_bundle", { jobId }),
  runScan: (jobId: string) => invoke<ScanBundle>("run_scan_job", { jobId }),
  cancelScan: (jobId: string) => invoke<ScanJob>("cancel_scan_job", { jobId }),
  attachReport: (projectId: string, reportId: string) => invoke<void>("attach_scan_report", { projectId, reportId }),
  browserStatus: () => invoke<BrowserSessionStatus>("get_browser_status"),
  launchBrowser: () => invoke<BrowserSessionStatus>("launch_scan_browser"),
  exportNovel: (projectId: string) => invoke<string | null>("export_novel", { projectId }),
  videoProduction: (projectId: string) => invoke<VideoProductionState>("get_video_production", { projectId }),
  mediaProfiles: () => invoke<MediaProfile[]>("list_media_profiles"),
  saveMediaProfile: (input: SaveMediaProfileInput) => invoke<MediaProfile>("save_media_profile", { input }),
  deleteMediaProfile: (profileId: string) => invoke<MediaProfile[]>("delete_media_profile", { profileId }),
  saveVideoSettings: (projectId: string, imageProfileId: string | null, videoProfileId: string | null) =>
    invoke<VideoProductionState>("save_video_project_settings", { input: { projectId, imageProfileId, videoProfileId } }),
  generateCharacterReference: (projectId: string, characterId: string, profileId: string) =>
    invoke<VideoProductionState>("generate_character_reference", { projectId, characterId, profileId }),
  importCharacterReference: (projectId: string, characterId: string) =>
    invoke<VideoProductionState | null>("import_character_reference", { projectId, characterId }),
  generateStoryboardImage: (projectId: string, shotId: string, profileId: string) =>
    invoke<VideoProductionState>("generate_storyboard_image", { projectId, shotId, profileId }),
  startShotVideo: (projectId: string, shotId: string, profileId: string) =>
    invoke<VideoProductionState>("start_shot_video", { projectId, shotId, profileId }),
  refreshVideoJobs: (projectId: string) => invoke<VideoProductionState>("refresh_video_jobs", { projectId }),
  abandonVideoJob: (projectId: string, jobId: string) => invoke<VideoProductionState>("abandon_video_job", { projectId, jobId }),
  videoAssetPreviewPath: (assetId: string) => invoke<string>("get_video_asset_preview_path", { assetId }),
  exportVideoAsset: (assetId: string) => invoke<string | null>("export_video_asset", { assetId }),
  composeSceneVideo: (projectId: string, sceneId: string) => invoke<VideoProductionState>("compose_scene_video", { projectId, sceneId }),
  composeProjectVideo: (projectId: string) => invoke<VideoProductionState>("compose_project_video", { projectId }),
};

export async function getDesktopModelSettings() { return invoke<DesktopModelSettings>("get_model_settings"); }
export async function saveDesktopModelSettings(settings: DesktopModelSettings) { return invoke<EngineInfo>("save_model_settings", { settings }); }
