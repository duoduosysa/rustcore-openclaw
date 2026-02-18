use std::sync::Arc;

use crate::memory::sqlite::SqliteMemoryStore;
use crate::memory::types::{MemorySearchProvider, MemorySearchResult};
use crate::logging::create_subsystem_logger;

/// Memory search manager with fallback behavior.
/// Matches TypeScript `FallbackMemoryManager` in `src/memory/search-manager.ts`.
pub struct MemoryManager {
    store: Arc<SqliteMemoryStore>,
}

impl MemoryManager {
    pub fn new(store: Arc<SqliteMemoryStore>) -> Self {
        Self { store }
    }

    /// Search memories relevant to a query. Used by Agent Runner to inject context.
    pub async fn search_for_context(&self, query: &str, limit: usize) -> Vec<MemorySearchResult> {
        match self.store.search_keyword(query, limit) {
            Ok(results) => results,
            Err(e) => {
                let log = create_subsystem_logger("memory");
                log.warn(&format!("memory search failed: {e}"));
                Vec::new()
            }
        }
    }

    /// Format memory search results as context text for prompt injection.
    pub fn format_as_context(results: &[MemorySearchResult]) -> String {
        if results.is_empty() {
            return String::new();
        }
        let mut lines = vec!["Relevant memories:".to_string()];
        for (i, r) in results.iter().enumerate() {
            let source = r.entry.source.as_deref().unwrap_or("memory");
            lines.push(format!("{}. [{}] {}", i + 1, source, r.entry.content));
        }
        lines.join("\n")
    }

    /// Add a memory entry.
    pub async fn add(&self, content: &str, source: Option<&str>) -> Result<String, String> {
        self.store.add_entry(content, source, None)
    }

    /// Remove a memory entry.
    pub async fn remove(&self, id: &str) -> Result<bool, String> {
        self.store.remove_entry(id)
    }

    /// Count total memories.
    pub async fn count(&self) -> Result<usize, String> {
        self.store.count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_manager() -> MemoryManager {
        let store = Arc::new(SqliteMemoryStore::open_in_memory().unwrap());
        MemoryManager::new(store)
    }

    #[tokio::test]
    async fn add_and_search_context() {
        let mgr = test_manager();
        mgr.add("User prefers dark mode", Some("MEMORY.md")).await.unwrap();
        mgr.add("User's timezone is UTC+8", Some("MEMORY.md")).await.unwrap();

        let results = mgr.search_for_context("dark mode", 5).await;
        assert!(!results.is_empty());
        assert!(results[0].entry.content.contains("dark mode"));
    }

    #[tokio::test]
    async fn format_context_text() {
        let mgr = test_manager();
        mgr.add("Likes Rust", Some("notes")).await.unwrap();
        let results = mgr.search_for_context("Rust", 5).await;
        let ctx = MemoryManager::format_as_context(&results);
        assert!(ctx.contains("Relevant memories:"));
        assert!(ctx.contains("Likes Rust"));
    }

    #[tokio::test]
    async fn empty_search_returns_empty_context() {
        let mgr = test_manager();
        let results = mgr.search_for_context("nothing", 5).await;
        assert!(results.is_empty());
        assert!(MemoryManager::format_as_context(&results).is_empty());
    }

    #[tokio::test]
    async fn add_and_remove() {
        let mgr = test_manager();
        let id = mgr.add("temporary", None).await.unwrap();
        assert_eq!(mgr.count().await.unwrap(), 1);
        assert!(mgr.remove(&id).await.unwrap());
        assert_eq!(mgr.count().await.unwrap(), 0);
    }
}
