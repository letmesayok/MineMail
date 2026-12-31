#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod tray;

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Local};
use directories::ProjectDirs;
use minemail_core::{
    AccountConfig, ComposeDraft, CredentialStore, EmailSummary, InboxCategory, MailStore,
    builtin_presets, detect_system_http_proxy, find_preset, imap_sync, smtp_send,
};
use minemail_render::{RenderOptions, open_html_in_browser, render_html_to_rgba};
#[cfg(target_os = "windows")]
use slint::winit_030::winit::platform::windows::{CornerPreference, WindowExtWindows};
use slint::winit_030::{WinitWindowAccessor, winit};
use slint::{
    CloseRequestResponse, Color, ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer,
    SharedString, Timer, TimerMode, VecModel,
};
use tokio::sync::mpsc;

slint::include_modules!();

#[cfg(target_os = "windows")]
fn trim_process_working_set() {
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn SetProcessWorkingSetSize(h: isize, min: usize, max: usize) -> i32;
    }
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

#[cfg(not(target_os = "windows"))]
fn trim_process_working_set() {}

#[derive(Default)]
struct ViewState {
    selected_account_id: Option<i64>,
    selected_folder_role: String,
    active_category: InboxCategory,
    search_query: String,
    selected_mail_id: Option<i64>,
    current_html: String,
    show_html_mode: bool,
    allow_remote_images: bool,
    compose_attachments: Vec<PathBuf>,
}

enum BgCommand {
    SyncAll,
    TestAndSaveAccount {
        acct: AccountConfig,
        password: String,
    },
    SendMail {
        draft: ComposeDraft,
    },
    RenderHtml {
        mail_id: i64,
        html: String,
        allow_remote: bool,
        width: u32,
    },
}

fn data_paths() -> (PathBuf, PathBuf) {
    if let Some(proj) = ProjectDirs::from("com", "minemail", "MineMail") {
        let dir = proj.data_local_dir().to_path_buf();
        (dir.join("minemail.db"), dir.join("attachments"))
    } else {
        let dir = PathBuf::from("data");
        (dir.join("minemail.db"), dir.join("attachments"))
    }
}

fn parse_hex_color(hex: &str) -> Color {
    let h = hex.trim_start_matches('#');
    if h.len() == 6
        && let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&h[0..2], 16),
            u8::from_str_radix(&h[2..4], 16),
            u8::from_str_radix(&h[4..6], 16),
        )
    {
        return Color::from_rgb_u8(r, g, b);
    }
    Color::from_rgb_u8(37, 99, 235)
}

fn extract_sender_parts(from_addr: &str) -> (String, String) {
    let trimmed = from_addr.trim();
    if let (Some(lt), Some(gt)) = (trimmed.rfind('<'), trimmed.rfind('>'))
        && gt > lt
    {
        let name = trimmed[..lt].trim().trim_matches('"').trim();
        let email = trimmed[lt + 1..gt].trim();
        if !name.is_empty() {
            return (name.to_string(), email.to_string());
        }
        return (email.to_string(), String::new());
    }
    (trimmed.to_string(), String::new())
}

fn avatar_initial(name: &str) -> String {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_string())
}

fn avatar_palette(seed: &str) -> (Color, Color) {
    const PALETTE: &[((u8, u8, u8), (u8, u8, u8))] = &[
        ((219, 234, 254), (29, 78, 216)),  // 蓝
        ((254, 226, 226), (185, 28, 28)),  // 红
        ((254, 243, 199), (180, 83, 9)),   // 琥珀
        ((204, 251, 241), (15, 118, 110)), // 青
        ((237, 233, 254), (109, 40, 217)), // 紫
        ((220, 252, 231), (21, 128, 61)),  // 绿
    ];
    let hash = seed
        .bytes()
        .fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize));
    let ((br, bg, bb), (fr, fg, fb)) = PALETTE[hash % PALETTE.len()];
    (Color::from_rgb_u8(br, bg, bb), Color::from_rgb_u8(fr, fg, fb))
}

fn category_style(cat: InboxCategory) -> (&'static str, Color, Color) {
    match cat {
        InboxCategory::All => (
            "",
            Color::from_rgb_u8(241, 245, 249),
            Color::from_rgb_u8(71, 85, 105),
        ),
        InboxCategory::Important => (
            "重要",
            Color::from_rgb_u8(237, 233, 254),
            Color::from_rgb_u8(109, 40, 217),
        ),
        InboxCategory::Alert => (
            "告警",
            Color::from_rgb_u8(254, 226, 226),
            Color::from_rgb_u8(185, 28, 28),
        ),
        InboxCategory::Invoice => (
            "发票",
            Color::from_rgb_u8(254, 243, 199),
            Color::from_rgb_u8(180, 83, 9),
        ),
        InboxCategory::Report => (
            "周报",
            Color::from_rgb_u8(204, 251, 241),
            Color::from_rgb_u8(15, 118, 110),
        ),
    }
}

fn format_smart_time(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    let Some(dt) = DateTime::from_timestamp(ts, 0) else {
        return String::new();
    };
    let local = dt.with_timezone(&Local);
    let now = Local::now();
    let date_local = local.date_naive();
    let date_now = now.date_naive();

    if date_local == date_now {
        local.format("%H:%M").to_string()
    } else if date_local == date_now.pred_opt().unwrap_or(date_now) {
        "昨天".to_string()
    } else if local.format("%Y").to_string() == now.format("%Y").to_string() {
        local.format("%m-%d").to_string()
    } else {
        local.format("%Y-%m-%d").to_string()
    }
}

fn format_full_time(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    match DateTime::from_timestamp(ts, 0) {
        Some(dt) => dt
            .with_timezone(&Local)
            .format("%Y-%m-%d %H:%M")
            .to_string(),
        None => String::new(),
    }
}

fn format_size(bytes: i64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn compute_render_width(ui: &MainWindow) -> u32 {
    let w = ui.get_reading_pane_width();
    if w > 300.0 {
        (w as u32).saturating_sub(16).clamp(620, 960)
    } else {
        680
    }
}

fn refresh_ui_lists(ui: &MainWindow, store: &Arc<Mutex<MailStore>>, state: &ViewState) {
    let guard = store.lock().unwrap();
    let accounts = guard.list_accounts().unwrap_or_default();
    let folders = guard.list_folders(state.selected_account_id).unwrap_or_default();

    let inbox_unread: i64 = folders
        .iter()
        .filter(|f| f.role == "inbox")
        .map(|f| f.unread_count)
        .sum();

    ui.set_selected_account_id(state.selected_account_id.unwrap_or(-1) as i32);

    let account_items: Vec<AccountItem> = accounts
        .iter()
        .map(|a| AccountItem {
            id: a.id as i32,
            name: a.name.clone().into(),
            email: a.email.clone().into(),
            provider: a.provider.clone().into(),
            is_demo: !a.enabled && a.credential_key == "demo",
            initial: avatar_initial(&a.name).into(),
            color: parse_hex_color(&a.color),
            selected: state.selected_account_id == Some(a.id),
        })
        .collect();
    ui.set_accounts(ModelRc::new(VecModel::from(account_items)));

    let compose_labels: Vec<SharedString> = accounts
        .iter()
        .map(|a| SharedString::from(format!("{} <{}>", a.name, a.email)))
        .collect();
    ui.set_compose_account_labels(ModelRc::new(VecModel::from(compose_labels)));

    let folder_items = vec![
        FolderItem {
            role: "inbox".into(),
            label: "收件箱".into(),
            unread: inbox_unread as i32,
            selected: state.selected_folder_role == "inbox",
        },
        FolderItem {
            role: "starred".into(),
            label: "星标邮件".into(),
            unread: 0,
            selected: state.selected_folder_role == "starred",
        },
        FolderItem {
            role: "sent".into(),
            label: "已发送".into(),
            unread: 0,
            selected: state.selected_folder_role == "sent",
        },
        FolderItem {
            role: "all".into(),
            label: "全部邮件".into(),
            unread: 0,
            selected: state.selected_folder_role == "all",
        },
    ];
    ui.set_folders(ModelRc::new(VecModel::from(folder_items)));

    let (folder_role, starred_only) = match state.selected_folder_role.as_str() {
        "inbox" => (Some("inbox"), false),
        "sent" => (Some("sent"), false),
        "starred" => (None, true),
        _ => (None, false),
    };

    let mails: Vec<EmailSummary> = guard
        .list_messages(
            state.selected_account_id,
            folder_role,
            starred_only,
            state.active_category,
            &state.search_query,
            200,
        )
        .unwrap_or_default();

    let rows: Vec<MailRow> = mails
        .iter()
        .map(|m| {
            let (cat_label, cat_bg, cat_fg) = category_style(m.category);
            let (sender_name, _) = extract_sender_parts(&m.from_addr);
            let (avatar_bg, avatar_fg) = avatar_palette(&sender_name);
            MailRow {
                id: m.id as i32,
                subject: m.subject.clone().into(),
                sender_initial: avatar_initial(&sender_name).into(),
                sender_name: sender_name.into(),
                avatar_bg,
                avatar_fg,
                time_text: format_smart_time(m.date_ts).into(),
                snippet: m.snippet.clone().into(),
                is_read: m.is_read,
                is_starred: m.is_starred,
                has_attachments: m.has_attachments,
                category_label: cat_label.into(),
                category_bg: cat_bg,
                category_fg: cat_fg,
                selected: state.selected_mail_id == Some(m.id),
            }
        })
        .collect();
    ui.set_messages(ModelRc::new(VecModel::from(rows)));
}

fn load_mail_detail(
    ui: &MainWindow,
    store: &Arc<Mutex<MailStore>>,
    state: &mut ViewState,
    bg_tx: &mpsc::UnboundedSender<BgCommand>,
    mail_id: i64,
) {
    let detail = {
        let guard = store.lock().unwrap();
        let _ = guard.mark_read(mail_id, true);
        guard.get_message_detail(mail_id).ok().flatten()
    };

    let Some(detail) = detail else {
        ui.set_has_selection(false);
        return;
    };

    state.selected_mail_id = Some(mail_id);
    state.current_html = detail.html_body.clone();
    state.allow_remote_images = false;

    let (sender_name, sender_email) = extract_sender_parts(&detail.summary.from_addr);
    let (avatar_bg, avatar_fg) = avatar_palette(&sender_name);

    let has_html = !detail.html_body.trim().is_empty();
    ui.set_has_selection(true);
    ui.set_selected_mail_id(mail_id as i32);
    ui.set_detail_subject(detail.summary.subject.into());
    ui.set_detail_sender_initial(avatar_initial(&sender_name).into());
    ui.set_detail_sender_name(sender_name.into());
    ui.set_detail_sender_email(sender_email.into());
    ui.set_detail_avatar_bg(avatar_bg);
    ui.set_detail_avatar_fg(avatar_fg);
    ui.set_detail_to(detail.to_addrs.into());
    ui.set_detail_time(format_full_time(detail.summary.date_ts).into());
    ui.set_detail_starred(detail.summary.is_starred);
    ui.set_detail_text_body(detail.text_body.into());
    ui.set_detail_has_html(has_html);
    ui.set_show_html_mode(state.show_html_mode);
    ui.set_allow_remote_images(false);
    ui.set_blocked_images_count(0);

    let atts: Vec<AttachmentItem> = detail
        .attachments
        .iter()
        .map(|a| AttachmentItem {
            id: a.id as i32,
            filename: a.filename.clone().into(),
            size_text: format_size(a.size_bytes).into(),
            local_path: a.local_path.clone().into(),
        })
        .collect();
    ui.set_detail_attachments(ModelRc::new(VecModel::from(atts)));

    if has_html && state.show_html_mode {
        ui.set_render_in_progress(true);
        let _ = bg_tx.send(BgCommand::RenderHtml {
            mail_id,
            html: detail.html_body,
            allow_remote: false,
            width: compute_render_width(ui),
        });
    } else {
        ui.set_render_in_progress(false);
    }

    refresh_ui_lists(ui, store, state);
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    let (db_path, attachments_root) = data_paths();
    let _ = std::fs::create_dir_all(&attachments_root);

    let store_inner = MailStore::open(&db_path)?;
    let _ = store_inner.seed_demo_data_if_empty()?;
    let store = Arc::new(Mutex::new(store_inner));

    let state = Rc::new(Mutex::new(ViewState {
        selected_account_id: None,
        selected_folder_role: "inbox".to_string(),
        active_category: InboxCategory::All,
        search_query: String::new(),
        selected_mail_id: None,
        current_html: String::new(),
        show_html_mode: true,
        allow_remote_images: false,
        compose_attachments: Vec::new(),
    }));

    let ui = MainWindow::new()?;
    let ui_weak = ui.as_weak();

    // 填充 4x2 邮箱品牌卡片网格
    let presets = builtin_presets();
    let cards: Vec<ProviderCard> = presets
        .iter()
        .map(|p| ProviderCard {
            id: p.id.into(),
            name: p.display_name.into(),
            short_tag: p.short_tag.into(),
            brand_color: parse_hex_color(p.brand_color),
        })
        .collect();
    let row1: Vec<ProviderCard> = cards.iter().take(4).cloned().collect();
    let row2: Vec<ProviderCard> = cards.iter().skip(4).take(4).cloned().collect();
    ui.set_provider_cards_row1(ModelRc::new(VecModel::from(row1)));
    ui.set_provider_cards_row2(ModelRc::new(VecModel::from(row2)));

    // 后台轻量 Tokio 引擎线程（单工作线程 + 低阻塞线程上限以省内存）
    let (bg_tx, mut bg_rx) = mpsc::unbounded_channel::<BgCommand>();
    let bg_store = Arc::clone(&store);
    let bg_ui = ui_weak.clone();
    let bg_att_root = attachments_root.clone();
    let bg_state_tx = bg_tx.clone();

    // 无边框窗口控制回调
    {
        let ui_w = ui_weak.clone();
        ui.on_start_window_drag(move || {
            if let Some(w) = ui_w.upgrade() {
                w.window().with_winit_window(|win| {
                    let _ = win.drag_window();
                });
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        ui.on_start_window_resize(move |dir| {
            let resize_dir = match dir.as_str() {
                "n" => winit::window::ResizeDirection::North,
                "s" => winit::window::ResizeDirection::South,
                "e" => winit::window::ResizeDirection::East,
                "w" => winit::window::ResizeDirection::West,
                "nw" => winit::window::ResizeDirection::NorthWest,
                "ne" => winit::window::ResizeDirection::NorthEast,
                "sw" => winit::window::ResizeDirection::SouthWest,
                "se" => winit::window::ResizeDirection::SouthEast,
                _ => return,
            };
            if let Some(w) = ui_w.upgrade() {
                w.window().with_winit_window(|win| {
                    let _ = win.drag_resize_window(resize_dir);
                });
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        ui.on_minimize_window(move || {
            if let Some(w) = ui_w.upgrade() {
                w.window().set_minimized(true);
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        ui.on_toggle_maximize(move || {
            if let Some(w) = ui_w.upgrade() {
                let next = !w.window().is_maximized();
                w.window().set_maximized(next);
                w.set_is_maximized(next);
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        ui.on_close_to_tray(move || {
            if let Some(w) = ui_w.upgrade() {
                w.set_detail_html_image(Image::default());
                let _ = w.hide();
                trim_process_working_set();
            }
        });
    }

    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .max_blocking_threads(2)
            .enable_all()
            .build()
            .expect("初始化 Tokio 运行时失败");

        rt.block_on(async move {
            let ticker_tx = bg_state_tx;
            tokio::spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_secs(180));
                interval.tick().await;
                loop {
                    interval.tick().await;
                    let _ = ticker_tx.send(BgCommand::SyncAll);
                }
            });

            while let Some(cmd) = bg_rx.recv().await {
                match cmd {
                    BgCommand::SyncAll => {
                        let ui_c = bg_ui.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = ui_c.upgrade() {
                                w.set_is_syncing(true);
                                w.set_status_text("正在同步邮件…".into());
                            }
                        });

                        let accounts = bg_store
                            .lock()
                            .unwrap()
                            .list_accounts()
                            .unwrap_or_default();
                        let mut total_synced = 0usize;
                        let mut total_new_unread = 0usize;
                        let mut last_subj = None;
                        let mut last_from = None;
                        let mut errors = Vec::new();

                        for acct in accounts.into_iter().filter(|a| a.enabled) {
                            let pwd = match CredentialStore::load(&acct.credential_key) {
                                Ok(p) => p,
                                Err(e) => {
                                    errors.push(format!("{}: {}", acct.email, e));
                                    continue;
                                }
                            };
                            let store_clone = Arc::clone(&bg_store);
                            let att_dir = bg_att_root.clone();
                            let sync_res = tokio::task::block_in_place(|| {
                                let guard = store_clone.lock().unwrap();
                                tokio::runtime::Handle::current().block_on(
                                    imap_sync::sync_account(&guard, &acct, &pwd, &att_dir, 50),
                                )
                            });
                            match sync_res {
                                Ok(rep) => {
                                    total_synced += rep.synced_count;
                                    total_new_unread += rep.new_unread_count;
                                    if rep.latest_subject.is_some() {
                                        last_subj = rep.latest_subject;
                                        last_from = rep.latest_from;
                                    }
                                }
                                Err(e) => errors.push(format!("{}: {}", acct.email, e)),
                            }
                        }

                        if total_new_unread > 0 {
                            let title = format!("MineMail · 收到 {total_new_unread} 封新邮件");
                            let body = format!(
                                "{} — {}",
                                last_from.unwrap_or_default(),
                                last_subj.unwrap_or_default()
                            );
                            tray::show_new_mail_toast(&title, &body);
                        }

                        let msg = if !errors.is_empty() {
                            format!("同步部分失败：{}", errors[0])
                        } else if total_synced > 0 {
                            format!("同步完成，拉取 {total_synced} 封邮件")
                        } else {
                            "已是最新".to_string()
                        };

                        let ui_c = bg_ui.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = ui_c.upgrade() {
                                w.set_is_syncing(false);
                                w.set_status_text(msg.into());
                                w.invoke_search_changed(w.get_search_query());
                            }
                        });
                    }
                    BgCommand::TestAndSaveAccount { acct, password } => {
                        let res = imap_sync::test_connection(&acct, &password).await;
                        match res {
                            Ok(()) => {
                                let cred_res =
                                    CredentialStore::save(&acct.credential_key, &password);
                                if let Err(e) = cred_res {
                                    let ui_c = bg_ui.clone();
                                    let err = format!("保存凭据失败：{e}");
                                    let _ = slint::invoke_from_event_loop(move || {
                                        if let Some(w) = ui_c.upgrade() {
                                            w.set_form_acct_busy(false);
                                            w.set_form_acct_status(err.into());
                                        }
                                    });
                                    continue;
                                }
                                let _ = bg_store.lock().unwrap().upsert_account(&acct);
                                let ui_c = bg_ui.clone();
                                let _ = slint::invoke_from_event_loop(move || {
                                    if let Some(w) = ui_c.upgrade() {
                                        w.set_form_acct_busy(false);
                                        w.set_show_add_account(false);
                                        w.set_form_password("".into());
                                        w.set_status_text("账号已保存，正在首次同步…".into());
                                        w.invoke_trigger_sync();
                                    }
                                });
                            }
                            Err(e) => {
                                let ui_c = bg_ui.clone();
                                let err = format!("连接测试失败：{e}");
                                let _ = slint::invoke_from_event_loop(move || {
                                    if let Some(w) = ui_c.upgrade() {
                                        w.set_form_acct_busy(false);
                                        w.set_form_acct_status(err.into());
                                    }
                                });
                            }
                        }
                    }
                    BgCommand::SendMail { draft } => {
                        let acct = bg_store
                            .lock()
                            .unwrap()
                            .list_accounts()
                            .unwrap_or_default()
                            .into_iter()
                            .find(|a| a.id == draft.account_id);
                        let Some(acct) = acct else {
                            let ui_c = bg_ui.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(w) = ui_c.upgrade() {
                                    w.set_compose_busy(false);
                                    w.set_compose_status("找不到发件账号".into());
                                }
                            });
                            continue;
                        };
                        if !acct.enabled {
                            let ui_c = bg_ui.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(w) = ui_c.upgrade() {
                                    w.set_compose_busy(false);
                                    w.set_compose_status(
                                        "演示账号不支持真实发信，请先添加真实邮箱账号".into(),
                                    );
                                }
                            });
                            continue;
                        }
                        let pwd = match CredentialStore::load(&acct.credential_key) {
                            Ok(p) => p,
                            Err(e) => {
                                let ui_c = bg_ui.clone();
                                let err = format!("读取邮箱凭据失败：{e}");
                                let _ = slint::invoke_from_event_loop(move || {
                                    if let Some(w) = ui_c.upgrade() {
                                        w.set_compose_busy(false);
                                        w.set_compose_status(err.into());
                                    }
                                });
                                continue;
                            }
                        };

                        match smtp_send::send_email(&acct, &pwd, &draft).await {
                            Ok(()) => {
                                let ui_c = bg_ui.clone();
                                let _ = slint::invoke_from_event_loop(move || {
                                    if let Some(w) = ui_c.upgrade() {
                                        w.set_compose_busy(false);
                                        w.set_show_compose(false);
                                        w.set_status_text("邮件已发送".into());
                                    }
                                });
                            }
                            Err(e) => {
                                let ui_c = bg_ui.clone();
                                let err = format!("{e}");
                                let _ = slint::invoke_from_event_loop(move || {
                                    if let Some(w) = ui_c.upgrade() {
                                        w.set_compose_busy(false);
                                        w.set_compose_status(err.into());
                                    }
                                });
                            }
                        }
                    }
                    BgCommand::RenderHtml {
                        mail_id,
                        html,
                        allow_remote,
                        width,
                    } => {
                        let res = tokio::task::spawn_blocking(move || {
                            render_html_to_rgba(
                                &html,
                                &RenderOptions {
                                    width,
                                    max_height: 4000,
                                    scale: 1.0,
                                    allow_remote_images: allow_remote,
                                },
                            )
                        })
                        .await;

                        let ui_c = bg_ui.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            let Some(w) = ui_c.upgrade() else {
                                return;
                            };
                            if w.get_selected_mail_id() != mail_id as i32 {
                                return;
                            }
                            w.set_render_in_progress(false);
                            match res {
                                Ok(Ok(rendered)) => {
                                    let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                                        &rendered.rgba,
                                        rendered.width,
                                        rendered.height,
                                    );
                                    w.set_detail_html_image(Image::from_rgba8(buf));
                                    w.set_detail_html_width(rendered.width as f32);
                                    w.set_detail_html_height(rendered.height as f32);
                                    w.set_blocked_images_count(
                                        rendered.blocked_remote_images as i32,
                                    );
                                }
                                _ => {
                                    w.set_show_html_mode(false);
                                    w.set_status_text(
                                        "Blitz 渲染异常，已自动回退纯文本（可点浏览器看原版）"
                                            .into(),
                                    );
                                }
                            }
                        });
                    }
                }
            }
        });
    });

    // 初始化列表并默认选中第一封
    {
        let st = state.lock().unwrap();
        refresh_ui_lists(&ui, &store, &st);
    }
    let first_id = {
        let guard = store.lock().unwrap();
        guard
            .list_messages(None, Some("inbox"), false, InboxCategory::All, "", 1)
            .ok()
            .and_then(|v| v.first().map(|m| m.id))
    };
    if let Some(id) = first_id {
        let mut st = state.lock().unwrap();
        load_mail_detail(&ui, &store, &mut st, &bg_tx, id);
    }

    // 业务回调
    {
        let ui_w = ui_weak.clone();
        let store_c = Arc::clone(&store);
        let state_c = Rc::clone(&state);
        ui.on_select_account(move |aid| {
            if let Some(w) = ui_w.upgrade() {
                let mut st = state_c.lock().unwrap();
                let target = if aid <= 0 { None } else { Some(aid as i64) };
                st.selected_account_id = if st.selected_account_id == target {
                    None
                } else {
                    target
                };
                refresh_ui_lists(&w, &store_c, &st);
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        let store_c = Arc::clone(&store);
        let state_c = Rc::clone(&state);
        ui.on_select_folder(move |role| {
            if let Some(w) = ui_w.upgrade() {
                let mut st = state_c.lock().unwrap();
                st.selected_folder_role = role.to_string();
                refresh_ui_lists(&w, &store_c, &st);
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        let store_c = Arc::clone(&store);
        let state_c = Rc::clone(&state);
        ui.on_select_category(move |idx| {
            if let Some(w) = ui_w.upgrade() {
                let mut st = state_c.lock().unwrap();
                st.active_category = match idx {
                    1 => InboxCategory::Important,
                    2 => InboxCategory::Alert,
                    3 => InboxCategory::Invoice,
                    4 => InboxCategory::Report,
                    _ => InboxCategory::All,
                };
                w.set_active_category(idx);
                refresh_ui_lists(&w, &store_c, &st);
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        let store_c = Arc::clone(&store);
        let state_c = Rc::clone(&state);
        ui.on_search_changed(move |q| {
            if let Some(w) = ui_w.upgrade() {
                let mut st = state_c.lock().unwrap();
                st.search_query = q.to_string();
                refresh_ui_lists(&w, &store_c, &st);
            }
        });
    }

    {
        let tx = bg_tx.clone();
        ui.on_trigger_sync(move || {
            let _ = tx.send(BgCommand::SyncAll);
        });
    }

    {
        let ui_w = ui_weak.clone();
        let store_c = Arc::clone(&store);
        let state_c = Rc::clone(&state);
        let tx = bg_tx.clone();
        ui.on_select_mail(move |id| {
            if let Some(w) = ui_w.upgrade() {
                let mut st = state_c.lock().unwrap();
                load_mail_detail(&w, &store_c, &mut st, &tx, id as i64);
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        let store_c = Arc::clone(&store);
        let state_c = Rc::clone(&state);
        ui.on_toggle_star(move || {
            if let Some(w) = ui_w.upgrade() {
                let st = state_c.lock().unwrap();
                if let Some(id) = st.selected_mail_id {
                    let starred = store_c.lock().unwrap().toggle_star(id).unwrap_or(false);
                    w.set_detail_starred(starred);
                    refresh_ui_lists(&w, &store_c, &st);
                }
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        let state_c = Rc::clone(&state);
        let tx = bg_tx.clone();
        ui.on_toggle_html_mode(move || {
            if let Some(w) = ui_w.upgrade() {
                let mut st = state_c.lock().unwrap();
                st.show_html_mode = !st.show_html_mode;
                w.set_show_html_mode(st.show_html_mode);
                if st.show_html_mode
                    && let Some(mail_id) = st.selected_mail_id
                    && !st.current_html.trim().is_empty()
                {
                    w.set_render_in_progress(true);
                    let _ = tx.send(BgCommand::RenderHtml {
                        mail_id,
                        html: st.current_html.clone(),
                        allow_remote: st.allow_remote_images,
                        width: compute_render_width(&w),
                    });
                }
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        let state_c = Rc::clone(&state);
        let tx = bg_tx.clone();
        ui.on_load_remote_images(move || {
            if let Some(w) = ui_w.upgrade() {
                let mut st = state_c.lock().unwrap();
                st.allow_remote_images = true;
                w.set_allow_remote_images(true);
                if let Some(mail_id) = st.selected_mail_id
                    && !st.current_html.trim().is_empty()
                {
                    w.set_render_in_progress(true);
                    let _ = tx.send(BgCommand::RenderHtml {
                        mail_id,
                        html: st.current_html.clone(),
                        allow_remote: true,
                        width: compute_render_width(&w),
                    });
                }
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        let state_c = Rc::clone(&state);
        ui.on_open_in_browser(move || {
            let st = state_c.lock().unwrap();
            let id = st.selected_mail_id.unwrap_or(0);
            if !st.current_html.trim().is_empty()
                && let Err(e) = open_html_in_browser(&st.current_html, &id.to_string())
                && let Some(w) = ui_w.upgrade()
            {
                w.set_status_text(format!("打开浏览器失败：{e}").into());
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        let store_c = Arc::clone(&store);
        let state_c = Rc::clone(&state);
        ui.on_open_attachment(move |att_id| {
            let st = state_c.lock().unwrap();
            let Some(mail_id) = st.selected_mail_id else {
                return;
            };
            let detail = store_c
                .lock()
                .unwrap()
                .get_message_detail(mail_id)
                .ok()
                .flatten();
            let Some(att) = detail
                .and_then(|d| d.attachments.into_iter().find(|a| a.id == att_id as i64))
            else {
                return;
            };
            if att.local_path.is_empty() {
                if let Some(w) = ui_w.upgrade() {
                    w.set_status_text("演示附件无本地文件，真实邮件下载后可直接打开".into());
                }
                return;
            }
            #[cfg(target_os = "windows")]
            {
                let _ = std::process::Command::new("cmd")
                    .args(["/C", "start", "", &att.local_path])
                    .spawn();
            }
        });
    }

    // 两步品牌化添加账号弹窗回调
    {
        let ui_w = ui_weak.clone();
        ui.on_open_add_account(move || {
            if let Some(w) = ui_w.upgrade() {
                w.set_add_acct_step(0);
                w.set_form_acct_status("".into());
                w.set_form_acct_busy(false);
                w.set_show_add_account(true);
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        ui.on_choose_provider(move |provider_id| {
            let Some(w) = ui_w.upgrade() else {
                return;
            };
            let Some(p) = find_preset(&provider_id) else {
                return;
            };
            w.set_form_provider_id(p.id.into());
            w.set_form_provider_name(p.display_name.into());
            w.set_form_auth_label(p.auth_label.into());
            w.set_form_email_placeholder(p.email_placeholder.into());
            w.set_form_setup_steps(p.setup_steps.into());
            w.set_form_imap_host(p.imap_host.into());
            w.set_form_imap_port(p.imap_port.to_string().into());
            w.set_form_smtp_host(p.smtp_host.into());
            w.set_form_smtp_port(p.smtp_port.to_string().into());
            w.set_form_smtp_starttls(p.smtp_starttls);
            w.set_form_username("".into());
            w.set_form_password("".into());
            w.set_form_acct_status("".into());
            w.set_form_show_advanced(p.is_advanced_default);
            w.set_form_show_proxy_inline(p.default_use_proxy);

            if p.default_use_proxy {
                let detected = detect_system_http_proxy().unwrap_or_default();
                w.set_form_proxy_url(detected.into());
            } else {
                w.set_form_proxy_url("".into());
            }

            w.set_add_acct_step(1);
        });
    }

    {
        let ui_w = ui_weak.clone();
        ui.on_back_to_provider_picker(move || {
            if let Some(w) = ui_w.upgrade() {
                w.set_form_acct_status("".into());
                w.set_add_acct_step(0);
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        ui.on_toggle_advanced_settings(move || {
            if let Some(w) = ui_w.upgrade() {
                w.set_form_show_advanced(!w.get_form_show_advanced());
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        ui.on_toggle_smtp_starttls(move || {
            if let Some(w) = ui_w.upgrade() {
                let next = !w.get_form_smtp_starttls();
                w.set_form_smtp_starttls(next);
                let cur_port = w.get_form_smtp_port().to_string();
                if next && cur_port == "465" {
                    w.set_form_smtp_port("587".into());
                } else if !next && cur_port == "587" {
                    w.set_form_smtp_port("465".into());
                }
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        ui.on_close_add_account(move || {
            if let Some(w) = ui_w.upgrade() {
                w.set_show_add_account(false);
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        let tx = bg_tx.clone();
        ui.on_submit_add_account(move || {
            let Some(w) = ui_w.upgrade() else {
                return;
            };
            let email = w.get_form_email().to_string().trim().to_string();
            let username = w.get_form_username().to_string().trim().to_string();
            let password = w.get_form_password().to_string().replace(' ', "");
            let imap_host = w.get_form_imap_host().to_string().trim().to_string();
            let smtp_host = w.get_form_smtp_host().to_string().trim().to_string();
            if email.is_empty()
                || password.is_empty()
                || imap_host.is_empty()
                || smtp_host.is_empty()
            {
                w.set_form_acct_status("请填写邮箱地址、授权码/密码和 IMAP/SMTP 服务器".into());
                return;
            }
            let imap_port = w.get_form_imap_port().parse::<u16>().unwrap_or(993);
            let smtp_port = w.get_form_smtp_port().parse::<u16>().unwrap_or(465);
            let provider = w.get_form_provider_id().to_string();
            let brand_color = find_preset(&provider)
                .map(|p| p.brand_color.to_string())
                .unwrap_or_else(|| "#0ea5e9".to_string());
            let name = {
                let n = w.get_form_acct_name().to_string();
                if n.trim().is_empty() {
                    email.clone()
                } else {
                    n.trim().to_string()
                }
            };
            let acct = AccountConfig {
                id: 0,
                name,
                credential_key: format!("acct:{email}"),
                email,
                username,
                provider,
                imap_host,
                imap_port,
                imap_starttls: false,
                smtp_host,
                smtp_port,
                smtp_starttls: w.get_form_smtp_starttls(),
                proxy_url: w.get_form_proxy_url().to_string().trim().to_string(),
                color: brand_color,
                enabled: true,
            };
            w.set_form_acct_busy(true);
            w.set_form_acct_status("".into());
            let _ = tx.send(BgCommand::TestAndSaveAccount { acct, password });
        });
    }

    // 写信 / 回复回调
    {
        let ui_w = ui_weak.clone();
        let state_c = Rc::clone(&state);
        ui.on_open_compose(move || {
            if let Some(w) = ui_w.upgrade() {
                state_c.lock().unwrap().compose_attachments.clear();
                w.set_compose_to("".into());
                w.set_compose_cc("".into());
                w.set_compose_subject("".into());
                w.set_compose_body("".into());
                w.set_compose_attachments_summary("无附件".into());
                w.set_compose_status("".into());
                w.set_compose_busy(false);
                w.set_show_compose(true);
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        let state_c = Rc::clone(&state);
        ui.on_open_reply(move || {
            if let Some(w) = ui_w.upgrade() {
                state_c.lock().unwrap().compose_attachments.clear();
                let name = w.get_detail_sender_name().to_string();
                let email = w.get_detail_sender_email().to_string();
                let reply_to = if !email.is_empty() {
                    email
                } else {
                    name.clone()
                };
                let subj = w.get_detail_subject().to_string();
                let reply_subj = if subj.to_lowercase().starts_with("re:") {
                    subj
                } else {
                    format!("Re: {subj}")
                };
                let quoted = format!(
                    "\n\n--- 原始邮件 ({name}) ---\n{}",
                    w.get_detail_text_body()
                );
                w.set_compose_to(reply_to.into());
                w.set_compose_cc("".into());
                w.set_compose_subject(reply_subj.into());
                w.set_compose_body(quoted.into());
                w.set_compose_attachments_summary("无附件".into());
                w.set_compose_status("".into());
                w.set_compose_busy(false);
                w.set_show_compose(true);
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        let state_c = Rc::clone(&state);
        ui.on_add_compose_attachment(move || {
            if let Some(files) = rfd::FileDialog::new().pick_files() {
                let mut st = state_c.lock().unwrap();
                st.compose_attachments.extend(files);
                let names: Vec<String> = st
                    .compose_attachments
                    .iter()
                    .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .collect();
                if let Some(w) = ui_w.upgrade() {
                    let summary = if names.is_empty() {
                        "无附件".to_string()
                    } else {
                        format!("{} 个附件：{}", names.len(), names.join(", "))
                    };
                    w.set_compose_attachments_summary(summary.into());
                }
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        let state_c = Rc::clone(&state);
        ui.on_clear_compose_attachments(move || {
            state_c.lock().unwrap().compose_attachments.clear();
            if let Some(w) = ui_w.upgrade() {
                w.set_compose_attachments_summary("无附件".into());
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        ui.on_close_compose(move || {
            if let Some(w) = ui_w.upgrade() {
                w.set_show_compose(false);
            }
        });
    }

    {
        let ui_w = ui_weak.clone();
        let store_c = Arc::clone(&store);
        let state_c = Rc::clone(&state);
        let tx = bg_tx.clone();
        ui.on_submit_compose(move || {
            let Some(w) = ui_w.upgrade() else {
                return;
            };
            let accounts = store_c.lock().unwrap().list_accounts().unwrap_or_default();
            let idx = w.get_compose_account_index().max(0) as usize;
            let Some(acct) = accounts.get(idx) else {
                w.set_compose_status("请先添加邮箱账号".into());
                return;
            };
            let to = w.get_compose_to().to_string().trim().to_string();
            let subject = w.get_compose_subject().to_string().trim().to_string();
            if to.is_empty() || subject.is_empty() {
                w.set_compose_status("请填写收件人和主题".into());
                return;
            }
            let attachments = state_c.lock().unwrap().compose_attachments.clone();
            let draft = ComposeDraft {
                account_id: acct.id,
                to,
                cc: w.get_compose_cc().to_string(),
                subject,
                body: w.get_compose_body().to_string(),
                attachments,
            };
            w.set_compose_busy(true);
            w.set_compose_status("".into());
            let _ = tx.send(BgCommand::SendMail { draft });
        });
    }

    // Windows 托盘常驻与关窗释放图像缓冲 + 回收内存
    let tray_handle = tray::create_tray().ok();
    {
        let ui_w = ui_weak.clone();
        ui.window().on_close_requested(move || {
            if let Some(w) = ui_w.upgrade() {
                w.set_detail_html_image(Image::default());
            }
            trim_process_working_set();
            CloseRequestResponse::HideWindow
        });
    }

    let tray_timer = Timer::default();
    if let Some(ref th) = tray_handle {
        let show_id = th.show_id.clone();
        let sync_id = th.sync_id.clone();
        let quit_id = th.quit_id.clone();
        let ui_w = ui_weak.clone();
        let state_c = Rc::clone(&state);
        let tx = bg_tx.clone();

        tray_timer.start(TimerMode::Repeated, Duration::from_millis(200), move || {
            while let Some(ev) = tray::poll_menu_event() {
                if ev.id == show_id {
                    if let Some(w) = ui_w.upgrade() {
                        let _ = w.show();
                        let st = state_c.lock().unwrap();
                        if st.show_html_mode
                            && let Some(mail_id) = st.selected_mail_id
                            && !st.current_html.trim().is_empty()
                        {
                            w.set_render_in_progress(true);
                            let _ = tx.send(BgCommand::RenderHtml {
                                mail_id,
                                html: st.current_html.clone(),
                                allow_remote: st.allow_remote_images,
                                width: compute_render_width(&w),
                            });
                        }
                    }
                } else if ev.id == sync_id {
                    let _ = tx.send(BgCommand::SyncAll);
                } else if ev.id == quit_id {
                    let _ = slint::quit_event_loop();
                }
            }
        });
    }

    // 启动稳定后回收初始化临时内存
    let trim_timer = Timer::default();
    trim_timer.start(TimerMode::SingleShot, Duration::from_millis(1500), move || {
        trim_process_working_set();
    });

    // 同步原生窗口圆角、阴影、浅色主题、任务栏图标
    ui.show()?;
    let (icon_rgba, icon_w, icon_h) = tray::envelope_icon_rgba();
    ui.window().with_winit_window(|win| {
        if let Ok(icon) = winit::window::Icon::from_rgba(icon_rgba, icon_w, icon_h) {
            win.set_window_icon(Some(icon));
        }
        win.set_theme(Some(winit::window::Theme::Light));
        #[cfg(target_os = "windows")]
        {
            win.set_undecorated_shadow(true);
            win.set_corner_preference(CornerPreference::Round);
        }
    });

    slint::run_event_loop_until_quit()?;
    Ok(())
}
