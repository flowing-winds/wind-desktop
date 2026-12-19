use std::collections::{HashSet, VecDeque};
use std::ptr::null_mut;
use std::sync::{Arc, Mutex};

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, VK_CONTROL, VK_ESCAPE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowTextLengthW, GetWindowTextW, IsWindowVisible, MessageBoxW, PostMessageW, SetWindowPos,
    SetWindowTextW, ShowWindow, SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE,
};

use crate::search::hotkey;
use crate::search::model::{
    unique_engine_id, SearchEngine, SearchHotkey, SearchSettings, MAX_ALIAS_CHARS, MAX_ENGINES,
    MAX_NAME_CHARS,
};
use crate::search::settings::layout::{
    self, ButtonId, SliderId, Target, FIT_KEYS, SIZE_MODE_KEYS,
};
use crate::search::settings::model::{FieldId, SettingsState};
use crate::search::settings::{close_window, FetchResult, WM_APP_ICON_FETCHED};
use crate::search::{store, window, SearchModule};
use crate::storage::StoragePaths;
use crate::ui;
use crate::web_icons::WebIconSource;

const IDYES: i32 = 6;
const MB_YESNO_ICONQUESTION: u32 = 0x0000_0004 | 0x0000_0020;

fn rect_contains(rect: RECT, x: i32, y: i32) -> bool {
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}

fn read_text(hwnd: HWND) -> String {
    unsafe {
        if hwnd.is_null() {
            return String::new();
        }
        let length = GetWindowTextLengthW(hwnd).max(0) as usize;
        let mut buffer = vec![0u16; length + 1];
        let copied = GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32).max(0) as usize;
        String::from_utf16_lossy(&buffer[..copied.min(length)])
    }
}

fn confirm(hwnd: HWND, title: &str, message: &str) -> bool {
    unsafe {
        let title = ui::wide(title);
        let message = ui::wide(message);
        MessageBoxW(hwnd, message.as_ptr(), title.as_ptr(), MB_YESNO_ICONQUESTION) == IDYES
    }
}

fn refresh_wallpaper_state(state: &mut SettingsState, paths: &StoragePaths) {
    state.wallpapers = store::list_wallpapers(paths);
    state.wallpaper_dims = state
        .draft
        .wallpaper
        .image
        .as_deref()
        .and_then(|reference| store::image_dimensions(&store::resolve_asset(paths, reference)));
}

fn refresh_wallpaper_dims(state: &mut SettingsState) {
    state.wallpaper_dims = state
        .draft
        .wallpaper
        .image
        .as_deref()
        .map(|reference| state.assets_dir.join(reference))
        .and_then(|path| store::image_dimensions(&path));
}

fn scroll_to_bottom(state: &mut SettingsState) {
    let layout = layout::compute(state.client_w, state.client_h, state.scale);
    let page = layout::build_page(state, &layout);
    state.scroll = page.max_scroll;
}

fn clamp_scroll(state: &mut SettingsState) {
    let layout = layout::compute(state.client_w, state.client_h, state.scale);
    let page = layout::build_page(state, &layout);
    state.scroll = state.scroll.clamp(0, page.max_scroll);
}

fn apply_slider(state: &mut SettingsState, id: SliderId, track: RECT, x: i32) {
    let fraction = ((x - track.left) as f32 / (track.right - track.left).max(1) as f32)
        .clamp(0.0, 1.0);
    match id {
        SliderId::CornerRadius => {
            state.draft.panel.corner_radius = (fraction * 48.0).round() as i32;
        }
        SliderId::Dim => {
            state.draft.panel.dim = (fraction * 80.0).round() as i32;
        }
        SliderId::IconSize => {
            state.draft.icon.size = 24 + (fraction * 40.0).round() as i32;
        }
        SliderId::IconRadius => {
            state.draft.icon.radius = (fraction * 32.0).round() as i32;
        }
    }
}

pub fn sync_edits(module: &mut SearchModule) {
    let Some(state) = module.settings_state.as_mut() else {
        return;
    };
    let layout = layout::compute(state.client_w, state.client_h, state.scale);
    let page = layout::build_page(state, &layout);
    if state.edits_dirty {
        let texts: [String; 6] = {
            let engine = state.selected_engine();
            [
                engine.map(|value| value.name.clone()).unwrap_or_default(),
                engine.map(|value| value.url.clone()).unwrap_or_default(),
                engine.map(|value| value.filters.clone()).unwrap_or_default(),
                state.draft.panel.width.to_string(),
                state.draft.panel.height.to_string(),
                state.engine_search.clone(),
            ]
        };
        state.syncing = true;
        unsafe {
            for field in FieldId::ALL {
                SetWindowTextW(state.edits[field.index()], ui::wide(&texts[field.index()]).as_ptr());
            }
        }
        state.syncing = false;
        state.edits_dirty = false;
    }
    let mut placed = [false; 6];
    for (field, rect, visible) in &page.fields {
        let index = field.index();
        let edit = state.edits[index];
        if edit.is_null() {
            continue;
        }
        if *visible {
            placed[index] = true;
            let width = (rect.right - rect.left).max(10);
            let height = (rect.bottom - rect.top).max(10);
            unsafe {
                if IsWindowVisible(edit) == 0 {
                    ShowWindow(edit, SW_SHOWNOACTIVATE);
                }
                SetWindowPos(
                    edit,
                    null_mut(),
                    rect.left,
                    rect.top,
                    width,
                    height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    }
    for (index, edit) in state.edits.iter().enumerate() {
        if !placed[index] && !edit.is_null() {
            unsafe {
                if IsWindowVisible(*edit) != 0 {
                    ShowWindow(*edit, SW_HIDE);
                }
            }
        }
    }
}

pub fn on_click(module: &mut SearchModule, x: i32, y: i32, _wparam: usize) {
    let target = {
        let Some(state) = module.settings_state.as_mut() else {
            return;
        };
        let layout = layout::compute(state.client_w, state.client_h, state.scale);
        let page = layout::build_page(state, &layout);
        let target = if state.page != layout::PAGE_COUNT - 1 && rect_contains(layout.reset_button, x, y) {
            Some(Target::Button(ButtonId::ResetPage))
        } else if rect_contains(layout.cancel, x, y) {
            Some(Target::Button(ButtonId::Cancel))
        } else if rect_contains(layout.save, x, y) {
            Some(Target::Button(ButtonId::Save))
        } else if let Some(index) = layout.nav.iter().position(|rect| rect_contains(*rect, x, y)) {
            Some(Target::Page(index))
        } else if let Some((hit, _)) = page.hits.iter().find(|(_, rect)| rect_contains(*rect, x, y)) {
            Some(*hit)
        } else {
            None
        };
        if let Some(target) = target {
            Some(target)
        } else if let Some((field, _, visible)) = page
            .fields
            .iter()
            .find(|(_, rect, visible)| *visible && rect_contains(*rect, x, y))
        {
            state.focus = Some(Target::Field(*field));
            let edit = state.edits[field.index()];
            if !edit.is_null() {
                unsafe { SetFocus(edit) };
            }
            return;
        } else {
            None
        }
    };
    let Some(target) = target else {
        if let Some(state) = module.settings_state.as_mut() {
            state.focus = None;
            state.capturing = false;
        }
        invalidate(module);
        return;
    };
    apply_target(module, target, x, y);
}

fn apply_target(module: &mut SearchModule, target: Target, click_x: i32, _click_y: i32) {
    if let Target::DeleteWallpaper(index) = target {
        let paths = module.paths.clone();
        let Some(state) = module.settings_state.as_mut() else {
            return;
        };
        state.capturing = false;
        state.focus = None;
        let Some(reference) = state.wallpapers.get(index).cloned() else {
            return;
        };
        let file_name = reference
            .rsplit('/')
            .next()
            .unwrap_or(&reference)
            .to_string();
        let message = format!("删除壁纸“{file_name}”？\n图片文件会从壁纸库中移除。");
        if !confirm(state.hwnd, "删除壁纸", &message) {
            return;
        }
        // Release the GDI+ thumbnail first: Windows keeps the file locked
        // while a Bitmap created from it is alive.
        state.thumbs.remove(&reference);
        match store::delete_wallpaper(&reference, &paths) {
            Ok(()) => {
                if state.draft.wallpaper.image.as_deref() == Some(reference.as_str()) {
                    state.draft.wallpaper.image = None;
                    refresh_wallpaper_dims(state);
                }
                refresh_wallpaper_state(state, &paths);
                state.clear_message();
                state.set_message("已删除壁纸，保存后生效。", false);
                clamp_scroll(state);
            }
            Err(error) => state.set_message(error, true),
        }
        invalidate(module);
        sync_edits(module);
        return;
    }
    if let Target::Button(id) = target {
        match id {
            ButtonId::Cancel => {
                close_window(module);
                return;
            }
            ButtonId::Save => {
                save_and_close(module);
                return;
            }
            other => {
                if let Some(state) = module.settings_state.as_mut() {
                    state.focus = Some(target);
                    state.capturing = false;
                }
                handle_button(module, other);
                invalidate(module);
                sync_edits(module);
                return;
            }
        }
    }
    let mut layout_changed = false;
    let mut capture_track: Option<RECT> = None;
    {
        let Some(state) = module.settings_state.as_mut() else {
            return;
        };
        state.focus = Some(target);
        state.capturing = false;
        match target {
            Target::Page(index) => {
                if index < layout::PAGE_COUNT {
                    state.page = index;
                    state.scroll = 0;
                    state.hover = None;
                    state.edits_dirty = true;
                    state.clear_message();
                    layout_changed = true;
                }
            }
            Target::Toggle(_) => {
                state.draft.auto_copy_selection = !state.draft.auto_copy_selection;
                state.clear_message();
            }
            Target::Segment(segment, index) => {
                state.clear_message();
                match segment {
                    layout::SegmentId::Fit => {
                        if let Some(key) = FIT_KEYS.get(index) {
                            state.draft.wallpaper.fit = (*key).to_string();
                        }
                    }
                    layout::SegmentId::SizeMode => {
                        if let Some(key) = SIZE_MODE_KEYS.get(index) {
                            state.draft.panel.size_mode = (*key).to_string();
                            state.edits_dirty = true;
                            layout_changed = true;
                        }
                    }
                    layout::SegmentId::IconSource => {
                        if let Some(source) = WebIconSource::ALL.get(index) {
                            state.draft.icon.source = source.key().to_string();
                        }
                    }
                }
            }
            Target::Slider(id) => {
                state.clear_message();
                let page_layout = layout::compute(state.client_w, state.client_h, state.scale);
                let page = layout::build_page(state, &page_layout);
                if let Some((_, track)) = page.hits.iter().find(|(hit, _)| *hit == target) {
                    state.drag = Some((target, *track));
                    apply_slider(state, id, *track, click_x);
                    capture_track = Some(*track);
                }
            }
            Target::Button(_) => {}
            Target::DeleteWallpaper(_) => {}
            Target::EngineRow(index) => {
                if index < state.draft.engines.len() {
                    state.selected_engine = Some(index);
                    state.edits_dirty = true;
                    state.clear_message();
                    layout_changed = true;
                }
            }
            Target::WallpaperThumb(index) => {
                if let Some(reference) = state.wallpapers.get(index).cloned() {
                    state.draft.wallpaper.image = Some(reference);
                    refresh_wallpaper_dims(state);
                    state.clear_message();
                }
            }
            Target::Field(field) => {
                let edit = state.edits[field.index()];
                if !edit.is_null() {
                    unsafe { SetFocus(edit) };
                }
            }
        }
    }
    if capture_track.is_some() {
        let hwnd = module.settings_hwnd;
        if !hwnd.is_null() {
            unsafe {
                SetCapture(hwnd);
            }
        }
    }
    if layout_changed {
        if let Some(state) = module.settings_state.as_mut() {
            clamp_scroll(state);
        }
    }
    invalidate(module);
    sync_edits(module);
}

pub fn on_mouse_move(module: &mut SearchModule, x: i32, y: i32) {
    let Some(state) = module.settings_state.as_mut() else {
        return;
    };
    if let Some((target, track)) = state.drag {
        if let Target::Slider(id) = target {
            apply_slider(state, id, track, x);
            invalidate(module);
        }
        return;
    }
    let layout = layout::compute(state.client_w, state.client_h, state.scale);
    let page = layout::build_page(state, &layout);
    let hover = if state.page != layout::PAGE_COUNT - 1 && rect_contains(layout.reset_button, x, y) {
        Some(Target::Button(ButtonId::ResetPage))
    } else if rect_contains(layout.cancel, x, y) {
        Some(Target::Button(ButtonId::Cancel))
    } else if rect_contains(layout.save, x, y) {
        Some(Target::Button(ButtonId::Save))
    } else if let Some(index) = layout.nav.iter().position(|rect| rect_contains(*rect, x, y)) {
        Some(Target::Page(index))
    } else {
        page.hits
            .iter()
            .find(|(_, rect)| rect_contains(*rect, x, y))
            .map(|(target, _)| *target)
    };
    if state.hover != hover {
        state.hover = hover;
        invalidate(module);
    }
}

pub fn on_mouse_up(module: &mut SearchModule) {
    if let Some(state) = module.settings_state.as_mut() {
        state.drag = None;
    }
    unsafe {
        ReleaseCapture();
    }
    invalidate(module);
}

pub fn on_wheel(module: &mut SearchModule, delta: i32) {
    let steps = delta / 120;
    if steps == 0 {
        return;
    }
    let changed = {
        let Some(state) = module.settings_state.as_mut() else {
            return;
        };
        let layout = layout::compute(state.client_w, state.client_h, state.scale);
        let page = layout::build_page(state, &layout);
        let step = layout.px(48);
        let next = (state.scroll - steps * step).clamp(0, page.max_scroll);
        if next == state.scroll {
            false
        } else {
            state.scroll = next;
            state.hover = None;
            true
        }
    };
    if changed {
        invalidate(module);
        sync_edits(module);
    }
}

pub fn on_key(module: &mut SearchModule, vk: u16) {
    let mut handled = false;
    let close = {
        let Some(state) = module.settings_state.as_mut() else {
            return;
        };
        if state.capturing {
            handled = true;
            if vk == VK_ESCAPE {
                state.capturing = false;
                state.clear_message();
            } else if matches!(vk, 0x10..=0x12 | 0xA0..=0xA5) {
                // Pure modifier keys wait for the actual key.
            } else {
                let modifiers = (if unsafe { GetKeyState(0x12) } < 0 { 1 } else { 0 })
                    | (if unsafe { GetKeyState(VK_CONTROL as i32) } < 0 { 2 } else { 0 })
                    | (if unsafe { GetKeyState(0x10) } < 0 { 4 } else { 0 });
                if SearchHotkey::valid(modifiers, vk as u32) {
                    state.draft.hotkey.modifiers = modifiers;
                    state.draft.hotkey.key = vk as u32;
                    state.capturing = false;
                    state.clear_message();
                } else {
                    state.set_message("请按 Ctrl 或 Alt，加字母、数字、F1–F11 或符号键。", true);
                }
            }
            false
        } else if vk == VK_ESCAPE {
            true
        } else {
            false
        }
    };
    if handled {
        invalidate(module);
    }
    if close {
        close_window(module);
    }
}

pub fn on_edit_changed(module: &mut SearchModule, field: FieldId) {
    let Some(state) = module.settings_state.as_mut() else {
        return;
    };
    if state.syncing {
        return;
    }
    let edit = state.edits[field.index()];
    let value = read_text(edit);
    state.clear_message();
    match field {
        FieldId::EngineName => {
            if let Some(engine) = state.selected_engine_mut() {
                engine.name = value;
            }
        }
        FieldId::EngineUrl => {
            if let Some(engine) = state.selected_engine_mut() {
                engine.url = value;
            }
        }
        FieldId::EngineFilters => {
            if let Some(engine) = state.selected_engine_mut() {
                engine.filters = value;
            }
        }
        FieldId::PanelWidth => {
            if let Ok(parsed) = value.trim().parse::<i32>() {
                state.draft.panel.width = parsed.clamp(480, 1600);
            }
        }
        FieldId::PanelHeight => {
            if let Ok(parsed) = value.trim().parse::<i32>() {
                state.draft.panel.height = parsed.clamp(320, 1200);
            }
        }
        FieldId::EngineSearch => {
            state.engine_search = value;
            state.scroll = 0;
            state.hover = None;
        }
    }
    invalidate(module);
}

pub fn on_edit_done(module: &mut SearchModule) {
    let hwnd = module.settings_hwnd;
    if !hwnd.is_null() {
        unsafe { SetFocus(hwnd) };
    }
    invalidate(module);
}

pub fn on_icon_fetched(module: &mut SearchModule) {
    let Some(state) = module.settings_state.as_mut() else {
        return;
    };
    let hwnd = state.hwnd;
    // Results live in a shared queue instead of a pointer smuggled through
    // the posted message. Draining here frees every entry, including stale
    // generations and anything whose notification was delivered late.
    let results: Vec<FetchResult> = match state.fetch_queue.lock() {
        Ok(mut queue) => queue.drain(..).collect(),
        Err(_) => return,
    };
    let mut changed = false;
    for result in results {
        if state.fetch_generation != result.generation {
            continue;
        }
        if result.done {
            state.fetch_busy = None;
            if !state.message_error {
                state.set_message("图标补全完成，保存后生效。", false);
            }
            changed = true;
            continue;
        }
        if state.fetch_busy.as_deref() != Some("batch") {
            state.fetch_busy = None;
        }
        let mut error_message: Option<String> = None;
        if let Some(engine) = state
            .draft
            .engines
            .iter_mut()
            .find(|engine| engine.id == result.engine_id)
        {
            match &result.result {
                Ok(reference) => engine.icon = Some(reference.clone()),
                Err(error) => error_message = Some(format!("获取图标失败：{error}")),
            }
        }
        if let Some(message) = error_message {
            state.set_message(message, true);
        } else {
            state.clear_message();
        }
        changed = true;
    }
    if changed {
        unsafe { InvalidateRect(hwnd, null_mut(), 0) };
    }
}

fn invalidate(module: &mut SearchModule) {
    let hwnd = module.settings_hwnd;
    if !hwnd.is_null() {
        unsafe { InvalidateRect(hwnd, null_mut(), 0) };
    }
}

fn handle_button(module: &mut SearchModule, id: ButtonId) {
    let SearchModule { settings_state, paths, .. } = module;
    let Some(state) = settings_state.as_mut() else {
        return;
    };
    match id {
        ButtonId::PickWallpaper => {
            let picked = unsafe {
                crate::pick_file(
                    state.hwnd,
                    "选择壁纸",
                    "图片 (*.png;*.jpg;*.jpeg;*.bmp;*.webp)\0*.png;*.jpg;*.jpeg;*.bmp;*.webp",
                )
            };
            if let Some(path) = picked {
                match store::import_search_wallpaper(std::path::Path::new(&path), paths) {
                    Ok(reference) => {
                        state.draft.wallpaper.image = Some(reference);
                        refresh_wallpaper_state(state, paths);
                        state.set_message("已更换壁纸，保存后生效。", false);
                    }
                    Err(error) => state.set_message(error, true),
                }
            }
        }
        ButtonId::ClearWallpaper => {
            state.draft.wallpaper.image = None;
            refresh_wallpaper_state(state, paths);
            state.set_message("已清除壁纸，保存后生效。", false);
        }
        ButtonId::NewEngine => {
            if state.draft.engines.len() >= MAX_ENGINES {
                state.set_message(format!("搜索引擎最多 {MAX_ENGINES} 个。"), true);
            } else {
                let existing: HashSet<String> = state
                    .draft
                    .engines
                    .iter()
                    .map(|engine| engine.id.clone())
                    .collect();
                let id = unique_engine_id("engine", &existing);
                state.draft.engines.push(SearchEngine {
                    id,
                    name: "新引擎".to_string(),
                    url: "https://example.com/search?q=%s".to_string(),
                    filters: String::new(),
                    icon: None,
                    enabled: true,
                    ..SearchEngine::default()
                });
                state.engine_search.clear();
                state.selected_engine = Some(state.draft.engines.len() - 1);
                state.edits_dirty = true;
                state.clear_message();
                scroll_to_bottom(state);
            }
        }
        ButtonId::ResetEngines => {
            if confirm(
                state.hwnd,
                "恢复默认引擎",
                "恢复默认的 24 个搜索引擎？当前列表会被替换，保存设置后生效。",
            ) {
                state.draft.engines = crate::search::model::default_engines();
                state.engine_search.clear();
                state.selected_engine = Some(0);
                state.edits_dirty = true;
                state.clear_message();
                clamp_scroll(state);
            }
        }
        ButtonId::ImportLegacy => {
            let picked = unsafe {
                crate::pick_file(state.hwnd, "选择旧版 search-engine.json", "JSON 文件 (*.json)\0*.json")
            };
            if let Some(path) = picked {
                match store::import_legacy_engines(std::path::Path::new(&path), paths) {
                    Ok(imported) => {
                        if imported.engines.is_empty() {
                            state.set_message("没有从该文件里读到可用的搜索引擎。", true);
                        } else {
                            let skipped = if imported.skipped.is_empty() {
                                String::new()
                            } else {
                                format!("\n跳过 {} 条：{}", imported.skipped.len(), imported.skipped.join("；"))
                            };
                            let message = format!(
                                "导入 {} 个引擎（含 {} 个图标），替换当前列表？{}",
                                imported.engines.len(),
                                imported.imported_icons,
                                skipped
                            );
                            if confirm(state.hwnd, "导入旧版配置", &message) {
                                state.draft.engines = imported.engines;
                                state.engine_search.clear();
                                state.selected_engine = Some(0);
                                state.edits_dirty = true;
                                state.clear_message();
                                clamp_scroll(state);
                            }
                        }
                    }
                    Err(error) => state.set_message(error, true),
                }
            }
        }
        ButtonId::MoveEngineUp | ButtonId::MoveEngineDown => {
            if let Some(index) = state.selected_engine {
                let target = if id == ButtonId::MoveEngineUp {
                    index.checked_sub(1)
                } else if index + 1 < state.draft.engines.len() {
                    Some(index + 1)
                } else {
                    None
                };
                if let Some(target) = target {
                    state.draft.engines.swap(index, target);
                    state.selected_engine = Some(target);
                    state.clear_message();
                }
            }
        }
        ButtonId::ToggleEngineEnabled => {
            if let Some(engine) = state.selected_engine_mut() {
                engine.enabled = !engine.enabled;
                state.clear_message();
            }
        }
        ButtonId::DeleteEngine => {
            if let Some(index) = state.selected_engine {
                let name = state
                    .draft
                    .engines
                    .get(index)
                    .map(|engine| engine.name.clone())
                    .unwrap_or_default();
                if confirm(
                    state.hwnd,
                    "删除搜索引擎",
                    &format!("删除搜索引擎“{name}”？保存设置后生效。"),
                ) {
                    state.draft.engines.remove(index);
                    state.selected_engine = if state.draft.engines.is_empty() {
                        None
                    } else {
                        Some(index.min(state.draft.engines.len() - 1))
                    };
                    state.edits_dirty = true;
                    state.clear_message();
                    clamp_scroll(state);
                }
            }
        }
        ButtonId::FetchIcon => {
            let selected = state
                .selected_engine()
                .map(|engine| (engine.id.clone(), engine.site_url()));
            let Some((engine_id, site)) = selected else {
                state.set_message("先选择一个引擎。", true);
                return;
            };
            let Some(site) = site else {
                state.set_message("无法从搜索 URL 识别站点，请检查 URL。", true);
                return;
            };
            let source = state.draft.icon.source();
            let generation = state.fetch_generation + 1;
            state.fetch_generation = generation;
            state.fetch_busy = Some(engine_id.clone());
            state.set_message("正在获取图标…", false);
            let hwnd_value = state.hwnd as usize;
            let paths_clone = paths.clone();
            let dest_dir = paths.search_icons_dir.clone();
            let queue = state.fetch_queue.clone();
            std::thread::spawn(move || {
                let hr = unsafe { CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED as u32) };
                let result = crate::web_icons::fetch_website_icon_into(
                    &paths_clone,
                    &dest_dir,
                    "search/icons",
                    &site,
                    source,
                )
                .map(|icon| icon.relative_path);
                if hr >= 0 {
                    unsafe { CoUninitialize() };
                }
                post_fetch_result(
                    &queue,
                    hwnd_value as HWND,
                    FetchResult { generation, engine_id, result, done: false },
                );
            });
        }
        ButtonId::PickIcon => {
            let picked = unsafe {
                crate::pick_file(
                    state.hwnd,
                    "选择图标",
                    "图标 (*.svg;*.png;*.ico;*.jpg;*.jpeg;*.bmp;*.gif;*.webp)\0*.svg;*.png;*.ico;*.jpg;*.jpeg;*.bmp;*.gif;*.webp",
                )
            };
            if let Some(path) = picked {
                match store::import_search_icon(std::path::Path::new(&path), paths) {
                    Ok(reference) => {
                        if let Some(engine) = state.selected_engine_mut() {
                            engine.icon = Some(reference);
                        }
                        state.clear_message();
                    }
                    Err(error) => state.set_message(error, true),
                }
            }
        }
        ButtonId::ClearIcon => {
            if let Some(engine) = state.selected_engine_mut() {
                engine.icon = None;
            }
            state.clear_message();
        }
        ButtonId::FillMissingIcons => {
            let pending: Vec<(String, String)> = state
                .draft
                .engines
                .iter()
                .filter(|engine| engine.enabled && engine.icon.is_none())
                .filter_map(|engine| engine.site_url().map(|site| (engine.id.clone(), site)))
                .collect();
            if pending.is_empty() {
                state.set_message("所有启用引擎都已有图标。", false);
                return;
            }
            let source = state.draft.icon.source();
            let generation = state.fetch_generation + 1;
            state.fetch_generation = generation;
            state.fetch_busy = Some("batch".to_string());
            state.set_message("正在补全缺失图标…", false);
            let hwnd_value = state.hwnd as usize;
            let paths_clone = paths.clone();
            let dest_dir = paths.search_icons_dir.clone();
            let queue = state.fetch_queue.clone();
            std::thread::spawn(move || {
                let hr = unsafe { CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED as u32) };
                let hwnd = hwnd_value as HWND;
                let total = pending.len();
                for (index, (engine_id, site)) in pending.iter().enumerate() {
                    let result = crate::web_icons::fetch_website_icon_into(
                        &paths_clone,
                        &dest_dir,
                        "search/icons",
                        site,
                        source,
                    )
                    .map(|icon| icon.relative_path);
                    post_fetch_result(
                        &queue,
                        hwnd,
                        FetchResult { generation, engine_id: engine_id.clone(), result, done: false },
                    );
                    if index + 1 == total {
                        post_fetch_result(
                            &queue,
                            hwnd,
                            FetchResult {
                                generation,
                                engine_id: String::new(),
                                result: Ok(String::new()),
                                done: true,
                            },
                        );
                    }
                }
                if hr >= 0 {
                    unsafe { CoUninitialize() };
                }
            });
        }
        ButtonId::CaptureHotkey => {
            state.capturing = !state.capturing;
            state.clear_message();
        }
        ButtonId::OpenDataDir => {
            let _ = std::process::Command::new("explorer").arg(&paths.local_root).spawn();
            state.clear_message();
        }
        ButtonId::ExportConfig => {
            let picked = unsafe {
                crate::pick_save_file(
                    state.hwnd,
                    "WindDesktop-search-settings.json",
                    "JSON 文件 (*.json)\0*.json\0\0",
                    "导出搜索面板配置",
                    "json",
                )
            };
            if let Some(path) = picked {
                let mut snapshot = state.draft.clone();
                snapshot.normalize();
                match serde_json::to_string_pretty(&snapshot)
                    .map_err(|error| format!("生成配置失败：{error}"))
                    .and_then(|text| {
                        std::fs::write(&path, text).map_err(|error| format!("写入文件失败：{error}"))
                    }) {
                    Ok(()) => {
                        state.clear_message();
                        state.set_message("配置文件已导出。", false);
                    }
                    Err(error) => state.set_message(error, true),
                }
            }
        }
        ButtonId::ResetPage => {
            let page = state.page;
            if page == 4 {
                return;
            }
            if confirm(state.hwnd, "恢复默认", "恢复当前页面的默认设置？保存设置后生效。") {
                match page {
                    0 => {
                        state.draft.wallpaper.image = None;
                        state.draft.wallpaper.fit = "cover".to_string();
                        state.draft.panel.corner_radius = 10;
                        state.draft.panel.dim = 0;
                        state.draft.panel.size_mode = "wallpaper".to_string();
                        state.draft.panel.width = 1096;
                        state.draft.panel.height = 728;
                        refresh_wallpaper_state(state, paths);
                    }
                    1 => {
                        state.draft.engines = crate::search::model::default_engines();
                        state.engine_search.clear();
                        state.selected_engine = Some(0);
                    }
                    2 => {
                        state.draft.icon.size = 40;
                        state.draft.icon.radius = 8;
                    }
                    3 => {
                        state.draft.hotkey = SearchHotkey::default();
                        state.draft.auto_copy_selection = true;
                        state.capturing = false;
                    }
                    _ => {}
                }
                state.scroll = 0;
                state.edits_dirty = true;
                state.clear_message();
                state.set_message("当前页面已恢复默认，保存后生效。", false);
                clamp_scroll(state);
            }
        }
        ButtonId::ResetAll => {
            if confirm(
                state.hwnd,
                "恢复默认设置",
                "恢复搜索面板的默认设置？\n壁纸、搜索引擎、图标与快捷键都会重置，保存设置后生效。",
            ) {
                let extra = state.draft.extra.clone();
                let mut fresh = SearchSettings::default();
                fresh.extra = extra;
                state.draft = fresh;
                state.engine_search.clear();
                state.selected_engine = Some(0);
                state.scroll = 0;
                state.capturing = false;
                state.edits_dirty = true;
                state.clear_message();
                state.set_message("已恢复默认设置，保存后生效。", false);
                refresh_wallpaper_state(state, paths);
            }
        }
        ButtonId::Cancel | ButtonId::Save => {}
    }
}

fn post_fetch_result(
    queue: &Arc<Mutex<VecDeque<FetchResult>>>,
    hwnd: HWND,
    result: FetchResult,
) {
    match queue.lock() {
        Ok(mut pending) => pending.push_back(result),
        Err(_) => return,
    }
    // The message is only a wake-up hint; it carries no heap pointer, so a
    // destroyed window discarding it cannot strand a queued result.
    unsafe { PostMessageW(hwnd, WM_APP_ICON_FETCHED, 0, 0) };
}

fn validate(draft: &mut SearchSettings, paths: &StoragePaths) -> Result<(), String> {
    let mut names = HashSet::new();
    let mut enabled = 0usize;
    for engine in &mut draft.engines {
        engine.normalize();
        if engine.name.is_empty() {
            return Err("引擎名称不能为空。".into());
        }
        if engine.name.chars().count() > MAX_NAME_CHARS {
            return Err(format!("引擎名称“{}”超过 {MAX_NAME_CHARS} 个字符。", engine.name));
        }
        if !names.insert(engine.name.to_lowercase()) {
            return Err(format!("引擎名称“{}”重复了，请改名。", engine.name));
        }
        if !(engine.url.starts_with("http://") || engine.url.starts_with("https://")) {
            return Err(format!("「{}」的搜索 URL 必须以 http:// 或 https:// 开头。", engine.name));
        }
        if engine.url.chars().any(char::is_whitespace) {
            return Err(format!("「{}」的搜索 URL 不能包含空格。", engine.name));
        }
        if !engine.url.contains("%s") {
            return Err(format!("「{}」的搜索 URL 必须包含 %s，搜索时会被替换为关键词。", engine.name));
        }
        for token in engine.filters.split_whitespace() {
            if token.chars().count() > MAX_ALIAS_CHARS {
                return Err(format!("「{}」的别名“{token}”超过 {MAX_ALIAS_CHARS} 个字符。", engine.name));
            }
        }
        if engine.enabled {
            enabled += 1;
        }
        let missing_icon = engine
            .icon
            .as_deref()
            .is_some_and(|icon| !store::resolve_asset(paths, icon).is_file());
        if missing_icon {
            engine.icon = None;
        }
    }
    if draft.engines.len() > MAX_ENGINES {
        return Err(format!("搜索引擎最多 {MAX_ENGINES} 个。"));
    }
    if enabled == 0 {
        return Err("至少启用一个搜索引擎。".into());
    }
    let missing_wallpaper = draft
        .wallpaper
        .image
        .as_deref()
        .is_some_and(|image| !store::resolve_asset(paths, image).is_file());
    if missing_wallpaper {
        draft.wallpaper.image = None;
    }
    Ok(())
}

pub fn save_and_close(module: &mut SearchModule) {
    let hwnd = module.settings_hwnd;
    if hwnd.is_null() {
        return;
    }
    let Some(state) = module.settings_state.as_mut() else {
        return;
    };
    let mut draft = state.draft.clone();
    draft.normalize();
    if let Err(message) = validate(&mut draft, &module.paths) {
        state.set_message(message, true);
        invalidate_hwnd(hwnd);
        return;
    }
    let changed = draft.hotkey.modifiers != module.settings.hotkey.modifiers
        || draft.hotkey.key != module.settings.hotkey.key;
    let need_registration = changed || !module.hotkey_registered;
    let mut next_id = module.hotkey_id;
    if need_registration {
        match hotkey::reserve(module.panel_hwnd, module.hotkey_id, &draft.hotkey) {
            Ok(id) => next_id = id,
            Err(message) => {
                state.set_message(message, true);
                invalidate_hwnd(hwnd);
                return;
            }
        }
    }
    if let Err(error) = store::save_search_settings(&module.paths, &draft) {
        if need_registration {
            hotkey::unregister(module.panel_hwnd, next_id);
        }
        state.set_message(format!("保存失败：{error}"), true);
        invalidate_hwnd(hwnd);
        return;
    }
    if need_registration {
        hotkey::commit(module.panel_hwnd, module.hotkey_id, module.hotkey_registered, next_id);
        module.hotkey_id = next_id;
        module.hotkey_registered = true;
    }
    module.settings = draft.clone();
    module.wallpaper_info = None;
    state.draft = draft;
    crate::logging::info("search", "search settings saved");
    window::apply_saved_settings(module);
    close_window(module);
}

pub fn invalidate_hwnd(hwnd: HWND) {
    if !hwnd.is_null() {
        unsafe { InvalidateRect(hwnd, null_mut(), 0) };
    }
}

/// Called when the settings window is created: fills wallpaper list and dims.
pub fn initialize_state(state: &mut SettingsState, paths: &StoragePaths) {
    refresh_wallpaper_state(state, paths);
}
