use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow};
use async_imap::types::Flag;
use futures_util::TryStreamExt;
use rustls::pki_types::ServerName;
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use crate::mime::parse_raw_email;
use crate::models::{AccountConfig, SyncReport};
use crate::storage::{FLAG_SEEN, FLAG_STARRED, MailStore};

fn build_tls_connector() -> Result<TlsConnector> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut root_store = rustls::RootCertStore::empty();
    root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = rustls::ClientConfig::builder()
        .with_root_certificates(root_store)
        .with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(config)))
}

async fn connect_imap(
    host: &str,
    port: u16,
    email: &str,
    password: &str,
) -> Result<async_imap::Session<TlsStream<TcpStream>>> {
    let tcp = TcpStream::connect((host, port))
        .await
        .with_context(|| format!("连接 IMAP 服务器 {host}:{port} 失败"))?;
    let connector = build_tls_connector()?;
    let server_name = ServerName::try_from(host.to_string())
        .map_err(|_| anyhow!("无效的 IMAP 主机名: {host}"))?;
    let tls = connector
        .connect(server_name, tcp)
        .await
        .context("IMAP TLS 握手失败")?;
    let client = async_imap::Client::new(tls);
    let session = client
        .login(email, password)
        .await
        .map_err(|(e, _)| anyhow!("IMAP 登录失败（请检查授权码/密码）: {e}"))?;
    Ok(session)
}

pub async fn test_connection(account: &AccountConfig, password: &str) -> Result<()> {
    let mut session = connect_imap(
        &account.imap_host,
        account.imap_port,
        &account.email,
        password,
    )
    .await?;
    session
        .select("INBOX")
        .await
        .context("打开 INBOX 文件夹失败")?;
    let _ = session.logout().await;
    Ok(())
}

pub async fn sync_account(
    store: &MailStore,
    account: &AccountConfig,
    password: &str,
    attachments_root: &Path,
    max_recent: u32,
) -> Result<SyncReport> {
    let mut session = connect_imap(
        &account.imap_host,
        account.imap_port,
        &account.email,
        password,
    )
    .await?;

    let mut report = SyncReport::default();
    let folders_to_sync = detect_folders(&mut session).await;

    for (remote_name, display_name, role) in folders_to_sync {
        let folder_id = store.upsert_folder(account.id, &remote_name, &display_name, &role)?;
        let (old_validity, old_last_uid) = store.get_folder_cursor(folder_id)?;

        let mailbox = match session.select(&remote_name).await {
            Ok(m) => m,
            Err(e) => {
                tracing::warn!("跳过文件夹 {}: {}", remote_name, e);
                continue;
            }
        };

        let validity = mailbox.uid_validity.unwrap_or(0);
        let effective_last_uid = if old_validity != 0 && old_validity != validity {
            0
        } else {
            old_last_uid
        };

        let uid_set = if effective_last_uid > 0 {
            let search_query = format!("UID {}:*", effective_last_uid + 1);
            let uids = session.uid_search(&search_query).await.unwrap_or_default();
            let mut filtered: Vec<u32> = uids
                .into_iter()
                .filter(|u| *u > effective_last_uid)
                .collect();
            filtered.sort_unstable();
            filtered
        } else {
            let mut uids: Vec<u32> = session
                .uid_search("ALL")
                .await
                .unwrap_or_default()
                .into_iter()
                .collect();
            uids.sort_unstable();
            if uids.len() > max_recent as usize {
                uids.split_off(uids.len() - max_recent as usize)
            } else {
                uids
            }
        };

        if uid_set.is_empty() {
            store.update_folder_cursor(folder_id, validity, effective_last_uid)?;
            continue;
        }

        let seq = uid_set
            .iter()
            .map(|u| u.to_string())
            .collect::<Vec<_>>()
            .join(",");

        let fetches: Vec<_> = session
            .uid_fetch(&seq, "(UID FLAGS BODY.PEEK[])")
            .await
            .context("拉取邮件内容失败")?
            .try_collect()
            .await
            .context("读取 IMAP 响应流失败")?;

        let mut max_uid = effective_last_uid;
        for fetch in fetches {
            let Some(uid) = fetch.uid else {
                continue;
            };
            let Some(raw) = fetch.body() else {
                continue;
            };
            if uid > max_uid {
                max_uid = uid;
            }

            let mut flags = 0_i64;
            for f in fetch.flags() {
                match f {
                    Flag::Seen => flags |= FLAG_SEEN,
                    Flag::Flagged => flags |= FLAG_STARRED,
                    _ => {}
                }
            }

            match parse_raw_email(raw) {
                Ok(parsed) => {
                    let mut saved_atts = Vec::new();
                    for (idx, att) in parsed.attachments.iter().enumerate() {
                        let safe_name = sanitize_filename(&att.filename);
                        let dir = attachments_root
                            .join(format!("acct_{}", account.id))
                            .join(format!("uid_{uid}"));
                        let _ = std::fs::create_dir_all(&dir);
                        let path = dir.join(format!("{idx}_{safe_name}"));
                        let local_path = if std::fs::write(&path, &att.bytes).is_ok() {
                            path.to_string_lossy().to_string()
                        } else {
                            String::new()
                        };
                        saved_atts.push((
                            att.filename.clone(),
                            att.mime_type.clone(),
                            att.bytes.len() as i64,
                            local_path,
                            att.is_inline,
                        ));
                    }

                    store.upsert_message(account.id, folder_id, uid, &parsed, flags, &saved_atts)?;
                    report.synced_count += 1;
                    if role == "inbox" && (flags & FLAG_SEEN) == 0 {
                        report.new_unread_count += 1;
                        report.latest_subject = Some(parsed.subject.clone());
                        report.latest_from = Some(parsed.from_addr.clone());
                    }
                }
                Err(e) => {
                    tracing::warn!("解析邮件 UID {} 失败: {}", uid, e);
                }
            }
        }

        store.update_folder_cursor(folder_id, validity, max_uid)?;
    }

    store.refresh_unread_counts()?;
    let _ = session.logout().await;
    Ok(report)
}

async fn detect_folders(
    session: &mut async_imap::Session<TlsStream<TcpStream>>,
) -> Vec<(String, String, String)> {
    let mut result = vec![("INBOX".to_string(), "收件箱".to_string(), "inbox".to_string())];
    if let Ok(stream) = session.list(Some(""), Some("*")).await {
        if let Ok(names) = stream.try_collect::<Vec<_>>().await {
            for name in names {
                let raw = name.name();
                let lower = raw.to_ascii_lowercase();
                if lower == "inbox" {
                    continue;
                }
                if (lower.contains("sent") || raw.contains("已发送"))
                    && !result.iter().any(|r| r.2 == "sent")
                {
                    result.push((raw.to_string(), "已发送".to_string(), "sent".to_string()));
                }
            }
        }
    }
    result
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c => c,
        })
        .collect();
    if cleaned.trim().is_empty() {
        "file.bin".to_string()
    } else {
        cleaned
    }
}
