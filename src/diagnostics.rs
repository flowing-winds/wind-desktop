//! Builds a human-readable diagnostics report exported from the settings
//! panel: environment, storage paths, settings/data summaries and recent logs.

use std::fs;
use std::path::Path;

use chrono::Local;

use crate::logging;
use crate::storage::AppData;

const RECENT_LOG_LINES: usize = 80;

pub fn build_report(app_data: &AppData, dpi: u32) -> String {
    let settings = &app_data.settings;
    let library = &app_data.library;
    let paths = &app_data.paths;
    let mut out = String::new();
    out.push_str("Wind Desktop 诊断信息\n");
    out.push_str(&format!("生成时间: {}\n", Local::now().format("%Y-%m-%d %H:%M:%S")));
    out.push_str(&format!("程序版本: {}\n", env!("CARGO_PKG_VERSION")));
    out.push_str(&format!("进程 ID: {}\n", std::process::id()));
    out.push_str(&format!("系统: {} {}\n", std::env::consts::OS, std::env::consts::ARCH));
    out.push_str(&format!("DPI: {}\n", dpi));

    out.push_str("\n[路径]\n");
    out.push_str(&format!("配置目录: {}\n", paths.roaming_root.display()));
    out.push_str(&format!("数据目录: {}\n", paths.local_root.display()));
    out.push_str(&format!("资源目录: {}\n", paths.assets_dir.display()));
    out.push_str(&format!("备份目录: {}\n", paths.backups_dir.display()));
    out.push_str(&format!("日志目录: {}\n", paths.logs_dir.display()));

    out.push_str("\n[设置概况]\n");
    out.push_str(&format!("主题: {}\n", settings.theme.mode));
    out.push_str(&format!("背景图片: {}\n", if settings.theme.background_image.is_some() { "已设置" } else { "无" }));
    out.push_str(&format!("时钟: 显示={}, 大小={}px\n", settings.theme.clock.show, settings.theme.clock.size_px()));
    let icon = &settings.theme.icon;
    out.push_str(&format!(
        "图标: 大小={}, 圆角={}, 不透明度={}%, 间距={}, 显示名称={}\n",
        icon.size, icon.radius, (icon.opacity * 100.0).round() as i32, icon.gap, icon.show_name
    ));
    out.push_str(&format!("固定项目数量: {}\n", library.items.iter().filter(|item| item.pinned).count()));
    out.push_str(&format!("全局热键: {}\n", settings.hotkey.label()));

    out.push_str("\n[数据概况]\n");
    out.push_str(&format!("分组数量: {}\n", library.categories.len()));
    out.push_str(&format!("项目数量: {}\n", library.items.len()));
    let urls = library.items.iter().filter(|item| item.kind == "url").count();
    let folders = library.items.iter().filter(|item| item.kind == "folder").count();
    out.push_str(&format!(
        "项目类型: 文件={}, 文件夹={}, 网址={}\n",
        library.items.len().saturating_sub(urls + folders), folders, urls
    ));

    out.push_str("\n[最近日志]\n");
    let log = logging::recent_log_in(&paths.logs_dir, RECENT_LOG_LINES);
    if log.trim().is_empty() {
        out.push_str("(无)\n");
    } else {
        out.push_str(log.trim_end());
        out.push('\n');
    }

    out.push_str("\n[最近崩溃]\n");
    match fs::read_to_string(paths.logs_dir.join("latest-crash.log")) {
        Ok(text) => {
            out.push_str(text.trim_end());
            out.push('\n');
        }
        Err(_) => out.push_str("(无)\n"),
    }
    out
}

pub fn write_report(path: &Path, report: &str) -> Result<(), String> {
    fs::write(path, report).map_err(|error| format!("写入诊断信息失败：{error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Category, Item, Library, Settings};
    use crate::storage::StoragePaths;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn report_summarizes_environment_settings_data_and_files() {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!(
            "wind-desktop-diagnostics-{}-{nonce}", std::process::id()
        ));
        let logs = root.join("logs");
        fs::create_dir_all(&logs).unwrap();
        fs::write(logs.join("latest-crash.log"), "2026-12-15 [PANIC] boom\n").unwrap();
        fs::write(logs.join("wind-desktop.log"), "2026-12-15 [INFO] app: started\n").unwrap();

        let mut paths = StoragePaths::discover().unwrap();
        paths.logs_dir = logs.clone();
        let mut settings = Settings::default();
        settings.theme.mode = "dark".into();
        settings.theme.icon.size = 100;
        settings.theme.clock.set_size_px(73);
        settings.hotkey.modifiers = 6;
        settings.hotkey.key = 0x4b;
        let mut library = Library::default();
        library.categories.push(Category { id: "work".into(), ..Category::default() });
        library.items = vec![
            Item { id: "a".into(), kind: "url".into(), ..Item::default() },
            Item { id: "b".into(), kind: "folder".into(), ..Item::default() },
            Item { id: "c".into(), kind: "file".into(), ..Item::default() },
        ];
        let data = AppData { settings, library, paths };
        let report = build_report(&data, 144);
        assert!(report.contains("Wind Desktop 诊断信息"));
        assert!(report.contains("DPI: 144"));
        assert!(report.contains("主题: dark"));
        assert!(report.contains("时钟: 显示=true, 大小=73px"));
        assert!(report.contains("图标: 大小=100"));
        assert!(report.contains("全局热键: Ctrl + Shift + K"));
        assert!(report.contains("分组数量: 2"));
        assert!(report.contains("项目数量: 3"));
        assert!(report.contains("项目类型: 文件=1, 文件夹=1, 网址=1"));
        assert!(report.contains(&logs.display().to_string()));
        assert!(report.contains("[最近崩溃]"));
        assert!(report.contains("2026-12-15 [PANIC] boom"));
        assert!(report.contains("2026-12-15 [INFO] app: started"));

        let target = root.join("diagnostics.txt");
        write_report(&target, &report).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), report);
        fs::remove_dir_all(root).unwrap();
    }
}
