use anyhow::{Context, Result};
use mail_parser::{AddressList, MessageParser};

use crate::models::{InboxCategory, NewAttachment, ParsedEmail};

pub fn parse_raw_email(raw: &[u8]) -> Result<ParsedEmail> {
    let msg = MessageParser::default()
        .parse(raw)
        .context("MIME 邮件解析失败")?;

    let message_id = msg
        .message_id()
        .map(|s| s.to_string())
        .unwrap_or_default();
    let subject = msg
        .subject()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "(无主题)".to_string());

    let from_addr = format_address(msg.from());
    let to_addrs = format_address(msg.to());
    let cc_addrs = format_address(msg.cc());
    let date_ts = msg.date().map(|d| d.to_timestamp()).unwrap_or(0);

    let text_body = msg
        .body_text(0)
        .map(|c| c.into_owned())
        .unwrap_or_default();
    let html_body = msg
        .body_html(0)
        .map(|c| c.into_owned())
        .unwrap_or_default();

    let effective_text = if !text_body.trim().is_empty() {
        text_body.clone()
    } else if !html_body.trim().is_empty() {
        strip_html_to_text(&html_body)
    } else {
        String::new()
    };

    let snippet = build_snippet(&effective_text, 96);

    let mut attachments = Vec::new();
    for part in msg.attachments() {
        let filename = part
            .attachment_name()
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("attachment_{}.bin", attachments.len() + 1));
        let mime_type = part
            .content_type()
            .map(|ct| match ct.subtype() {
                Some(sub) => format!("{}/{}", ct.ctype(), sub),
                None => ct.ctype().to_string(),
            })
            .unwrap_or_else(|| "application/octet-stream".to_string());
        let is_inline = part.is_inline();
        attachments.push(NewAttachment {
            filename,
            mime_type,
            bytes: part.decoded().into_owned(),
            is_inline,
        });
    }

    let final_text = if text_body.trim().is_empty() {
        effective_text
    } else {
        text_body
    };

    Ok(ParsedEmail {
        message_id,
        subject,
        from_addr,
        to_addrs,
        cc_addrs,
        date_ts,
        snippet,
        text_body: final_text,
        html_body,
        attachments,
    })
}

fn format_address(addr: Option<AddressList<'_>>) -> String {
    let Some(addr) = addr else {
        return String::new();
    };
    let mut parts = Vec::new();
    for a in addr.mailboxes() {
        let email = a.address().unwrap_or("");
        match a.name() {
            Some(name) if !name.trim().is_empty() && !email.is_empty() => {
                parts.push(format!("{} <{}>", name.trim(), email));
            }
            Some(name) if !name.trim().is_empty() => parts.push(name.trim().to_string()),
            _ if !email.is_empty() => parts.push(email.to_string()),
            _ => {}
        }
    }
    parts.join(", ")
}

pub fn strip_html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let mut in_tag = false;
    let mut in_skip_block = false;
    let mut tag_buf = String::new();

    for ch in html.chars() {
        match ch {
            '<' => {
                in_tag = true;
                tag_buf.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                let tag = tag_buf.trim().to_ascii_lowercase();
                if tag.starts_with("script") || tag.starts_with("style") {
                    in_skip_block = true;
                } else if tag.starts_with("/script") || tag.starts_with("/style") {
                    in_skip_block = false;
                } else if !in_skip_block
                    && (tag.starts_with("br")
                        || tag.starts_with("/p")
                        || tag.starts_with("/div")
                        || tag.starts_with("/tr")
                        || tag.starts_with("/li")
                        || tag.starts_with("/h"))
                {
                    out.push('\n');
                }
            }
            _ if in_tag => tag_buf.push(ch),
            _ if !in_skip_block => out.push(ch),
            _ => {}
        }
    }

    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");

    decoded
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn build_snippet(text: &str, max_chars: usize) -> String {
    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for (i, ch) in compact.chars().enumerate() {
        if i >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

pub fn classify_category(
    subject: &str,
    from_addr: &str,
    attachment_names: &[String],
) -> InboxCategory {
    let hay = format!(
        "{} {} {}",
        subject.to_lowercase(),
        from_addr.to_lowercase(),
        attachment_names.join(" ").to_lowercase()
    );

    if hay.contains("发票")
        || hay.contains("invoice")
        || hay.contains("receipt")
        || hay.contains("报销")
        || hay.contains("账单")
    {
        return InboxCategory::Invoice;
    }

    if hay.contains("告警")
        || hay.contains("报警")
        || hay.contains("alert")
        || hay.contains("warning")
        || hay.contains("p0")
        || hay.contains("p1")
        || hay.contains("cpu")
        || hay.contains("磁盘")
        || hay.contains("arms")
        || hay.contains("监控")
    {
        return InboxCategory::Alert;
    }

    if hay.contains("周报")
        || hay.contains("日报")
        || hay.contains("月报")
        || hay.contains("weekly")
        || hay.contains("汇报")
    {
        return InboxCategory::Report;
    }

    if hay.contains("重要")
        || hay.contains("紧急")
        || hay.contains("审批")
        || hay.contains("urgent")
        || hay.contains("合同")
    {
        return InboxCategory::Important;
    }

    InboxCategory::All
}
