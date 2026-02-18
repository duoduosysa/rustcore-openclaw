use serde::{Deserialize, Serialize};

use crate::logging::create_subsystem_logger;

const TELEGRAM_API_BASE: &str = "https://api.telegram.org";

/// Telegram Bot API client.
/// Matches TypeScript `src/telegram/bot.ts` + `src/telegram/api.ts`.
pub struct TelegramApi {
    token: String,
    client: reqwest::Client,
}

/// Telegram Bot info from getMe.
#[derive(Debug, Clone, Deserialize)]
pub struct BotInfo {
    pub id: u64,
    pub is_bot: bool,
    pub first_name: String,
    pub username: Option<String>,
}

/// A Telegram Update from getUpdates.
#[derive(Debug, Clone, Deserialize)]
pub struct Update {
    pub update_id: u64,
    pub message: Option<Message>,
}

/// A Telegram Message.
#[derive(Debug, Clone, Deserialize)]
pub struct Message {
    pub message_id: u64,
    pub from: Option<User>,
    pub chat: Chat,
    pub text: Option<String>,
    pub photo: Option<Vec<PhotoSize>>,
    pub document: Option<Document>,
    pub reply_to_message: Option<Box<Message>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct User {
    pub id: u64,
    pub first_name: String,
    pub last_name: Option<String>,
    pub username: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Chat {
    pub id: i64,
    #[serde(rename = "type")]
    pub chat_type: String, // "private" | "group" | "supergroup" | "channel"
    pub title: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PhotoSize {
    pub file_id: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Document {
    pub file_id: String,
    pub file_name: Option<String>,
}

#[derive(Deserialize)]
struct ApiResponse<T> {
    ok: bool,
    result: Option<T>,
    description: Option<String>,
}

impl TelegramApi {
    pub fn new(token: &str) -> Self {
        Self {
            token: token.to_string(),
            client: reqwest::Client::new(),
        }
    }

    fn url(&self, method: &str) -> String {
        format!("{}/bot{}/{}", TELEGRAM_API_BASE, self.token, method)
    }

    /// Verify the bot token and get bot info.
    pub async fn get_me(&self) -> Result<BotInfo, String> {
        let resp: ApiResponse<BotInfo> = self.client
            .get(&self.url("getMe"))
            .send().await.map_err(|e| format!("getMe request: {e}"))?
            .json().await.map_err(|e| format!("getMe parse: {e}"))?;

        if !resp.ok {
            return Err(resp.description.unwrap_or("getMe failed".into()));
        }
        resp.result.ok_or("getMe: no result".into())
    }

    /// Long-poll for new updates.
    pub async fn get_updates(&self, offset: u64, timeout: u32) -> Result<Vec<Update>, String> {
        let resp: ApiResponse<Vec<Update>> = self.client
            .get(&self.url("getUpdates"))
            .query(&[
                ("offset", offset.to_string()),
                ("timeout", timeout.to_string()),
                ("allowed_updates", r#"["message"]"#.to_string()),
            ])
            .send().await.map_err(|e| format!("getUpdates: {e}"))?
            .json().await.map_err(|e| format!("getUpdates parse: {e}"))?;

        if !resp.ok {
            return Err(resp.description.unwrap_or("getUpdates failed".into()));
        }
        Ok(resp.result.unwrap_or_default())
    }

    /// Send a text message.
    pub async fn send_message(&self, chat_id: i64, text: &str, parse_mode: Option<&str>) -> Result<Message, String> {
        let mut params = serde_json::json!({
            "chat_id": chat_id,
            "text": text,
        });
        if let Some(mode) = parse_mode {
            params["parse_mode"] = serde_json::json!(mode);
        }

        let resp: ApiResponse<Message> = self.client
            .post(&self.url("sendMessage"))
            .json(&params)
            .send().await.map_err(|e| format!("sendMessage: {e}"))?
            .json().await.map_err(|e| format!("sendMessage parse: {e}"))?;

        if !resp.ok {
            return Err(resp.description.unwrap_or("sendMessage failed".into()));
        }
        resp.result.ok_or("sendMessage: no result".into())
    }

    /// Get file download path for a file_id.
    pub async fn get_file_path(&self, file_id: &str) -> Result<String, String> {
        #[derive(Deserialize)]
        struct FileInfo { file_path: Option<String> }

        let resp: ApiResponse<FileInfo> = self.client
            .get(&self.url("getFile"))
            .query(&[("file_id", file_id)])
            .send().await.map_err(|e| format!("getFile: {e}"))?
            .json().await.map_err(|e| format!("getFile parse: {e}"))?;

        resp.result.and_then(|f| f.file_path)
            .ok_or("getFile: no file_path".into())
    }

    /// Download a file by its path.
    pub async fn download_file(&self, file_path: &str) -> Result<Vec<u8>, String> {
        let url = format!("{}/file/bot{}/{}", TELEGRAM_API_BASE, self.token, file_path);
        let bytes = self.client.get(&url)
            .send().await.map_err(|e| format!("download: {e}"))?
            .bytes().await.map_err(|e| format!("download read: {e}"))?;
        Ok(bytes.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_url_format() {
        let api = TelegramApi::new("123456:ABC-DEF");
        assert_eq!(api.url("getMe"), "https://api.telegram.org/bot123456:ABC-DEF/getMe");
    }

    #[test]
    fn parse_update_json() {
        let json = r#"{
            "update_id": 100,
            "message": {
                "message_id": 1,
                "from": {"id": 42, "first_name": "Alice", "is_bot": false},
                "chat": {"id": 42, "type": "private"},
                "text": "Hello bot!"
            }
        }"#;
        let update: Update = serde_json::from_str(json).unwrap();
        assert_eq!(update.update_id, 100);
        let msg = update.message.unwrap();
        assert_eq!(msg.text.unwrap(), "Hello bot!");
        assert_eq!(msg.chat.chat_type, "private");
        assert_eq!(msg.from.unwrap().first_name, "Alice");
    }

    #[test]
    fn parse_group_message() {
        let json = r#"{
            "update_id": 200,
            "message": {
                "message_id": 5,
                "from": {"id": 10, "first_name": "Bob", "is_bot": false},
                "chat": {"id": -100123, "type": "supergroup", "title": "Dev Team"},
                "text": "Hi everyone"
            }
        }"#;
        let update: Update = serde_json::from_str(json).unwrap();
        let msg = update.message.unwrap();
        assert_eq!(msg.chat.chat_type, "supergroup");
        assert_eq!(msg.chat.title.unwrap(), "Dev Team");
    }

    #[test]
    fn parse_photo_message() {
        let json = r#"{
            "update_id": 300,
            "message": {
                "message_id": 10,
                "from": {"id": 1, "first_name": "X", "is_bot": false},
                "chat": {"id": 1, "type": "private"},
                "photo": [
                    {"file_id": "small", "width": 90, "height": 90},
                    {"file_id": "large", "width": 800, "height": 600}
                ]
            }
        }"#;
        let update: Update = serde_json::from_str(json).unwrap();
        let msg = update.message.unwrap();
        let photos = msg.photo.unwrap();
        assert_eq!(photos.len(), 2);
        assert_eq!(photos[1].file_id, "large");
    }
}
