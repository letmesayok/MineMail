use std::path::Path;

use anyhow::{Context, Result};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};

use crate::mime::{classify_category, strip_html_to_text};
use crate::models::{
    AccountConfig, AttachmentInfo, EmailDetail, EmailSummary, Folder, InboxCategory, ParsedEmail,
};

pub const FLAG_SEEN: i64 = 1;
pub const FLAG_STARRED: i64 = 2;
const FTS_SCHEMA_VERSION: i64 = 2;

pub struct MailStore {
    conn: Connection,
}

impl MailStore {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).context("创建数据库目录失败")?;
        }
        let conn = Connection::open(path).context("打开 SQLite 数据库失败")?;
        let store = Self { conn };
        store.init_schema()?;
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory().context("打开内存 SQLite 数据库失败")?;
        let store = Self { conn };
        store.init_schema()?;
        Ok(store)
    }

    fn init_schema(&self) -> Result<()> {
        self.conn
            .execute_batch(
                "
                PRAGMA foreign_keys = ON;
                PRAGMA journal_mode = WAL;

                CREATE TABLE IF NOT EXISTS accounts (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    name TEXT NOT NULL,
                    email TEXT NOT NULL UNIQUE,
                    username TEXT NOT NULL DEFAULT '',
                    provider TEXT NOT NULL,
                    imap_host TEXT NOT NULL,
                    imap_port INTEGER NOT NULL,
                    imap_starttls INTEGER NOT NULL DEFAULT 0,
                    smtp_host TEXT NOT NULL,
                    smtp_port INTEGER NOT NULL,
                    smtp_starttls INTEGER NOT NULL DEFAULT 0,
                    proxy_url TEXT NOT NULL DEFAULT '',
                    credential_key TEXT NOT NULL,
                    color TEXT NOT NULL DEFAULT '#2563eb',
                    enabled INTEGER NOT NULL DEFAULT 1
                );

                CREATE TABLE IF NOT EXISTS folders (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                    remote_name TEXT NOT NULL,
                    display_name TEXT NOT NULL,
                    role TEXT NOT NULL,
                    uid_validity INTEGER NOT NULL DEFAULT 0,
                    last_uid INTEGER NOT NULL DEFAULT 0,
                    unread_count INTEGER NOT NULL DEFAULT 0,
                    UNIQUE(account_id, remote_name)
                );

                CREATE TABLE IF NOT EXISTS messages (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                    folder_id INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
                    uid INTEGER NOT NULL DEFAULT 0,
                    message_id TEXT NOT NULL DEFAULT '',
                    thread_id TEXT NOT NULL DEFAULT '',
                    subject TEXT NOT NULL,
                    from_addr TEXT NOT NULL,
                    to_addrs TEXT NOT NULL DEFAULT '',
                    cc_addrs TEXT NOT NULL DEFAULT '',
                    date_ts INTEGER NOT NULL DEFAULT 0,
                    snippet TEXT NOT NULL DEFAULT '',
                    text_body TEXT NOT NULL DEFAULT '',
                    html_body TEXT NOT NULL DEFAULT '',
                    flags INTEGER NOT NULL DEFAULT 0,
                    category TEXT NOT NULL DEFAULT 'all',
                    has_attachments INTEGER NOT NULL DEFAULT 0,
                    UNIQUE(account_id, folder_id, uid)
                );

                CREATE INDEX IF NOT EXISTS idx_messages_date ON messages(date_ts DESC);
                CREATE INDEX IF NOT EXISTS idx_messages_folder ON messages(folder_id, date_ts DESC);

                CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
                    subject_seg,
                    body_seg,
                    from_seg,
                    attachments_seg,
                    content='',
                    contentless_delete=1,
                    tokenize='unicode61'
                );

                CREATE TABLE IF NOT EXISTS attachments (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                    filename TEXT NOT NULL,
                    mime_type TEXT NOT NULL,
                    size_bytes INTEGER NOT NULL DEFAULT 0,
                    local_path TEXT NOT NULL DEFAULT '',
                    is_inline INTEGER NOT NULL DEFAULT 0
                );

                CREATE TABLE IF NOT EXISTS rules (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    name TEXT NOT NULL,
                    account_id INTEGER,
                    match_field TEXT NOT NULL,
                    match_pattern TEXT NOT NULL,
                    target_category TEXT NOT NULL,
                    auto_fold INTEGER NOT NULL DEFAULT 0,
                    enabled INTEGER NOT NULL DEFAULT 1,
                    priority INTEGER NOT NULL DEFAULT 100
                );
                ",
            )
            .context("初始化数据库表结构失败")?;

        // 兼容升级旧版 accounts 表（忽略已存在列报错）
        let _ = self
            .conn
            .execute("ALTER TABLE accounts ADD COLUMN username TEXT NOT NULL DEFAULT ''", []);
        let _ = self.conn.execute(
            "ALTER TABLE accounts ADD COLUMN imap_starttls INTEGER NOT NULL DEFAULT 0",
            [],
        );
        let _ = self
            .conn
            .execute("ALTER TABLE accounts ADD COLUMN proxy_url TEXT NOT NULL DEFAULT ''", []);

        // 若从旧版 jieba 索引升级，重建为零内存开销的 CJK Bigram FTS5 索引
        let user_ver: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if user_ver < FTS_SCHEMA_VERSION {
            self.rebuild_fts_index()?;
            self.conn
                .execute_batch(&format!("PRAGMA user_version = {FTS_SCHEMA_VERSION};"))?;
        }

        Ok(())
    }

    fn rebuild_fts_index(&self) -> Result<()> {
        self.conn.execute_batch(
            "
            DROP TABLE IF EXISTS messages_fts;
            CREATE VIRTUAL TABLE messages_fts USING fts5(
                subject_seg,
                body_seg,
                from_seg,
                attachments_seg,
                content='',
                contentless_delete=1,
                tokenize='unicode61'
            );
            ",
        )?;
        let rows: Vec<(i64, String, String, String, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT id, subject, text_body, html_body, from_addr FROM messages",
            )?;
            let mapped = stmt.query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()?
        };

        for (msg_id, subject, text_body, html_body, from_addr) in rows {
            let mut att_stmt = self
                .conn
                .prepare("SELECT filename FROM attachments WHERE message_id = ?1")?;
            let att_names: Vec<String> = att_stmt
                .query_map(params![msg_id], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            let full_body = if html_body.trim().is_empty() {
                text_body
            } else {
                format!("{text_body} {}", strip_html_to_text(&html_body))
            };

            self.conn.execute(
                "INSERT INTO messages_fts (rowid, subject_seg, body_seg, from_seg, attachments_seg)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    msg_id,
                    tokenize_for_index(&subject),
                    tokenize_for_index(&full_body),
                    tokenize_for_index(&from_addr),
                    tokenize_for_index(&att_names.join(" ")),
                ],
            )?;
        }
        Ok(())
    }

    pub fn upsert_account(&self, acct: &AccountConfig) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO accounts (name, email, username, provider, imap_host, imap_port, imap_starttls, smtp_host, smtp_port, smtp_starttls, proxy_url, credential_key, color, enabled)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT(email) DO UPDATE SET
               name = excluded.name,
               username = excluded.username,
               provider = excluded.provider,
               imap_host = excluded.imap_host,
               imap_port = excluded.imap_port,
               imap_starttls = excluded.imap_starttls,
               smtp_host = excluded.smtp_host,
               smtp_port = excluded.smtp_port,
               smtp_starttls = excluded.smtp_starttls,
               proxy_url = excluded.proxy_url,
               credential_key = excluded.credential_key,
               color = excluded.color,
               enabled = excluded.enabled",
            params![
                acct.name,
                acct.email,
                acct.username,
                acct.provider,
                acct.imap_host,
                acct.imap_port,
                acct.imap_starttls as i64,
                acct.smtp_host,
                acct.smtp_port,
                acct.smtp_starttls as i64,
                acct.proxy_url,
                acct.credential_key,
                acct.color,
                acct.enabled as i64,
            ],
        )?;
        let id: i64 = self.conn.query_row(
            "SELECT id FROM accounts WHERE email = ?1",
            params![acct.email],
            |row| row.get(0),
        )?;
        Ok(id)
    }

    pub fn list_accounts(&self) -> Result<Vec<AccountConfig>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, email, username, provider, imap_host, imap_port, imap_starttls, smtp_host, smtp_port, smtp_starttls, proxy_url, credential_key, color, enabled
             FROM accounts ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(AccountConfig {
                id: row.get(0)?,
                name: row.get(1)?,
                email: row.get(2)?,
                username: row.get(3)?,
                provider: row.get(4)?,
                imap_host: row.get(5)?,
                imap_port: row.get(6)?,
                imap_starttls: row.get::<_, i64>(7)? != 0,
                smtp_host: row.get(8)?,
                smtp_port: row.get(9)?,
                smtp_starttls: row.get::<_, i64>(10)? != 0,
                proxy_url: row.get(11)?,
                credential_key: row.get(12)?,
                color: row.get(13)?,
                enabled: row.get::<_, i64>(14)? != 0,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn upsert_folder(
        &self,
        account_id: i64,
        remote_name: &str,
        display_name: &str,
        role: &str,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO folders (account_id, remote_name, display_name, role)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(account_id, remote_name) DO UPDATE SET
               display_name = excluded.display_name,
               role = excluded.role",
            params![account_id, remote_name, display_name, role],
        )?;
        let id: i64 = self.conn.query_row(
            "SELECT id FROM folders WHERE account_id = ?1 AND remote_name = ?2",
            params![account_id, remote_name],
            |row| row.get(0),
        )?;
        Ok(id)
    }

    pub fn get_folder_cursor(&self, folder_id: i64) -> Result<(u32, u32)> {
        let row = self.conn.query_row(
            "SELECT uid_validity, last_uid FROM folders WHERE id = ?1",
            params![folder_id],
            |r| Ok((r.get::<_, u32>(0)?, r.get::<_, u32>(1)?)),
        )?;
        Ok(row)
    }

    pub fn update_folder_cursor(
        &self,
        folder_id: i64,
        uid_validity: u32,
        last_uid: u32,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE folders SET uid_validity = ?1, last_uid = ?2 WHERE id = ?3",
            params![uid_validity, last_uid, folder_id],
        )?;
        Ok(())
    }

    pub fn refresh_unread_counts(&self) -> Result<()> {
        self.conn.execute(
            "UPDATE folders SET unread_count = (
                SELECT COUNT(*) FROM messages m
                WHERE m.folder_id = folders.id AND (m.flags & ?1) = 0
            )",
            params![FLAG_SEEN],
        )?;
        Ok(())
    }

    pub fn list_folders(&self, account_id: Option<i64>) -> Result<Vec<Folder>> {
        let sql = if account_id.is_some() {
            "SELECT id, account_id, remote_name, display_name, role, uid_validity, last_uid, unread_count
             FROM folders WHERE account_id = ?1 ORDER BY id ASC"
        } else {
            "SELECT id, account_id, remote_name, display_name, role, uid_validity, last_uid, unread_count
             FROM folders ORDER BY id ASC"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let map_row = |row: &rusqlite::Row<'_>| {
            Ok(Folder {
                id: row.get(0)?,
                account_id: row.get(1)?,
                remote_name: row.get(2)?,
                display_name: row.get(3)?,
                role: row.get(4)?,
                uid_validity: row.get(5)?,
                last_uid: row.get(6)?,
                unread_count: row.get(7)?,
            })
        };
        let rows = if let Some(aid) = account_id {
            stmt.query_map(params![aid], map_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?
        } else {
            stmt.query_map([], map_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        Ok(rows)
    }

    pub fn upsert_message(
        &self,
        account_id: i64,
        folder_id: i64,
        uid: u32,
        parsed: &ParsedEmail,
        flags: i64,
        saved_attachments: &[(String, String, i64, String, bool)],
    ) -> Result<i64> {
        let att_names: Vec<String> = saved_attachments.iter().map(|a| a.0.clone()).collect();
        let category = classify_category(&parsed.subject, &parsed.from_addr, &att_names);
        let has_attachments = if saved_attachments.iter().any(|a| !a.4) {
            1
        } else {
            0
        };

        let existing_id: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM messages WHERE account_id = ?1 AND folder_id = ?2 AND uid = ?3",
                params![account_id, folder_id, uid],
                |r| r.get(0),
            )
            .optional()?;

        let msg_id = if let Some(id) = existing_id {
            self.conn.execute(
                "UPDATE messages SET
                    message_id = ?1, subject = ?2, from_addr = ?3, to_addrs = ?4, cc_addrs = ?5,
                    date_ts = ?6, snippet = ?7, text_body = ?8, html_body = ?9, flags = ?10,
                    category = ?11, has_attachments = ?12
                 WHERE id = ?13",
                params![
                    parsed.message_id,
                    parsed.subject,
                    parsed.from_addr,
                    parsed.to_addrs,
                    parsed.cc_addrs,
                    parsed.date_ts,
                    parsed.snippet,
                    parsed.text_body,
                    parsed.html_body,
                    flags,
                    category.as_str(),
                    has_attachments,
                    id
                ],
            )?;
            self.conn
                .execute("DELETE FROM attachments WHERE message_id = ?1", params![id])?;
            self.conn
                .execute("DELETE FROM messages_fts WHERE rowid = ?1", params![id])?;
            id
        } else {
            self.conn.execute(
                "INSERT INTO messages (account_id, folder_id, uid, message_id, thread_id, subject, from_addr, to_addrs, cc_addrs, date_ts, snippet, text_body, html_body, flags, category, has_attachments)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
                params![
                    account_id,
                    folder_id,
                    uid,
                    parsed.message_id,
                    parsed.message_id,
                    parsed.subject,
                    parsed.from_addr,
                    parsed.to_addrs,
                    parsed.cc_addrs,
                    parsed.date_ts,
                    parsed.snippet,
                    parsed.text_body,
                    parsed.html_body,
                    flags,
                    category.as_str(),
                    has_attachments,
                ],
            )?;
            self.conn.last_insert_rowid()
        };

        for (filename, mime_type, size_bytes, local_path, is_inline) in saved_attachments {
            self.conn.execute(
                "INSERT INTO attachments (message_id, filename, mime_type, size_bytes, local_path, is_inline)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    msg_id,
                    filename,
                    mime_type,
                    size_bytes,
                    local_path,
                    *is_inline as i64
                ],
            )?;
        }

        let full_body = if parsed.html_body.trim().is_empty() {
            parsed.text_body.clone()
        } else {
            format!("{} {}", parsed.text_body, strip_html_to_text(&parsed.html_body))
        };

        self.conn.execute(
            "INSERT INTO messages_fts (rowid, subject_seg, body_seg, from_seg, attachments_seg)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                msg_id,
                tokenize_for_index(&parsed.subject),
                tokenize_for_index(&full_body),
                tokenize_for_index(&parsed.from_addr),
                tokenize_for_index(&att_names.join(" ")),
            ],
        )?;

        Ok(msg_id)
    }

    pub fn list_messages(
        &self,
        account_id: Option<i64>,
        folder_role: Option<&str>,
        starred_only: bool,
        category: InboxCategory,
        search_query: &str,
        limit: usize,
    ) -> Result<Vec<EmailSummary>> {
        let mut conditions = Vec::new();
        let mut values: Vec<rusqlite::types::Value> = Vec::new();

        let fts_match = tokenize_for_query(search_query);
        let join_fts = fts_match.is_some();
        if let Some(q) = fts_match {
            values.push(q.into());
            conditions.push(format!("messages_fts MATCH ?{}", values.len()));
        }

        if let Some(aid) = account_id {
            values.push(aid.into());
            conditions.push(format!("m.account_id = ?{}", values.len()));
        }

        if let Some(role) = folder_role {
            values.push(role.to_string().into());
            conditions.push(format!("f.role = ?{}", values.len()));
        }

        if starred_only {
            conditions.push(format!("(m.flags & {}) != 0", FLAG_STARRED));
        }

        if category != InboxCategory::All {
            values.push(category.as_str().to_string().into());
            conditions.push(format!("m.category = ?{}", values.len()));
        }

        let where_clause = if conditions.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", conditions.join(" AND "))
        };

        values.push((limit as i64).into());
        let limit_placeholder = values.len();

        let from_clause = if join_fts {
            "FROM messages m
             JOIN messages_fts ON messages_fts.rowid = m.id
             JOIN accounts a ON a.id = m.account_id
             JOIN folders f ON f.id = m.folder_id"
        } else {
            "FROM messages m
             JOIN accounts a ON a.id = m.account_id
             JOIN folders f ON f.id = m.folder_id"
        };

        let sql = format!(
            "SELECT m.id, m.account_id, m.folder_id, m.subject, m.from_addr, m.date_ts,
                    m.snippet, m.flags, m.category, m.has_attachments, a.color
             {from_clause}
             {where_clause}
             ORDER BY m.date_ts DESC, m.id DESC
             LIMIT ?{limit_placeholder}"
        );

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(values.iter()), |row| {
            let flags: i64 = row.get(7)?;
            Ok(EmailSummary {
                id: row.get(0)?,
                account_id: row.get(1)?,
                folder_id: row.get(2)?,
                subject: row.get(3)?,
                from_addr: row.get(4)?,
                date_ts: row.get(5)?,
                snippet: row.get(6)?,
                is_read: (flags & FLAG_SEEN) != 0,
                is_starred: (flags & FLAG_STARRED) != 0,
                category: InboxCategory::from_db(&row.get::<_, String>(8)?),
                has_attachments: row.get::<_, i64>(9)? != 0,
                account_color: row.get(10)?,
            })
        })?;

        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn get_message_detail(&self, message_id: i64) -> Result<Option<EmailDetail>> {
        let detail = self
            .conn
            .query_row(
                "SELECT m.id, m.account_id, m.folder_id, m.subject, m.from_addr, m.date_ts,
                        m.snippet, m.flags, m.category, m.has_attachments, a.color,
                        m.to_addrs, m.cc_addrs, m.text_body, m.html_body
                 FROM messages m
                 JOIN accounts a ON a.id = m.account_id
                 WHERE m.id = ?1",
                params![message_id],
                |row| {
                    let flags: i64 = row.get(7)?;
                    Ok(EmailDetail {
                        summary: EmailSummary {
                            id: row.get(0)?,
                            account_id: row.get(1)?,
                            folder_id: row.get(2)?,
                            subject: row.get(3)?,
                            from_addr: row.get(4)?,
                            date_ts: row.get(5)?,
                            snippet: row.get(6)?,
                            is_read: (flags & FLAG_SEEN) != 0,
                            is_starred: (flags & FLAG_STARRED) != 0,
                            category: InboxCategory::from_db(&row.get::<_, String>(8)?),
                            has_attachments: row.get::<_, i64>(9)? != 0,
                            account_color: row.get(10)?,
                        },
                        to_addrs: row.get(11)?,
                        cc_addrs: row.get(12)?,
                        text_body: row.get(13)?,
                        html_body: row.get(14)?,
                        attachments: Vec::new(),
                    })
                },
            )
            .optional()?;

        let Some(mut detail) = detail else {
            return Ok(None);
        };

        let mut stmt = self.conn.prepare(
            "SELECT id, message_id, filename, mime_type, size_bytes, local_path, is_inline
             FROM attachments WHERE message_id = ?1 ORDER BY id ASC",
        )?;
        let atts = stmt.query_map(params![message_id], |row| {
            Ok(AttachmentInfo {
                id: row.get(0)?,
                message_id: row.get(1)?,
                filename: row.get(2)?,
                mime_type: row.get(3)?,
                size_bytes: row.get(4)?,
                local_path: row.get(5)?,
                is_inline: row.get::<_, i64>(6)? != 0,
            })
        })?;
        detail.attachments = atts.collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(Some(detail))
    }

    pub fn mark_read(&self, message_id: i64, is_read: bool) -> Result<()> {
        if is_read {
            self.conn.execute(
                "UPDATE messages SET flags = flags | ?1 WHERE id = ?2",
                params![FLAG_SEEN, message_id],
            )?;
        } else {
            self.conn.execute(
                "UPDATE messages SET flags = flags & ~?1 WHERE id = ?2",
                params![FLAG_SEEN, message_id],
            )?;
        }
        self.refresh_unread_counts()?;
        Ok(())
    }

    pub fn toggle_star(&self, message_id: i64) -> Result<bool> {
        self.conn.execute(
            "UPDATE messages SET flags = flags ^ ?1 WHERE id = ?2",
            params![FLAG_STARRED, message_id],
        )?;
        let flags: i64 = self.conn.query_row(
            "SELECT flags FROM messages WHERE id = ?1",
            params![message_id],
            |r| r.get(0),
        )?;
        Ok((flags & FLAG_STARRED) != 0)
    }

    pub fn seed_demo_data_if_empty(&self) -> Result<bool> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get(0))?;
        if count > 0 {
            return Ok(false);
        }

        let demo_account = AccountConfig {
            id: 0,
            name: "演示邮箱 (可随时添加真实账号)".to_string(),
            email: "demo@minemail.local".to_string(),
            username: String::new(),
            provider: "custom".to_string(),
            imap_host: "localhost".to_string(),
            imap_port: 993,
            imap_starttls: false,
            smtp_host: "localhost".to_string(),
            smtp_port: 465,
            smtp_starttls: false,
            proxy_url: String::new(),
            credential_key: "demo".to_string(),
            color: "#2563eb".to_string(),
            enabled: false,
        };
        let aid = self.upsert_account(&demo_account)?;
        let inbox_id = self.upsert_folder(aid, "INBOX", "收件箱", "inbox")?;
        let _sent_id = self.upsert_folder(aid, "Sent Messages", "已发送", "sent")?;

        let now = Utc::now().timestamp();

        let demo1 = ParsedEmail {
            message_id: "<demo-alert-1@minemail.local>".to_string(),
            subject: "[P1 告警] 阿里云 k8s-worker-03 CPU 使用率超过 90%".to_string(),
            from_addr: "阿里云监控告警 <alert@aliyun.com>".to_string(),
            to_addrs: "wangqingliang@xdcx.com".to_string(),
            cc_addrs: String::new(),
            date_ts: now - 1800,
            snippet: "节点 k8s-worker-03 连续 5 分钟 CPU 使用率达到 93.4%，请及时排查高负载 Pod。"
                .to_string(),
            text_body: "节点 k8s-worker-03 连续 5 分钟 CPU 使用率达到 93.4%，影响服务 bi-center-backend，请登录控制台排查慢 SQL 或异常流量。"
                .to_string(),
            html_body: r#"<div style="font-family: 'Microsoft YaHei UI', sans-serif; color: #1f2328;">
  <div style="background:#fff1f2; border-left:4px solid #e11d48; padding:12px 16px; margin-bottom:16px;">
    <h2 style="margin:0 0 6px 0; color:#be123c; font-size:18px;">P1 集群节点 CPU 告警</h2>
    <p style="margin:0; font-size:13px;">节点 <b>k8s-worker-03</b> 连续 5 分钟 CPU 使用率超过阈值（当前 <b>93.4%</b>）。</p>
  </div>
  <table style="width:100%; border-collapse:collapse; font-size:13px; margin-bottom:14px;">
    <thead>
      <tr style="background:#f6f8fa;">
        <th style="border:1px solid #d0d7de; padding:8px; text-align:left;">指标项</th>
        <th style="border:1px solid #d0d7de; padding:8px; text-align:left;">当前值</th>
        <th style="border:1px solid #d0d7de; padding:8px; text-align:left;">阈值</th>
        <th style="border:1px solid #d0d7de; padding:8px; text-align:left;">重点服务</th>
      </tr>
    </thead>
    <tbody>
      <tr>
        <td style="border:1px solid #d0d7de; padding:8px;">CPU 使用率</td>
        <td style="border:1px solid #d0d7de; padding:8px; color:#be123c;"><b>93.4%</b></td>
        <td style="border:1px solid #d0d7de; padding:8px;">90.0%</td>
        <td style="border:1px solid #d0d7de; padding:8px;">bi-center-backend</td>
      </tr>
      <tr>
        <td style="border:1px solid #d0d7de; padding:8px;">内存使用率</td>
        <td style="border:1px solid #d0d7de; padding:8px;">71.2%</td>
        <td style="border:1px solid #d0d7de; padding:8px;">85.0%</td>
        <td style="border:1px solid #d0d7de; padding:8px;">token-mid-platform</td>
      </tr>
    </tbody>
  </table>
  <p style="font-size:13px; color:#57606a;">建议措施：先通过 SLS 按节点聚合日志，确认是否为定时任务或慢查询拉满。</p>
  <p style="font-size:12px; color:#8c959f;">（本封为内置演示邮件，用于验证 Blitz 纯 Rust HTML 渲染与表格排版）</p>
  <img src="https://tracker.example.com/pixel.gif" width="1" height="1" alt="" />
</div>"#
                .to_string(),
            attachments: Vec::new(),
        };
        self.upsert_message(aid, inbox_id, 1, &demo1, 0, &[])?;

        let demo2 = ParsedEmail {
            message_id: "<demo-invoice-2@minemail.local>".to_string(),
            subject: "电子发票：12月云服务费增值税电子普通发票（￥2,480.00）".to_string(),
            from_addr: "财务发票平台 <invoice@cloudbill.cn>".to_string(),
            to_addrs: "wangqingliang@xdcx.com".to_string(),
            cc_addrs: String::new(),
            date_ts: now - 7200,
            snippet: "您好，您申请的 2026年12月云服务费电子发票已开具，金额 2,480.00 元，请查收附件 PDF。"
                .to_string(),
            text_body: "您好，您申请的 2026年12月云服务费电子发票已开具，合计金额 2,480.00 元，报销前请核对抬头与税号。"
                .to_string(),
            html_body: r#"<div style="font-family: 'Microsoft YaHei UI', sans-serif; color:#1f2328;">
  <h2 style="font-size:17px; color:#0969da; margin-top:0;">增值税电子普通发票开具通知</h2>
  <p style="font-size:13px;">您申请的 <b>2026年12月云服务费</b> 电子发票已开具，明细如下：</p>
  <ul style="font-size:13px; line-height:1.8;">
    <li>发票金额：<b>￥2,480.00</b></li>
    <li>开票日期：2026-12-30</li>
    <li>附件文件：2026-12_云服务费电子发票.pdf（演示附件）</li>
  </ul>
  <p style="font-size:12px; color:#57606a;">提示：可在顶部切换「发票」标签快速过滤所有发票与报销邮件。</p>
</div>"#
                .to_string(),
            attachments: Vec::new(),
        };
        let demo_atts = vec![(
            "2026-12_云服务费电子发票.pdf".to_string(),
            "application/pdf".to_string(),
            128_432_i64,
            String::new(),
            false,
        )];
        self.upsert_message(aid, inbox_id, 2, &demo2, FLAG_STARRED, &demo_atts)?;

        let demo3 = ParsedEmail {
            message_id: "<demo-report-3@minemail.local>".to_string(),
            subject: "中台与济南研发中心本周工作周报汇总".to_string(),
            from_addr: "王庆亮 <wangqingliang@xdcx.com>".to_string(),
            to_addrs: "team@xdcx.com".to_string(),
            cc_addrs: String::new(),
            date_ts: now - 86400,
            snippet: "本周重点完成 BI 中心连接池参数收敛、SelectDB 慢查询排查以及 MineMail 纯 Rust 客户端原型调研。"
                .to_string(),
            text_body: "本周工作总结：1. 完成 BI 中心连接池参数收敛；2. 排查 SelectDB P99 查询波动；3. 启动纯 Rust 轻量桌面邮箱客户端 MineMail 开发，目标常规内存控制在 20~45 MB。"
                .to_string(),
            html_body: r#"<div style="font-family: 'Microsoft YaHei UI', sans-serif; color:#1f2328;">
  <h2 style="font-size:17px; margin-top:0;">本周工作周报汇总</h2>
  <p style="font-size:13px;">以下为各小组本周核心推进事项：</p>
  <table style="width:100%; border-collapse:collapse; font-size:13px;">
    <thead>
      <tr style="background:#f6f8fa;">
        <th style="border:1px solid #d0d7de; padding:6px 10px; text-align:left;">方向</th>
        <th style="border:1px solid #d0d7de; padding:6px 10px; text-align:left;">本周进展</th>
        <th style="border:1px solid #d0d7de; padding:6px 10px; text-align:left;">下周计划</th>
      </tr>
    </thead>
    <tbody>
      <tr>
        <td style="border:1px solid #d0d7de; padding:6px 10px;">数据平台</td>
        <td style="border:1px solid #d0d7de; padding:6px 10px;">排查 SelectDB P99 慢查询</td>
        <td style="border:1px solid #d0d7de; padding:6px 10px;">补充索引与定时任务隔离</td>
      </tr>
      <tr>
        <td style="border:1px solid #d0d7de; padding:6px 10px;">工具提效</td>
        <td style="border:1px solid #d0d7de; padding:6px 10px;">MineMail 纯 Rust 客户端启动</td>
        <td style="border:1px solid #d0d7de; padding:6px 10px;">接入真实企业邮箱实测内存</td>
      </tr>
    </tbody>
  </table>
</div>"#
                .to_string(),
            attachments: Vec::new(),
        };
        self.upsert_message(aid, inbox_id, 3, &demo3, FLAG_SEEN, &[])?;

        self.refresh_unread_counts()?;
        Ok(true)
    }
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x3040..=0x30FF
            | 0xAC00..=0xD7AF
    )
}

/// 零内存开销中文分词索引：ASCII 词 + CJK 单字 + 重叠二元词（Bigram）
pub fn tokenize_for_index(text: &str) -> String {
    let mut out = Vec::new();
    let mut ascii_buf = String::new();
    let mut cjk_buf: Vec<char> = Vec::new();

    let flush_ascii = |buf: &mut String, out: &mut Vec<String>| {
        if !buf.is_empty() {
            out.push(std::mem::take(buf));
        }
    };
    let flush_cjk = |buf: &mut Vec<char>, out: &mut Vec<String>| {
        if buf.is_empty() {
            return;
        }
        for &c in buf.iter() {
            out.push(c.to_string());
        }
        for win in buf.windows(2) {
            let mut s = String::with_capacity(8);
            s.push(win[0]);
            s.push(win[1]);
            out.push(s);
        }
        buf.clear();
    };

    for ch in text.chars() {
        if is_cjk(ch) {
            flush_ascii(&mut ascii_buf, &mut out);
            cjk_buf.push(ch);
        } else if ch.is_ascii_alphanumeric() {
            flush_cjk(&mut cjk_buf, &mut out);
            ascii_buf.push(ch.to_ascii_lowercase());
        } else {
            flush_ascii(&mut ascii_buf, &mut out);
            flush_cjk(&mut cjk_buf, &mut out);
        }
    }
    flush_ascii(&mut ascii_buf, &mut out);
    flush_cjk(&mut cjk_buf, &mut out);
    out.join(" ")
}

/// 将用户搜索词转换为 FTS5 MATCH 表达式（支持任意中文单字/子串及英文）
pub fn tokenize_for_query(query: &str) -> Option<String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut terms = Vec::new();
    let mut ascii_buf = String::new();
    let mut cjk_buf: Vec<char> = Vec::new();

    let flush_ascii = |buf: &mut String, out: &mut Vec<String>| {
        if !buf.is_empty() {
            out.push(format!("\"{}\"", std::mem::take(buf)));
        }
    };
    let flush_cjk = |buf: &mut Vec<char>, out: &mut Vec<String>| {
        if buf.len() == 1 {
            out.push(format!("\"{}\"", buf[0]));
        } else if buf.len() >= 2 {
            for win in buf.windows(2) {
                let mut s = String::with_capacity(10);
                s.push('"');
                s.push(win[0]);
                s.push(win[1]);
                s.push('"');
                out.push(s);
            }
        }
        buf.clear();
    };

    for ch in trimmed.chars() {
        if is_cjk(ch) {
            flush_ascii(&mut ascii_buf, &mut terms);
            cjk_buf.push(ch);
        } else if ch.is_ascii_alphanumeric() {
            flush_cjk(&mut cjk_buf, &mut terms);
            ascii_buf.push(ch.to_ascii_lowercase());
        } else {
            flush_ascii(&mut ascii_buf, &mut terms);
            flush_cjk(&mut cjk_buf, &mut terms);
        }
    }
    flush_ascii(&mut ascii_buf, &mut terms);
    flush_cjk(&mut cjk_buf, &mut terms);

    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" AND "))
    }
}
