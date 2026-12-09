//! Request bodies. Fields left as `None` (or empty) aren't sent.

use serde::Serialize;
use std::collections::BTreeMap;

/// A file attached to an email. `content` is base64-encoded.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Attachment {
    pub filename: String,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
}

/// Body of `POST /messages`. See <https://sendhiiv.com/docs/email/send/>.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SendEmail {
    pub to: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variables: Option<BTreeMap<String, serde_json::Value>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub send_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch_interval_minutes: Option<u32>,
}

/// Body of `POST /sms/messages`.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SendSms {
    /// One number or up to 1,000.
    pub to: Vec<String>,
    pub message: String,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<BTreeMap<String, serde_json::Value>>,
}

/// Body of `POST /verify`.
#[derive(Debug, Clone, Default, Serialize)]
pub struct StartVerification {
    pub to: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code_length: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_in_minutes: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Body of `POST /verify/check`: identify the code by `id` or by `to`.
#[derive(Debug, Clone, Default, Serialize)]
pub struct CheckVerification {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    pub code: String,
}

/// Body of `POST /suppressions`.
#[derive(Debug, Clone, Default, Serialize)]
pub struct AddSuppression {
    pub email: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
}

/// Body of `POST /suppressions/import`.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ImportSuppressions {
    pub csv: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
