//! Compact launcher menu with its own rounded window and DPI-scaled layout.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromPoint,
    UpdateWindow, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, PAINTSTRUCT, SRCCOPY,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipCreateFromHDC, GdipCreatePen1, GdipDeleteGraphics, GdipDeletePen, GdipDrawArc,
    GdipDrawEllipse, GdipDrawLine, GdipSetPixelOffsetMode, GdipSetSmoothingMode, GpGraphics,
    GpPen, PixelOffsetModeNone, RectF, SmoothingModeAntiAlias,
    StringAlignmentCenter, StringAlignmentNear, UnitPixel,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, GetKeyState, ReleaseCapture, SetCapture, SetFocus, VK_CONTROL, VK_DOWN,
    VK_END, VK_ESCAPE, VK_F, VK_HOME, VK_RETURN, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, IsWindow, IsWindowVisible, LoadCursorW, PostQuitMessage,
    RegisterClassW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    TranslateMessage, CREATESTRUCTW, CS_DROPSHADOW, GWLP_USERDATA, IDC_ARROW, MSG,
    SWP_NOACTIVATE, SWP_NOZORDER, SW_SHOWNORMAL, WA_INACTIVE, WM_ACTIVATE, WM_CANCELMODE,
    WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND,
    WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCCREATE, WM_PAINT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN,
    WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::ui::{self, bitmap::Bitmap};

const CLASS_NAME: &str = "WindDesktop.LauncherMenu";
const MENU_WIDTH: i32 = 232;
const ROW_HEIGHT: i32 = 32;
const PADDING: i32 = 6;
const SEPARATOR_HEIGHT: i32 = 10;
const CORNER_RADIUS: i32 = 12;
const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWCP_ROUND: i32 = 2;
const SURFACE: u32 = 0xFFFA_FAFC;
const BORDER: u32 = 0xFFE2_E4E8;
const INK: u32 = 0xFF27_292D;
const ICON: u32 = 0xFF5B_6068;
const ACCENT: u32 = 0xFF00_7AFF;
const WHITE: u32 = 0xFFFF_FFFF;

static CLASS_REGISTERED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    AddFile,
    AddFolder,
    AddUrl,
    Overview,
    Search,
    Settings,
}

impl Action {
    const ALL: [Self; 6] = [Self::AddFile, Self::AddFolder, Self::AddUrl,
        Self::Overview, Self::Search, Self::Settings];

    fn label(self) -> &'static str {
        match self {
            Self::AddFile => "添加文件",
            Self::AddFolder => "添加文件夹",
            Self::AddUrl => "添加网址",
            Self::Overview => "屏幕总览",
            Self::Search => "搜索",
            Self::Settings => "设置",
        }
    }
}

struct Layout {
    dpi: u32,
    width: i32,
    height: i32,
    rows: [RECT; 6],
}

impl Layout {
    fn new(dpi: u32) -> Self {
        let dpi = dpi.max(96);
        let p = |value| crate::scale_px(value, dpi);
        let width = p(MENU_WIDTH);
        let height = p(PADDING * 2 + ROW_HEIGHT * 6 + SEPARATOR_HEIGHT);
        let rows = std::array::from_fn(|index| {
            let top = PADDING + ROW_HEIGHT * index as i32
                + if index >= 3 { SEPARATOR_HEIGHT } else { 0 };
            RECT { left: p(PADDING), top: p(top), right: width - p(PADDING), bottom: p(top + ROW_HEIGHT) }
        });
        Self { dpi, width, height, rows }
    }

    fn px(&self, value: i32) -> i32 { crate::scale_px(value, self.dpi) }

    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        self.rows.iter().position(|rect|
            x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom)
    }

    fn position(&self, cursor: POINT, work: RECT) -> POINT {
        let x = if cursor.x + self.width <= work.right { cursor.x } else { cursor.x - self.width };
        let y = if cursor.y + self.height <= work.bottom { cursor.y } else { cursor.y - self.height };
        POINT {
            x: x.clamp(work.left, (work.right - self.width).max(work.left)),
            y: y.clamp(work.top, (work.bottom - self.height).max(work.top)),
        }
    }
}

struct MenuState {
    layout: Layout,
    selection: Option<usize>,
    pressed: Option<usize>,
    command: Option<Action>,
    done: bool,
    face: Vec<u16>,
    buffer: Option<Bitmap>,
}

impl MenuState {
    fn select(&mut self, hwnd: HWND, selection: Option<usize>) {
        if self.selection != selection {
            self.selection = selection;
            unsafe { InvalidateRect(hwnd, null_mut(), 0); }
        }
    }

    fn move_selection(&mut self, hwnd: HWND, backwards: bool) {
        self.pressed = None;
        self.select(hwnd, Some(match (self.selection, backwards) {
            (Some(index), false) => (index + 1) % Action::ALL.len(),
            (Some(index), true) => (index + Action::ALL.len() - 1) % Action::ALL.len(),
            (None, false) => 0,
            (None, true) => Action::ALL.len() - 1,
        }));
    }

    fn activate(&mut self, index: Option<usize>) {
        if let Some(action) = index.and_then(|index| Action::ALL.get(index)).copied() {
            self.command = Some(action);
            self.done = true;
        }
    }
}

fn register_class() -> Result<(), String> {
    if CLASS_REGISTERED.load(Ordering::SeqCst) { return Ok(()); }
    unsafe {
        let class_name = ui::wide(CLASS_NAME);
        let mut class: WNDCLASSW = zeroed();
        class.style = CS_DROPSHADOW;
        class.lpfnWndProc = Some(menu_proc);
        class.hInstance = GetModuleHandleW(null_mut());
        class.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        class.lpszClassName = class_name.as_ptr();
        if RegisterClassW(&class) == 0 { return Err("无法注册右键菜单窗口。".into()); }
    }
    CLASS_REGISTERED.store(true, Ordering::SeqCst);
    Ok(())
}

fn draw_icon(graphics: *mut GpGraphics, action: Action, row: RECT, layout: &Layout, color: u32) {
    let size = layout.px(20) as f32;
    let x = row.left as f32 + layout.px(10) as f32;
    let y = (row.top + row.bottom - size as i32) as f32 / 2.0;
    let unit = size / 24.0;
    let p = |value: i32| value as f32 * unit;
    let stroke = 2.0 * layout.dpi as f32 / 96.0;
    unsafe {
        let mut pen: *mut GpPen = null_mut();
        if GdipCreatePen1(color, stroke, UnitPixel, &mut pen) != 0 || pen.is_null() { return; }

        let line = |x1: i32, y1: i32, x2: i32, y2: i32| {
            GdipDrawLine(graphics, pen, x + p(x1), y + p(y1), x + p(x2), y + p(y2));
        };
        let polyline = |points: &[(f32, f32)]| {
            for pair in points.windows(2) {
                GdipDrawLine(graphics, pen, x + pair[0].0 * unit, y + pair[0].1 * unit,
                    x + pair[1].0 * unit, y + pair[1].1 * unit);
            }
        };
        let outline = |left: i32, top: i32, right: i32, bottom: i32, radius: i32| {
            if radius <= 0 {
                line(left, top, right, top);
                line(right, top, right, bottom);
                line(right, bottom, left, bottom);
                line(left, bottom, left, top);
            } else {
                let r = p(radius);
                let l = x + p(left);
                let t = y + p(top);
                let rr = x + p(right);
                let b = y + p(bottom);
                let d = r * 2.0;
                GdipDrawArc(graphics, pen, l, t, d, d, 180.0, 90.0);
                GdipDrawArc(graphics, pen, rr - d, t, d, d, 270.0, 90.0);
                GdipDrawArc(graphics, pen, rr - d, b - d, d, d, 0.0, 90.0);
                GdipDrawArc(graphics, pen, l, b - d, d, d, 90.0, 90.0);
                GdipDrawLine(graphics, pen, l + r, t, rr - r, t);
                GdipDrawLine(graphics, pen, rr, t + r, rr, b - r);
                GdipDrawLine(graphics, pen, rr - r, b, l + r, b);
                GdipDrawLine(graphics, pen, l, b - r, l, t + r);
            }
        };
        let ellipse = |left: i32, top: i32, right: i32, bottom: i32| {
            GdipDrawEllipse(graphics, pen, x + p(left), y + p(top), p(right - left), p(bottom - top));
        };

        match action {
            Action::AddFile => {
                polyline(&[(6.0, 2.0), (14.0, 2.0), (18.0, 6.0), (18.0, 22.0), (6.0, 22.0), (6.0, 2.0)]);
                polyline(&[(14.0, 2.0), (14.0, 6.0), (18.0, 6.0)]);
                line(9, 14, 15, 14);
                line(12, 11, 12, 17);
            }
            Action::AddFolder => {
                polyline(&[(2.0, 6.0), (9.0, 6.0), (11.0, 8.0), (22.0, 8.0), (22.0, 20.0), (2.0, 20.0), (2.0, 6.0)]);
                line(13, 14, 19, 14);
                line(16, 11, 16, 17);
            }
            Action::AddUrl => {
                outline(1, 6, 14, 14, 4);
                outline(9, 6, 22, 14, 4);
                line(7, 10, 16, 10);
                line(17, 19, 23, 19);
                line(20, 16, 20, 22);
            }
            Action::Overview => {
                for (left, top) in [(3, 3), (15, 3), (3, 15), (15, 15)] {
                    outline(left, top, left + 6, top + 6, 0);
                }
            }
            Action::Search => {
                ellipse(3, 3, 17, 17);
                line(15, 15, 22, 22);
            }
            Action::Settings => {
                let points: Vec<(f32, f32)> = (0..=32).map(|index| {
                    let radius = if matches!(index % 4, 1 | 2) { 11.0 } else { 9.0 };
                    let angle = index as f32 * std::f32::consts::TAU / 32.0;
                    (12.0 + radius * angle.cos(), 12.0 + radius * angle.sin())
                }).collect();
                polyline(&points);
                ellipse(8, 8, 16, 16);
            }
        }
        GdipDeletePen(pen);
    }
}

fn set_rounded_corners(hwnd: HWND) {
    let preference = DWMWCP_ROUND;
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE,
            &preference as *const i32 as *const _, size_of::<i32>() as u32);
    }
}

unsafe fn paint_menu(hwnd: HWND, state: &mut MenuState) {
    let mut paint: PAINTSTRUCT = zeroed();
    let hdc = BeginPaint(hwnd, &mut paint);
    let layout = &state.layout;
    if state.buffer.is_none() { state.buffer = Bitmap::new(layout.width, layout.height); }
    if let Some(buffer) = state.buffer.as_ref() {
        let mut graphics: *mut GpGraphics = null_mut();
        if GdipCreateFromHDC(buffer.hdc, &mut graphics) == 0 && !graphics.is_null() {
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeNone);
            ui::fill_rect(graphics, 0, 0, layout.width, layout.height, SURFACE);
            ui::stroke_round_rect(graphics, 0, 0, layout.width - 1, layout.height - 1,
                layout.px(CORNER_RADIUS), BORDER, layout.dpi as f32 / 96.0);
            let separator_y = layout.px(PADDING + ROW_HEIGHT * 3 + SEPARATOR_HEIGHT / 2);
            ui::draw_line(graphics, layout.px(14), separator_y, layout.width - layout.px(14),
                separator_y, BORDER, layout.dpi as f32 / 96.0);
            for (index, action) in Action::ALL.iter().enumerate() {
                let row = layout.rows[index];
                let selected = state.selection == Some(index);
                if selected {
                    ui::fill_round_rect(graphics, row.left, row.top, row.right, row.bottom,
                        layout.px(7), ACCENT);
                }
                draw_icon(graphics, *action, row, layout, if selected { WHITE } else { ICON });
                let left = row.left + layout.px(40);
                ui::draw_text_cached(graphics, &state.face, layout.px(14), false, action.label(),
                    RectF { X: left as f32, Y: row.top as f32,
                        Width: (row.right - layout.px(12) - left) as f32,
                        Height: (row.bottom - row.top) as f32 },
                    if selected { WHITE } else { INK }, StringAlignmentNear, StringAlignmentCenter, false);
            }
            GdipDeleteGraphics(graphics);
            BitBlt(hdc, 0, 0, layout.width, layout.height, buffer.hdc, 0, 0, SRCCOPY);
        }
    }
    EndPaint(hwnd, &paint);
}

fn mouse_point(lparam: LPARAM) -> (i32, i32) {
    let value = lparam as u32;
    ((value & 0xFFFF) as u16 as i16 as i32, (value >> 16) as u16 as i16 as i32)
}

unsafe extern "system" fn menu_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        return 1;
    }
    let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut MenuState;
    if state.is_null() { return DefWindowProcW(hwnd, message, wparam, lparam); }
    let state = &mut *state;
    match message {
        WM_ERASEBKGND => 1,
        WM_PAINT => { paint_menu(hwnd, state); 0 }
        WM_MOUSEMOVE => {
            let (x, y) = mouse_point(lparam);
            state.select(hwnd, state.layout.hit(x, y));
            0
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
            let (x, y) = mouse_point(lparam);
            state.pressed = state.layout.hit(x, y);
            state.select(hwnd, state.pressed);
            // Separators and padding are inert; an outside press dismisses.
            if x < 0 || y < 0 || x >= state.layout.width || y >= state.layout.height { state.done = true; }
            0
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let (x, y) = mouse_point(lparam);
            let hit = state.layout.hit(x, y);
            if hit == state.pressed { state.activate(hit); }
            state.pressed = None;
            0
        }
        WM_MOUSEWHEEL => {
            state.move_selection(hwnd, ((wparam >> 16) as u16 as i16) > 0);
            0
        }
        WM_KEYDOWN => {
            match wparam as u16 {
                VK_UP => state.move_selection(hwnd, true),
                VK_DOWN => state.move_selection(hwnd, false),
                VK_TAB => state.move_selection(hwnd, GetKeyState(VK_SHIFT as i32) < 0),
                VK_HOME => state.select(hwnd, Some(0)),
                VK_END => state.select(hwnd, Some(Action::ALL.len() - 1)),
                VK_RETURN | VK_SPACE => state.activate(state.selection),
                VK_F if GetKeyState(VK_CONTROL as i32) < 0 => { state.command = Some(Action::Search); state.done = true; }
                VK_ESCAPE => state.done = true,
                _ => {}
            }
            0
        }
        WM_ACTIVATE if wparam & 0xFFFF == WA_INACTIVE as usize => { state.done = true; 0 }
        WM_CAPTURECHANGED if lparam as HWND != hwnd => { state.done = true; 0 }
        WM_CLOSE | WM_CANCELMODE | WM_KILLFOCUS | WM_SYSKEYDOWN | WM_MBUTTONDOWN | WM_DPICHANGED | WM_DESTROY => {
            state.done = true;
            0
        }
        WM_CHAR => 0,
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

pub fn show(owner: HWND, cursor: POINT) -> Result<Option<Action>, String> {
    register_class()?;
    let mut state = Box::new(MenuState { layout: Layout::new(96), selection: None,
        pressed: None, command: None, done: false, face: ui::wide("Microsoft YaHei UI"), buffer: None });
    unsafe {
        let class_name = ui::wide(CLASS_NAME);
        SetForegroundWindow(owner);
        // Create on the cursor's monitor before measuring: scale exactly once
        // using the popup's DPI, which can differ from the launcher's monitor.
        let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, class_name.as_ptr(), class_name.as_ptr(), WS_POPUP,
            cursor.x, cursor.y, 1, 1, owner, null_mut(), GetModuleHandleW(null_mut()),
            &mut *state as *mut MenuState as *const c_void);
        if hwnd.is_null() { return Err("无法创建右键菜单窗口。".into()); }
        state.layout = Layout::new(GetDpiForWindow(hwnd));
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST), &mut info) == 0 {
            DestroyWindow(hwnd);
            return Err("无法获取菜单所在屏幕的工作区。".into());
        }
        let position = state.layout.position(cursor, info.rcWork);
        SetWindowPos(hwnd, null_mut(), position.x, position.y, state.layout.width, state.layout.height,
            SWP_NOZORDER | SWP_NOACTIVATE);
        set_rounded_corners(hwnd);
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
        SetCapture(hwnd);
        UpdateWindow(hwnd);
        let mut quit = None;
        while !state.done {
            let mut message: MSG = zeroed();
            let result = GetMessageW(&mut message, null_mut(), 0, 0);
            if result <= 0 {
                if result == 0 { quit = Some(message.wParam as i32); }
                break;
            }
            TranslateMessage(&message);
            DispatchMessageW(&message);
            if IsWindow(owner) == 0 || IsWindowVisible(owner) == 0 { state.done = true; }
        }
        if GetCapture() == hwnd { ReleaseCapture(); }
        DestroyWindow(hwnd);
        // Dismissal must not reactivate an app after Alt+Tab or an outside click.
        // Destroying an active owned popup restores focus to its owner normally.
        if let Some(code) = quit { PostQuitMessage(code); }
        Ok(state.command)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_menu_rows_and_separator_follow_each_monitor_dpi() {
        for dpi in [96, 120, 144, 192] {
            let layout = Layout::new(dpi);
            assert_eq!((layout.width, layout.height), (crate::scale_px(232, dpi), crate::scale_px(214, dpi)));
            for (index, row) in layout.rows.iter().enumerate() {
                assert_eq!(layout.hit((row.left + row.right) / 2, (row.top + row.bottom) / 2), Some(index));
                assert!(row.left > 0 && row.right < layout.width && row.top > 0 && row.bottom < layout.height);
            }
            assert_eq!(layout.hit(layout.width / 2, (layout.rows[2].bottom + layout.rows[3].top) / 2), None);
            assert_eq!(layout.hit(-1, 10), None);
            assert_eq!(layout.hit(layout.width, 10), None);
        }
    }

    #[test]
    fn popup_stays_inside_negative_coordinate_monitors_and_screen_edges() {
        let work = RECT { left: -1920, top: -200, right: 0, bottom: 840 };
        for dpi in [96, 120, 144, 192] {
            let layout = Layout::new(dpi);
            for cursor in [POINT { x: -1919, y: -199 }, POINT { x: -1, y: 839 }, POINT { x: -960, y: 400 }] {
                let position = layout.position(cursor, work);
                assert!(position.x >= work.left && position.x + layout.width <= work.right);
                assert!(position.y >= work.top && position.y + layout.height <= work.bottom);
            }
        }
    }
}
