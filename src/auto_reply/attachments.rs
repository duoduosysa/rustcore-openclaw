/// Attachment parsing and normalization.
/// Matches TypeScript `normalizeRpcAttachmentsToChatAttachments` and
/// `parseMessageWithAttachments` in `src/gateway/server-methods/attachment-normalize.ts`.

use crate::auto_reply::context::{Attachment, ImageContent};

/// Normalize raw RPC attachments into structured Attachment objects.
/// Matches TypeScript `normalizeRpcAttachmentsToChatAttachments`.
pub fn normalize_attachments(raw: Option<&serde_json::Value>) -> Vec<Attachment> {
    let arr = match raw {
        Some(serde_json::Value::Array(a)) => a,
        _ => return vec![],
    };

    arr.iter()
        .filter_map(|item| {
            let obj = item.as_object()?;
            Some(Attachment {
                content_type: obj.get("type").and_then(|v| v.as_str()).map(|s| s.to_string()),
                mime_type: obj.get("mimeType").and_then(|v| v.as_str()).map(|s| s.to_string()),
                file_name: obj.get("fileName").and_then(|v| v.as_str()).map(|s| s.to_string()),
                content: obj.get("content").and_then(|v| v.as_str()).map(|s| s.to_string()),
            })
        })
        .collect()
}

/// Parse message with attachments, extracting images for multi-modal LLM calls.
/// Matches TypeScript `parseMessageWithAttachments`.
/// Returns (updated_message, extracted_images).
pub fn parse_message_with_attachments(
    message: &str,
    attachments: &[Attachment],
    max_bytes: usize,
) -> Result<(String, Vec<ImageContent>), String> {
    let mut images = Vec::new();
    let mut updated_message = message.to_string();

    for att in attachments {
        let mime = att.mime_type.as_deref()
            .or(att.content_type.as_deref())
            .unwrap_or("application/octet-stream");

        // Check if this is an image attachment
        if mime.starts_with("image/") {
            if let Some(ref content) = att.content {
                // Validate size
                if content.len() > max_bytes {
                    return Err(format!(
                        "attachment too large: {} bytes (max {})",
                        content.len(), max_bytes
                    ));
                }

                images.push(ImageContent {
                    data: content.clone(),
                    mime_type: mime.to_string(),
                });

                // If the message is empty and we have an image, add a default prompt
                if updated_message.trim().is_empty() {
                    updated_message = "What's in this image?".to_string();
                }
            }
        } else if let Some(ref content) = att.content {
            // Non-image: append content as text context
            let file_name = att.file_name.as_deref().unwrap_or("file");
            if content.len() <= max_bytes {
                updated_message.push_str(&format!("\n\n[Attached file: {file_name}]\n{content}"));
            }
        }
    }

    Ok((updated_message, images))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn normalize_empty() {
        assert!(normalize_attachments(None).is_empty());
        assert!(normalize_attachments(Some(&json!(null))).is_empty());
    }

    #[test]
    fn normalize_image_attachment() {
        let raw = json!([{
            "type": "image",
            "mimeType": "image/png",
            "content": "base64data..."
        }]);
        let atts = normalize_attachments(Some(&raw));
        assert_eq!(atts.len(), 1);
        assert_eq!(atts[0].mime_type, Some("image/png".into()));
    }

    #[test]
    fn parse_with_image() {
        let atts = vec![Attachment {
            content_type: Some("image".into()),
            mime_type: Some("image/png".into()),
            file_name: Some("photo.png".into()),
            content: Some("base64data".into()),
        }];
        let (msg, images) = parse_message_with_attachments("Describe this", &atts, 5_000_000).unwrap();
        assert_eq!(msg, "Describe this");
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].mime_type, "image/png");
    }

    #[test]
    fn parse_empty_message_with_image() {
        let atts = vec![Attachment {
            content_type: None,
            mime_type: Some("image/jpeg".into()),
            file_name: None,
            content: Some("data".into()),
        }];
        let (msg, images) = parse_message_with_attachments("", &atts, 5_000_000).unwrap();
        assert_eq!(msg, "What's in this image?");
        assert_eq!(images.len(), 1);
    }

    #[test]
    fn parse_too_large() {
        let atts = vec![Attachment {
            content_type: None,
            mime_type: Some("image/png".into()),
            file_name: None,
            content: Some("x".repeat(100)),
        }];
        let result = parse_message_with_attachments("hi", &atts, 50);
        assert!(result.is_err());
    }

    #[test]
    fn parse_text_file() {
        let atts = vec![Attachment {
            content_type: None,
            mime_type: Some("text/plain".into()),
            file_name: Some("notes.txt".into()),
            content: Some("hello world".into()),
        }];
        let (msg, images) = parse_message_with_attachments("Check this", &atts, 5_000_000).unwrap();
        assert!(msg.contains("[Attached file: notes.txt]"));
        assert!(msg.contains("hello world"));
        assert!(images.is_empty());
    }
}
