use serde::{Deserialize, Serialize};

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
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StoredModelSettings {
    pub base_url: String,
    pub model: String,
    pub provider_name: String,
    pub api_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSettings {
    pub base_url: String,
    pub model: String,
    pub provider_name: String,
    pub has_api_key: bool,
    pub api_key: Option<String>,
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
