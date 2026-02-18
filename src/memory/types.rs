use serde::{Deserialize, Serialize};

/// A memory entry stored in the memory system.
/// Matches TypeScript memory types in `src/memory/types.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryEntry {
    pub id: String,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<serde_json::Value>,
    pub timestamp_ms: u64,
    /// Optional embedding vector for vector search.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub embedding: Option<Vec<f32>>,
}

/// A memory search result with relevance score.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemorySearchResult {
    pub entry: MemoryEntry,
    pub score: f64,
    pub match_type: String, // "keyword" | "vector" | "hybrid"
}

/// Memory search manager trait.
/// Matches TypeScript `MemorySearchManager` concept in `src/memory/types.ts`.
pub trait MemorySearchProvider: Send + Sync {
    fn search(
        &self,
        query: &str,
        limit: usize,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<MemorySearchResult>, String>> + Send + '_>,
    >;

    fn add(
        &self,
        content: &str,
        source: Option<&str>,
        metadata: Option<serde_json::Value>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<String, String>> + Send + '_>>;

    fn remove(
        &self,
        id: &str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<bool, String>> + Send + '_>>;

    fn count(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<usize, String>> + Send + '_>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_entry_serde() {
        let entry = MemoryEntry {
            id: "m1".into(),
            content: "The user prefers dark mode".into(),
            source: Some("MEMORY.md".into()),
            metadata: None,
            timestamp_ms: 1700000000000,
            embedding: None,
        };
        let json = serde_json::to_value(&entry).unwrap();
        assert_eq!(json["id"], "m1");
        assert_eq!(json["content"], "The user prefers dark mode");
        assert!(json.get("embedding").is_none()); // skipped when None

        let parsed: MemoryEntry = serde_json::from_value(json).unwrap();
        assert_eq!(parsed.content, "The user prefers dark mode");
    }

    #[test]
    fn memory_search_result_serde() {
        let result = MemorySearchResult {
            entry: MemoryEntry {
                id: "m1".into(),
                content: "test".into(),
                source: None,
                metadata: None,
                timestamp_ms: 0,
                embedding: None,
            },
            score: 0.95,
            match_type: "keyword".into(),
        };
        let json = serde_json::to_value(&result).unwrap();
        assert_eq!(json["score"], 0.95);
        assert_eq!(json["matchType"], "keyword");
    }
}
