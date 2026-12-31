use crate::models::ProviderPreset;

pub fn builtin_presets() -> Vec<ProviderPreset> {
    vec![
        ProviderPreset {
            id: "exmail_qq",
            display_name: "企业微信 / 腾讯企业邮",
            short_tag: "专用密码",
            brand_color: "#0082EF",
            brand_mark: "企",
            auth_label: "客户端专用密码",
            email_placeholder: "name@company.com",
            setup_steps: "1. 登录企微邮箱网页版 → 设置 → 账户 → 开启 IMAP/SMTP 服务\n2. 若开启了微信/安全登录，请在此页面生成「客户端专用密码」填入下方",
            is_advanced_default: false,
            needs_imap_id: false,
            default_use_proxy: false,
            imap_host: "imap.exmail.qq.com",
            imap_port: 993,
            imap_starttls: false,
            smtp_host: "smtp.exmail.qq.com",
            smtp_port: 465,
            smtp_starttls: false,
        },
        ProviderPreset {
            id: "qq",
            display_name: "QQ 邮箱",
            short_tag: "16位授权码",
            brand_color: "#12B7F5",
            brand_mark: "QQ",
            auth_label: "16 位授权码",
            email_placeholder: "123456@qq.com",
            setup_steps: "1. 登录 QQ 邮箱网页版 → 设置 → 账号与安全 → POP3/IMAP/SMTP\n2. 开启「IMAP/SMTP 服务」并短信验证生成 16 位授权码（不是 QQ 密码）",
            is_advanced_default: false,
            needs_imap_id: false,
            default_use_proxy: false,
            imap_host: "imap.qq.com",
            imap_port: 993,
            imap_starttls: false,
            smtp_host: "smtp.qq.com",
            smtp_port: 465,
            smtp_starttls: false,
        },
        ProviderPreset {
            id: "netease_163",
            display_name: "网易 163 邮箱",
            short_tag: "需ID握手",
            brand_color: "#D43C33",
            brand_mark: "163",
            auth_label: "客户端授权密码",
            email_placeholder: "name@163.com",
            setup_steps: "1. 登录 163 邮箱 → 设置 → POP3/SMTP/IMAP → 开启 IMAP/SMTP 并新增授权密码\n2. MineMail 已内置 RFC 2971 IMAP ID 握手，自动避开网易 Unsafe Login 拦截",
            is_advanced_default: false,
            needs_imap_id: true,
            default_use_proxy: false,
            imap_host: "imap.163.com",
            imap_port: 993,
            imap_starttls: false,
            smtp_host: "smtp.163.com",
            smtp_port: 465,
            smtp_starttls: false,
        },
        ProviderPreset {
            id: "netease_126",
            display_name: "网易 126 邮箱",
            short_tag: "需ID握手",
            brand_color: "#16A34A",
            brand_mark: "126",
            auth_label: "客户端授权密码",
            email_placeholder: "name@126.com",
            setup_steps: "1. 登录 126 邮箱 → 设置 → POP3/SMTP/IMAP → 开启 IMAP/SMTP 并新增授权密码\n2. MineMail 已内置 RFC 2971 IMAP ID 握手，自动避开网易 Unsafe Login 拦截",
            is_advanced_default: false,
            needs_imap_id: true,
            default_use_proxy: false,
            imap_host: "imap.126.com",
            imap_port: 993,
            imap_starttls: false,
            smtp_host: "smtp.126.com",
            smtp_port: 465,
            smtp_starttls: false,
        },
        ProviderPreset {
            id: "aliyun_exmail",
            display_name: "阿里企业邮",
            short_tag: "SSL直连",
            brand_color: "#FF6A00",
            brand_mark: "阿",
            auth_label: "邮箱密码 / 专用密码",
            email_placeholder: "name@company.com",
            setup_steps: "1. 通常直接用邮箱登录密码即可；如管理员开启「三方客户端安全密码」，请生成后填入\n2. 默认走 imap.qiye.aliyun.com:993（SSL）与 smtp.qiye.aliyun.com:465",
            is_advanced_default: false,
            needs_imap_id: false,
            default_use_proxy: false,
            imap_host: "imap.qiye.aliyun.com",
            imap_port: 993,
            imap_starttls: false,
            smtp_host: "smtp.qiye.aliyun.com",
            smtp_port: 465,
            smtp_starttls: false,
        },
        ProviderPreset {
            id: "gmail",
            display_name: "Gmail",
            short_tag: "应用密码+代理",
            brand_color: "#EA4335",
            brand_mark: "M",
            auth_label: "Google 应用专用密码",
            email_placeholder: "name@gmail.com",
            setup_steps: "1. Google 账号开启两步验证 → 搜索「应用专用密码」生成 16 位密码（去掉空格）\n2. 国内网络通常需走本地 HTTP 代理（下方已尝试自动填入系统代理，直连可清空）",
            is_advanced_default: false,
            needs_imap_id: false,
            default_use_proxy: true,
            imap_host: "imap.gmail.com",
            imap_port: 993,
            imap_starttls: false,
            smtp_host: "smtp.gmail.com",
            smtp_port: 465,
            smtp_starttls: false,
        },
        ProviderPreset {
            id: "outlook",
            display_name: "Outlook / M365",
            short_tag: "STARTTLS",
            brand_color: "#0078D4",
            brand_mark: "O",
            auth_label: "应用密码 / 账户密码",
            email_placeholder: "name@outlook.com",
            setup_steps: "1. SMTP 自动走 587 端口 STARTTLS；个人版若遇拦截请在微软安全中心启用两步验证并创建应用密码\n2. 若企业组织禁用了基本 IMAP 认证，后续 Phase 2 会支持 OAuth2 浏览器登录",
            is_advanced_default: false,
            needs_imap_id: false,
            default_use_proxy: false,
            imap_host: "outlook.office365.com",
            imap_port: 993,
            imap_starttls: false,
            smtp_host: "smtp.office365.com",
            smtp_port: 587,
            smtp_starttls: true,
        },
        ProviderPreset {
            id: "custom",
            display_name: "其他 / 自定义",
            short_tag: "手动配置",
            brand_color: "#475569",
            brand_mark: "⚙",
            auth_label: "密码 / 授权码",
            email_placeholder: "user@domain.com",
            setup_steps: "手动填写 IMAP / SMTP 服务器地址、端口、独立登录用户名（如与邮箱不同）及可选代理",
            is_advanced_default: true,
            needs_imap_id: false,
            default_use_proxy: false,
            imap_host: "",
            imap_port: 993,
            imap_starttls: false,
            smtp_host: "",
            smtp_port: 465,
            smtp_starttls: false,
        },
    ]
}

pub fn find_preset(id: &str) -> Option<ProviderPreset> {
    builtin_presets().into_iter().find(|p| p.id == id)
}

/// 尝试自动读取当前环境变量或 Windows 系统 HTTP 代理（零额外依赖）
pub fn detect_system_http_proxy() -> Option<String> {
    for key in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"] {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        let output = std::process::Command::new("reg")
            .args([
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings",
            ])
            .output()
            .ok()?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut enabled = false;
        let mut server = None;
        for line in stdout.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 3 && parts[0].eq_ignore_ascii_case("ProxyEnable") {
                enabled = parts[2] == "0x1" || parts[2] == "1";
            } else if parts.len() >= 3 && parts[0].eq_ignore_ascii_case("ProxyServer") {
                let raw = parts[2].trim();
                if !raw.is_empty() {
                    let normalized = if raw.starts_with("http://") || raw.starts_with("https://") {
                        raw.to_string()
                    } else if let Some(first) = raw.split(';').next() {
                        let host_port = first
                            .split_once('=')
                            .map(|(_, v)| v)
                            .unwrap_or(first);
                        format!("http://{host_port}")
                    } else {
                        format!("http://{raw}")
                    };
                    server = Some(normalized);
                }
            }
        }
        if enabled {
            return server;
        }
    }

    None
}
