use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rusqlite::{params, Connection};
use uuid::Uuid;

use crate::config::loader::resolve_state_dir;
use crate::memory::types::{MemoryEntry, MemorySearchProvider, MemorySearchResult};

/// Default memory database path.
pub fn resolve_memory_db_path() -> PathBuf {
    resolve_state_dir().join("memory").join("memory.db")
}

/// SQLite-backed memory storage with FTS5 full-text search.
/// Matches TypeScript `src/memory/sqlite.ts`.
pub struct SqliteMemoryStore {
    conn: Mutex<Connection>,
}

impl SqliteMemoryStore {
    /// Open or create a memory database at the given path.
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create dir: {e}"))?;
        }
        let conn = Connection::open(path).map_err(|e| format!("open db: {e}"))?;
        let store = Self { conn: Mutex::new(conn) };
        store.init_tables()?;
        Ok(store)
    }

    /// Open an in-memory database (for testing).
    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| format!("open memory db: {e}"))?;
        let store = Self { conn: Mutex::new(conn) };
        store.init_tables()?;
        Ok(store)
    }

    fn init_tables(&self) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS memory_entries (
                id TEXT PRIMARY KEY,
                content TEXT NOT NULL,
                source TEXT,
                metadata TEXT,
                timestamp_ms INTEGER NOT NULL,
                embedding BLOB
            );
            CREATE VIRTUAL TABLE IF NOT EXISTS memory_fts USING fts5(
                content, id UNINDEXED, content='memory_entries', content_rowid='rowid'
            );
            CREATE TRIGGER IF NOT EXISTS memory_ai AFTER INSERT ON memory_entries BEGIN
                INSERT INTO memory_fts(rowid, content, id) VALUES (new.rowid, new.content, new.id);
            END;
            CREATE TRIGGER IF NOT EXISTS memory_ad AFTER DELETE ON memory_entries BEGIN
                INSERT INTO memory_fts(memory_fts, rowid, content, id) VALUES('delete', old.rowid, old.content, old.id);
            END;"
        ).map_err(|e| format!("init tables: {e}"))?;
        Ok(())
    }

    /// Add a memory entry. Returns the generated ID.
    pub fn add_entry(&self, content: &str, source: Option<&str>, metadata: Option<serde_json::Value>) -> Result<String, String> {
        let id = Uuid::new_v4().to_string();
        let now_ms = now_millis();
        let meta_str = metadata.map(|m| serde_json::to_string(&m).unwrap_or_default());

        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO memory_entries (id, content, source, metadata, timestamp_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, content, source, meta_str, now_ms],
        ).map_err(|e| format!("insert: {e}"))?;

        Ok(id)
    }

    /// Remove a memory entry by ID. Returns true if found.
    pub fn remove_entry(&self, id: &str) -> Result<bool, String> {
        let conn = self.conn.lock().unwrap();
        let count = conn.execute("DELETE FROM memory_entries WHERE id = ?1", params![id])
            .map_err(|e| format!("delete: {e}"))?;
        Ok(count > 0)
    }

    /// Full-text keyword search using FTS5.
    pub fn search_keyword(&self, query: &str, limit: usize) -> Result<Vec<MemorySearchResult>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT e.id, e.content, e.source, e.metadata, e.timestamp_ms, rank
             FROM memory_fts f
             JOIN memory_entries e ON f.rowid = e.rowid
             WHERE memory_fts MATCH ?1
             ORDER BY rank
             LIMIT ?2"
        ).map_err(|e| format!("prepare search: {e}"))?;

        let results = stmt.query_map(params![query, limit as i64], |row| {
            let id: String = row.get(0)?;
            let content: String = row.get(1)?;
            let source: Option<String> = row.get(2)?;
            let meta_str: Option<String> = row.get(3)?;
            let timestamp_ms: u64 = row.get(4)?;
            let rank: f64 = row.get(5)?;

            Ok(MemorySearchResult {
                entry: MemoryEntry {
                    id, content, source,
                    metadata: meta_str.and_then(|s| serde_json::from_str(&s).ok()),
                    timestamp_ms,
                    embedding: None,
                },
                score: -rank, // FTS5 rank is negative (lower = better)
                match_type: "keyword".to_string(),
            })
        }).map_err(|e| format!("query: {e}"))?;

        let mut out = Vec::new();
        for r in results {
            if let Ok(result) = r {
                out.push(result);
            }
        }
        Ok(out)
    }

    /// Count total entries.
    pub fn count(&self) -> Result<usize, String> {
        let conn = self.conn.lock().unwrap();
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM memory_entries", [],
            |row| row.get(0),
        ).map_err(|e| format!("count: {e}"))?;
        Ok(count as usize)
    }
}

impl MemorySearchProvider for SqliteMemoryStore {
    fn search(&self, query: &str, limit: usize) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<MemorySearchResult>, String>> + Send + '_>> {
        let query = query.to_string();
        Box::pin(async move { self.search_keyword(&query, limit) })
    }

    fn add(&self, content: &str, source: Option<&str>, metadata: Option<serde_json::Value>) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<String, String>> + Send + '_>> {
        let content = content.to_string();
        let source = source.map(|s| s.to_string());
        let metadata = metadata;
        Box::pin(async move { self.add_entry(&content, source.as_deref(), metadata) })
    }

    fn remove(&self, id: &str) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<bool, String>> + Send + '_>> {
        let id = id.to_string();
        Box::pin(async move { self.remove_entry(&id) })
    }

    fn count(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<usize, String>> + Send + '_>> {
        Box::pin(async move { SqliteMemoryStore::count(self) })
    }
}

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_and_count() {
        let store = SqliteMemoryStore::open_in_memory().unwrap();
        assert_eq!(store.count().unwrap(), 0);
        store.add_entry("hello world", Some("test"), None).unwrap();
        assert_eq!(store.count().unwrap(), 1);
    }

    #[test]
    fn add_and_search() {
        let store = SqliteMemoryStore::open_in_memory().unwrap();
        store.add_entry("The user prefers dark mode in all applications", Some("MEMORY.md"), None).unwrap();
        store.add_entry("The user's favorite language is Rust", Some("MEMORY.md"), None).unwrap();
        store.add_entry("Meeting notes from Tuesday", Some("notes.md"), None).unwrap();

        let results = store.search_keyword("dark mode", 10).unwrap();
        assert!(!results.is_empty(), "should find 'dark mode'");
        assert!(results[0].entry.content.contains("dark mode"));
        assert_eq!(results[0].match_type, "keyword");
    }

    #[test]
    fn remove_entry() {
        let store = SqliteMemoryStore::open_in_memory().unwrap();
        let id = store.add_entry("temporary", None, None).unwrap();
        assert_eq!(store.count().unwrap(), 1);
        assert!(store.remove_entry(&id).unwrap());
        assert_eq!(store.count().unwrap(), 0);
        assert!(!store.remove_entry(&id).unwrap()); // Already removed
    }

    #[test]
    fn search_no_results() {
        let store = SqliteMemoryStore::open_in_memory().unwrap();
        store.add_entry("hello world", None, None).unwrap();
        let results = store.search_keyword("xyznonexistent", 10).unwrap();
        assert!(results.is_empty());
    }

    #[test]
    fn metadata_roundtrip() {
        let store = SqliteMemoryStore::open_in_memory().unwrap();
        let meta = serde_json::json!({"tags": ["important"], "priority": 1});
        let id = store.add_entry("with metadata", None, Some(meta.clone())).unwrap();

        let results = store.search_keyword("metadata", 10).unwrap();
        assert_eq!(results.len(), 1);
        let found_meta = results[0].entry.metadata.as_ref().unwrap();
        assert_eq!(found_meta["tags"][0], "important");
    }

    #[test]
    fn persistent_db() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");

        // Write
        {
            let store = SqliteMemoryStore::open(&path).unwrap();
            store.add_entry("persistent entry", None, None).unwrap();
        }

        // Read from new connection
        {
            let store = SqliteMemoryStore::open(&path).unwrap();
            assert_eq!(store.count().unwrap(), 1);
            let results = store.search_keyword("persistent", 10).unwrap();
            assert_eq!(results.len(), 1);
        }
    }
}
