use crate::models::ProviderPreset;

pub fn builtin_presets() -> Vec<ProviderPreset> {
    vec![
        ProviderPreset {
            id: "exmail_qq",
            display_name: "企业微信 / 腾讯企业邮",
            imap_host: "imap.exmail.qq.com",
            imap_port: 993,
            smtp_host: "smtp.exmail.qq.com",
            smtp_port: 465,
            smtp_starttls: false,
            note: "请在企微/企业邮设置中开启安全登录并生成客户端专用密码",
        },
        ProviderPreset {
            id: "qq",
            display_name: "QQ 邮箱",
            imap_host: "imap.qq.com",
            imap_port: 993,
            smtp_host: "smtp.qq.com",
            smtp_port: 465,
            smtp_starttls: false,
            note: "请使用 16 位 IMAP/SMTP 授权码登录",
        },
        ProviderPreset {
            id: "netease_163",
            display_name: "网易 163 邮箱",
            imap_host: "imap.163.com",
            imap_port: 993,
            smtp_host: "smtp.163.com",
            smtp_port: 465,
            smtp_starttls: false,
            note: "请使用网易邮箱授权密码登录",
        },
        ProviderPreset {
            id: "netease_126",
            display_name: "网易 126 邮箱",
            imap_host: "imap.126.com",
            imap_port: 993,
            smtp_host: "smtp.126.com",
            smtp_port: 465,
            smtp_starttls: false,
            note: "请使用网易邮箱授权密码登录",
        },
        ProviderPreset {
            id: "aliyun_exmail",
            display_name: "阿里企业邮",
            imap_host: "imap.qiye.aliyun.com",
            imap_port: 993,
            smtp_host: "smtp.qiye.aliyun.com",
            smtp_port: 465,
            smtp_starttls: false,
            note: "如开启三方安全密码，请使用专用密码",
        },
        ProviderPreset {
            id: "gmail",
            display_name: "Gmail (应用专用密码)",
            imap_host: "imap.gmail.com",
            imap_port: 993,
            smtp_host: "smtp.gmail.com",
            smtp_port: 465,
            smtp_starttls: false,
            note: "需开启两步验证并使用 Google 应用专用密码",
        },
        ProviderPreset {
            id: "outlook",
            display_name: "Outlook / Microsoft 365",
            imap_host: "outlook.office365.com",
            imap_port: 993,
            smtp_host: "smtp.office365.com",
            smtp_port: 587,
            smtp_starttls: true,
            note: "Phase 1 走 IMAP/SMTP（端口 587 STARTTLS），OAuth2 见 Phase 2",
        },
        ProviderPreset {
            id: "custom",
            display_name: "自定义 IMAP / SMTP",
            imap_host: "",
            imap_port: 993,
            smtp_host: "",
            smtp_port: 465,
            smtp_starttls: false,
            note: "手动填写 IMAP 与 SMTP 服务器地址和端口",
        },
    ]
}

pub fn find_preset(id: &str) -> Option<ProviderPreset> {
    builtin_presets().into_iter().find(|p| p.id == id)
}
