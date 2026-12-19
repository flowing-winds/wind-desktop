use std::ffi::c_void;
use std::fs;
use std::path::Path;
use std::ptr::null_mut;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::storage::StoragePaths;
use crate::svg_icons;

const MAX_ICON_BYTES: u64 = 4 * 1024 * 1024;
const FAVICONS_PAGE_RENDER_PIXELS: u32 = 256;
const FAVICONS_PAGE_API: &str = "https://favicons.page/color/";
const TWENTY_ICONS_API: &str = "https://twenty-icons.com/";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebIconSource {
    FaviconsPage,
    TwentyIcons,
    Google,
}

impl WebIconSource {
    pub const ALL: [Self; 3] = [Self::FaviconsPage, Self::TwentyIcons, Self::Google];

    pub fn label(self) -> &'static str {
        match self {
            Self::FaviconsPage => "Favicons.page",
            Self::TwentyIcons => "Twenty Icons",
            Self::Google => "Google",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::FaviconsPage => "Favicons.page 开源图标，无需 API Key",
            Self::TwentyIcons => "Twenty Icons 自动获取站点最高 192 px 可用图标",
            Self::Google => "Google 图标在部分网络环境下可能无法访问",
        }
    }

    /// Stable key stored in `search.json` (`icon.source`).
    pub fn key(self) -> &'static str {
        match self {
            Self::FaviconsPage => "faviconsPage",
            Self::TwentyIcons => "twentyIcons",
            Self::Google => "google",
        }
    }

    pub fn from_key(value: &str) -> Option<Self> {
        match value.trim() {
            "faviconsPage" => Some(Self::FaviconsPage),
            "twentyIcons" => Some(Self::TwentyIcons),
            "google" => Some(Self::Google),
            _ => None,
        }
    }
}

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
    source: WebIconSource,
) -> Result<FetchedWebsiteIcon, String> {
    fetch_website_icon_into(paths, &paths.icons_dir, "icons", raw_url, source)
}

/// Same fetch pipeline as [`fetch_website_icon`], but stores the downloaded
/// file in `dest_dir` and reports the reference as `{relative_prefix}/{file}`.
/// The search panel uses this to keep engine icons under `assets/search/icons`.
pub fn fetch_website_icon_into(
    _paths: &StoragePaths,
    dest_dir: &Path,
    relative_prefix: &str,
    raw_url: &str,
    source: WebIconSource,
) -> Result<FetchedWebsiteIcon, String> {
    let url = normalize_site_url(raw_url)?;
    let host = url_host(&url).ok_or_else(|| "无法识别网站域名".to_string())?;
    let favicons_url = format!("{FAVICONS_PAGE_API}{host}");
    let twenty_url = twenty_icons_url(&host);
    let google_url = google_icon_url(&host);
    let site_favicon = site_favicon_url(&url).unwrap_or_default();
    let candidates = match source {
        WebIconSource::FaviconsPage => {
            vec![favicons_url, site_favicon, google_url]
        }
        WebIconSource::TwentyIcons => {
            vec![twenty_url, favicons_url, site_favicon, google_url]
        }
        WebIconSource::Google => {
            vec![google_url, favicons_url, site_favicon]
        }
    };

    fs::create_dir_all(dest_dir)
        .map_err(|error| format!("创建图标目录失败: {error}"))?;
    let mut last_error = "未找到可用的网站图标".to_string();
    for candidate in candidates.into_iter().filter(|value| !value.is_empty()) {
        match download_icon(dest_dir, relative_prefix, &candidate) {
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

fn download_icon(
    dest_dir: &Path,
    relative_prefix: &str,
    url: &str,
) -> Result<String, String> {
    let marker = unique_suffix();
    let temp = dest_dir.join(format!("web-{marker}.tmp"));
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
        let destination = dest_dir.join(&final_name);
        render_svg(&bytes, &destination)?;
        let _ = fs::remove_file(&temp);
        return Ok(format!("{relative_prefix}/{final_name}"));
    }

    let final_name = format!("web-{marker}{suffix}");
    let destination = dest_dir.join(&final_name);
    fs::rename(&temp, &destination).map_err(|error| format!("保存网站图标失败: {error}"))?;
    Ok(format!("{relative_prefix}/{final_name}"))
}

fn render_svg(bytes: &[u8], destination: &Path) -> Result<(), String> {
    svg_icons::render_png(bytes, FAVICONS_PAGE_RENDER_PIXELS, destination)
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
        "https://www.google.com/s2/favicons?domain={}&sz=128",
        percent_encode(host)
    )
}

fn twenty_icons_url(host: &str) -> String {
    format!("{TWENTY_ICONS_API}{host}")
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
    fn icon_source_keys_round_trip() {
        for source in WebIconSource::ALL {
            assert_eq!(WebIconSource::from_key(source.key()), Some(source));
        }
        assert_eq!(WebIconSource::from_key("unknown"), None);
    }

    #[test]
    fn lists_icon_sources_in_dropdown_order() {
        assert_eq!(
            WebIconSource::ALL,
            [WebIconSource::FaviconsPage, WebIconSource::TwentyIcons, WebIconSource::Google]
        );
    }

    #[test]
    fn requests_twenty_icons_highest_available() {
        assert_eq!(twenty_icons_url("airbnb.com"), "https://twenty-icons.com/airbnb.com");
    }

    #[test]
    fn uses_google_default_bucket() {
        assert!(google_icon_url("example.com").ends_with("sz=128"));
    }

    #[test]
    fn renders_favicons_page_svg_to_256_png() {
        let path = std::env::temp_dir().join(format!("wind-favicons-{}.png", unique_suffix()));
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" rx="8" fill="#6366f1"/></svg>"##;
        render_svg(svg, &path).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert!(bytes.starts_with(b"\x89PNG"));
        assert_eq!(u32::from_be_bytes(bytes[16..20].try_into().unwrap()), 256);
        assert_eq!(u32::from_be_bytes(bytes[20..24].try_into().unwrap()), 256);
        let _ = fs::remove_file(path);
    }
}
