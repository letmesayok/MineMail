use anyhow::{Context, Result, anyhow};
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart, header::ContentType};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

use crate::models::{AccountConfig, ComposeDraft};

pub async fn send_email(
    account: &AccountConfig,
    password: &str,
    draft: &ComposeDraft,
) -> Result<()> {
    let from_mb: Mailbox = if account.name.trim().is_empty() {
        account
            .email
            .parse()
            .with_context(|| format!("发件人邮箱无效: {}", account.email))?
    } else {
        format!("{} <{}>", account.name, account.email)
            .parse()
            .or_else(|_| account.email.parse())
            .with_context(|| format!("发件人邮箱无效: {}", account.email))?
    };

    let mut builder = Message::builder()
        .from(from_mb)
        .subject(draft.subject.trim());

    let to_list: Vec<&str> = draft
        .to
        .split([';', ','])
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if to_list.is_empty() {
        return Err(anyhow!("请填写至少一个收件人邮箱"));
    }
    for addr in to_list {
        let mb: Mailbox = addr
            .parse()
            .with_context(|| format!("收件人地址格式不正确: {addr}"))?;
        builder = builder.to(mb);
    }

    for addr in draft
        .cc
        .split([';', ','])
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        let mb: Mailbox = addr
            .parse()
            .with_context(|| format!("抄送地址格式不正确: {addr}"))?;
        builder = builder.cc(mb);
    }

    let email = if draft.attachments.is_empty() {
        builder
            .header(ContentType::TEXT_PLAIN)
            .body(draft.body.clone())
            .context("构建邮件正文失败")?
    } else {
        let mut mp = MultiPart::mixed().singlepart(
            SinglePart::builder()
                .header(ContentType::TEXT_PLAIN)
                .body(draft.body.clone()),
        );
        for path in &draft.attachments {
            let bytes = std::fs::read(path)
                .with_context(|| format!("读取附件失败: {}", path.display()))?;
            let filename = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "attachment.bin".to_string());
            let ct = ContentType::parse("application/octet-stream").unwrap();
            mp = mp.singlepart(Attachment::new(filename).body(bytes, ct));
        }
        builder.multipart(mp).context("构建带附件邮件失败")?
    };

    let login_user = if account.username.trim().is_empty() {
        account.email.clone()
    } else {
        account.username.trim().to_string()
    };
    let creds = Credentials::new(login_user, password.to_string());
    let mailer = if account.smtp_starttls {
        AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&account.smtp_host)
            .with_context(|| format!("初始化 SMTP STARTTLS 失败: {}", account.smtp_host))?
            .port(account.smtp_port)
            .credentials(creds)
            .build()
    } else {
        AsyncSmtpTransport::<Tokio1Executor>::relay(&account.smtp_host)
            .with_context(|| format!("初始化 SMTP TLS 失败: {}", account.smtp_host))?
            .port(account.smtp_port)
            .credentials(creds)
            .build()
    };

    mailer
        .send(email)
        .await
        .context("SMTP 发送失败，请检查服务器配置和授权码")?;
    Ok(())
}
