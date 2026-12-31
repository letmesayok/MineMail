use anyhow::Result;
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

pub struct TrayHandle {
    pub _tray: TrayIcon,
    pub show_id: MenuId,
    pub sync_id: MenuId,
    pub quit_id: MenuId,
}

pub fn create_tray() -> Result<TrayHandle> {
    let menu = Menu::new();
    let show_item = MenuItem::new("显示 MineMail", true, None);
    let sync_item = MenuItem::new("立即同步邮件", true, None);
    let quit_item = MenuItem::new("退出", true, None);

    let show_id = show_item.id().clone();
    let sync_id = sync_item.id().clone();
    let quit_id = quit_item.id().clone();

    menu.append(&show_item)?;
    menu.append(&sync_item)?;
    menu.append(&quit_item)?;

    let icon = build_envelope_icon()?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("MineMail · 纯 Rust 桌面邮箱")
        .with_icon(icon)
        .build()?;

    Ok(TrayHandle {
        _tray: tray,
        show_id,
        sync_id,
        quit_id,
    })
}

pub fn poll_menu_event() -> Option<MenuEvent> {
    MenuEvent::receiver().try_recv().ok()
}

pub fn show_new_mail_toast(title: &str, body: &str) {
    #[cfg(target_os = "windows")]
    {
        let _ = winrt_notification::Toast::new(winrt_notification::Toast::POWERSHELL_APP_ID)
            .title(title)
            .text1(body)
            .show();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (title, body);
    }
}

/// 生成 32x32 蓝色信封图标（供系统托盘与主窗口/任务栏共用，无需外部 .ico 文件）
pub fn envelope_icon_rgba() -> (Vec<u8>, u32, u32) {
    let size = 32_usize;
    let mut rgba = vec![0_u8; size * size * 4];

    let set_px = |buf: &mut [u8], x: usize, y: usize, r: u8, g: u8, b: u8, a: u8| {
        if x < size && y < size {
            let idx = (y * size + x) * 4;
            buf[idx] = r;
            buf[idx + 1] = g;
            buf[idx + 2] = b;
            buf[idx + 3] = a;
        }
    };

    // 蓝色圆角底板 (#2563eb)
    for y in 2..30 {
        for x in 2..30 {
            let corner = (x < 6 || x >= 26) && (y < 6 || y >= 26);
            if !corner {
                set_px(&mut rgba, x, y, 37, 99, 235, 255);
            }
        }
    }

    // 白色信封外框
    for x in 7..25 {
        set_px(&mut rgba, x, 10, 255, 255, 255, 255);
        set_px(&mut rgba, x, 11, 255, 255, 255, 255);
        set_px(&mut rgba, x, 21, 255, 255, 255, 255);
        set_px(&mut rgba, x, 22, 255, 255, 255, 255);
    }
    for y in 10..23 {
        set_px(&mut rgba, 7, y, 255, 255, 255, 255);
        set_px(&mut rgba, 8, y, 255, 255, 255, 255);
        set_px(&mut rgba, 23, y, 255, 255, 255, 255);
        set_px(&mut rgba, 24, y, 255, 255, 255, 255);
    }

    // 白色信封折角 V
    for i in 0..9 {
        let y = 11 + (i * 6) / 8;
        set_px(&mut rgba, 8 + i, y, 255, 255, 255, 255);
        set_px(&mut rgba, 8 + i, y + 1, 255, 255, 255, 255);
        set_px(&mut rgba, 23 - i, y, 255, 255, 255, 255);
        set_px(&mut rgba, 23 - i, y + 1, 255, 255, 255, 255);
    }

    (rgba, size as u32, size as u32)
}

fn build_envelope_icon() -> Result<Icon> {
    let (rgba, w, h) = envelope_icon_rgba();
    Icon::from_rgba(rgba, w, h).map_err(Into::into)
}
