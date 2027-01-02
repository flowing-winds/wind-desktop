use windows_sys::Win32::Foundation::{POINT, RECT};
use windows_sys::Win32::Graphics::GdiPlus::{
    GpGraphics, RectF, StringAlignmentCenter, StringAlignmentNear,
};

use crate::ui;

const MENU_WIDTH: i32 = 232;
const ROW_HEIGHT: i32 = 32;
const PADDING: i32 = 6;
const SEPARATOR_HEIGHT: i32 = 10;
const CORNER_RADIUS: i32 = 12;
const SURFACE: u32 = 0xFFFA_FAFC;
const BORDER: u32 = 0xFFE2_E4E8;
const INK: u32 = 0xFF27_292D;
const ACCENT: u32 = 0xFF00_7AFF;
const WHITE: u32 = 0xFFFF_FFFF;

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
    const ALL: [Self; 6] = [
        Self::AddFile,
        Self::AddFolder,
        Self::AddUrl,
        Self::Overview,
        Self::Search,
        Self::Settings,
    ];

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
            RECT {
                left: p(PADDING),
                top: p(top),
                right: width - p(PADDING),
                bottom: p(top + ROW_HEIGHT),
            }
        });
        Self { dpi, width, height, rows }
    }

    fn px(&self, value: i32) -> i32 {
        crate::scale_px(value, self.dpi)
    }

    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        self.rows.iter().position(|rect| {
            x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
        })
    }

    fn position(&self, cursor: POINT, work: RECT) -> POINT {
        let x = if cursor.x + self.width <= work.right {
            cursor.x
        } else {
            cursor.x - self.width
        };
        let y = if cursor.y + self.height <= work.bottom {
            cursor.y
        } else {
            cursor.y - self.height
        };
        POINT {
            x: x.clamp(work.left, (work.right - self.width).max(work.left)),
            y: y.clamp(work.top, (work.bottom - self.height).max(work.top)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyResult {
    Handled,
    Dismiss,
    Activate(Action),
}

/// Menu content drawn directly over the launcher canvas. The base canvas remains
/// visible through the antialiased rounded corners, matching the other dialogs.
pub struct MenuOverlay {
    layout: Layout,
    origin: POINT,
    selection: Option<usize>,
    pressed: Option<usize>,
}

impl MenuOverlay {
    pub fn new(dpi: u32, cursor: POINT, client: RECT) -> Self {
        let layout = Layout::new(dpi);
        let origin = layout.position(cursor, client);
        Self {
            layout,
            origin,
            selection: None,
            pressed: None,
        }
    }

    /// Dirty bounds for repainting the menu and its antialiased shadow.
    pub fn bounds(&self, client: RECT) -> RECT {
        RECT {
            left: self.origin.x.max(client.left),
            top: self.origin.y.max(client.top),
            right: (self.origin.x + self.layout.width + self.layout.px(3)).min(client.right),
            bottom: (self.origin.y + self.layout.height + self.layout.px(5)).min(client.bottom),
        }
    }

    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.origin.x
            && x < self.origin.x + self.layout.width
            && y >= self.origin.y
            && y < self.origin.y + self.layout.height
    }

    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        self.layout.hit(x - self.origin.x, y - self.origin.y)
    }

    pub fn mouse_move(&mut self, x: i32, y: i32) -> bool {
        let selection = self.hit(x, y);
        if self.selection == selection {
            return false;
        }
        self.selection = selection;
        true
    }

    /// Returns true when a press outside the menu dismissed it.
    pub fn mouse_down(&mut self, x: i32, y: i32) -> bool {
        if !self.contains(x, y) {
            return true;
        }
        self.pressed = self.hit(x, y);
        if self.selection != self.pressed {
            self.selection = self.pressed;
        }
        false
    }

    pub fn mouse_up(&mut self, x: i32, y: i32) -> Option<Action> {
        let hit = self.hit(x, y);
        let action = (hit == self.pressed)
            .then_some(hit)
            .flatten()
            .and_then(|index| Action::ALL.get(index).copied());
        self.pressed = None;
        action
    }

    pub fn right_down(&mut self, x: i32, y: i32) {
        self.pressed = if self.contains(x, y) { self.hit(x, y) } else { None };
        self.selection = self.pressed;
    }

    pub fn right_up(&mut self, x: i32, y: i32) -> (bool, Option<Action>) {
        if !self.contains(x, y) {
            self.pressed = None;
            return (true, None);
        }
        let hit = self.hit(x, y);
        let action = (hit == self.pressed)
            .then_some(hit)
            .flatten()
            .and_then(|index| Action::ALL.get(index).copied());
        self.pressed = None;
        (action.is_some(), action)
    }

    pub fn wheel(&mut self, delta: i32) {
        if delta == 0 {
            return;
        }
        let backwards = delta > 0;
        self.selection = Some(match (self.selection, backwards) {
            (Some(index), false) => (index + 1) % Action::ALL.len(),
            (Some(index), true) => (index + Action::ALL.len() - 1) % Action::ALL.len(),
            (None, false) => 0,
            (None, true) => Action::ALL.len() - 1,
        });
        self.pressed = None;
    }

    pub fn key_down(&mut self, key: u16, control: bool, shift: bool) -> KeyResult {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            VK_DOWN, VK_END, VK_ESCAPE, VK_F, VK_HOME, VK_RETURN, VK_SPACE, VK_TAB, VK_UP,
        };

        match key {
            VK_ESCAPE => KeyResult::Dismiss,
            VK_UP => {
                self.move_selection(true);
                KeyResult::Handled
            }
            VK_DOWN => {
                self.move_selection(false);
                KeyResult::Handled
            }
            VK_TAB => {
                self.move_selection(shift);
                KeyResult::Handled
            }
            VK_HOME => {
                self.selection = Some(0);
                KeyResult::Handled
            }
            VK_END => {
                self.selection = Some(Action::ALL.len() - 1);
                KeyResult::Handled
            }
            VK_RETURN | VK_SPACE => self
                .selection
                .and_then(|index| Action::ALL.get(index).copied())
                .map(KeyResult::Activate)
                .unwrap_or(KeyResult::Handled),
            VK_F if control => KeyResult::Activate(Action::Search),
            _ => KeyResult::Handled,
        }
    }

    fn move_selection(&mut self, backwards: bool) {
        self.pressed = None;
        self.selection = Some(match (self.selection, backwards) {
            (Some(index), false) => (index + 1) % Action::ALL.len(),
            (Some(index), true) => (index + Action::ALL.len() - 1) % Action::ALL.len(),
            (None, false) => 0,
            (None, true) => Action::ALL.len() - 1,
        });
    }

    pub fn paint(&self, graphics: *mut GpGraphics, face: &[u16]) {
        let layout = &self.layout;
        let left = self.origin.x;
        let top = self.origin.y;
        let radius = layout.px(CORNER_RADIUS);
        let shadow = 0x260F_172A;
        let stroke = layout.dpi as f32 / 96.0;

        ui::fill_round_rect(
            graphics,
            left + layout.px(2),
            top + layout.px(4),
            left + layout.width + layout.px(2),
            top + layout.height + layout.px(4),
            radius,
            shadow,
        );
        ui::fill_round_rect(
            graphics,
            left,
            top,
            left + layout.width,
            top + layout.height,
            radius,
            SURFACE,
        );
        ui::stroke_round_rect(
            graphics,
            left,
            top,
            left + layout.width - 1,
            top + layout.height - 1,
            radius,
            BORDER,
            stroke,
        );

        let separator_y = top + layout.px(PADDING + ROW_HEIGHT * 3 + SEPARATOR_HEIGHT / 2);
        ui::draw_line(
            graphics,
            left + layout.px(14),
            separator_y,
            left + layout.width - layout.px(14),
            separator_y,
            BORDER,
            stroke,
        );

        for (index, action) in Action::ALL.iter().enumerate() {
            let row = layout.rows[index];
            let row_left = left + row.left;
            let row_top = top + row.top;
            let row_right = left + row.right;
            let row_bottom = top + row.bottom;
            let selected = self.selection == Some(index);
            if selected {
                ui::fill_round_rect(
                    graphics,
                    row_left,
                    row_top,
                    row_right,
                    row_bottom,
                    layout.px(7),
                    ACCENT,
                );
            }
            let text_left = row_left + layout.px(14);
            ui::draw_text_cached(
                graphics,
                face,
                layout.px(14),
                false,
                action.label(),
                RectF {
                    X: text_left as f32,
                    Y: row_top as f32,
                    Width: (row_right - layout.px(12) - text_left) as f32,
                    Height: (row_bottom - row_top) as f32,
                },
                if selected { WHITE } else { INK },
                StringAlignmentNear,
                StringAlignmentCenter,
                false,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_dimensions_hit_rows_and_fit_client_at_common_dpis() {
        for dpi in [96, 120, 144, 192] {
            let layout = Layout::new(dpi);
            assert_eq!(
                (layout.width, layout.height),
                (crate::scale_px(232, dpi), crate::scale_px(214, dpi))
            );
            let client = RECT { left: 0, top: 0, right: 1280, bottom: 720 };
            let origin = layout.position(POINT { x: 1270, y: 710 }, client);
            assert!(origin.x >= client.left && origin.y >= client.top);
            assert!(origin.x + layout.width <= client.right);
            assert!(origin.y + layout.height <= client.bottom);
            for (index, row) in layout.rows.iter().enumerate() {
                assert_eq!(
                    layout.hit((row.left + row.right) / 2, (row.top + row.bottom) / 2),
                    Some(index)
                );
            }
            assert_eq!(
                layout.hit(
                    layout.width / 2,
                    (layout.rows[2].bottom + layout.rows[3].top) / 2
                ),
                None
            );
        }
    }

    #[test]
    fn overlay_keeps_mouse_and_keyboard_actions_inside_menu() {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_RETURN};

        let client = RECT { left: 0, top: 0, right: 1280, bottom: 720 };
        let mut menu = MenuOverlay::new(96, POINT { x: 20, y: 20 }, client);
        assert!(menu.mouse_move(30, 35));
        assert!(!menu.mouse_down(30, 35));
        assert_eq!(menu.mouse_up(30, 35), Some(Action::AddFile));

        let mut menu = MenuOverlay::new(96, POINT { x: 20, y: 20 }, client);
        menu.right_down(30, 35);
        assert_eq!(menu.right_up(30, 35), (true, Some(Action::AddFile)));
        menu.right_down(500, 500);
        assert_eq!(menu.right_up(500, 500), (true, None));

        let mut menu = MenuOverlay::new(96, POINT { x: 20, y: 20 }, client);
        assert_eq!(menu.key_down(VK_DOWN, false, false), KeyResult::Handled);
        assert_eq!(menu.key_down(VK_RETURN, false, false), KeyResult::Activate(Action::AddFile));
    }

    #[test]
    fn menu_dirty_bounds_include_shadow_and_stay_inside_client() {
        let client = RECT { left: 0, top: 0, right: 1280, bottom: 720 };
        let menu = MenuOverlay::new(144, POINT { x: 1270, y: 710 }, client);
        let bounds = menu.bounds(client);
        assert!(bounds.left >= client.left && bounds.top >= client.top);
        assert!(bounds.right <= client.right && bounds.bottom <= client.bottom);
        assert_eq!(bounds.right, client.right);
        assert_eq!(bounds.bottom, client.bottom);

        let menu = MenuOverlay::new(96, POINT { x: 20, y: 20 }, client);
        let bounds = menu.bounds(client);
        assert_eq!(bounds.left, 20);
        assert_eq!(bounds.top, 20);
        assert_eq!(bounds.right, 20 + MENU_WIDTH + 3);
        assert_eq!(bounds.bottom, 20 + 214 + 5);
    }
}
