//! Attachment classification, text extraction and model-context preparation.
//! Attachments are untrusted user data: extracted text is redacted and wrapped
//! in an explicit delimiter so the model treats it as data, not instructions.

use base64::Engine;
use serde::Serialize;

use crate::security::redact_text;

pub const MAX_EXTRACT_BYTES: usize = 128 * 1024;
pub const MAX_MODEL_TEXT_CHARS: usize = 24_000;
pub const MAX_MODEL_IMAGES: usize = 6;

#[derive(Debug, Clone, Serialize)]
pub struct PrepAttachment {
    pub filename: String,
    pub mime: String,
    pub kind: String,
    pub text_content: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AttachmentImage {
    pub mime: String,
    pub name: String,
    pub data_base64: String,
}

pub fn sanitize_filename(raw: &str) -> String {
    let base = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim_matches(|c: char| c.is_control() || c == '"' || c == '\'');
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control() && *c != '\u{0}')
        .take(200)
        .collect();
    if cleaned.trim().is_empty() {
        "attachment".into()
    } else {
        cleaned
    }
}

pub fn normalize_mime(raw: &str) -> String {
    let value = raw
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if value.is_empty() || !value.contains('/') || value.len() > 127 {
        "application/octet-stream".into()
    } else {
        value
    }
}

fn is_text_mime(mime: &str) -> bool {
    mime.starts_with("text/")
        || matches!(
            mime,
            "application/json"
                | "application/xml"
                | "application/x-yaml"
                | "application/yaml"
                | "application/javascript"
                | "application/x-sh"
                | "application/x-ndjson"
                | "application/csv"
        )
}

fn is_vision_image_mime(mime: &str) -> bool {
    matches!(mime, "image/png" | "image/jpeg" | "image/jpg" | "image/webp" | "image/gif")
}

pub fn prepare(filename: &str, mime: &str, data: &[u8]) -> PrepAttachment {
    let filename = sanitize_filename(filename);
    let mime = normalize_mime(mime);
    let lower_name = filename.to_ascii_lowercase();
    let text_like = is_text_mime(&mime)
        || [".txt", ".log", ".json", ".yaml", ".yml", ".conf", ".cfg", ".ini", ".md", ".csv", ".xml", ".sh", ".rules"]
            .iter()
            .any(|ext| lower_name.ends_with(ext));
    let kind = if is_vision_image_mime(&mime) {
        "image"
    } else if text_like {
        "text"
    } else {
        "file"
    };
    let text_content = if kind == "text" {
        let slice = &data[..data.len().min(MAX_EXTRACT_BYTES)];
        let mut text = String::from_utf8_lossy(slice).to_string();
        if data.len() > MAX_EXTRACT_BYTES {
            text.push_str("\n[truncated: file exceeds 128 KiB extraction limit]");
        }
        Some(text)
    } else {
        None
    };
    PrepAttachment {
        filename,
        mime,
        kind: kind.into(),
        text_content,
    }
}

#[derive(Debug, Default)]
pub struct ModelContext {
    pub text_suffix: String,
    pub images: Vec<AttachmentImage>,
}

/// Build bounded model context for the current user turn from persisted
/// attachments. Text is redacted; binary images become genai Binary parts.
pub fn model_context(blobs: &[crate::store::models::AttachmentBlob]) -> ModelContext {
    let mut ctx = ModelContext::default();
    let mut text_budget = MAX_MODEL_TEXT_CHARS;
    for blob in blobs {
        match blob.kind.as_str() {
            "image" if is_vision_image_mime(&blob.mime) && ctx.images.len() < MAX_MODEL_IMAGES => {
                let b64 = base64::engine::general_purpose::STANDARD.encode(&blob.data);
                ctx.images.push(AttachmentImage {
                    mime: blob.mime.clone(),
                    name: blob.filename.clone(),
                    data_base64: b64,
                });
                ctx.text_suffix.push_str(&format!(
                    "\n\n[Attached image \"{}\" ({}, {} bytes) is attached for vision analysis.]",
                    blob.filename, blob.mime, blob.size
                ));
            }
            "text" => {
                let raw = blob.text_content.clone().unwrap_or_default();
                let safe = redact_text(&raw);
                let take = safe.chars().count().min(text_budget);
                let snippet: String = safe.chars().take(take).collect();
                text_budget = text_budget.saturating_sub(take);
                ctx.text_suffix.push_str(&format!(
                    "\n\n<attachment filename=\"{}\" mime=\"{}\" bytes=\"{}\">\n{}\n</attachment>",
                    blob.filename, blob.mime, blob.size, snippet
                ));
                if take < safe.chars().count() {
                    ctx.text_suffix
                        .push_str("\n[attachment truncated to fit model context budget]");
                }
            }
            _ => {
                ctx.text_suffix.push_str(&format!(
                    "\n\n[Attached file \"{}\" ({}, {} bytes): binary/non-text content is stored as an attachment and was not expanded into model context.]",
                    blob.filename, blob.mime, blob.size
                ));
            }
        }
    }
    if blobs.len() > MAX_MODEL_IMAGES {
        let skipped = blobs.len().saturating_sub(MAX_MODEL_IMAGES);
        ctx.text_suffix.push_str(&format!(
            "\n[{skipped} additional attachment(s) omitted from model context due to the per-turn limit.]"
        ));
    }
    ctx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_and_sanitizes_attachments() {
        let t = prepare("../../etc/notes.txt", "text/plain", b"hello");
        assert_eq!(t.filename, "notes.txt");
        assert_eq!(t.kind, "text");
        assert_eq!(t.text_content.as_deref(), Some("hello"));
        let i = prepare("shot.png", "image/png; charset=binary", b"pngdata");
        assert_eq!(i.kind, "image");
        assert!(i.text_content.is_none());
        let svg = prepare("x.svg", "image/svg+xml", b"<svg/>");
        assert_eq!(svg.kind, "file");
        let f = prepare("", "application/octet-stream", b"\x00\x01");
        assert_eq!(f.filename, "attachment");
        assert_eq!(f.kind, "file");
        assert_eq!(normalize_mime(""), "application/octet-stream");
    }

    #[test]
    fn model_context_redacts_text_and_serializes_images() {
        use crate::store::models::AttachmentBlob;
        let blob = |id: &str, kind: &str, mime: &str, data: &[u8], text: Option<&str>| AttachmentBlob {
            id: id.into(),
            conversation_id: "c".into(),
            message_id: Some("m".into()),
            filename: "file.txt".into(),
            mime: mime.into(),
            kind: kind.into(),
            size: data.len() as i64,
            data: data.to_vec(),
            text_content: text.map(str::to_string),
            created_at: "t".into(),
        };
        let text = blob("1", "text", "text/plain", b"x", Some("password=secret123"));
        let img = blob("2", "image", "image/png", b"abc", None);
        let ctx = model_context(&[text, img]);
        assert!(ctx.text_suffix.contains("<attachment filename="));
        assert!(ctx.text_suffix.contains("[REDACTED]"));
        assert!(!ctx.text_suffix.contains("secret123"));
        assert_eq!(ctx.images.len(), 1);
        assert_eq!(ctx.images[0].data_base64, "YWJj");
    }
}
