use std::ffi::c_void;
use std::fs;
use std::path::Path;
use std::ptr::null_mut;
use std::time::{SystemTime, UNIX_EPOCH};

use resvg::{tiny_skia, usvg};

use crate::storage::StoragePaths;

const MAX_ICON_BYTES: u64 = 4 * 1024 * 1024;
const MAX_WEB_ICON_PIXELS: f32 = 192.0;
// Google only honors fixed buckets; sz=192 falls back to a 16 px icon, while 256 keeps the largest source.
const GOOGLE_ICON_REQUEST_PX: u32 = 256;
const FAVICONS_PAGE_API: &str = "https://favicons.page/color/";

#[link(name = "urlmon")]
extern "system" {
    fn URLDownloadToFileW(
        caller: *mut c_void,
        url: *const u16,
        file_name: *const u16,
        reserved: u32,
        callback: *mut c_void,
    ) -> i32;
}

#[derive(Debug, Clone)]
pub struct FetchedWebsiteIcon {
    pub relative_path: String,
    pub name: String,
    pub color: Option<String>,
}

pub fn fetch_website_icon(
    paths: &StoragePaths,
    raw_url: &str,
    source_is_google: bool,
) -> Result<FetchedWebsiteIcon, String> {
    let url = normalize_site_url(raw_url)?;
    let host = url_host(&url).ok_or_else(|| "无法识别网站域名".to_string())?;
    let favicons_url = format!("{FAVICONS_PAGE_API}{host}");
    let google_url = google_icon_url(&host);
    let candidates = if source_is_google {
        vec![google_url, favicons_url, site_favicon_url(&url).unwrap_or_default()]
    } else {
        vec![favicons_url, site_favicon_url(&url).unwrap_or_default(), google_url]
    };

    let mut last_error = "未找到可用的网站图标".to_string();
    for candidate in candidates.into_iter().filter(|value| !value.is_empty()) {
        match download_icon(paths, &candidate) {
            Ok(relative_path) => {
                return Ok(FetchedWebsiteIcon {
                    relative_path,
                    name: host,
                    color: None,
                });
            }
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

pub fn normalize_site_url(raw_url: &str) -> Result<String, String> {
    let value = raw_url.trim().trim_matches('"').trim();
    if value.is_empty() {
        return Err("请先填写网址".to_string());
    }
    if value.chars().any(char::is_whitespace) {
        return Err("网址中不能包含空格".to_string());
    }
    let normalized = if value.starts_with("http://") || value.starts_with("https://") {
        value.to_string()
    } else {
        format!("https://{value}")
    };
    if url_host(&normalized).is_none() {
        return Err("网址格式不正确".to_string());
    }
    Ok(normalized)
}

fn download_icon(paths: &StoragePaths, url: &str) -> Result<String, String> {
    let marker = unique_suffix();
    let temp = paths.icons_dir.join(format!("web-{marker}.tmp"));
    download_file(url, &temp)?;
    let metadata = fs::metadata(&temp).map_err(|error| format!("读取图标文件失败: {error}"))?;
    if metadata.len() == 0 {
        let _ = fs::remove_file(&temp);
        return Err("下载到的图标为空".to_string());
    }
    if metadata.len() > MAX_ICON_BYTES {
        let _ = fs::remove_file(&temp);
        return Err("图标文件超过 4 MB".to_string());
    }
    let bytes = fs::read(&temp).map_err(|error| format!("读取图标内容失败: {error}"))?;
    let Some(suffix) = icon_suffix(&bytes) else {
        let _ = fs::remove_file(&temp);
        return Err("下载内容不是支持的图片格式".to_string());
    };

    if suffix == ".svg" {
        let final_name = format!("web-{marker}.png");
        let destination = paths.icons_dir.join(&final_name);
        render_svg(&bytes, &destination)?;
        let _ = fs::remove_file(&temp);
        return Ok(format!("icons/{final_name}"));
    }

    let final_name = format!("web-{marker}{suffix}");
    let destination = paths.icons_dir.join(&final_name);
    fs::rename(&temp, &destination).map_err(|error| format!("保存网站图标失败: {error}"))?;
    Ok(format!("icons/{final_name}"))
}

fn render_svg(bytes: &[u8], destination: &Path) -> Result<(), String> {
    let options = usvg::Options::default();
    let tree = usvg::Tree::from_data(bytes, &options)
        .map_err(|error| format!("favicons.page 返回的 SVG 无法解析: {error}"))?;
    let source_width = tree.size().width().max(1.0);
    let source_height = tree.size().height().max(1.0);
    let scale = MAX_WEB_ICON_PIXELS / source_width.max(source_height);
    let width = (source_width * scale).round().max(1.0) as u32;
    let height = (source_height * scale).round().max(1.0) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| "无法创建 SVG 渲染画布".to_string())?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap
        .save_png(destination)
        .map_err(|error| format!("保存 SVG 图标失败: {error}"))
}

fn download_file(url: &str, destination: &Path) -> Result<(), String> {
    let url = wide(url);
    let destination = wide(&destination.to_string_lossy());
    let result = unsafe {
        URLDownloadToFileW(
            null_mut(),
            url.as_ptr(),
            destination.as_ptr(),
            0,
            null_mut(),
        )
    };
    if result < 0 {
        Err(format!("网络下载失败: 0x{result:08X}"))
    } else {
        Ok(())
    }
}

fn icon_suffix(bytes: &[u8]) -> Option<&'static str> {
    let head = bytes.get(..512).unwrap_or(bytes);
    if head.starts_with(b"\x89PNG") {
        Some(".png")
    } else if head.starts_with(b"\xff\xd8") {
        Some(".jpg")
    } else if head.starts_with(b"GIF8") {
        Some(".gif")
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        Some(".webp")
    } else if head.starts_with(b"\x00\x00\x01\x00") {
        Some(".ico")
    } else if head.starts_with(b"BM") {
        Some(".bmp")
    } else if head.starts_with(b"<svg")
        || (head.starts_with(b"<?xml") && head.windows(4).any(|value| value == b"<svg"))
    {
        Some(".svg")
    } else {
        None
    }
}

fn google_icon_url(host: &str) -> String {
    format!(
        "https://www.google.com/s2/favicons?domain={}&sz={}",
        percent_encode(host),
        GOOGLE_ICON_REQUEST_PX
    )
}

fn site_favicon_url(url: &str) -> Option<String> {
    let scheme_end = url.find("://")?;
    let scheme = &url[..scheme_end];
    let rest = &url[scheme_end + 3..];
    let authority = rest.split('/').next().filter(|value| !value.is_empty())?;
    Some(format!("{scheme}://{authority}/favicon.ico"))
}

fn url_host(url: &str) -> Option<String> {
    let rest = url.split_once("://").map(|(_, value)| value)?;
    let authority = rest.split('/').next()?.trim();
    if authority.is_empty() {
        return None;
    }
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let host = if host.starts_with('[') {
        host.split(']').next()?.trim_start_matches('[')
    } else {
        host.split(':').next().unwrap_or(host)
    };
    (!host.is_empty()).then(|| host.to_string())
}

fn percent_encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len() * 3);
    for byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(*byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn unique_suffix() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    format!("{nanos:x}-{}", std::process::id())
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_missing_scheme() {
        assert_eq!(normalize_site_url("example.com").unwrap(), "https://example.com");
    }

    #[test]
    fn extracts_site_favicon() {
        assert_eq!(
            site_favicon_url("https://example.com/path?q=1").as_deref(),
            Some("https://example.com/favicon.ico")
        );
    }

    #[test]
    fn percent_encodes_query_values() {
        assert_eq!(percent_encode("https://example.com/a b"), "https%3A%2F%2Fexample.com%2Fa%20b");
    }

    #[test]
    fn requests_google_largest_supported_bucket() {
        assert!(google_icon_url("example.com").ends_with("sz=256"));
    }

    #[test]
    fn renders_favicons_page_svg_to_192_png() {
        let path = std::env::temp_dir().join(format!("wind-favicons-{}.png", unique_suffix()));
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" rx="8" fill="#6366f1"/></svg>"##;
        render_svg(svg, &path).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert!(bytes.starts_with(b"\x89PNG"));
        assert_eq!(u32::from_be_bytes(bytes[16..20].try_into().unwrap()), 192);
        assert_eq!(u32::from_be_bytes(bytes[20..24].try_into().unwrap()), 192);
        let _ = fs::remove_file(path);
    }
}
