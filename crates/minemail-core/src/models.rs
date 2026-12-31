use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum InboxCategory {
    #[default]
    All,
    Important,
    Alert,
    Invoice,
    Report,
}

impl InboxCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Important => "important",
            Self::Alert => "alert",
            Self::Invoice => "invoice",
            Self::Report => "report",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "important" => Self::Important,
            "alert" => Self::Alert,
            "invoice" => Self::Invoice,
            "report" => Self::Report,
            _ => Self::All,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Important => "重要",
            Self::Alert => "告警",
            Self::Invoice => "发票",
            Self::Report => "周报",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderPreset {
    pub id: &'static str,
    pub display_name: &'static str,
    pub short_tag: &'static str,
    pub brand_color: &'static str,
    pub brand_mark: &'static str,
    pub auth_label: &'static str,
    pub email_placeholder: &'static str,
    pub setup_steps: &'static str,
    pub is_advanced_default: bool,
    pub needs_imap_id: bool,
    pub default_use_proxy: bool,
    pub imap_host: &'static str,
    pub imap_port: u16,
    pub imap_starttls: bool,
    pub smtp_host: &'static str,
    pub smtp_port: u16,
    pub smtp_starttls: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountConfig {
    pub id: i64,
    pub name: String,
    pub email: String,
    /// 可选：独立登录用户名（留空时默认使用 email）
    pub username: String,
    pub provider: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub imap_starttls: bool,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_starttls: bool,
    /// 可选：HTTP CONNECT 代理地址（例如 http://127.0.0.1:7890）
    pub proxy_url: String,
    pub credential_key: String,
    pub color: String,
    pub enabled: bool,
}

#[derive(Debug, Clone)]
pub struct Folder {
    pub id: i64,
    pub account_id: i64,
    pub remote_name: String,
    pub display_name: String,
    pub role: String,
    pub uid_validity: u32,
    pub last_uid: u32,
    pub unread_count: i64,
}

#[derive(Debug, Clone)]
pub struct EmailSummary {
    pub id: i64,
    pub account_id: i64,
    pub folder_id: i64,
    pub subject: String,
    pub from_addr: String,
    pub date_ts: i64,
    pub snippet: String,
    pub is_read: bool,
    pub is_starred: bool,
    pub category: InboxCategory,
    pub has_attachments: bool,
    pub account_color: String,
}

#[derive(Debug, Clone)]
pub struct AttachmentInfo {
    pub id: i64,
    pub message_id: i64,
    pub filename: String,
    pub mime_type: String,
    pub size_bytes: i64,
    pub local_path: String,
    pub is_inline: bool,
}

#[derive(Debug, Clone)]
pub struct EmailDetail {
    pub summary: EmailSummary,
    pub to_addrs: String,
    pub cc_addrs: String,
    pub text_body: String,
    pub html_body: String,
    pub attachments: Vec<AttachmentInfo>,
}

#[derive(Debug, Clone)]
pub struct NewAttachment {
    pub filename: String,
    pub mime_type: String,
    pub bytes: Vec<u8>,
    pub is_inline: bool,
}

#[derive(Debug, Clone)]
pub struct ParsedEmail {
    pub message_id: String,
    pub subject: String,
    pub from_addr: String,
    pub to_addrs: String,
    pub cc_addrs: String,
    pub date_ts: i64,
    pub snippet: String,
    pub text_body: String,
    pub html_body: String,
    pub attachments: Vec<NewAttachment>,
}

#[derive(Debug, Clone)]
pub struct ComposeDraft {
    pub account_id: i64,
    pub to: String,
    pub cc: String,
    pub subject: String,
    pub body: String,
    pub attachments: Vec<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub struct SyncReport {
    pub synced_count: usize,
    pub new_unread_count: usize,
    pub latest_subject: Option<String>,
    pub latest_from: Option<String>,
}
