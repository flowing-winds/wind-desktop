use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::ptr::null_mut;
use std::sync::{Arc, Mutex};

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, VK_CONTROL, VK_DOWN, VK_END, VK_ESCAPE,
    VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowTextLengthW, GetWindowTextW, IsWindowVisible, KillTimer, MessageBoxW, PostMessageW,
    SetTimer, SetWindowPos, SetWindowTextW, ShowWindow, SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE,
    SW_SHOWNOACTIVATE,
};

use crate::models::{ClockSettings, HotkeySettings, IconSettings, Settings, Theme};
use crate::search::hotkey;
use crate::search::panel::px;
use crate::search::model::{
    unique_engine_id, SearchEngine, SearchHotkey, SearchSettings, MAX_ALIAS_CHARS, MAX_ENGINES,
    MAX_NAME_CHARS,
};
use crate::search::store;
use crate::settings::layout::{
    self, ButtonId, Section, SliderId, Target, FIT_KEYS, SIZE_MODE_KEYS,
};
use crate::settings::model::{CaptureTarget, EngineDrag, FieldId, SettingsState};
use crate::settings::{FetchResult, WM_APP_ICON_FETCHED};
use crate::storage::{self, StoragePaths};
use crate::ui;
use crate::web_icons::WebIconSource;
use crate::AppState;

const IDYES: i32 = 6;
const MB_YESNO_ICONQUESTION: u32 = 0x0000_0004 | 0x0000_0020;
pub(super) const AUTOSAVE_TIMER_ID: usize = 2;
const AUTOSAVE_DEBOUNCE_MS: u32 = 600;

pub(super) fn schedule_autosave(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    unsafe {
        KillTimer(hwnd, AUTOSAVE_TIMER_ID);
        SetTimer(hwnd, AUTOSAVE_TIMER_ID, AUTOSAVE_DEBOUNCE_MS, None);
    }
}

fn rect_contains(rect: RECT, x: i32, y: i32) -> bool {
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}

fn field_control(page: &layout::PageModel, field: FieldId) -> Option<RECT> {
    page.fields.iter().find(|(id, _, visible)| *id == field && *visible)?;
    page.widgets.iter().find_map(|widget| match &widget.kind {
        layout::WidgetKind::Field { id, .. } if *id == field => Some(widget.control),
        _ => None,
    })
}

fn target_at(
    state: &SettingsState,
    layout: &layout::Layout,
    page: &layout::PageModel,
    x: i32,
    y: i32,
) -> Option<(Target, RECT)> {
    if state.route().can_reset() && rect_contains(layout.reset_button, x, y) {
        return Some((Target::Button(ButtonId::ResetPage), layout.reset_button));
    }
    if let Some(index) = layout.nav_sections.iter().position(|rect| rect_contains(*rect, x, y)) {
        return Some((Target::Section(Section::ALL[index]), layout.nav_sections[index]));
    }
    if let Some(index) = layout.nav.iter().position(|rect| rect_contains(*rect, x, y)) {
        return layout::nav_route(index).map(|route| (Target::Page(route), layout.nav[index]));
    }
    if let Some((target, rect)) = page.hits.iter().find(|(_, rect)| rect_contains(*rect, x, y)) {
        return Some((*target, *rect));
    }
    page.fields
        .iter()
        .filter(|(_, _, visible)| *visible)
        .find_map(|(field, _, _)| {
            let rect = field_control(page, *field)?;
            rect_contains(rect, x, y).then_some((Target::Field(*field), rect))
        })
}

fn update_hover(state: &mut SettingsState, next: Option<(Target, RECT)>) -> Vec<RECT> {
    let next = next.filter(|(target, _)| !matches!(target, Target::Field(_)));
    let next_target = next.map(|(target, _)| target);
    let next_rect = next.map(|(_, rect)| rect);
    let dirty = if state.hover != next_target {
        state.hover_rect.into_iter().chain(next_rect).collect()
    } else {
        Vec::new()
    };
    state.hover = next_target;
    state.hover_rect = next_rect;
    dirty
}

fn union_rects(rects: &[RECT]) -> Option<RECT> {
    let first = *rects.first()?;
    Some(rects.iter().skip(1).fold(first, |bounds, rect| RECT {
        left: bounds.left.min(rect.left),
        top: bounds.top.min(rect.top),
        right: bounds.right.max(rect.right),
        bottom: bounds.bottom.max(rect.bottom),
    }))
}

fn invalidate_regions(app: *mut AppState, rects: &[RECT]) {
    if app.is_null() || rects.is_empty() {
        return;
    }
    let Some(state) = (unsafe { (*app).settings_state.as_ref() }) else { return };
    let hwnd = state.hwnd;
    if hwnd.is_null() {
        return;
    }
    let margin = px(state.scale, 12);
    let client = RECT { left: 0, top: 0, right: state.client_w, bottom: state.client_h };
    let visible: Vec<RECT> = rects.iter().filter_map(|rect| layout::intersect(*rect, client)).collect();
    let Some(bounds) = union_rects(&visible) else { return };
    let dirty = RECT {
        left: (bounds.left - margin).max(0),
        top: (bounds.top - margin).max(0),
        right: (bounds.right + margin).min(state.client_w),
        bottom: (bounds.bottom + margin).min(state.client_h),
    };
    let area = (dirty.right - dirty.left).max(0) as i64 * (dirty.bottom - dirty.top).max(0) as i64;
    let client_area = state.client_w.max(1) as i64 * state.client_h.max(1) as i64;
    unsafe {
        if dirty.right <= dirty.left || dirty.bottom <= dirty.top || area * 2 >= client_area {
            InvalidateRect(hwnd, null_mut(), 0);
        } else {
            InvalidateRect(hwnd, &dirty, 0);
        }
    }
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

fn refresh_desktop_wallpaper_dims(state: &mut SettingsState) {
    state.desktop_wallpaper_dims = state
        .desktop
        .theme
        .background_image
        .as_deref()
        .and_then(|reference| {
            let path = Path::new(reference);
            let path = if path.is_absolute() {
                path.to_path_buf()
            } else {
                state.assets_dir.join(path)
            };
            store::image_dimensions(&path)
        });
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
    let (min, max) = slider_limits(id);
    set_slider_value(state, id, min + (fraction * (max - min) as f32).round() as i32);
}

fn slider_value(state: &SettingsState, id: SliderId) -> i32 {
    match id {
        SliderId::CornerRadius => state.draft.panel.corner_radius,
        SliderId::Dim => state.draft.panel.dim,
        SliderId::PanelShadowOpacity => state.draft.panel.shadow_opacity,
        SliderId::PanelShadowBlur => state.draft.panel.shadow_blur,
        SliderId::PanelShadowY => state.draft.panel.shadow_y,
        SliderId::IconSize => state.draft.icon.size,
        SliderId::IconRadius => state.draft.icon.radius,
        SliderId::ClockSize => state.desktop.theme.clock.size_px(),
        SliderId::ShadowBlur => state.desktop.theme.clock.shadow_blur,
        SliderId::ShadowY => state.desktop.theme.clock.shadow_y,
        SliderId::ShadowOpacity => state.desktop.theme.clock.shadow_opacity,
        SliderId::DesktopIconSize => state.desktop.theme.icon.size,
        SliderId::DesktopIconRadius => state.desktop.theme.icon.radius,
        SliderId::IconOpacity => (state.desktop.theme.icon.opacity * 100.0).round() as i32,
        SliderId::IconGap => state.desktop.theme.icon.gap,
        SliderId::NameSize => state.desktop.theme.icon.name_size,
    }
}

fn refresh_slider_widget(page: &mut layout::PageModel, id: SliderId, current: i32) {
    for widget in &mut page.widgets {
        if let layout::WidgetKind::Slider { target, value, display, .. } = &mut widget.kind {
            if *target == Target::Slider(id) {
                *value = current;
                *display = match id {
                    SliderId::Dim | SliderId::PanelShadowOpacity | SliderId::ShadowOpacity | SliderId::IconOpacity => format!("{current}%"),
                    _ => format!("{current} px"),
                };
            }
        }
    }
}

fn slider_dirty_rects(state: &SettingsState, id: SliderId, track: RECT) -> Vec<RECT> {
    let margin = px(state.scale, 3);
    let mut rects = vec![RECT {
        left: track.left - px(state.scale, 104),
        top: track.top - margin,
        right: track.right + px(state.scale, 68),
        bottom: track.bottom + margin,
    }];
    let layout = layout::compute(state.client_w, state.client_h, state.scale);
    if state.section == Section::Search && state.page == 0 {
        rects.push(layout.wall_preview);
    } else {
        let fresh_page = state.page_cache.is_none().then(|| layout::build_page(state, &layout));
        let page = state.page_cache.as_ref().or(fresh_page.as_ref()).expect("settings page geometry");
        let preview = page.widgets.iter().find_map(|widget| match (&widget.kind, id) {
            (layout::WidgetKind::ClockPreview, SliderId::ClockSize | SliderId::ShadowBlur | SliderId::ShadowY | SliderId::ShadowOpacity) => Some(widget.rect),
            (layout::WidgetKind::IconShowcase, SliderId::IconSize | SliderId::IconRadius) => Some(widget.rect),
            _ => None,
        });
        if let Some(preview) = preview {
            rects.push(preview);
        }
    }
    rects
}

fn slider_limits(id: SliderId) -> (i32, i32) {
    match id {
        SliderId::CornerRadius => (0, 48),
        SliderId::Dim | SliderId::ShadowBlur => (0, 80),
        SliderId::PanelShadowOpacity | SliderId::ShadowOpacity
        | SliderId::DesktopIconRadius | SliderId::IconOpacity => (0, 100),
        SliderId::PanelShadowBlur | SliderId::IconRadius => (0, 32),
        SliderId::PanelShadowY | SliderId::ShadowY => (0, 40),
        SliderId::IconSize => (24, 64),
        SliderId::ClockSize => (ClockSettings::MIN_SIZE_PX, ClockSettings::MAX_SIZE_PX),
        SliderId::DesktopIconSize => (20, 200),
        SliderId::IconGap => (0, 240),
        SliderId::NameSize => (8, 48),
    }
}

fn set_slider_value(state: &mut SettingsState, id: SliderId, value: i32) {
    let (min, max) = slider_limits(id);
    let value = value.clamp(min, max);
    match id {
        SliderId::CornerRadius => state.draft.panel.corner_radius = value,
        SliderId::Dim => state.draft.panel.dim = value,
        SliderId::PanelShadowOpacity => state.draft.panel.shadow_opacity = value,
        SliderId::PanelShadowBlur => state.draft.panel.shadow_blur = value,
        SliderId::PanelShadowY => state.draft.panel.shadow_y = value,
        SliderId::IconSize => state.draft.icon.size = value,
        SliderId::IconRadius => state.draft.icon.radius = value,
        SliderId::ClockSize => state.desktop.theme.clock.set_size_px(value),
        SliderId::ShadowBlur => state.desktop.theme.clock.shadow_blur = value,
        SliderId::ShadowY => state.desktop.theme.clock.shadow_y = value,
        SliderId::ShadowOpacity => state.desktop.theme.clock.shadow_opacity = value,
        SliderId::DesktopIconSize => state.desktop.theme.icon.size = value,
        SliderId::DesktopIconRadius => state.desktop.theme.icon.radius = value,
        SliderId::IconOpacity => state.desktop.theme.icon.opacity = value as f64 / 100.0,
        SliderId::IconGap => state.desktop.theme.icon.gap = value,
        SliderId::NameSize => state.desktop.theme.icon.name_size = value,
    }
}

fn focused_rect(state: &SettingsState, layout: &layout::Layout, page: &layout::PageModel, target: Target) -> Option<RECT> {
    match target {
        Target::Page(route) => Some(layout.nav[route.nav_index()]),
        Target::Section(section) => Some(layout.nav_sections[section.index()]),
        Target::Button(ButtonId::ResetPage) if state.route().can_reset() => Some(layout.reset_button),
        Target::Field(field) => field_control(page, field),
        _ => page.hits.iter().find(|(hit, _)| *hit == target).map(|(_, rect)| *rect),
    }
}

fn keyboard_targets(state: &SettingsState, layout: &layout::Layout, page: &layout::PageModel) -> Vec<(Target, RECT)> {
    let mut targets: Vec<(Target, RECT)> = layout.nav.iter().enumerate()
        .filter_map(|(index, rect)| layout::nav_route(index).map(|route| (Target::Page(route), *rect)))
        .collect();
    if state.route().can_reset() {
        targets.push((Target::Button(ButtonId::ResetPage), layout.reset_button));
    }
    let mut content = page.focus_targets.clone();
    content.sort_by_key(|(_, rect)| (rect.top, rect.left));
    let mut seen = HashSet::new();
    targets.extend(content.into_iter().filter(|(target, _)| seen.insert(*target)));
    targets
}

fn reveal_target(state: &mut SettingsState, layout: &layout::Layout, page: &layout::PageModel, target: Target) -> bool {
    let Some((_, rect)) = page.focus_targets.iter().find(|(hit, _)| *hit == target) else { return false };
    let viewport = if page.scroll_clip.is_some() {
        if !matches!(target, Target::EngineRow(_)) {
            return false;
        }
        layout.engine_list_view
    } else {
        page.clip
    };
    let margin = layout.px(5);
    let delta = if rect.top < viewport.top + margin {
        rect.top - viewport.top - margin
    } else if rect.bottom > viewport.bottom - margin {
        rect.bottom - viewport.bottom + margin
    } else {
        0
    };
    let next = (state.scroll + delta).clamp(0, page.max_scroll);
    if next == state.scroll {
        return false;
    }
    state.scroll = next;
    state.hover = None;
    state.hover_rect = None;
    state.page_cache = None;
    true
}

fn segment_count(segment: layout::SegmentId) -> usize {
    match segment {
        layout::SegmentId::ThemeMode => layout::THEME_KEYS.len(),
        layout::SegmentId::Fit => FIT_KEYS.len(),
        layout::SegmentId::SizeMode => SIZE_MODE_KEYS.len(),
        layout::SegmentId::IconSource => WebIconSource::ALL.len(),
        layout::SegmentId::RadiusScope => layout::RADIUS_SCOPE_OPTIONS.len(),
    }
}

fn released_target(pressed: Option<Target>, hit: Option<Target>) -> Option<Target> {
    pressed.filter(|target| !matches!(target, Target::Slider(_) | Target::EngineRow(_)))
        .filter(|target| hit == Some(*target))
}

pub fn clear_hover(app: *mut AppState) {
    if app.is_null() { return; }
    let rect = unsafe { (*app).settings_state.as_mut().and_then(|state| {
        state.hover = None;
        state.hover_rect.take()
    }) };
    if let Some(rect) = rect {
        invalidate_regions(app, &[rect]);
    }
}

pub fn cancel_pointer(app: *mut AppState) {
    if app.is_null() { return; }
    let rects = unsafe { (*app).settings_state.as_mut().map(|state| {
        let active = state.pressed.is_some() || state.drag.is_some() || state.engine_drag.is_some();
        let mut rects: Vec<RECT> = state.pressed_rect.take().into_iter().collect();
        if let Some((Target::Slider(id), track)) = state.drag.take() {
            rects.extend(slider_dirty_rects(state, id, track));
        }
        if state.engine_drag.take().is_some_and(|drag| drag.active) {
            rects.push(layout::compute(state.client_w, state.client_h, state.scale).engine_list_view);
        }
        state.pressed = None;
        if active {
            rects.extend(update_hover(state, None));
        }
        rects
    }).unwrap_or_default() };
    invalidate_regions(app, &rects);
}

pub fn on_field_focus(app: *mut AppState, edit: HWND, focused: bool) {
    if app.is_null() { return; }
    let rects = {
        let Some(state) = (unsafe { (*app).settings_state.as_mut() }) else { return };
        if state.syncing { return; }
        let Some(index) = state.edits.iter().position(|hwnd| *hwnd == edit) else { return };
        let target = Target::Field(FieldId::ALL[index]);
        let layout = layout::compute(state.client_w, state.client_h, state.scale);
        let page = state.page_cache.take().unwrap_or_else(|| layout::build_page(state, &layout));
        let mut rects = Vec::new();
        if let Some(previous) = state.focus {
            rects.extend(focused_rect(state, &layout, &page, previous));
        }
        if focused {
            state.focus = Some(target);
        } else if state.focus == Some(target) {
            state.focus = None;
        }
        rects.extend(focused_rect(state, &layout, &page, target));
        state.page_cache = Some(page);
        rects
    };
    invalidate_regions(app, &rects);
}

fn sync_edit_colors(state: &mut SettingsState) {
    let background = crate::search::render::colorref(crate::settings::paint::surface_color(state.dark));
    let foreground = crate::search::render::colorref(crate::settings::paint::ink_color(state.dark));
    unsafe {
        let brush = windows_sys::Win32::Graphics::Gdi::CreateSolidBrush(background);
        if !brush.is_null() {
            if !state.edit_brush.is_null() {
                windows_sys::Win32::Graphics::Gdi::DeleteObject(state.edit_brush);
            }
            state.edit_brush = brush;
            state.edit_bg = background;
            state.edit_fg = foreground;
        }
    }
}

fn set_dark_mode(state: &mut SettingsState, dark: bool) {
    let dark = dark && state.desktop.theme.sync_settings_theme;
    if state.dark != dark {
        state.dark = dark;
        sync_edit_colors(state);
    }
}

pub fn sync_edits(app: *mut AppState) {
    if app.is_null() {
        return;
    }
    let Some(state) = (unsafe { (*app).settings_state.as_mut() }) else {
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

pub fn on_click(app: *mut AppState, x: i32, y: i32, _wparam: usize) {
    if app.is_null() {
        return;
    }
    let mut focus_window = None;
    let mut clear_background = false;
    let mut dirty = Vec::new();
    let target = {
        let Some(state) = (unsafe { (*app).settings_state.as_mut() }) else {
            return;
        };
        let layout = layout::compute(state.client_w, state.client_h, state.scale);
        let page = layout::build_page(state, &layout);
        if let Some(previous) = state.focus {
            dirty.extend(focused_rect(state, &layout, &page, previous));
        }
        dirty.extend(state.hover_rect);
        state.keyboard_focus = false;
        match target_at(state, &layout, &page, x, y) {
            Some((target, rect)) => {
                state.focus = Some(target);
                dirty.push(rect);
                if let Target::Field(field) = target {
                    state.hover = None;
                    state.hover_rect = None;
                    state.pressed = None;
                    state.pressed_rect = None;
                    focus_window = Some(state.edits[field.index()]);
                    None
                } else {
                    state.hover = Some(target);
                    state.hover_rect = Some(rect);
                    state.pressed = Some(target);
                    state.pressed_rect = Some(rect);
                    focus_window = Some(state.hwnd);
                    Some(target)
                }
            }
            None => {
                state.focus = None;
                focus_window = Some(state.hwnd);
                clear_background = state.capturing.take().is_some();
                state.engine_drag = None;
                state.hover = None;
                state.hover_rect = None;
                state.pressed = None;
                state.pressed_rect = None;
                None
            }
        }
    };
    if let Some(hwnd) = focus_window {
        if !hwnd.is_null() { unsafe { SetFocus(hwnd); } }
    }
    if let Some(target) = target {
        if matches!(target, Target::Slider(_) | Target::EngineRow(_)) {
            apply_target(app, target, x, y, true);
            schedule_autosave(unsafe { (*app).settings_hwnd });
        } else {
            unsafe { SetCapture((*app).settings_hwnd); }
            invalidate_regions(app, &dirty);
        }
    } else if clear_background {
        invalidate(app);
    } else {
        invalidate_regions(app, &dirty);
    }
}

fn apply_target(app: *mut AppState, target: Target, click_x: i32, click_y: i32, pointer: bool) {
    if app.is_null() {
        return;
    }
    if let Target::DeleteWallpaper(index) = target {
        let paths = unsafe { (*app).app_data.paths.clone() };
        let Some(state) = (unsafe { (*app).settings_state.as_mut() }) else {
            return;
        };
        state.capturing = None;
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
            invalidate(app);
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
                clamp_scroll(state);
            }
            Err(error) => state.set_message(error, true),
        }
        invalidate(app);
        sync_edits(app);
        return;
    }
    if let Target::Button(id) = target {
        if let Some(state) = unsafe { (*app).settings_state.as_mut() } {
            state.focus = Some(target);
            state.hover = None;
            state.hover_rect = None;
            // Recording buttons toggle capture. Other actions finish it.
            if !matches!(id, ButtonId::CaptureHotkey | ButtonId::CaptureDesktopHotkey) {
                state.capturing = None;
            }
        }
        let hwnd = unsafe { (*app).settings_hwnd };
        if !hwnd.is_null() { unsafe { SetFocus(hwnd); } }
        handle_button(app, id);
        invalidate(app);
        sync_edits(app);
        return;
    }
    let mut layout_changed = false;
    let mut capture_mouse = false;
    {
        let Some(state) = (unsafe { (*app).settings_state.as_mut() }) else {
            return;
        };
        state.focus = Some(target);
        state.capturing = None;
        if !matches!(target, Target::EngineRow(_)) {
            state.engine_drag = None;
        }
        match target {
            Target::Page(route) => {
                state.section = route.section;
                state.page = route.page;
                state.scroll = 0;
                state.wheel_remainder = 0;
                state.hover = None;
                state.hover_rect = None;
                state.edits_dirty = true;
                state.clear_message();
                if route.section == Section::System { state.refresh_autostart(); }
                layout_changed = true;
            }
            Target::Section(section) => {
                state.section = section;
                state.page = 0;
                state.scroll = 0;
                state.wheel_remainder = 0;
                state.hover = None;
                state.hover_rect = None;
                state.edits_dirty = true;
                state.clear_message();
                if section == Section::System { state.refresh_autostart(); }
                layout_changed = true;
            }
            Target::Toggle(id) => {
                state.clear_message();
                match id {
                    layout::ToggleId::Autostart => {
                        let enabled = !state.autostart_enabled;
                        match crate::autostart::set_enabled(enabled) {
                            Ok(()) => {
                                state.autostart_enabled = enabled;
                                state.set_message(if enabled { "已启用开机自动启动。" } else { "已关闭开机自动启动。" }, false);
                            }
                            Err(error) => {
                                state.refresh_autostart();
                                state.set_message(format!("无法更新开机自动启动设置：{error}"), true);
                            }
                        }
                    }
                    layout::ToggleId::AutoCopy => {
                        state.draft.auto_copy_selection = !state.draft.auto_copy_selection;
                    }
                    layout::ToggleId::ThemeSync => {
                        state.desktop.theme.sync_settings_theme = !state.desktop.theme.sync_settings_theme;
                        let dark = state.desktop.theme.mode == "dark";
                        set_dark_mode(state, dark);
                    }
                    layout::ToggleId::ClockShow => {
                        state.desktop.theme.clock.show = !state.desktop.theme.clock.show;
                    }
                    layout::ToggleId::ClockShadow => {
                        state.desktop.theme.clock.shadow = !state.desktop.theme.clock.shadow;
                    }
                    layout::ToggleId::ShowNames => {
                        state.desktop.theme.icon.show_name = !state.desktop.theme.icon.show_name;
                    }
                    layout::ToggleId::PanelShadow => {
                        state.draft.panel.shadow = !state.draft.panel.shadow;
                        layout_changed = true;
                    }
                }
            }
            Target::Segment(segment, index) => {
                state.clear_message();
                match segment {
                    layout::SegmentId::ThemeMode => {
                        if let Some(key) = layout::THEME_KEYS.get(index) {
                            state.desktop.theme.mode = (*key).to_string();
                            set_dark_mode(state, *key == "dark");
                        }
                    }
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
                    layout::SegmentId::RadiusScope => {
                        state.desktop.theme.icon.radius_scope =
                            if index == 1 { "web" } else { "all" }.to_string();
                    }
                }
            }
            Target::Slider(id) => {
                state.clear_message();
                let page_layout = layout::compute(state.client_w, state.client_h, state.scale);
                let page = layout::build_page(state, &page_layout);
                if let Some((_, track)) = page.hits.iter().find(|(hit, _)| *hit == target) {
                    if pointer { state.drag = Some((target, *track)); }
                    apply_slider(state, id, *track, click_x);
                    capture_mouse = pointer;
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
                    if pointer && state.engine_search.trim().is_empty() {
                        state.engine_drag = Some(EngineDrag {
                            index,
                            start_y: click_y,
                            active: false,
                        });
                        capture_mouse = true;
                    }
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
    if capture_mouse {
        let hwnd = unsafe { (*app).settings_hwnd };
        if !hwnd.is_null() {
            unsafe {
                SetCapture(hwnd);
            }
        }
    }
    if layout_changed {
        if let Some(state) = unsafe { (*app).settings_state.as_mut() } {
            state.hover = None;
            state.hover_rect = None;
            clamp_scroll(state);
        }
    }
    invalidate(app);
    sync_edits(app);
}

pub fn on_mouse_move(app: *mut AppState, x: i32, y: i32) {
    if app.is_null() {
        return;
    }

    let slider_drag = {
        let Some(state) = (unsafe { (*app).settings_state.as_mut() }) else { return };
        match state.drag {
            Some((Target::Slider(id), track)) => {
                let before = slider_value(state, id);
                apply_slider(state, id, track, x);
                let changed = before != slider_value(state, id);
                let current = slider_value(state, id);
                if changed {
                    if let Some(page) = state.page_cache.as_mut() {
                        refresh_slider_widget(page, id, current);
                    }
                }
                let dirty = if changed { slider_dirty_rects(state, id, track) } else { Vec::new() };
                Some((changed, dirty, state.hwnd))
            }
            Some(_) => Some((false, Vec::new(), state.hwnd)),
            None => None,
        }
    };
    if let Some((changed, dirty, hwnd)) = slider_drag {
        if changed {
            schedule_autosave(hwnd);
            invalidate_regions(app, &dirty);
        }
        return;
    }

    let mut reordered = false;
    let mut drag_changed = false;
    {
        let Some(state) = (unsafe { (*app).settings_state.as_mut() }) else {
            return;
        };
        if let Some(mut engine_drag) = state.engine_drag {
            let threshold = crate::search::panel::px(state.scale, 4).max(2);
            if !engine_drag.active && (y - engine_drag.start_y).abs() >= threshold {
                engine_drag.active = true;
                state.engine_drag = Some(engine_drag);
                state.hover = None;
                state.hover_rect = None;
                drag_changed = true;
            }
            if engine_drag.active && state.engine_search.trim().is_empty() {
                let layout = layout::compute(state.client_w, state.client_h, state.scale);
                let list_view = layout.engine_list_view;
                let row_h = layout.px(50) + layout.px(2);
                let count = state.draft.engines.len();
                if count > 1 && row_h > 0 && engine_drag.index < count {
                    let clamped_y = y.clamp(list_view.top, (list_view.bottom - 1).max(list_view.top));
                    let target_index =
                        (((clamped_y - list_view.top + state.scroll) / row_h) as usize).min(count - 1);
                    if target_index != engine_drag.index {
                        let engine = state.draft.engines.remove(engine_drag.index);
                        state.draft.engines.insert(target_index, engine);
                        state.selected_engine = Some(target_index);
                        engine_drag.index = target_index;
                        state.engine_drag = Some(engine_drag);
                        state.edits_dirty = true;
                        state.clear_message();
                        reordered = true;
                        drag_changed = true;
                    }
                }
            }
            if drag_changed {
                invalidate(app);
            }
            if reordered {
                schedule_autosave(state.hwnd);
                sync_edits(app);
            }
            return;
        }
        if state.hover_rect.is_some_and(|rect| rect_contains(rect, x, y))
            && !matches!(state.hover, Some(Target::WallpaperThumb(_)))
        {
            return;
        }
        let layout = layout::compute(state.client_w, state.client_h, state.scale);
        let page = state.page_cache.take().unwrap_or_else(|| layout::build_page(state, &layout));
        let next = target_at(state, &layout, &page, x, y);
        state.page_cache = Some(page);
        let dirty = update_hover(state, next);
        invalidate_regions(app, &dirty);
    }
}

pub fn on_mouse_up(app: *mut AppState, x: i32, y: i32) {
    if app.is_null() { return; }
    let (activation, dirty, changed) = {
        let Some(state) = (unsafe { (*app).settings_state.as_mut() }) else { return };
        let mut dirty: Vec<RECT> = state.pressed_rect.take().into_iter().collect();
        let pressed = state.pressed.take();
        let dragged = state.drag.take();
        let reordered = state.engine_drag.take();
        if let Some((Target::Slider(id), track)) = dragged {
            dirty.extend(slider_dirty_rects(state, id, track));
        }
        if reordered.is_some_and(|drag| drag.active) {
            dirty.push(layout::compute(state.client_w, state.client_h, state.scale).engine_list_view);
        }
        let layout = layout::compute(state.client_w, state.client_h, state.scale);
        let page = state.page_cache.take().unwrap_or_else(|| layout::build_page(state, &layout));
        let hit = target_at(state, &layout, &page, x, y);
        let activation = released_target(pressed, hit.map(|(target, _)| target));
        dirty.extend(update_hover(state, hit));
        state.page_cache = Some(page);
        (activation, dirty, dragged.is_some() || reordered.is_some())
    };
    unsafe { ReleaseCapture(); }
    invalidate_regions(app, &dirty);
    if let Some(target) = activation {
        apply_target(app, target, x, y, false);
        schedule_autosave(unsafe { (*app).settings_hwnd });
    } else {
        if changed { schedule_autosave(unsafe { (*app).settings_hwnd }); }
    }
}

fn wheel_distance(state: &mut SettingsState, delta: i32, step: i32) -> i32 {
    let units = delta as i64 * step as i64 + state.wheel_remainder as i64;
    state.wheel_remainder = (units % 120) as i32;
    (units / 120) as i32
}

pub fn on_wheel(app: *mut AppState, delta: i32) {
    if app.is_null() {
        return;
    }
    let changed = {
        let Some(state) = (unsafe { (*app).settings_state.as_mut() }) else {
            return;
        };
        let layout = layout::compute(state.client_w, state.client_h, state.scale);
        let page = state.page_cache.take().unwrap_or_else(|| layout::build_page(state, &layout));
        let step = layout.px(48);
        let distance = wheel_distance(state, delta, step);
        let next = state.scroll.saturating_sub(distance).clamp(0, page.max_scroll);
        if next == state.scroll {
            state.page_cache = Some(page);
            None
        } else {
            state.scroll = next;
            let feedback: Vec<RECT> = state.hover_rect.take().into_iter()
                .chain(state.pressed_rect.take()).collect();
            state.hover = None;
            state.pressed = None;
            state.page_cache = None;
            Some((state.hwnd, page.scroll_rect, !page.fields.is_empty(), feedback))
        }
    };
    if let Some((hwnd, viewport, has_fields, feedback)) = changed {
        unsafe { InvalidateRect(hwnd, &viewport, 0); }
        invalidate_regions(app, &feedback);
        if has_fields { sync_edits(app); }
    }
}

pub fn on_key(app: *mut AppState, vk: u16) {
    if app.is_null() {
        return;
    }
    let mut handled = false;
    let mut activation = None;
    let mut dirty_rects = Vec::new();
    let mut full_redraw = false;
    let mut scroll_redraw = false;
    let mut sync_fields = false;
    let mut focus_window = None;
    let mut value_changed = false;
    let close = {
        let Some(state) = (unsafe { (*app).settings_state.as_mut() }) else {
            return;
        };
        if let Some(capture) = state.capturing {
            handled = true;
            full_redraw = true;
            state.page_cache = None;
            if vk == VK_ESCAPE {
                state.capturing = None;
                state.clear_message();
            } else if matches!(vk, 0x10..=0x12 | 0xA0..=0xA5) {
                // Pure modifier keys wait for the actual key.
            } else {
                let modifiers = (if unsafe { GetKeyState(0x12) } < 0 { 1 } else { 0 })
                    | (if unsafe { GetKeyState(VK_CONTROL as i32) } < 0 { 2 } else { 0 })
                    | (if unsafe { GetKeyState(0x10) } < 0 { 4 } else { 0 });
                match capture {
                    CaptureTarget::Search => {
                        if SearchHotkey::valid(modifiers, vk as u32) {
                            state.draft.hotkey.modifiers = modifiers;
                            state.draft.hotkey.key = vk as u32;
                            state.capturing = None;
                            state.clear_message();
                            value_changed = true;
                        } else {
                            state.set_message("请按 Ctrl 或 Alt，加字母、数字、F1–F11 或符号键。", true);
                        }
                    }
                    CaptureTarget::Desktop => {
                        if HotkeySettings::valid(modifiers, vk as u32) {
                            state.desktop.hotkey.modifiers = modifiers;
                            state.desktop.hotkey.key = vk as u32;
                            state.capturing = None;
                            state.clear_message();
                            value_changed = true;
                        } else {
                            state.set_message("请按 Ctrl 或 Alt，加字母、数字或 F1–F11。", true);
                        }
                    }
                }
            }
            false
        } else if vk == VK_TAB {
            let page_layout = layout::compute(state.client_w, state.client_h, state.scale);
            let mut page = state.page_cache.take().unwrap_or_else(|| layout::build_page(state, &page_layout));
            let targets = keyboard_targets(state, &page_layout, &page);
            let previous = state.focus.and_then(|focus| targets.iter().position(|(target, _)| *target == focus));
            let backwards = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
            let index = match (previous, backwards) {
                (Some(index), true) => (index + targets.len() - 1) % targets.len(),
                (Some(index), false) => (index + 1) % targets.len(),
                (None, true) => targets.len() - 1,
                (None, false) => 0,
            };
            if let Some(focus) = state.focus {
                dirty_rects.extend(focused_rect(state, &page_layout, &page, focus));
            }
            let target = targets[index].0;
            state.focus = Some(target);
            state.keyboard_focus = true;
            if reveal_target(state, &page_layout, &page, target) {
                page = layout::build_page(state, &page_layout);
                scroll_redraw = true;
                sync_fields = !page.fields.is_empty();
            }
            dirty_rects.extend(focused_rect(state, &page_layout, &page, target));
            focus_window = Some(match target {
                Target::Field(field) if !state.edits[field.index()].is_null() => state.edits[field.index()],
                _ => state.hwnd,
            });
            state.page_cache = Some(page);
            handled = true;
            false
        } else if matches!(vk, VK_RETURN | VK_SPACE) {
            if let Some(focus) = state.focus {
                let page_layout = layout::compute(state.client_w, state.client_h, state.scale);
                let page = state.page_cache.take().unwrap_or_else(|| layout::build_page(state, &page_layout));
                state.keyboard_focus = true;
                dirty_rects.extend(focused_rect(state, &page_layout, &page, focus));
                match focus {
                    Target::Field(field) => focus_window = Some(state.edits[field.index()]),
                    Target::Slider(_) => {}
                    _ => {
                        activation = focused_rect(state, &page_layout, &page, focus)
                            .map(|rect| (focus, (rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2));
                    }
                }
                state.page_cache = Some(page);
                handled = true;
            }
            false
        } else if matches!(vk, VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_HOME | VK_END) {
            let page_layout = layout::compute(state.client_w, state.client_h, state.scale);
            let mut page = state.page_cache.take().unwrap_or_else(|| layout::build_page(state, &page_layout));
            match state.focus {
                Some(Target::Slider(id)) => {
                    let (min, max) = slider_limits(id);
                    let before = slider_value(state, id);
                    let step = if unsafe { GetKeyState(VK_SHIFT as i32) } < 0 { 10 } else { 1 };
                    let next = match vk {
                        VK_HOME => min,
                        VK_END => max,
                        VK_LEFT | VK_DOWN => (before - step).max(min),
                        _ => (before + step).min(max),
                    };
                    set_slider_value(state, id, next);
                    value_changed = before != slider_value(state, id);
                    state.keyboard_focus = true;
                    dirty_rects.extend(focused_rect(state, &page_layout, &page, Target::Slider(id)));
                    if value_changed {
                        if let Some(track) = focused_rect(state, &page_layout, &page, Target::Slider(id)) {
                            dirty_rects.extend(slider_dirty_rects(state, id, track));
                        }
                        state.clear_message();
                        refresh_slider_widget(&mut page, id, slider_value(state, id));
                    }
                    handled = true;
                }
                Some(Target::Segment(segment, index)) if matches!(vk, VK_LEFT | VK_RIGHT | VK_HOME | VK_END) => {
                    let count = segment_count(segment);
                    let next = match vk {
                        VK_HOME => 0,
                        VK_END => count - 1,
                        VK_LEFT => index.saturating_sub(1),
                        _ => (index + 1).min(count - 1),
                    };
                    let target = Target::Segment(segment, next);
                    activation = focused_rect(state, &page_layout, &page, target)
                        .map(|rect| (target, (rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2));
                    state.keyboard_focus = true;
                    handled = true;
                }
                _ => {}
            }
            state.page_cache = Some(page);
            false
        } else if matches!(vk, VK_PRIOR | VK_NEXT) {
            let page_layout = layout::compute(state.client_w, state.client_h, state.scale);
            let page = layout::build_page(state, &page_layout);
            let viewport = page.scroll_clip.unwrap_or(page.clip);
            let step = (viewport.bottom - viewport.top - page_layout.px(24)).max(page_layout.px(48));
            let next = (state.scroll + if vk == VK_PRIOR { -step } else { step }).clamp(0, page.max_scroll);
            if next != state.scroll {
                state.scroll = next;
                dirty_rects.extend(state.hover_rect.take());
                dirty_rects.extend(state.pressed_rect.take());
                state.hover = None;
                state.pressed = None;
                state.page_cache = None;
                scroll_redraw = true;
                sync_fields = !page.fields.is_empty();
            }
            handled = true;
            false
        } else if vk == VK_ESCAPE {
            true
        } else {
            false
        }
    };
    if handled {
        if value_changed {
            if let Some(state) = unsafe { (*app).settings_state.as_ref() } {
                let layout = layout::compute(state.client_w, state.client_h, state.scale);
                dirty_rects.push(layout.message);
            }
            schedule_autosave(unsafe { (*app).settings_hwnd });
        }
        if scroll_redraw {
            if let Some(state) = unsafe { (*app).settings_state.as_ref() } {
                let layout = layout::compute(state.client_w, state.client_h, state.scale);
                let page = layout::build_page(state, &layout);
                unsafe { InvalidateRect(state.hwnd, &page.scroll_rect, 0); }
            }
        }
        if full_redraw { invalidate(app); } else { invalidate_regions(app, &dirty_rects); }
    }
    if sync_fields { sync_edits(app); }
    if let Some(hwnd) = focus_window {
        if !hwnd.is_null() { unsafe { SetFocus(hwnd); } }
    }
    if let Some((target, x, y)) = activation {
        if let Some(state) = unsafe { (*app).settings_state.as_mut() } {
            state.keyboard_focus = true;
        }
        apply_target(app, target, x, y, false);
        schedule_autosave(unsafe { (*app).settings_hwnd });
    }
    if close {
        let hwnd = unsafe { (*app).settings_hwnd };
        if !hwnd.is_null() {
            unsafe { PostMessageW(hwnd, super::WM_CLOSE, 0, 0) };
        }
    }
}

pub fn on_edit_changed(app: *mut AppState, field: FieldId) {
    if app.is_null() {
        return;
    }
    let Some(state) = (unsafe { (*app).settings_state.as_mut() }) else {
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
            state.hover_rect = None;
        }
    }
    schedule_autosave(state.hwnd);
    invalidate(app);
}

pub fn on_edit_done(app: *mut AppState) {
    if app.is_null() {
        return;
    }
    let focused = unsafe { (*app).settings_state.as_ref().and_then(|state| state.focus) };
    let hwnd = unsafe { (*app).settings_hwnd };
    if !hwnd.is_null() {
        unsafe { SetFocus(hwnd) };
        schedule_autosave(hwnd);
    }
    if let Some(state) = unsafe { (*app).settings_state.as_mut() } {
        state.focus = focused;
        state.keyboard_focus = true;
    }
    invalidate(app);
}

pub fn on_icon_fetched(app: *mut AppState) {
    if app.is_null() {
        return;
    }
    let Some(state) = (unsafe { (*app).settings_state.as_mut() }) else {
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
                state.set_message("图标补全完成。", false);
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
        state.page_cache = None;
        schedule_autosave(hwnd);
        unsafe { InvalidateRect(hwnd, null_mut(), 0) };
    }
}

fn invalidate(app: *mut AppState) {
    if app.is_null() {
        return;
    }
    if let Some(state) = unsafe { (*app).settings_state.as_mut() } {
        state.page_cache = None;
        state.appearance_cache = None;
        state.wallpaper_previews.clear();
    }
    let hwnd = unsafe { (*app).settings_hwnd };
    if !hwnd.is_null() {
        unsafe { InvalidateRect(hwnd, null_mut(), 0) };
    }
}

fn handle_button(app: *mut AppState, id: ButtonId) {
    if app.is_null() {
        return;
    }
    let app_ref = unsafe { &mut *app };
    let AppState { app_data, settings_state, .. } = app_ref;
    let Some(state) = settings_state.as_mut() else {
        return;
    };
    let paths = &app_data.paths;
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
                match store::import_search_wallpaper(Path::new(&path), paths) {
                    Ok(reference) => {
                        state.draft.wallpaper.image = Some(reference);
                        refresh_wallpaper_state(state, paths);
                        state.clear_message();
                    }
                    Err(error) => state.set_message(error, true),
                }
            }
        }
        ButtonId::ClearWallpaper => {
            state.draft.wallpaper.image = None;
            refresh_wallpaper_state(state, paths);
            state.clear_message();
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
                "恢复默认的 24 个搜索引擎？当前列表会被替换。",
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
                match store::import_legacy_engines(Path::new(&path), paths) {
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
                    &format!("删除搜索引擎“{name}”？"),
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
                match store::import_search_icon(Path::new(&path), paths) {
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
            state.capturing = if state.capturing == Some(CaptureTarget::Search) {
                None
            } else {
                Some(CaptureTarget::Search)
            };
            state.clear_message();
        }
        ButtonId::CaptureDesktopHotkey => {
            state.capturing = if state.capturing == Some(CaptureTarget::Desktop) {
                None
            } else {
                Some(CaptureTarget::Desktop)
            };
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
                        state.set_message("数据已导出。", false);
                    }
                    Err(error) => state.set_message(error, true),
                }
            }
        }
        ButtonId::ImportConfig => {
            let picked = unsafe {
                crate::pick_file(state.hwnd, "导入数据", "JSON 文件 (*.json)\0*.json")
            };
            if let Some(path) = picked {
                match store::import_search_settings(Path::new(&path), paths) {
                    Ok(loaded) => {
                        if confirm(
                            state.hwnd,
                            "导入数据",
                            "载入文件中的搜索面板设置并替换当前设置？",
                        ) {
                            state.draft = loaded;
                            state.engine_search.clear();
                            state.selected_engine = if state.draft.engines.is_empty() {
                                None
                            } else {
                                Some(0)
                            };
                            state.edits_dirty = true;
                            state.scroll = 0;
                            refresh_wallpaper_state(state, paths);
                            state.clear_message();
                        }
                    }
                    Err(error) => state.set_message(error, true),
                }
            }
        }
        ButtonId::ResetPage => {
            let route = state.route();
            if !route.can_reset() {
                return;
            }
            if confirm(state.hwnd, "恢复默认", "恢复当前页面的默认设置？") {
                match route.section {
                    Section::Desktop => match route.page {
                        0 => {
                            let defaults = Settings::default();
                            state.desktop.theme.mode = defaults.theme.mode;
                            state.desktop.theme.sync_settings_theme = defaults.theme.sync_settings_theme;
                            state.desktop.theme.background_image = None;
                            state.desktop_wallpaper_dims = None;
                            state.desktop.theme.page_dot_color = defaults.theme.page_dot_color;
                            state.desktop.theme.sidebar_width = defaults.theme.sidebar_width;
                            let dark = state.desktop.theme.mode == "dark";
                            set_dark_mode(state, dark);
                        }
                        1 => {
                            let defaults = ClockSettings::default();
                            let extra = state.desktop.theme.clock.extra.clone();
                            state.desktop.theme.clock = ClockSettings { extra, ..defaults };
                        }
                        2 => {
                            let defaults = IconSettings::default();
                            let extra = state.desktop.theme.icon.extra.clone();
                            state.desktop.theme.icon = IconSettings { extra, ..defaults };
                        }
                        3 => {
                            let defaults = HotkeySettings::default();
                            let extra = state.desktop.hotkey.extra.clone();
                            state.desktop.hotkey = HotkeySettings { extra, ..defaults };
                        }
                        _ => {}
                    },
                    Section::Search => match route.page {
                        0 => {
                            state.draft.wallpaper.image = None;
                            state.draft.wallpaper.fit = "cover".to_string();
                            state.draft.panel.corner_radius = 10;
                            state.draft.panel.dim = 0;
                            let defaults = crate::search::model::PanelSettings::default();
                            state.draft.panel.shadow = defaults.shadow;
                            state.draft.panel.shadow_opacity = defaults.shadow_opacity;
                            state.draft.panel.shadow_blur = defaults.shadow_blur;
                            state.draft.panel.shadow_y = defaults.shadow_y;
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
                            state.capturing = None;
                        }
                        _ => {}
                    },
                    Section::System => {}
                }
                state.scroll = 0;
                state.edits_dirty = true;
                state.clear_message();
                clamp_scroll(state);
            }
        }
        ButtonId::ResetAll => {
            if confirm(
                state.hwnd,
                "恢复默认设置",
                "恢复搜索面板的默认设置？\n壁纸、搜索引擎、图标与快捷键都会重置。",
            ) {
                let extra = state.draft.extra.clone();
                let mut fresh = SearchSettings::default();
                fresh.extra = extra;
                state.draft = fresh;
                state.engine_search.clear();
                state.selected_engine = Some(0);
                state.scroll = 0;
                state.capturing = None;
                state.edits_dirty = true;
                state.clear_message();
                refresh_wallpaper_state(state, paths);
            }
        }
        ButtonId::PickBackground => {
            let picked = unsafe {
                crate::pick_file(
                    state.hwnd,
                    "选择背景图片",
                    "图片 (*.png;*.jpg;*.jpeg;*.bmp;*.webp)\0*.png;*.jpg;*.jpeg;*.bmp;*.webp",
                )
            };
            if let Some(path) = picked {
                if store::image_dimensions(Path::new(&path)).is_none() {
                    state.set_message("无法解码这张图片，请选择有效的图片文件。", true);
                } else {
                    match storage::import_background(Path::new(&path), paths) {
                        Ok(reference) => {
                            state.desktop.theme.background_image = Some(reference);
                            refresh_desktop_wallpaper_dims(state);
                            state.clear_message();
                        }
                        Err(error) => state.set_message(error, true),
                    }
                }
            }
        }
        ButtonId::ClearBackground => {
            state.desktop.theme.background_image = None;
            state.desktop_wallpaper_dims = None;
            state.clear_message();
        }
        ButtonId::PickPageDotColor => {
            let current = state.desktop.theme.page_dot_color.clone();
            if let Some(value) = unsafe { crate::pick_icon_color(state.hwnd, Some(&current)) } {
                state.desktop.theme.page_dot_color = value;
                state.clear_message();
            }
        }
        ButtonId::PickClockColor => {
            let current = state.desktop.theme.clock.color.clone();
            if let Some(value) = unsafe { crate::pick_icon_color(state.hwnd, Some(&current)) } {
                state.desktop.theme.clock.color = value;
                state.clear_message();
            }
        }
        ButtonId::PickShadowColor => {
            let current = state.desktop.theme.clock.shadow_color.clone();
            if let Some(value) = unsafe { crate::pick_icon_color(state.hwnd, Some(&current)) } {
                state.desktop.theme.clock.shadow_color = value;
                state.clear_message();
            }
        }
        ButtonId::ExportSettings => {
            let picked = unsafe {
                crate::pick_save_file(
                    state.hwnd,
                    "WindDesktop-settings.json",
                    "JSON 文件 (*.json)\0*.json\0\0",
                    "导出设置",
                    "json",
                )
            };
            if let Some(path) = picked {
                match storage::export_settings(Path::new(&path), &state.desktop, paths) {
                    Ok(()) => {
                        state.clear_message();
                        state.set_message("已导出设置和背景图片。", false);
                    }
                    Err(error) => state.set_message(error, true),
                }
            }
        }
        ButtonId::ImportSettings => {
            let picked = unsafe {
                crate::pick_file(state.hwnd, "导入设置", "JSON 文件 (*.json)\0*.json")
            };
            if let Some(path) = picked {
                match storage::import_settings(Path::new(&path), paths) {
                    Ok(draft) => {
                        state.desktop = draft;
                        refresh_desktop_wallpaper_dims(state);
                        let dark = state.desktop.theme.mode == "dark";
                        set_dark_mode(state, dark);
                        state.clear_message();
                    }
                    Err(error) => state.set_message(error, true),
                }
            }
        }
        ButtonId::ExportDiagnostics => {
            let picked = unsafe {
                crate::pick_save_file(
                    state.hwnd,
                    "WindDesktop-diagnostics.txt",
                    "文本文件 (*.txt)\0*.txt\0\0",
                    "导出诊断信息",
                    "txt",
                )
            };
            if let Some(path) = picked {
                let dpi = (state.scale * 96.0).round().max(96.0) as u32;
                let report = crate::diagnostics::build_report(app_data, dpi);
                match crate::diagnostics::write_report(Path::new(&path), &report) {
                    Ok(()) => {
                        crate::logging::info("settings", &format!("diagnostics exported to {path}"));
                        state.clear_message();
                        state.set_message("已导出诊断信息。", false);
                    }
                    Err(error) => state.set_message(error, true),
                }
            }
        }
        ButtonId::ResetDesktop => {
            if confirm(
                state.hwnd,
                "恢复默认设置",
                "恢复桌面启动器的默认设置？\n外观、时钟、图标和全局热键都会重置。",
            ) {
                let defaults = Settings::default();
                let theme_extra = state.desktop.theme.extra.clone();
                let clock_extra = state.desktop.theme.clock.extra.clone();
                let icon_extra = state.desktop.theme.icon.extra.clone();
                let hotkey_extra = state.desktop.hotkey.extra.clone();
                state.desktop.theme = Theme {
                    mode: defaults.theme.mode,
                    sync_settings_theme: defaults.theme.sync_settings_theme,
                    background_image: defaults.theme.background_image,
                    page_dot_color: defaults.theme.page_dot_color,
                    sidebar_width: defaults.theme.sidebar_width,
                    clock: ClockSettings { extra: clock_extra, ..defaults.theme.clock },
                    icon: IconSettings { extra: icon_extra, ..defaults.theme.icon },
                    extra: theme_extra,
                };
                state.desktop.hotkey = HotkeySettings { extra: hotkey_extra, ..defaults.hotkey };
                refresh_desktop_wallpaper_dims(state);
                let dark = state.desktop.theme.mode == "dark";
                set_dark_mode(state, dark);
                state.scroll = 0;
                state.capturing = None;
                state.clear_message();
            }
        }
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

pub fn save_settings(app_ptr: *mut AppState) -> bool {
    if app_ptr.is_null() {
        return false;
    }
    unsafe {
        let hwnd = (*app_ptr).settings_hwnd;
        if hwnd.is_null() {
            return false;
        }
        let Some(state) = (*app_ptr).settings_state.as_ref() else {
            return false;
        };
        if !state.is_dirty() {
            return true;
        }
        // Phase 1: validate both drafts before touching any persisted state.
        let app_paths = (*app_ptr).app_data.paths.clone();
        let (search_draft, desktop_draft) = {
            let Some(state) = (*app_ptr).settings_state.as_mut() else {
                return false;
            };
            let mut search_draft = state.draft.clone();
            search_draft.normalize();
            if let Err(message) = validate(&mut search_draft, &app_paths) {
                state.set_message(message, true);
                invalidate_hwnd(hwnd);
                return false;
            }
            let mut desktop_draft = state.desktop.clone();
            desktop_draft.normalize();
            if let Some(reference) = desktop_draft.theme.background_image.as_ref() {
                let path = Path::new(reference);
                let path = if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    app_paths.assets_dir.join(path)
                };
                if store::image_dimensions(&path).is_none() {
                    state.set_message("背景图片无法读取，请重新选择图片或清除背景。", true);
                    invalidate_hwnd(hwnd);
                    return false;
                }
            }
            (search_draft, desktop_draft)
        };
        // Phase 2: reserve the search hotkey if it changed.
        let search_hotkey_changed = {
            let search = &*(*app_ptr).search;
            search_draft.hotkey.modifiers != search.settings.hotkey.modifiers
                || search_draft.hotkey.key != search.settings.hotkey.key
        };
        let previous_hotkey_id = (*app_ptr).search.hotkey_id;
        let previous_hotkey_registered = (*app_ptr).search.hotkey_registered;
        let need_search_registration = search_hotkey_changed || !previous_hotkey_registered;
        let mut next_search_id = previous_hotkey_id;
        if need_search_registration {
            let search = &mut *(*app_ptr).search;
            match hotkey::reserve(search.panel_hwnd, search.hotkey_id, &search_draft.hotkey) {
                Ok(id) => next_search_id = id,
                Err(message) => {
                    if let Some(state) = (*app_ptr).settings_state.as_mut() {
                        state.set_message(message, true);
                    }
                    invalidate_hwnd(hwnd);
                    return false;
                }
            }
        }
        // Phase 3: persist search.json first; roll back the reservation on error.
        let search_paths = (*app_ptr).search.paths.clone();
        if let Err(error) = store::save_search_settings(&search_paths, &search_draft) {
            if need_search_registration {
                hotkey::unregister((*app_ptr).search.panel_hwnd, next_search_id);
            }
            if let Some(state) = (*app_ptr).settings_state.as_mut() {
                state.set_message(format!("无法保存搜索面板设置：{error}"), true);
            }
            invalidate_hwnd(hwnd);
            return false;
        }
        // Phase 4: persist desktop settings, including its hotkey registration.
        let previous_search = (*app_ptr).search.settings.clone();
        if let Err(error) = crate::save_desktop_settings(app_ptr, desktop_draft.clone()) {
            let _ = store::save_search_settings(&search_paths, &previous_search);
            if need_search_registration {
                hotkey::unregister((*app_ptr).search.panel_hwnd, next_search_id);
            }
            if let Some(state) = (*app_ptr).settings_state.as_mut() {
                state.set_message(error, true);
            }
            invalidate_hwnd(hwnd);
            return false;
        }
        // Phase 5: commit the search hotkey and in-memory search settings.
        {
            let search = &mut *(*app_ptr).search;
            if need_search_registration {
                hotkey::commit(
                    search.panel_hwnd,
                    previous_hotkey_id,
                    previous_hotkey_registered,
                    next_search_id,
                );
                search.hotkey_id = next_search_id;
                search.hotkey_registered = true;
            }
            search.settings = search_draft.clone();
            search.wallpaper_info = None;
            crate::logging::info("search", "search settings saved");
            search.apply_saved_settings();
        }
        if let Some(state) = (*app_ptr).settings_state.as_mut() {
            let edits_changed_by_normalization =
                serde_json::to_value(&state.draft).ok() != serde_json::to_value(&search_draft).ok();
            state.draft = search_draft;
            state.saved = state.draft.clone();
            state.desktop = desktop_draft;
            state.desktop_saved = state.desktop.clone();
            state.edits_dirty |= edits_changed_by_normalization;
            state.capturing = None;
            state.page_cache = None;
            state.clear_message();
        }
        crate::logging::info("settings", "settings saved");
        sync_edits(app_ptr);
        invalidate_hwnd(hwnd);
        true
    }
}

pub fn invalidate_hwnd(hwnd: HWND) {
    if !hwnd.is_null() {
        unsafe { InvalidateRect(hwnd, null_mut(), 0) };
    }
}

/// Called when the settings window is created: fills wallpaper list and dims.
pub fn initialize_state(state: &mut SettingsState, paths: &StoragePaths) {
    refresh_wallpaper_state(state, paths);
    refresh_desktop_wallpaper_dims(state);
    if state.section == Section::System { state.refresh_autostart(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::layout::{Route, ToggleId, WINDOW_LOGICAL_H, WINDOW_LOGICAL_W};

    fn state(section: Section, page: usize, scale: f32, height: i32) -> SettingsState {
        SettingsState::new(
            null_mut(), Settings::default(), SearchSettings::default(), false, scale,
            px(scale, WINDOW_LOGICAL_W), px(scale, height),
            &StoragePaths::discover().expect("storage locations"), Route::new(section, page),
        )
    }

    #[test]
    fn keyboard_order_includes_every_control_and_reveals_scrolled_targets() {
        for scale in [0.75f32, 1.0, 1.25, 1.5, 2.0] {
            for section in Section::ALL {
                for page_id in 0..section.page_count() {
                    let mut state = state(section, page_id, scale, 600);
                    let layout = layout::compute(state.client_w, state.client_h, scale);
                    let page = layout::build_page(&state, &layout);
                    let targets = keyboard_targets(&state, &layout, &page);
                    let mut seen = HashSet::new();
                    assert!(targets.iter().all(|(target, _)| seen.insert(*target)));
                    for (target, _) in &page.focus_targets {
                        assert!(seen.contains(target), "{target:?} is keyboard reachable");
                    }
                    let last = page.focus_targets.last().map(|(target, _)| *target);
                    if let Some(target) = last {
                        reveal_target(&mut state, &layout, &page, target);
                        let visible = layout::build_page(&state, &layout);
                        assert!(focused_rect(&state, &layout, &visible, target).is_some(),
                            "{target:?} is visible after keyboard navigation");
                    }
                }
            }
        }
        let state = state(Section::Search, 1, 1.0, WINDOW_LOGICAL_H);
        let layout = layout::compute(state.client_w, state.client_h, state.scale);
        let page = layout::build_page(&state, &layout);
        let targets = keyboard_targets(&state, &layout, &page);
        for field in [FieldId::EngineSearch, FieldId::EngineName, FieldId::EngineUrl, FieldId::EngineFilters] {
            assert!(targets.iter().any(|(target, _)| *target == Target::Field(field)));
        }
    }

    #[test]
    fn slider_input_preserves_bounds_and_refreshes_values_in_the_cached_page() {
        let ids = [
            SliderId::CornerRadius, SliderId::Dim, SliderId::PanelShadowOpacity,
            SliderId::PanelShadowBlur, SliderId::PanelShadowY, SliderId::IconSize,
            SliderId::IconRadius, SliderId::ClockSize, SliderId::ShadowBlur, SliderId::ShadowY,
            SliderId::ShadowOpacity, SliderId::DesktopIconSize, SliderId::DesktopIconRadius,
            SliderId::IconOpacity, SliderId::IconGap, SliderId::NameSize,
        ];
        let track = RECT { left: 100, top: 0, right: 500, bottom: 32 };
        let mut state = state(Section::Desktop, 1, 1.0, WINDOW_LOGICAL_H);
        for id in ids {
            let (min, max) = slider_limits(id);
            apply_slider(&mut state, id, track, 0);
            assert_eq!(slider_value(&state, id), min);
            apply_slider(&mut state, id, track, 900);
            assert_eq!(slider_value(&state, id), max);
            set_slider_value(&mut state, id, min + 1);
            assert_eq!(slider_value(&state, id), min + 1);
        }
        let layout = layout::compute(state.client_w, state.client_h, state.scale);
        let mut page = layout::build_page(&state, &layout);
        refresh_slider_widget(&mut page, SliderId::ClockSize, 47);
        assert!(page.widgets.iter().any(|widget| matches!(&widget.kind,
            layout::WidgetKind::Slider { target, value: 47, display, .. }
                if *target == Target::Slider(SliderId::ClockSize) && display == "47 px")));
    }

    #[test]
    fn release_cancels_outside_controls_and_keeps_nested_wallpaper_actions_distinct() {
        let target = Target::Toggle(ToggleId::ClockShow);
        assert_eq!(released_target(Some(target), Some(target)), Some(target));
        assert_eq!(released_target(Some(target), None), None);
        assert_eq!(released_target(Some(target), Some(Target::Toggle(ToggleId::ShowNames))), None);
        assert_eq!(released_target(Some(Target::Slider(SliderId::ClockSize)), Some(Target::Slider(SliderId::ClockSize))), None);
        let mut state = state(Section::Search, 0, 1.0, WINDOW_LOGICAL_H);
        state.wallpapers = vec!["search/wallpapers/sample.png".into()];
        let layout = layout::compute(state.client_w, state.client_h, state.scale);
        let page = layout::build_page(&state, &layout);
        let (_, badge) = page.hits.iter().find(|(target, _)| *target == Target::DeleteWallpaper(0)).expect("delete badge");
        assert_eq!(target_at(&state, &layout, &page, (badge.left + badge.right) / 2, (badge.top + badge.bottom) / 2)
            .map(|(target, _)| target), Some(Target::DeleteWallpaper(0)));
        assert_eq!(released_target(Some(Target::WallpaperThumb(0)), Some(Target::DeleteWallpaper(0))), None);
    }

    #[test]
    fn field_focus_bounds_cover_the_outer_frame_and_hover_clears_outside() {
        for scale in [0.75f32, 1.0, 1.25, 1.5, 2.0] {
            let mut state = state(Section::Search, 1, scale, WINDOW_LOGICAL_H);
            let layout = layout::compute(state.client_w, state.client_h, scale);
            let page = layout::build_page(&state, &layout);
            let target = Target::Field(FieldId::EngineSearch);
            let frame = focused_rect(&state, &layout, &page, target).expect("search field frame");
            let edit = page.fields.iter().find(|(id, _, _)| *id == FieldId::EngineSearch).expect("search edit").1;
            assert!(frame.left < edit.left);
            assert!(frame.top < edit.top);
            let hit = target_at(&state, &layout, &page, frame.left + layout.px(3), (frame.top + frame.bottom) / 2);
            assert_eq!(hit.map(|(target, _)| target), Some(target));
            let slider = Target::Slider(SliderId::ClockSize);
            state.hover = Some(slider);
            state.hover_rect = Some(frame);
            let dirty = update_hover(&mut state, None);
            assert_eq!(dirty.len(), 1);
            assert!(state.hover.is_none() && state.hover_rect.is_none());
            assert!(update_hover(&mut state, hit).is_empty());
            assert!(state.hover.is_none(), "native fields keep focus feedback separate from hover");
        }
    }

    #[test]
    fn high_resolution_wheel_input_preserves_fractional_distance() {
        for scale in [0.75f32, 1.0, 1.25, 1.5, 2.0] {
            let mut state = state(Section::Desktop, 0, scale, WINDOW_LOGICAL_H);
            let step = px(scale, 48);
            let down: i32 = (0..10).map(|_| wheel_distance(&mut state, -12, step)).sum();
            assert_eq!(down, -step);
            assert_eq!(state.wheel_remainder, 0);
            let up: i32 = (0..120).map(|_| wheel_distance(&mut state, 1, step)).sum();
            assert_eq!(up, step);
            assert_eq!(state.wheel_remainder, 0);
            assert_eq!(wheel_distance(&mut state, 240, step), step * 2);
        }
    }
}
