use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryProject {
    pub id: String,
    pub title: String,
    pub genre: String,
    pub platform: String,
    pub premise: String,
    pub tone: String,
    pub target_words: i64,
    pub total_chapters: i64,
    pub current_chapter: i64,
    pub stage: String,
    pub status: String,
    pub progress: i64,
    pub created_at: String,
    pub updated_at: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryArtifact {
    pub id: String,
    pub project_id: String,
    pub kind: String,
    pub title: String,
    pub content: String,
    pub version: i64,
    pub locked: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chapter {
    pub id: String,
    pub project_id: String,
    pub chapter_no: i64,
    pub title: String,
    pub outline: String,
    pub content: String,
    pub summary: String,
    pub status: String,
    pub word_count: i64,
    pub review_score: i64,
    pub created_at: String,
    pub updated_at: String,
    pub analysis_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryItem {
    pub id: String,
    pub project_id: String,
    pub chapter_no: i64,
    pub r#type: String,
    pub title: String,
    pub content: String,
    pub state: String,
    pub importance: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationRun {
    pub id: String,
    pub project_id: String,
    pub stage: String,
    pub status: String,
    pub provider: String,
    pub message: String,
    pub tokens: i64,
    pub created_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewIssue {
    pub id: String,
    pub project_id: String,
    pub chapter_no: i64,
    pub severity: String,
    pub category: String,
    pub message: String,
    pub status: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineInfo {
    pub mode: String,
    pub provider: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectBundle {
    pub project: StoryProject,
    pub artifacts: Vec<StoryArtifact>,
    pub chapters: Vec<Chapter>,
    pub memory: Vec<MemoryItem>,
    pub runs: Vec<GenerationRun>,
    pub issues: Vec<ReviewIssue>,
    pub engine: EngineInfo,
    pub short_spec: Option<ShortStorySpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectListResponse {
    pub projects: Vec<StoryProject>,
    pub engine: EngineInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateProjectInput {
    pub title: String,
    pub genre: String,
    pub platform: String,
    pub premise: String,
    pub tone: String,
    pub target_words: i64,
    #[serde(default = "default_project_kind")]
    pub kind: String,
    #[serde(default)]
    pub short_spec: Option<CreateShortStoryInput>,
}

fn default_project_kind() -> String { "long".into() }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PremiseChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PremiseAssistInput {
    pub kind: String,
    pub title: String,
    pub genre: String,
    pub platform: String,
    pub tone: String,
    pub target_words: i64,
    pub current_premise: String,
    pub instruction: String,
    #[serde(default)]
    pub history: Vec<PremiseChatMessage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PremiseAssistResponse {
    pub premise: String,
    pub alternatives: Vec<String>,
    pub reply: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateShortStoryInput {
    pub target_emotion: String,
    pub point_of_view: String,
    pub platform_template: String,
    pub workflow_mode: String,
    pub section_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortStorySpec {
    pub project_id: String,
    pub target_emotion: String,
    pub point_of_view: String,
    pub platform_template: String,
    pub workflow_mode: String,
    pub section_count: i64,
    pub core_reversal: String,
    pub current_section: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateChapterInput {
    pub title: String,
    pub outline: String,
    pub content: String,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeslopChapterInput {
    pub chapter_id: String,
    #[serde(default)]
    pub instruction: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterAssistMessage {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterAssistInput {
    pub chapter_id: String,
    pub instruction: String,
    pub action: String,
    pub title: String,
    pub outline: String,
    pub content: String,
    pub summary: String,
    #[serde(default)]
    pub history: Vec<ChapterAssistMessage>,
    pub model_profile_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterAssistResponse {
    pub reply: String,
    pub proposed_title: Option<String>,
    pub proposed_outline: Option<String>,
    pub proposed_content: Option<String>,
    pub proposed_summary: Option<String>,
    pub changes: Vec<String>,
    pub provider: String,
    pub tokens: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterRevision {
    pub id: String,
    pub chapter_id: String,
    pub version: i64,
    pub title: String,
    pub outline: String,
    pub content: String,
    pub summary: String,
    pub word_count: i64,
    pub review_score: i64,
    pub source: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashItem {
    pub id: String,
    pub entity_type: String,
    pub entity_id: String,
    pub parent_id: Option<String>,
    pub display_name: String,
    pub deleted_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelConversation {
    pub id: String,
    pub profile_id: String,
    pub provider_name: String,
    pub model: String,
    pub adapter_mode: String,
    pub request_text: String,
    pub response_text: String,
    pub status: String,
    pub error_message: String,
    pub tokens: i64,
    pub duration_ms: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FreeSession {
    pub id: String,
    pub title: String,
    pub mode: String,
    pub context_type: String,
    pub project_id: Option<String>,
    pub custom_context: String,
    pub model_profile_id: Option<String>,
    pub pinned: bool,
    pub created_at: String,
    pub updated_at: String,
    pub last_message_preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FreeMessage {
    pub id: String,
    pub session_id: String,
    pub role: String,
    pub content: String,
    pub provider_name: String,
    pub model_profile_id: Option<String>,
    pub tokens: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FreeSessionBundle {
    pub session: FreeSession,
    pub messages: Vec<FreeMessage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateFreeSessionInput {
    pub title: String,
    pub mode: String,
    pub context_type: String,
    pub project_id: Option<String>,
    pub custom_context: String,
    pub model_profile_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateFreeSessionInput {
    pub title: String,
    pub mode: String,
    pub context_type: String,
    pub project_id: Option<String>,
    pub custom_context: String,
    pub model_profile_id: Option<String>,
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FreeChatInput {
    pub session_id: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveFreeMessageInput {
    pub message_id: String,
    pub project_id: String,
    pub title: String,
    pub kind: String,
}


#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelProfile {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub model: String,
    pub provider_name: String,
    pub adapter_mode: String,
    pub has_api_key: bool,
    pub is_default: bool,
    pub request_interval_ms: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveModelProfileInput {
    pub id: Option<String>,
    pub name: String,
    pub base_url: String,
    pub model: String,
    pub provider_name: String,
    #[serde(default = "default_adapter_mode")]
    pub adapter_mode: String,
    pub api_key: Option<String>,
    pub is_default: bool,
    #[serde(default)]
    pub request_interval_ms: i64,
}

fn default_adapter_mode() -> String {
    "openai".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillDefinition {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub category: String,
    pub enabled: bool,
    pub executable: bool,
    pub active_version_id: String,
    pub upstream_version: String,
    pub upstream_commit: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillVersion {
    pub id: String,
    pub skill_id: String,
    pub version: String,
    pub status: String,
    pub source: String,
    pub markdown: String,
    pub references_json: String,
    pub parameters_json: String,
    pub model_profile_id: Option<String>,
    pub parent_version_id: Option<String>,
    pub changelog: String,
    pub checksum: String,
    pub created_at: String,
    pub published_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveSkillDraftInput {
    pub skill_id: String,
    pub version_id: Option<String>,
    pub markdown: String,
    pub references_json: String,
    pub parameters_json: String,
    pub model_profile_id: Option<String>,
    pub changelog: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanJob {
    pub id: String,
    pub platform: String,
    pub rank_type: String,
    pub channel: String,
    pub sample_limit: i64,
    pub detail_depth: String,
    pub status: String,
    pub progress: i64,
    pub message: String,
    pub error: String,
    pub created_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateScanJobInput {
    pub platform: String,
    pub rank_type: String,
    pub channel: String,
    pub sample_limit: i64,
    pub detail_depth: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanEntry {
    pub id: String,
    pub job_id: String,
    pub rank: i64,
    pub book_id: String,
    pub title: String,
    pub author: String,
    pub genre: String,
    pub status: String,
    pub word_count: i64,
    pub metric_name: String,
    pub metric_value: String,
    pub tags: Vec<String>,
    pub intro: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub id: String,
    pub job_id: String,
    pub title: String,
    pub content: String,
    pub quality_status: String,
    pub valid_count: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanBundle {
    pub job: ScanJob,
    pub entries: Vec<ScanEntry>,
    pub report: Option<ScanReport>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserSessionStatus {
    pub status: String,
    pub chrome_path: String,
    pub profile_path: String,
    pub port: i64,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillUpdateResult {
    pub checked: i64,
    pub created: i64,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedAnalysis {
    pub summary: String,
    pub facts: Vec<GeneratedFact>,
    pub review: GeneratedReview,
    pub provider: String,
    pub tokens: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredModelSettings {
    #[serde(default, skip_serializing)]
    pub profile_id: String,
    pub base_url: String,
    pub model: String,
    pub provider_name: String,
    #[serde(default = "default_adapter_mode")]
    pub adapter_mode: String,
    #[serde(default)]
    pub request_interval_ms: i64,
    #[serde(default, skip_serializing)]
    pub api_key: String,
    #[serde(skip)]
    pub conversation_db_path: Option<PathBuf>,
}

impl Default for StoredModelSettings {
    fn default() -> Self {
        Self {
            profile_id: String::new(),
            base_url: String::new(),
            model: String::new(),
            provider_name: String::new(),
            adapter_mode: default_adapter_mode(),
            request_interval_ms: 0,
            api_key: String::new(),
            conversation_db_path: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSettings {
    pub base_url: String,
    pub model: String,
    pub provider_name: String,
    #[serde(default = "default_adapter_mode")]
    pub adapter_mode: String,
    pub has_api_key: bool,
    pub api_key: Option<String>,
    pub request_interval_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedFact {
    pub r#type: String,
    pub title: String,
    pub content: String,
    pub importance: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedReview {
    pub score: i64,
    pub note: String,
    pub category: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedChapter {
    pub title: String,
    pub content: String,
    pub summary: String,
    pub facts: Vec<GeneratedFact>,
    pub review: GeneratedReview,
    pub provider: String,
    pub tokens: i64,
}

#[cfg(test)]
mod tests {
    use super::StoredModelSettings;

    #[test]
    fn stored_settings_never_serialize_the_api_key() {
        let settings = StoredModelSettings {
            profile_id: "model_test".into(),
            base_url: "https://example.com/v1".into(),
            model: "example-model".into(),
            provider_name: "Example".into(),
            adapter_mode: "openai".into(),
            request_interval_ms: 3_000,
            api_key: "must-not-appear".into(),
            conversation_db_path: None,
        };
        let serialized = serde_json::to_string(&settings).expect("serialize settings");
        assert!(!serialized.contains("must-not-appear"));
        assert!(!serialized.contains("apiKey"));
        assert!(!serialized.contains("model_test"));
        assert!(serialized.contains("requestIntervalMs"));
    }
}
