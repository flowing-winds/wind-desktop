use std::ptr::null_mut;

use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::search::model::SearchEngine;

/// Percent-encodes a search query for URL templates. Keeps the same unreserved
/// set as Python's `urllib.parse.quote` default (`/` stays unescaped).
pub fn percent_encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len() * 3);
    for byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.' | b'~' | b'/') {
            encoded.push(*byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// Replaces every `%s` in the engine template with the encoded query.
pub fn build_url(template: &str, query: &str) -> String {
    template.replace("%s", &percent_encode(query))
}

/// How the `@` suffix of the input is interpreted when submitting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilterTail {
    /// No `@` in the text: show every engine.
    NoAt,
    /// Text ends with `@` (the alias is still being typed): show every engine.
    EmptyTail,
    /// `@` followed by alias text; lowercase and trimmed.
    Tail(String),
}

pub fn filter_tail(text: &str) -> FilterTail {
    let text = text.trim();
    match text.rfind('@') {
        None => FilterTail::NoAt,
        Some(at) => {
            let tail = text[at + 1..].trim().to_lowercase();
            if tail.is_empty() {
                FilterTail::EmptyTail
            } else {
                FilterTail::Tail(tail)
            }
        }
    }
}

/// True when the tail matches at least one enabled engine's name or filters.
pub fn tail_matches_any(engines: &[SearchEngine], tail_lower: &str) -> bool {
    engines
        .iter()
        .any(|engine| engine.enabled && engine.matches_tail(tail_lower))
}

/// Result of resolving the raw input into a search keyword.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedQuery {
    /// Keyword passed to the URL template; never empty.
    pub query: String,
    /// True when the `@tail` did not match any engine (e.g. an e-mail address),
    /// so the caller should show every engine again.
    pub restore_all: bool,
}

/// Mirrors the legacy `openSelectedEngine` text handling:
/// - no `@`: the whole text is the keyword;
/// - trailing `@`: drop the `@`;
/// - `@tail` matching an engine: strip the suffix;
/// - `@tail` not matching any engine: keep the whole text as the keyword.
pub fn resolve_query(text: &str, engines: &[SearchEngine]) -> Option<ResolvedQuery> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let mut query = text.to_string();
    let mut restore_all = false;
    if let Some(at) = text.rfind('@') {
        if at == text.len() - 1 {
            query = text[..at].trim().to_string();
        } else {
            let tail = text[at + 1..].trim().to_lowercase();
            if tail_matches_any(engines, &tail) {
                query = text[..at].trim().to_string();
            } else {
                restore_all = true;
            }
        }
    }
    let query = query.trim().to_string();
    if query.is_empty() {
        return None;
    }
    Some(ResolvedQuery { query, restore_all })
}

/// Opens a URL with the system default browser.
pub fn open_url(url: &str) -> Result<(), String> {
    let operation = wide("open");
    let target = wide(url);
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            operation.as_ptr(),
            target.as_ptr(),
            null_mut(),
            null_mut(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize <= 32 {
        Err(format!("系统未能打开链接：{url}"))
    } else {
        Ok(())
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::model::default_engines;

    #[test]
    fn percent_encoding_matches_python_quote_defaults() {
        assert_eq!(percent_encode("hello world"), "hello%20world");
        assert_eq!(percent_encode("中文"), "%E4%B8%AD%E6%96%87");
        assert_eq!(percent_encode("a/b-c_d.e~f"), "a/b-c_d.e~f");
        assert_eq!(percent_encode("a+b&c=d"), "a%2Bb%26c%3Dd");
    }

    #[test]
    fn url_template_replaces_every_placeholder() {
        let url = build_url("https://example.com/?q=%s&lang=%s", "风 桌面");
        assert_eq!(url, "https://example.com/?q=%E9%A3%8E%20%E6%A1%8C%E9%9D%A2&lang=%E9%A3%8E%20%E6%A1%8C%E9%9D%A2");
        assert_eq!(build_url("https://example.com/?q=%s", "a"), "https://example.com/?q=a");
    }

    #[test]
    fn filter_tail_distinguishes_missing_empty_and_alias() {
        assert_eq!(filter_tail("plain text"), FilterTail::NoAt);
        assert_eq!(filter_tail("hello @"), FilterTail::EmptyTail);
        assert_eq!(filter_tail("hello @GG "), FilterTail::Tail("gg".into()));
        assert_eq!(filter_tail("@搜索"), FilterTail::Tail("搜索".into()));
    }

    #[test]
    fn resolve_query_handles_alias_email_and_trailing_at() {
        let engines = default_engines();
        let plain = resolve_query("rust async", &engines).unwrap();
        assert_eq!(plain.query, "rust async");
        assert!(!plain.restore_all);

        let alias = resolve_query("rust @gg", &engines).unwrap();
        assert_eq!(alias.query, "rust");
        assert!(!alias.restore_all);

        let chinese_alias = resolve_query("rust @搜索", &engines).unwrap();
        assert_eq!(chinese_alias.query, "rust");

        let email = resolve_query("a@b.com", &engines).unwrap();
        assert_eq!(email.query, "a@b.com");
        assert!(email.restore_all);

        let trailing = resolve_query("rust @", &engines).unwrap();
        assert_eq!(trailing.query, "rust");

        assert_eq!(resolve_query("   ", &engines), None);
        assert_eq!(resolve_query("@gg", &engines), None);
        assert_eq!(resolve_query("@", &engines), None);
    }
}
