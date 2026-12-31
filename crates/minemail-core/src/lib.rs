pub mod credentials;
pub mod imap_sync;
pub mod mime;
pub mod models;
pub mod providers;
pub mod smtp_send;
pub mod storage;

pub use credentials::CredentialStore;
pub use models::*;
pub use providers::{builtin_presets, detect_system_http_proxy, find_preset};
pub use storage::{FLAG_SEEN, FLAG_STARRED, MailStore};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mime::parse_raw_email;

    #[test]
    fn test_provider_presets() {
        let presets = builtin_presets();
        for id in [
            "exmail_qq",
            "qq",
            "netease_163",
            "netease_126",
            "aliyun_exmail",
            "gmail",
            "outlook",
            "custom",
        ] {
            let p = presets.iter().find(|x| x.id == id).expect("preset missing");
            assert_eq!(p.imap_port, 993);
            assert!(p.smtp_port == 465 || p.smtp_port == 587);
            assert!(!p.brand_color.is_empty());
            assert!(!p.auth_label.is_empty());
            assert!(!p.setup_steps.is_empty());
        }

        assert!(find_preset("netease_163").unwrap().needs_imap_id);
        assert!(find_preset("netease_126").unwrap().needs_imap_id);
        assert!(find_preset("gmail").unwrap().default_use_proxy);
        assert!(find_preset("outlook").unwrap().smtp_starttls);
        assert!(find_preset("custom").unwrap().is_advanced_default);
    }

    #[test]
    fn test_chinese_fts5_search() {
        let store = MailStore::open_in_memory().unwrap();
        store.seed_demo_data_if_empty().unwrap();

        // 单字中文检索
        let hits = store
            .list_messages(None, None, false, InboxCategory::All, "票", 20)
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].category, InboxCategory::Invoice);

        // 搜主题中文关键词
        let hits = store
            .list_messages(None, None, false, InboxCategory::All, "阿里云", 20)
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].subject.contains("k8s-worker-03"));

        // 搜任意中文子串（Bigram 召回）
        let hits = store
            .list_messages(None, None, false, InboxCategory::All, "服务费", 20)
            .unwrap();
        assert_eq!(hits.len(), 1);

        // 搜 HTML 正文中文关键词
        let hits = store
            .list_messages(None, None, false, InboxCategory::All, "慢查询", 20)
            .unwrap();
        assert_eq!(hits.len(), 2);

        // 搜英文与数字
        let hits = store
            .list_messages(None, None, false, InboxCategory::All, "k8s-worker-03", 20)
            .unwrap();
        assert_eq!(hits.len(), 1);

        // 按分类筛选
        let alerts = store
            .list_messages(None, None, false, InboxCategory::Alert, "", 20)
            .unwrap();
        assert_eq!(alerts.len(), 1);
    }

    #[test]
    fn test_mime_parse_utf8_and_gbk() {
        let utf8_raw = b"From: =?UTF-8?B?5byg5LiJ?= <zhang@example.com>\r\n\
To: li@example.com\r\n\
Subject: =?UTF-8?B?5rWL6K+V5Lit5paH5Li76aKY?=\r\n\
MIME-Version: 1.0\r\n\
Content-Type: multipart/mixed; boundary=\"B123\"\r\n\
\r\n\
--B123\r\n\
Content-Type: text/html; charset=utf-8\r\n\
\r\n\
<h1>\xE4\xBD\xA0\xE5\xA5\xBD\xE4\xB8\x96\xE7\x95\x8C</h1>\r\n\
--B123\r\n\
Content-Type: text/plain; name=\"note.txt\"\r\n\
Content-Disposition: attachment; filename=\"note.txt\"\r\n\
\r\n\
hello attachment\r\n\
--B123--\r\n";

        let parsed = parse_raw_email(utf8_raw).unwrap();
        assert_eq!(parsed.subject, "测试中文主题");
        assert!(parsed.from_addr.contains("张三"));
        assert!(parsed.html_body.contains("你好世界"));
        assert_eq!(parsed.attachments.len(), 1);
        assert_eq!(parsed.attachments[0].filename, "note.txt");

        // GBK encoded subject & body: "中文测试" -> D6 D0 CE C4 B2 E2 CA D4
        let mut gbk_raw = Vec::new();
        gbk_raw.extend_from_slice(
            b"From: a@example.com\r\nTo: b@example.com\r\nSubject: =?GBK?B?1tDOxLLiytQ=?=\r\nContent-Type: text/plain; charset=gbk\r\n\r\n",
        );
        gbk_raw.extend_from_slice(&[0xD6, 0xD0, 0xCE, 0xC4, 0xB2, 0xE2, 0xCA, 0xD4]);
        let parsed_gbk = parse_raw_email(&gbk_raw).unwrap();
        assert_eq!(parsed_gbk.subject, "中文测试");
        assert!(parsed_gbk.text_body.contains("中文测试"));
    }
}
