use std::path::PathBuf;

use anyhow::{Context, Result};
use anyrender::ImageRenderer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::DocumentConfig;
use blitz_html::HtmlDocument;
use blitz_traits::shell::{ColorScheme, Viewport};

#[derive(Debug, Clone)]
pub struct RenderOptions {
    pub width: u32,
    pub max_height: u32,
    pub scale: f32,
    pub allow_remote_images: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            width: 760,
            max_height: 4000,
            scale: 1.0,
            allow_remote_images: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RenderedEmail {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub blocked_remote_images: usize,
}

/// 移除 `<script>` / `<iframe>` 等危险标签，并在未允许时拦截外链追踪图片。
pub fn sanitize_and_wrap_html(raw_html: &str, allow_remote_images: bool) -> (String, usize) {
    let cleaned = strip_tag_block(raw_html, "script");
    let cleaned = strip_tag_block(&cleaned, "iframe");
    let (cleaned, blocked_count) = if allow_remote_images {
        (cleaned, 0)
    } else {
        neutralize_remote_images(&cleaned)
    };

    let wrapped = format!(
        r#"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
<style>
  html, body {{
    margin: 0;
    padding: 0;
    background-color: #ffffff;
    color: #1f2328;
    font-family: "Microsoft YaHei UI", "Microsoft YaHei", "Segoe UI", sans-serif;
    font-size: 14px;
    line-height: 1.6;
  }}
  body {{
    padding: 16px 20px;
    box-sizing: border-box;
    word-wrap: break-word;
  }}
  a {{
    color: #0969da;
    text-decoration: none;
  }}
  img {{
    max-width: 100%;
    height: auto;
  }}
  table {{
    border-collapse: collapse;
    max-width: 100%;
  }}
  td, th {{
    border: 1px solid #d0d7de;
    padding: 6px 10px;
  }}
  blockquote {{
    margin: 8px 0;
    padding-left: 12px;
    border-left: 3px solid #d0d7de;
    color: #57606a;
  }}
  pre, code {{
    font-family: "Cascadia Mono", Consolas, monospace;
    background-color: #f6f8fa;
  }}
</style>
</head>
<body>
{cleaned}
</body>
</html>"#
    );

    (wrapped, blocked_count)
}

/// 纯 Rust Blitz 离屏光栅化 HTML 邮件为 RGBA8 像素缓冲。
pub fn render_html_to_rgba(raw_html: &str, opts: &RenderOptions) -> Result<RenderedEmail> {
    let width = opts.width.clamp(320, 2400);
    let max_height = opts.max_height.clamp(200, 8192);
    let scale = if opts.scale > 0.5 && opts.scale.is_finite() {
        opts.scale
    } else {
        1.0
    };

    let (wrapped, blocked_remote_images) =
        sanitize_and_wrap_html(raw_html, opts.allow_remote_images);

    let initial_height = 800_u32;
    let config = DocumentConfig {
        viewport: Some(Viewport::new(width, initial_height, scale, ColorScheme::Light)),
        ..Default::default()
    };

    let mut doc = HtmlDocument::from_html(&wrapped, config);
    doc.resolve_at_time_origin();

    let logical_h = doc.root_element().scroll_height().max(
        doc.root_element().final_layout().size.height,
    );
    let content_h = ((logical_h * scale).ceil() as u32 + 24).clamp(200, max_height);

    // 按实际排版高度重新设置视口尺寸后再绘制一次，避免底部内容被裁切
    doc.set_viewport(Viewport::new(width, content_h, scale, ColorScheme::Light));
    doc.resolve_at_frame_time();

    let mut renderer = VelloCpuImageRenderer::new(width, content_h);
    let mut rgba = Vec::with_capacity((width as usize) * (content_h as usize) * 4);
    renderer.render_to_vec(
        |scene| {
            blitz_paint::paint_scene(scene, &mut doc, 1.0, width, content_h, 0, 0);
        },
        &mut rgba,
    );

    // 确保完全透明区域回退为纯白底，避免在 Slint 中发黑
    for px in rgba.chunks_exact_mut(4) {
        if px[3] == 0 {
            px[0] = 255;
            px[1] = 255;
            px[2] = 255;
            px[3] = 255;
        }
    }

    Ok(RenderedEmail {
        width,
        height: content_h,
        rgba,
        blocked_remote_images,
    })
}

/// 导出净化后的安全临时 HTML 并用系统默认浏览器打开。
pub fn open_html_in_browser(raw_html: &str, safe_name: &str) -> Result<PathBuf> {
    let (wrapped, _) = sanitize_and_wrap_html(raw_html, true);
    let dir = std::env::temp_dir().join("MineMail");
    std::fs::create_dir_all(&dir).context("创建临时预览目录失败")?;

    let sanitized_name: String = safe_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let filename = if sanitized_name.is_empty() {
        "preview.html".to_string()
    } else {
        format!("preview_{sanitized_name}.html")
    };
    let path = dir.join(filename);
    std::fs::write(&path, wrapped).context("写入临时预览 HTML 失败")?;

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", &path.to_string_lossy()])
            .spawn()
            .context("调用系统默认浏览器打开失败")?;
    }

    Ok(path)
}

fn strip_tag_block(html: &str, tag_name: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let open_pat = format!("<{tag_name}");
    let close_pat = format!("</{tag_name}>");
    let mut out = String::with_capacity(html.len());
    let mut cursor = 0;

    while let Some(rel_start) = lower[cursor..].find(&open_pat) {
        let start = cursor + rel_start;
        out.push_str(&html[cursor..start]);

        // 确认标签名边界（避免误伤 <scripting> 等）
        let after_name = start + open_pat.len();
        let valid_boundary = html
            .as_bytes()
            .get(after_name)
            .map(|b| matches!(b, b'>' | b' ' | b'\t' | b'\r' | b'\n' | b'/'))
            .unwrap_or(false);
        if !valid_boundary {
            out.push_str(&html[start..after_name]);
            cursor = after_name;
            continue;
        }

        if let Some(rel_end) = lower[after_name..].find(&close_pat) {
            cursor = after_name + rel_end + close_pat.len();
        } else if let Some(rel_gt) = lower[after_name..].find('>') {
            cursor = after_name + rel_gt + 1;
        } else {
            cursor = html.len();
            break;
        }
    }

    if cursor < html.len() {
        out.push_str(&html[cursor..]);
    }
    out
}

fn neutralize_remote_images(html: &str) -> (String, usize) {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut cursor = 0;
    let mut blocked = 0;

    while let Some(rel_start) = lower[cursor..].find("<img") {
        let start = cursor + rel_start;
        out.push_str(&html[cursor..start]);
        let after_tag = start + 4;
        let is_img_tag = html
            .as_bytes()
            .get(after_tag)
            .map(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>'))
            .unwrap_or(false);
        if !is_img_tag {
            out.push_str(&html[start..after_tag]);
            cursor = after_tag;
            continue;
        }

        let Some(rel_end) = html[after_tag..].find('>') else {
            out.push_str(&html[start..]);
            cursor = html.len();
            break;
        };
        let end = after_tag + rel_end + 1;
        let tag = &html[start..end];
        let tag_lower = &lower[start..end];

        if tag_lower.contains("http://") || tag_lower.contains("https://") {
            let neutralized = replace_remote_src(tag, tag_lower);
            if neutralized != tag {
                blocked += 1;
                out.push_str(&neutralized);
            } else {
                out.push_str(tag);
            }
        } else {
            out.push_str(tag);
        }
        cursor = end;
    }

    if cursor < html.len() {
        out.push_str(&html[cursor..]);
    }
    (out, blocked)
}

fn replace_remote_src(tag: &str, tag_lower: &str) -> String {
    let Some(idx) = tag_lower.find("src=") else {
        return tag.to_string();
    };
    let val_start = idx + 4;
    let bytes = tag.as_bytes();
    if val_start >= bytes.len() {
        return tag.to_string();
    }
    let (quote, inner_start) = match bytes[val_start] {
        b'"' => (Some('"'), val_start + 1),
        b'\'' => (Some('\''), val_start + 1),
        _ => (None, val_start),
    };
    let inner_end = match quote {
        Some(q) => tag[inner_start..]
            .find(q)
            .map(|i| inner_start + i)
            .unwrap_or(tag.len()),
        None => tag[inner_start..]
            .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
            .map(|i| inner_start + i)
            .unwrap_or(tag.len()),
    };
    let url = tag[inner_start..inner_end].trim().to_ascii_lowercase();
    if url.starts_with("http://") || url.starts_with("https://") {
        let mut s = String::with_capacity(tag.len());
        s.push_str(&tag[..idx]);
        s.push_str("data-blocked-src=");
        s.push_str(&tag[val_start..]);
        s
    } else {
        tag.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_strips_script_and_blocks_trackers() {
        let raw = r#"<div><script>alert('xss')</script><p>正文</p><img src="https://tracker.test/p.gif" /><img src="data:image/png;base64,AAAA" /></div>"#;
        let (wrapped, blocked) = sanitize_and_wrap_html(raw, false);
        assert!(!wrapped.to_lowercase().contains("<script"));
        assert!(!wrapped.contains("alert('xss')"));
        assert_eq!(blocked, 1);
        assert!(wrapped.contains("data-blocked-src="));
        assert!(wrapped.contains("data:image/png;base64,AAAA"));
    }

    #[test]
    fn test_blitz_renders_chinese_html_email() {
        let raw = r#"
        <div>
          <h1 style="color:#0969da;">阿里云 CPU 告警通知</h1>
          <p>节点 <b>k8s-worker-03</b> 当前 CPU 使用率达到 <b>93.4%</b>，请及时排查慢查询。</p>
          <table>
            <tr><th>服务</th><th>CPU</th><th>内存</th></tr>
            <tr><td>bi-center-backend</td><td>93.4%</td><td>71.2%</td></tr>
          </table>
          <script>window.evil = 1;</script>
        </div>"#;

        let opts = RenderOptions {
            width: 680,
            max_height: 2000,
            scale: 1.0,
            allow_remote_images: false,
        };
        let rendered = render_html_to_rgba(raw, &opts).unwrap();
        assert_eq!(rendered.width, 680);
        assert!(rendered.height >= 200);
        assert_eq!(
            rendered.rgba.len(),
            (rendered.width * rendered.height * 4) as usize
        );

        let non_white_pixels = rendered
            .rgba
            .chunks_exact(4)
            .filter(|px| px[0] < 245 || px[1] < 245 || px[2] < 245)
            .count();
        assert!(
            non_white_pixels > 500,
            "expected Blitz to paint visible Chinese HTML pixels, got {non_white_pixels}"
        );
    }
}
