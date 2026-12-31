# MineMail

面向 Windows 的纯 Rust、零 WebView 桌面邮箱客户端，主打极致省资源（目标常规运行 **20~45 MB** 内存、托盘常驻）并贴合国内办公场景。

## 核心技术栈

| 层级 | 选型 | 说明 |
| :--- | :--- | :--- |
| GUI 框架 | **Slint** | 纯 Rust 声明式 UI，Windows Fluent 风格，中文 IME 支持较稳 |
| HTML 渲染 | **Blitz** + 默认浏览器兜底 | `blitz-html` / `blitz-paint` + `anyrender_vello_cpu` 离屏光栅化为 RGBA 图像交由 Slint 显示，无 JS、默认挡追踪图 |
| 邮件引擎 | `tokio` + `async-imap` (`rustls`) + `mail-parser` + `lettre` | 异步 IMAP 增量同步/IDLE、MIME/GBK 解析、SMTP 发信 |
| 存储与搜索 | `rusqlite` (`bundled` + FTS5) + `jieba-rs` | 本地 SQLite 缓存，中文分词全文秒搜 |
| 安全与系统集成 | `keyring` + `tray-icon` + Windows Toast | 凭据存入 Windows 凭据管理器，托盘常驻与新邮件通知 |

## 计划目录结构（Cargo Workspace）

```text
MineMail/
├── Cargo.toml
├── docs/
│   └── 架构设计.md
└── crates/
    ├── minemail-core/      # 配置、凭据、邮箱预设、IMAP/SMTP、MIME、SQLite/FTS5、附件管理
    ├── minemail-render/    # Blitz HTML 净化与离屏渲染、浏览器兜底导出
    └── minemail-app/       # Slint Fluent 三栏界面、托盘常驻与 Toast 通知
```

## 路线图

- **Phase 1（MVP · 含 Blitz）**：多账号管理（国内主流邮箱预设 + Gmail/Outlook 应用专用密码）、IMAP 增量同步与 IDLE、Blitz HTML 离屏阅读与浏览器兜底、中文 FTS5 秒搜、附件查看/下载、基础写信/回复/转发、Windows 托盘与新邮件通知。
- **Phase 2（效率增强）**：Split Inbox 场景分流（全部/重要/告警/发票/周报）、规则降噪折叠、发票/附件批量导出工作台、AI 摘要/待办/辅助写信、Gmail 与 Microsoft 365 浏览器 OAuth2 登录。

## 本地编译前置条件

1. **Visual Studio 2022/2026 Build Tools**：安装「使用 C++ 的桌面开发」工作负载及 **Windows 11 SDK**。
2. **Rust 工具链**：安装 Rustup（默认 `x86_64-pc-windows-msvc` 目标），完成后新开终端确认 `rustc --version` 与 `cargo --version` 可用。

## 本地运行与测试

```powershell
# 运行单元测试（含中文 FTS5 分词搜索、UTF-8/GBK 解析与 Blitz 离屏渲染）
cargo test --workspace -j 4

# 编译 Release 版本（产物：target\release\minemail-app.exe）
cargo build --release -j 4

# 或直接启动
cargo run --release -p minemail-app
```
