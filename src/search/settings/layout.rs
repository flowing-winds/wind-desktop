use std::path::Path;

use windows_sys::Win32::Foundation::RECT;

use crate::search::model::{SearchEngine, SearchSettings};
use crate::search::panel::px;
use crate::search::settings::model::{FieldId, SettingsState};
use crate::web_icons::WebIconSource;

pub const PAGE_COUNT: usize = 5;
/// Sidebar display order (page indices): wallpaper, icons, engines, keys, data.
pub const NAV_ORDER: [usize; PAGE_COUNT] = [0, 2, 1, 3, 4];
/// Indexed by page id.
pub const NAV_LABELS: [&str; PAGE_COUNT] = ["壁纸与外观", "搜索引擎", "图标样式", "快捷键", "数据管理"];
pub const PAGE_TITLES: [&str; PAGE_COUNT] = ["壁纸与外观", "搜索引擎", "图标样式", "快捷键", "数据管理"];
pub const PAGE_HINTS: [&str; PAGE_COUNT] = [
    "打造属于你的搜索面板，所有调整都将实时预览。",
    "管理常用搜索服务、快捷别名和显示顺序。",
    "调整搜索引擎图标的外观与展示效果。",
    "设置唤出搜索面板的快捷键及相关行为。",
    "管理本地配置、资源与设置备份。",
];
pub const NAV_SECTIONS: [&str; 3] = ["个性化", "功能设置", "系统"];
pub const FIT_OPTIONS: [&str; 3] = ["填充", "适应", "拉伸"];
pub const FIT_KEYS: [&str; 3] = ["cover", "contain", "stretch"];
pub const SIZE_MODE_OPTIONS: [&str; 2] = ["跟随壁纸", "固定尺寸"];
pub const SIZE_MODE_KEYS: [&str; 2] = ["wallpaper", "fixed"];
pub const ICON_SOURCE_LABELS: [&str; 3] = ["Favicons.page", "Twenty Icons", "Google"];

pub const WINDOW_LOGICAL_W: i32 = 1280;
pub const WINDOW_LOGICAL_H: i32 = 720;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Glyph {
    Wind,
    Image,
    Images,
    Grid,
    Search,
    Keyboard,
    Database,
    Sliders,
    Scan,
    Plus,
    Shapes,
    Refresh,
    MousePointer,
    HardDrive,
    Archive,
    AlertTriangle,
    Lock,
    FileJson,
    Check,
    X,
    RotateCcw,
    Upload,
    Download,
    Folder,
    Trash,
    ArrowUp,
    ArrowDown,
    Sparkles,
    Eraser,
    Info,
    Pencil,
    Grip,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum PillTone {
    Neutral,
    Green,
    Accent,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum ButtonStyle {
    Primary,
    Secondary,
    Danger,
}

#[derive(Clone)]
pub struct ButtonSpec {
    pub target: Target,
    pub label: String,
    pub style: ButtonStyle,
    pub glyph: Option<Glyph>,
    pub width: i32,
    pub disabled: bool,
}

pub struct PlacedButton {
    pub rect: RECT,
    pub spec: ButtonSpec,
}

#[derive(Clone)]
pub enum BetweenControl {
    Toggle { target: Target, on: bool },
    Button { target: Target, label: String, style: ButtonStyle, glyph: Option<Glyph> },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum ToggleId {
    AutoCopy,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SegmentId {
    Fit,
    SizeMode,
    IconSource,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SliderId {
    CornerRadius,
    Dim,
    IconSize,
    IconRadius,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum ButtonId {
    PickWallpaper,
    ClearWallpaper,
    NewEngine,
    ResetEngines,
    ImportLegacy,
    MoveEngineUp,
    MoveEngineDown,
    ToggleEngineEnabled,
    DeleteEngine,
    FetchIcon,
    PickIcon,
    ClearIcon,
    FillMissingIcons,
    CaptureHotkey,
    OpenDataDir,
    ExportConfig,
    ResetAll,
    ResetPage,
    Cancel,
    Save,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Target {
    Page(usize),
    Toggle(ToggleId),
    Segment(SegmentId, usize),
    Slider(SliderId),
    Button(ButtonId),
    EngineRow(usize),
    WallpaperThumb(usize),
    DeleteWallpaper(usize),
    Field(FieldId),
}

pub struct Layout {
    pub scale: f32,
    pub client_w: i32,
    pub client_h: i32,
    pub sidebar_w: i32,
    pub brand_logo: RECT,
    pub brand_name: RECT,
    pub brand_sub: RECT,
    pub nav: [RECT; PAGE_COUNT],
    pub nav_sections: [RECT; 3],
    pub nav_seps: [i32; 2],
    pub side_tip: RECT,
    pub side_keys: RECT,
    pub version: RECT,
    pub content: RECT,
    pub title: RECT,
    pub hint: RECT,
    pub reset_button: RECT,
    pub body: RECT,
    pub wall_left: RECT,
    pub wall_preview: RECT,
    pub preview_head: RECT,
    pub stage: RECT,
    pub preview_info: RECT,
    pub preview_note: RECT,
    pub engine_list_card: RECT,
    pub engine_list_header: RECT,
    pub engine_list_view: RECT,
    pub engine_list_footer: RECT,
    pub engine_editor: RECT,
    pub narrow: RECT,
    pub footer_top: i32,
    pub save_state: RECT,
    pub message: RECT,
    pub cancel: RECT,
    pub save: RECT,
    pub row_h: i32,
}

impl Layout {
    pub fn px(&self, value: i32) -> i32 {
        px(self.scale, value)
    }
}

fn zero_rect() -> RECT {
    RECT { left: 0, top: 0, right: 0, bottom: 0 }
}

pub fn compute(client_w: i32, client_h: i32, scale: f32) -> Layout {
    let p = |value: i32| px(scale, value);
    let sidebar_w = p(220);
    let footer_h = p(64);
    let footer_top = client_h - footer_h;

    // Sidebar brand
    let logo_size = p(38);
    let brand_logo = RECT {
        left: p(18),
        top: p(22),
        right: p(18) + logo_size,
        bottom: p(22) + logo_size,
    };
    let brand_name = RECT {
        left: brand_logo.right + p(10),
        top: p(20),
        right: sidebar_w - p(8),
        bottom: p(20) + p(22),
    };
    let brand_sub = RECT {
        left: brand_name.left,
        top: brand_name.bottom - p(2),
        right: brand_name.right,
        bottom: brand_name.bottom + p(16),
    };

    // Sidebar navigation
    let nav_left = p(14);
    let nav_right = sidebar_w - p(14);
    let section_h = p(22);
    let item_h = p(40);
    let item_gap = p(4);
    let mut nav_sections = [zero_rect(); 3];
    let mut nav = [zero_rect(); PAGE_COUNT];
    let mut nav_seps = [0i32; 2];
    let mut y = p(96);
    nav_sections[0] = RECT { left: nav_left + p(12), top: y, right: nav_right, bottom: y + section_h };
    y += section_h;
    for page in [0usize, 2usize] {
        nav[page] = RECT { left: nav_left, top: y, right: nav_right, bottom: y + item_h };
        y += item_h + item_gap;
    }
    y += p(6);
    nav_seps[0] = y;
    y += p(12);
    nav_sections[1] = RECT { left: nav_left + p(12), top: y, right: nav_right, bottom: y + section_h };
    y += section_h;
    for page in [1usize, 3usize] {
        nav[page] = RECT { left: nav_left, top: y, right: nav_right, bottom: y + item_h };
        y += item_h + item_gap;
    }
    y += p(6);
    nav_seps[1] = y;
    y += p(12);
    nav_sections[2] = RECT { left: nav_left + p(12), top: y, right: nav_right, bottom: y + section_h };
    y += section_h;
    nav[4] = RECT { left: nav_left, top: y, right: nav_right, bottom: y + item_h };

    // Sidebar bottom tip and version
    let version = RECT {
        left: nav_left + p(12),
        top: client_h - p(32),
        right: nav_right - p(4),
        bottom: client_h - p(14),
    };
    let tip_h = p(64);
    let side_tip = RECT {
        left: nav_left,
        top: version.top - p(12) - tip_h,
        right: nav_right,
        bottom: version.top - p(12),
    };
    let side_keys = RECT {
        left: side_tip.left + p(12),
        top: side_tip.top + p(32),
        right: side_tip.right - p(10),
        bottom: side_tip.bottom - p(10),
    };

    // Workspace header
    let content = RECT { left: sidebar_w, top: 0, right: client_w, bottom: footer_top };
    let pad_x = p(32);
    let inner_left = sidebar_w + pad_x;
    let inner_right = client_w - pad_x;
    let title = RECT { left: inner_left, top: p(20), right: inner_right - p(128), bottom: p(20) + p(34) };
    let hint = RECT { left: inner_left, top: title.bottom, right: inner_right - p(128), bottom: title.bottom + p(20) };
    let reset_button = RECT {
        left: inner_right - p(104),
        top: title.top + p(2),
        right: inner_right,
        bottom: title.top + p(2) + p(34),
    };
    let header_bottom = hint.bottom + p(14);
    let body = RECT {
        left: inner_left,
        top: header_bottom,
        right: inner_right,
        bottom: footer_top - p(16),
    };
    let body_w = (body.right - body.left).max(1);
    let gap = p(18);

    // Wallpaper page columns
    let wall_left_w = (((body_w - gap).max(1) as f32) * 0.43).round() as i32;
    let wall_left_w = wall_left_w.clamp(p(340), (body_w - gap - p(360)).max(p(300)));
    let wall_left = RECT { left: body.left, top: body.top, right: body.left + wall_left_w, bottom: body.bottom };
    let wall_preview = RECT { left: wall_left.right + gap, top: body.top, right: body.right, bottom: body.bottom };
    let preview_pad = p(16);
    let preview_head = RECT {
        left: wall_preview.left + p(18),
        top: wall_preview.top + preview_pad,
        right: wall_preview.right - p(18),
        bottom: wall_preview.top + preview_pad + p(24),
    };
    let stage_top = preview_head.bottom + p(12);
    let stage_bottom = (wall_preview.bottom - p(112)).max(stage_top + p(140));
    let stage = RECT { left: wall_preview.left + p(14), top: stage_top, right: wall_preview.right - p(14), bottom: stage_bottom };
    let preview_info = RECT {
        left: wall_preview.left + p(14),
        top: stage.bottom + p(10),
        right: wall_preview.right - p(14),
        bottom: stage.bottom + p(10) + p(54),
    };
    let preview_note = RECT {
        left: wall_preview.left + p(14),
        top: preview_info.bottom + p(2),
        right: wall_preview.right - p(14),
        bottom: wall_preview.bottom - p(10),
    };

    // Engine page columns
    let engine_left_w = (((body_w - gap).max(1) as f32) * 0.40).round() as i32;
    let engine_left_w = engine_left_w.clamp(p(330), (body_w - gap - p(380)).max(p(300)));
    let engine_list_card = RECT { left: body.left, top: body.top, right: body.left + engine_left_w, bottom: body.bottom };
    let engine_editor = RECT { left: engine_list_card.right + gap, top: body.top, right: body.right, bottom: body.bottom };
    let list_pad = p(14);
    let engine_list_header = RECT {
        left: engine_list_card.left + list_pad,
        top: engine_list_card.top + list_pad,
        right: engine_list_card.right - list_pad,
        bottom: engine_list_card.top + list_pad + p(24),
    };
    let search_top = engine_list_header.bottom + p(12);
    let search_bottom = search_top + p(34);
    let list_footer_top = engine_list_card.bottom - list_pad - p(32);
    let engine_list_footer = RECT {
        left: engine_list_card.left + list_pad,
        top: list_footer_top,
        right: engine_list_card.right - list_pad,
        bottom: list_footer_top + p(32),
    };
    let engine_list_view = RECT {
        left: engine_list_card.left + p(6),
        top: search_bottom + p(10),
        right: engine_list_card.right - p(6),
        bottom: engine_list_footer.top - p(10),
    };

    // Centered narrow column for icons / keys / data pages
    let narrow_w = body_w.min(p(780));
    let narrow_left = body.left + (body_w - narrow_w) / 2;
    let narrow = RECT { left: narrow_left, top: body.top, right: narrow_left + narrow_w, bottom: body.bottom };

    // Footer
    let button_h = p(36);
    let button_top = footer_top + (footer_h - button_h) / 2;
    let save = RECT { left: inner_right - p(112), top: button_top, right: inner_right, bottom: button_top + button_h };
    let cancel = RECT {
        left: save.left - p(10) - p(84),
        top: button_top,
        right: save.left - p(10),
        bottom: button_top + button_h,
    };
    let save_state = RECT { left: inner_left, top: footer_top, right: inner_left + p(190), bottom: client_h };
    let message = RECT { left: save_state.right + p(12), top: footer_top, right: cancel.left - p(12), bottom: client_h };

    Layout {
        scale,
        client_w,
        client_h,
        sidebar_w,
        brand_logo,
        brand_name,
        brand_sub,
        nav,
        nav_sections,
        nav_seps,
        side_tip,
        side_keys,
        version,
        content,
        title,
        hint,
        reset_button,
        body,
        wall_left,
        wall_preview,
        preview_head,
        stage,
        preview_info,
        preview_note,
        engine_list_card,
        engine_list_header,
        engine_list_view,
        engine_list_footer,
        engine_editor,
        narrow,
        footer_top,
        save_state,
        message,
        cancel,
        save,
        row_h: p(42),
    }
}

pub fn intersect(left: RECT, right: RECT) -> Option<RECT> {
    let result = RECT {
        left: left.left.max(right.left),
        top: left.top.max(right.top),
        right: left.right.min(right.right),
        bottom: left.bottom.min(right.bottom),
    };
    (result.right > result.left && result.bottom > result.top).then_some(result)
}

pub fn slider_track(control: RECT, scale: f32) -> RECT {
    RECT {
        left: control.left,
        right: (control.right - px(scale, 66)).max(control.left + px(scale, 20)),
        top: control.top,
        bottom: control.bottom,
    }
}

pub fn slider_value_rect(track: RECT, scale: f32) -> RECT {
    RECT {
        left: track.right + px(scale, 8),
        right: track.right + px(scale, 66),
        top: track.top + px(scale, 5),
        bottom: track.bottom - px(scale, 5),
    }
}

/// Option rectangles inside a segmented control (matches the painted pill).
pub fn segment_option_rects(control: RECT, scale: f32, count: usize) -> Vec<RECT> {
    let count = count.max(1) as i32;
    let pad = px(scale, 3);
    let inner_left = control.left + pad;
    let inner_right = (control.right - pad).max(inner_left + 1);
    let inner_top = control.top + pad;
    let inner_bottom = (control.bottom - pad).max(inner_top + 1);
    let width = (inner_right - inner_left) / count;
    (0..count)
        .map(|index| {
            let left = inner_left + index * width;
            let right = if index + 1 == count { inner_right } else { inner_left + (index + 1) * width };
            RECT { left, top: inner_top, right, bottom: inner_bottom }
        })
        .collect()
}

/// Preview tile and the three buttons of the engine icon picker.
pub fn icon_picker_rects(row: RECT, scale: f32) -> (RECT, [RECT; 3]) {
    let height = (row.bottom - row.top).max(1);
    let size = px(scale, 40).min(height);
    let tile_top = row.top + (height - size) / 2;
    let tile = RECT { left: row.left, top: tile_top, right: row.left + size, bottom: tile_top + size };
    let button_h = px(scale, 30).min(height);
    let button_top = row.top + (height - button_h) / 2;
    let button_w = px(scale, 78);
    let gap = px(scale, 6);
    let mut start = tile.right + px(scale, 10);
    let buttons = std::array::from_fn(|_| {
        let rect = RECT { left: start, top: button_top, right: start + button_w, bottom: button_top + button_h };
        start += button_w + gap;
        rect
    });
    (tile, buttons)
}

pub enum WidgetKind {
    Card { danger: bool },
    CardHeader { glyph: Option<Glyph>, title: String, danger: bool },
    Button {
        target: Target,
        label: String,
        style: ButtonStyle,
        glyph: Option<Glyph>,
        small: bool,
        disabled: bool,
    },
    Link { target: Target, label: String, glyph: Option<Glyph> },
    Pill { text: String, tone: PillTone },
    Between { title: String, desc: String, control: BetweenControl },
    Slider { target: Target, value: i32, min: i32, max: i32, display: String },
    Segment { segment: SegmentId, options: &'static [&'static str], selected: usize },
    Field { id: FieldId, glyph: Option<Glyph> },
    IconPicker { icon: Option<String>, busy: bool },
    WallpaperGrid { items: Vec<WallpaperItem> },
    IconShowcase,
    KeyStage { modifiers: u32, key: u32, capturing: bool },
    InfoBox { lines: Vec<String>, glyph: Glyph },
    DataRow { glyph: Glyph, title: String, desc: String, pill: String, divider: bool },
    EngineRow { index: usize, selected: bool, enabled: bool },
    EditorHeader { icon: Option<String>, name: String, enabled: bool },
    ButtonRow { buttons: Vec<PlacedButton> },
    SectionLabel { text: String },
    Divider,
    Note { text: String },
    Empty { text: String },
}

pub struct WallpaperItem {
    pub reference: String,
    pub selected: bool,
}

pub struct Widget {
    pub rect: RECT,
    pub control: RECT,
    pub label: String,
    pub kind: WidgetKind,
}

pub struct PageModel {
    pub widgets: Vec<Widget>,
    pub hits: Vec<(Target, RECT)>,
    /// Child EDIT rectangles: `(field, rect, visible)`.
    pub fields: Vec<(FieldId, RECT, bool)>,
    pub max_scroll: i32,
    /// Widgets from this index on are clipped to `scroll_clip` (engine list).
    pub scroll_start: usize,
    pub scroll_clip: Option<RECT>,
    /// Region clipped for the whole page widgets.
    pub clip: RECT,
    /// Region whose right edge hosts the scrollbar.
    pub scroll_rect: RECT,
}

struct Builder {
    scale: f32,
    clip_rect: RECT,
    column_left: i32,
    column_right: i32,
    left: i32,
    right: i32,
    y: i32,
    start_y: i32,
    widgets: Vec<Widget>,
    hits: Vec<(Target, RECT)>,
    fields: Vec<(FieldId, RECT, bool)>,
    card_top: i32,
    card_left: i32,
    card_right: i32,
    card_pad: i32,
    card_danger: bool,
    card_header_rect: RECT,
}

impl Builder {
    fn new(layout: &Layout, body: RECT, scroll: i32) -> Builder {
        Builder::new_clipped(layout, body, body.left, body.right, body.top, scroll)
    }

    fn new_clipped(
        layout: &Layout,
        clip_rect: RECT,
        left: i32,
        right: i32,
        top: i32,
        scroll: i32,
    ) -> Builder {
        let y = top - scroll;
        Builder {
            scale: layout.scale,
            clip_rect,
            column_left: left,
            column_right: right,
            left,
            right,
            y,
            start_y: y,
            widgets: Vec::new(),
            hits: Vec::new(),
            fields: Vec::new(),
            card_top: top,
            card_left: left,
            card_right: right,
            card_pad: px(layout.scale, 18),
            card_danger: false,
            card_header_rect: zero_rect(),
        }
    }

    fn max_scroll(&self) -> i32 {
        let content_height = self.y - self.start_y;
        let view_height = (self.clip_rect.bottom - self.clip_rect.top).max(1);
        (content_height - view_height).max(0)
    }

    fn px(&self, value: i32) -> i32 {
        px(self.scale, value)
    }

    fn clip(&self, rect: RECT) -> Option<RECT> {
        intersect(rect, self.clip_rect)
    }

    fn hit(&mut self, target: Target, rect: RECT) {
        if let Some(clipped) = self.clip(rect) {
            self.hits.push((target, clipped));
        }
    }

    fn push(&mut self, rect: RECT, control: RECT, label: &str, kind: WidgetKind) {
        self.widgets.push(Widget { rect, control, label: label.to_string(), kind });
    }

    fn card_begin_ex(&mut self, glyph: Option<Glyph>, title: &str, danger: bool) -> usize {
        let index = self.widgets.len();
        let pad = self.px(18);
        let top = self.y;
        self.card_top = top;
        self.card_left = self.column_left;
        self.card_right = self.column_right;
        self.card_pad = pad;
        self.card_danger = danger;
        self.left = self.column_left + pad;
        self.right = self.column_right - pad;
        self.y = top + pad;
        if title.is_empty() {
            self.card_header_rect = RECT { left: self.left, top: self.y, right: self.right, bottom: self.y };
        } else {
            let header_rect = RECT { left: self.left, top: self.y, right: self.right, bottom: self.y + self.px(24) };
            self.card_header_rect = header_rect;
            self.widgets.push(Widget {
                rect: header_rect,
                control: header_rect,
                label: String::new(),
                kind: WidgetKind::CardHeader { glyph, title: title.to_string(), danger },
            });
            self.y = header_rect.bottom + self.px(14);
        }
        index
    }

    fn card_begin(&mut self, glyph: Option<Glyph>, title: &str) -> usize {
        self.card_begin_ex(glyph, title, false)
    }

    fn card_begin_danger(&mut self, glyph: Option<Glyph>, title: &str) -> usize {
        self.card_begin_ex(glyph, title, true)
    }

    fn card_end(&mut self, index: usize) {
        let bottom = self.y + self.card_pad;
        let rect = RECT { left: self.card_left, top: self.card_top, right: self.card_right, bottom };
        self.widgets.insert(
            index,
            Widget {
                rect,
                control: rect,
                label: String::new(),
                kind: WidgetKind::Card { danger: self.card_danger },
            },
        );
        self.left = self.column_left;
        self.right = self.column_right;
        self.y = bottom + self.px(14);
    }

    fn header_button(
        &mut self,
        label: &str,
        target: Target,
        style: ButtonStyle,
        glyph: Option<Glyph>,
        width: i32,
    ) -> RECT {
        let header = self.card_header_rect;
        let h = self.px(28);
        let center = (header.top + header.bottom) / 2;
        let rect = RECT { left: header.right - width, top: center - h / 2, right: header.right, bottom: center + h / 2 };
        self.hit(target, rect);
        self.push(
            rect,
            rect,
            "",
            WidgetKind::Button { target, label: label.to_string(), style, glyph, small: true, disabled: false },
        );
        rect
    }

    fn header_link(&mut self, label: &str, target: Target, width: i32, glyph: Option<Glyph>) -> RECT {
        let header = self.card_header_rect;
        let h = self.px(26);
        let center = (header.top + header.bottom) / 2;
        let rect = RECT { left: header.right - width, top: center - h / 2, right: header.right, bottom: center + h / 2 };
        self.hit(target, rect);
        self.push(rect, rect, "", WidgetKind::Link { target, label: label.to_string(), glyph });
        rect
    }

    fn header_pill_right(&mut self, right: i32, text: &str, tone: PillTone, width: i32) -> RECT {
        let header = self.card_header_rect;
        let h = self.px(22);
        let center = (header.top + header.bottom) / 2;
        let rect = RECT { left: right - width, top: center - h / 2, right, bottom: center + h / 2 };
        self.push(rect, rect, "", WidgetKind::Pill { text: text.to_string(), tone });
        rect
    }

    fn header_pill(&mut self, text: &str, tone: PillTone, width: i32) -> RECT {
        self.header_pill_right(self.card_header_rect.right, text, tone, width)
    }

    fn note(&mut self, text: &str) {
        let height = self.px(18);
        let rect = RECT { left: self.left, top: self.y, right: self.right, bottom: self.y + height };
        self.push(rect, rect, "", WidgetKind::Note { text: text.to_string() });
        self.y += height;
    }

    fn hint(&mut self, text: &str) {
        self.note(text);
    }

    fn section_label(&mut self, text: &str) {
        let height = self.px(22);
        let rect = RECT { left: self.left, top: self.y, right: self.right, bottom: self.y + height };
        self.push(rect, rect, "", WidgetKind::SectionLabel { text: text.to_string() });
        self.y += height;
    }

    fn divider(&mut self) {
        let height = self.px(16);
        let rect = RECT { left: self.left, top: self.y, right: self.right, bottom: self.y + height };
        self.push(rect, rect, "", WidgetKind::Divider);
        self.y += height;
    }

    fn empty(&mut self, text: &str) {
        let height = self.px(72);
        let rect = RECT { left: self.left, top: self.y, right: self.right, bottom: self.y + height };
        self.push(rect, rect, "", WidgetKind::Empty { text: text.to_string() });
        self.y += height;
    }

    fn field_at(
        &mut self,
        label: &str,
        id: FieldId,
        left: i32,
        top: i32,
        width: i32,
        glyph: Option<Glyph>,
    ) -> i32 {
        let label_h = if label.is_empty() { 0 } else { self.px(19) + self.px(4) };
        let input_h = self.px(34);
        let rect = RECT { left, top, right: left + width, bottom: top + label_h + input_h };
        let control = RECT { left, top: top + label_h, right: left + width, bottom: top + label_h + input_h };
        let inset_x = if glyph.is_some() { self.px(30) } else { self.px(10) };
        let edit_rect = RECT {
            left: control.left + inset_x,
            top: control.top + self.px(2),
            right: control.right - self.px(10),
            bottom: control.bottom - self.px(2),
        };
        let (clipped, visible) = match self.clip(edit_rect) {
            Some(clipped)
                if clipped.bottom - clipped.top >= edit_rect.bottom - edit_rect.top - self.px(2) =>
            {
                (clipped, true)
            }
            _ => (edit_rect, false),
        };
        self.fields.push((id, clipped, visible));
        self.push(rect, control, label, WidgetKind::Field { id, glyph });
        rect.bottom
    }

    fn field_block(&mut self, label: &str, id: FieldId, glyph: Option<Glyph>) {
        let bottom = self.field_at(label, id, self.left, self.y, self.right - self.left, glyph);
        self.y = bottom + self.px(8);
    }

    fn dimension_fields(&mut self) {
        let gap = self.px(12);
        let total = self.right - self.left;
        let col_w = ((total - gap) / 2).max(1);
        let top = self.y;
        let bottom = self.field_at("宽度", FieldId::PanelWidth, self.left, top, col_w, None);
        let _ = self.field_at("高度", FieldId::PanelHeight, self.left + col_w + gap, top, col_w, None);
        self.y = bottom + self.px(8);
    }

    fn slider_row(&mut self, label: &str, target: Target, value: i32, min: i32, max: i32, display: String) {
        let height = self.px(42);
        let rect = RECT { left: self.left, top: self.y, right: self.right, bottom: self.y + height };
        let label_w = self.px(98).min((self.right - self.left) / 2);
        let control = RECT {
            left: self.left + label_w,
            top: self.y + self.px(3),
            right: self.right,
            bottom: self.y + height - self.px(3),
        };
        let track = slider_track(control, self.scale);
        self.hit(target, track);
        self.push(rect, control, label, WidgetKind::Slider { target, value, min, max, display });
        self.y += height + self.px(2);
    }

    fn segment_row(
        &mut self,
        label: &str,
        segment: SegmentId,
        options: &'static [&'static str],
        selected: usize,
        width: i32,
    ) {
        let height = self.px(34);
        let rect = RECT { left: self.left, top: self.y, right: self.right, bottom: self.y + height };
        let control = if label.is_empty() {
            RECT { left: self.left, top: self.y, right: self.right, bottom: self.y + height }
        } else {
            let w = width.min(self.right - self.left);
            RECT { left: self.right - w, top: self.y, right: self.right, bottom: self.y + height }
        };
        for (index, option) in segment_option_rects(control, self.scale, options.len()).into_iter().enumerate() {
            self.hit(Target::Segment(segment, index), option);
        }
        self.push(rect, control, label, WidgetKind::Segment { segment, options, selected });
        self.y += height + self.px(8);
    }

    fn between_row(&mut self, title: &str, desc: &str, control: BetweenControl, control_w: i32, height: i32) {
        let rect = RECT { left: self.left, top: self.y, right: self.right, bottom: self.y + height };
        let ctrl_h = match control {
            BetweenControl::Toggle { .. } => self.px(24),
            BetweenControl::Button { .. } => self.px(34),
        };
        let top = self.y + (height - ctrl_h) / 2;
        let control_rect = RECT { left: rect.right - control_w, top, right: rect.right, bottom: top + ctrl_h };
        let target = match &control {
            BetweenControl::Toggle { target, .. } => *target,
            BetweenControl::Button { target, .. } => *target,
        };
        self.hit(target, control_rect);
        self.push(
            rect,
            control_rect,
            "",
            WidgetKind::Between { title: title.to_string(), desc: desc.to_string(), control },
        );
        self.y += height;
    }

    fn action_row(&mut self, left_items: &[ButtonSpec], right_item: Option<ButtonSpec>, height: i32) {
        let rect = RECT { left: self.left, top: self.y, right: self.right, bottom: self.y + height };
        let btn_h = self.px(30).min(height);
        let top = self.y + (height - btn_h) / 2;
        let gap = self.px(8);
        let mut buttons = Vec::new();
        let mut x = self.left;
        for spec in left_items {
            let w = spec.width.max(self.px(40));
            let brect = RECT { left: x, top, right: x + w, bottom: top + btn_h };
            if !spec.disabled {
                self.hit(spec.target, brect);
            }
            buttons.push(PlacedButton { rect: brect, spec: spec.clone() });
            x += w + gap;
        }
        if let Some(spec) = right_item {
            let w = spec.width.max(self.px(40));
            let brect = RECT { left: rect.right - w, top, right: rect.right, bottom: top + btn_h };
            if !spec.disabled {
                self.hit(spec.target, brect);
            }
            buttons.push(PlacedButton { rect: brect, spec });
        }
        self.push(rect, rect, "", WidgetKind::ButtonRow { buttons });
        self.y += height;
    }

    fn icon_picker(&mut self, icon: Option<&str>, busy: bool) {
        self.section_label("引擎图标");
        let height = self.px(42);
        let rect = RECT { left: self.left, top: self.y, right: self.right, bottom: self.y + height };
        let (tile, buttons) = icon_picker_rects(rect, self.scale);
        let _ = tile;
        if !busy {
            self.hit(Target::Button(ButtonId::FetchIcon), buttons[0]);
        }
        self.hit(Target::Button(ButtonId::PickIcon), buttons[1]);
        self.hit(Target::Button(ButtonId::ClearIcon), buttons[2]);
        self.push(
            rect,
            rect,
            "",
            WidgetKind::IconPicker { icon: icon.map(|value| value.to_string()), busy },
        );
        self.y += height + self.px(6);
    }

    fn wallpaper_grid(&mut self, items: Vec<WallpaperItem>) {
        let gap_x = self.px(10);
        let gap_y = self.px(10);
        let thumb_h = self.px(72);
        let label_h = self.px(18);
        let cell_h = thumb_h + self.px(5) + label_h;
        let inner_w = self.right - self.left;
        let cell_w = ((inner_w - gap_x * 2) / 3).max(1);
        let total_cells = items.len() as i32 + 1;
        let rows = (total_cells + 2) / 3;
        let total_h = rows * cell_h + (rows - 1).max(0) * gap_y;
        let rect = RECT { left: self.left, top: self.y, right: self.right, bottom: self.y + total_h };
        for index in 0..items.len() {
            let row = index as i32 / 3;
            let col = index as i32 % 3;
            let left = self.left + col * (cell_w + gap_x);
            let top = self.y + row * (cell_h + gap_y);
            let cell = RECT { left, top, right: left + cell_w, bottom: top + cell_h };
            let thumb = RECT { left, top, right: left + cell_w, bottom: top + thumb_h };
            let badge = self.px(18);
            let delete_rect = RECT {
                left: thumb.right - badge - self.px(3),
                top: thumb.top + self.px(3),
                right: thumb.right - self.px(3),
                bottom: thumb.top + self.px(3) + badge,
            };
            self.hit(Target::DeleteWallpaper(index), delete_rect);
            self.hit(Target::WallpaperThumb(index), cell);
        }
        let upload = items.len() as i32;
        let row = upload / 3;
        let col = upload % 3;
        let left = self.left + col * (cell_w + gap_x);
        let top = self.y + row * (cell_h + gap_y);
        let upload_cell = RECT { left, top, right: left + cell_w, bottom: top + cell_h };
        self.hit(Target::Button(ButtonId::PickWallpaper), upload_cell);
        self.push(rect, rect, "", WidgetKind::WallpaperGrid { items });
        self.y = rect.bottom + self.px(4);
    }

    fn icon_showcase(&mut self) {
        let height = self.px(146);
        let rect = RECT { left: self.left, top: self.y, right: self.right, bottom: self.y + height };
        self.push(rect, rect, "", WidgetKind::IconShowcase);
        self.y += height + self.px(14);
    }

    fn key_stage(&mut self, modifiers: u32, key: u32, capturing: bool) {
        let height = self.px(112);
        let rect = RECT { left: self.left, top: self.y, right: self.right, bottom: self.y + height };
        self.push(rect, rect, "", WidgetKind::KeyStage { modifiers, key, capturing });
        self.y += height + self.px(10);
    }

    fn info_box(&mut self, lines: Vec<String>, glyph: Glyph) {
        let height = lines.len().max(1) as i32 * self.px(18) + self.px(20);
        let rect = RECT { left: self.left, top: self.y, right: self.right, bottom: self.y + height };
        self.push(rect, rect, "", WidgetKind::InfoBox { lines, glyph });
        self.y += height + self.px(6);
    }

    fn data_row(&mut self, glyph: Glyph, title: &str, desc: &str, pill: &str, divider: bool) {
        let height = self.px(64);
        let rect = RECT { left: self.left, top: self.y, right: self.right, bottom: self.y + height };
        self.push(
            rect,
            rect,
            "",
            WidgetKind::DataRow {
                glyph,
                title: title.to_string(),
                desc: desc.to_string(),
                pill: pill.to_string(),
                divider,
            },
        );
        self.y += height;
    }

    fn editor_header(&mut self, engine: &SearchEngine) {
        let height = self.px(52);
        let rect = RECT { left: self.left, top: self.y, right: self.right, bottom: self.y + height };
        let ctrl_w = self.px(46);
        let ctrl_h = self.px(30);
        let control = RECT {
            left: rect.right - ctrl_w,
            top: rect.top + (height - ctrl_h) / 2,
            right: rect.right,
            bottom: rect.top + (height - ctrl_h) / 2 + ctrl_h,
        };
        self.hit(Target::Button(ButtonId::ToggleEngineEnabled), control);
        self.push(
            rect,
            control,
            "",
            WidgetKind::EditorHeader {
                icon: engine.icon.clone(),
                name: engine.name.clone(),
                enabled: engine.enabled,
            },
        );
        self.y = rect.bottom + self.px(4);
    }

    fn engine_row(&mut self, index: usize, selected: bool, enabled: bool) {
        let height = self.px(50);
        let rect = RECT { left: self.left, top: self.y, right: self.right, bottom: self.y + height };
        self.hit(Target::EngineRow(index), rect);
        self.push(rect, rect, "", WidgetKind::EngineRow { index, selected, enabled });
        self.y += height + self.px(2);
    }
}

fn build_wallpaper(state: &SettingsState, layout: &Layout) -> PageModel {
    let draft = &state.draft;
    let mut b = Builder::new(layout, layout.wall_left, state.scroll);

    let card = b.card_begin(Some(Glyph::Images), "面板壁纸");
    b.header_link("清除壁纸", Target::Button(ButtonId::ClearWallpaper), 82, Some(Glyph::Eraser));
    let items: Vec<WallpaperItem> = state
        .wallpapers
        .iter()
        .map(|reference| WallpaperItem {
            reference: reference.clone(),
            selected: draft.wallpaper.image.as_deref() == Some(reference.as_str()),
        })
        .collect();
    b.wallpaper_grid(items);
    b.divider();
    let fit_index = FIT_KEYS.iter().position(|key| *key == draft.wallpaper.fit).unwrap_or(0);
    b.segment_row("适应方式", SegmentId::Fit, &FIT_OPTIONS, fit_index, 196);
    b.card_end(card);

    let card = b.card_begin(Some(Glyph::Sliders), "面板外观");
    b.slider_row(
        "面板圆角",
        Target::Slider(SliderId::CornerRadius),
        draft.panel.corner_radius,
        0,
        48,
        format!("{} px", draft.panel.corner_radius),
    );
    b.slider_row(
        "壁纸压暗",
        Target::Slider(SliderId::Dim),
        draft.panel.dim,
        0,
        80,
        format!("{}%", draft.panel.dim),
    );
    b.card_end(card);

    let card = b.card_begin(Some(Glyph::Scan), "面板尺寸");
    let size_index = if draft.panel.size_mode == "fixed" { 1 } else { 0 };
    b.segment_row("尺寸模式", SegmentId::SizeMode, &SIZE_MODE_OPTIONS, size_index, 196);
    if draft.panel.size_mode == "fixed" {
        b.dimension_fields();
        b.hint("单位为逻辑像素，保存后按系统缩放生效。");
    }
    b.card_end(card);

    let max_scroll = b.max_scroll();
    PageModel {
        widgets: b.widgets,
        hits: b.hits,
        fields: b.fields,
        max_scroll,
        scroll_start: 0,
        scroll_clip: None,
        clip: layout.wall_left,
        scroll_rect: layout.wall_left,
    }
}

fn build_icons(state: &SettingsState, layout: &Layout) -> PageModel {
    let draft = &state.draft;
    let mut b = Builder::new(layout, layout.narrow, state.scroll);

    let card = b.card_begin(Some(Glyph::Shapes), "图标外观");
    b.header_pill("实时预览", PillTone::Green, 74);
    b.icon_showcase();
    b.slider_row(
        "图标大小",
        Target::Slider(SliderId::IconSize),
        draft.icon.size,
        24,
        64,
        format!("{} px", draft.icon.size),
    );
    b.slider_row(
        "图标圆角",
        Target::Slider(SliderId::IconRadius),
        draft.icon.radius,
        0,
        32,
        format!("{} px", draft.icon.radius),
    );
    b.card_end(card);

    let card = b.card_begin(Some(Glyph::Refresh), "图标补全");
    b.between_row(
        "自动补全缺失图标",
        "为尚未设置图标的启用引擎自动获取图标，使用搜索引擎页选定的获取来源。",
        BetweenControl::Button {
            target: Target::Button(ButtonId::FillMissingIcons),
            label: "自动补全".to_string(),
            style: ButtonStyle::Secondary,
            glyph: Some(Glyph::Refresh),
        },
        98,
        56,
    );
    b.card_end(card);

    let max_scroll = b.max_scroll();
    PageModel {
        widgets: b.widgets,
        hits: b.hits,
        fields: b.fields,
        max_scroll,
        scroll_start: 0,
        scroll_clip: None,
        clip: layout.narrow,
        scroll_rect: layout.narrow,
    }
}

fn build_keys(state: &SettingsState, layout: &Layout) -> PageModel {
    let draft = &state.draft;
    let mut b = Builder::new(layout, layout.narrow, state.scroll);

    let card = b.card_begin(Some(Glyph::Keyboard), "唤出快捷键");
    b.header_pill("全局快捷键", PillTone::Neutral, 78);
    b.key_stage(draft.hotkey.modifiers, draft.hotkey.key, state.capturing);
    let label = if state.capturing { "取消录制" } else { "修改快捷键" };
    b.between_row(
        "显示或隐藏搜索面板",
        "组合键需包含 Ctrl 或 Alt，按 Esc 取消录制。",
        BetweenControl::Button {
            target: Target::Button(ButtonId::CaptureHotkey),
            label: label.to_string(),
            style: ButtonStyle::Secondary,
            glyph: Some(Glyph::Pencil),
        },
        104,
        54,
    );
    b.card_end(card);

    let card = b.card_begin(Some(Glyph::MousePointer), "唤出行为");
    b.between_row(
        "自动带入选中的文本",
        "唤出面板时，将当前选中的内容作为搜索关键词。",
        BetweenControl::Toggle { target: Target::Toggle(ToggleId::AutoCopy), on: draft.auto_copy_selection },
        44,
        54,
    );
    b.card_end(card);

    b.info_box(
        vec![
            "开启后会在唤出时向前台窗口发送一次 Ctrl+C 并带入选中文本，".to_string(),
            "在终端或游戏中可关闭。".to_string(),
        ],
        Glyph::Info,
    );

    let max_scroll = b.max_scroll();
    PageModel {
        widgets: b.widgets,
        hits: b.hits,
        fields: b.fields,
        max_scroll,
        scroll_start: 0,
        scroll_clip: None,
        clip: layout.narrow,
        scroll_rect: layout.narrow,
    }
}

fn build_data(state: &SettingsState, layout: &Layout) -> PageModel {
    let draft = &state.draft;
    let mut b = Builder::new(layout, layout.narrow, state.scroll);

    let size_text = std::fs::metadata(Path::new(&state.search_file_text))
        .map(|metadata| format!("{:.1} KB", metadata.len() as f64 / 1024.0))
        .unwrap_or_else(|_| "0 KB".to_string());
    let assets_count = state.wallpapers.len()
        + draft.engines.iter().filter(|engine| engine.icon.is_some()).count();

    let card = b.card_begin(Some(Glyph::HardDrive), "本地存储");
    b.header_pill("本地配置", PillTone::Green, 74);
    b.data_row(Glyph::FileJson, "设置与搜索引擎", &state.search_file_text, &size_text, true);
    b.data_row(
        Glyph::Image,
        "壁纸与图标资源",
        &state.assets_dir_text,
        &format!("{assets_count} 个资源"),
        false,
    );
    b.info_box(
        vec!["配置只保存在本机，不会上传到网络；清除数据前建议先备份。".to_string()],
        Glyph::Lock,
    );
    b.card_end(card);

    let card = b.card_begin(Some(Glyph::Archive), "备份与迁移");
    b.between_row(
        "导出配置文件",
        "将当前搜索面板设置导出为 JSON 文件。",
        BetweenControl::Button {
            target: Target::Button(ButtonId::ExportConfig),
            label: "导出配置".to_string(),
            style: ButtonStyle::Secondary,
            glyph: Some(Glyph::Download),
        },
        98,
        54,
    );
    b.divider();
    b.between_row(
        "打开数据目录",
        "在文件资源管理器中查看配置文件与资源目录。",
        BetweenControl::Button {
            target: Target::Button(ButtonId::OpenDataDir),
            label: "打开文件夹".to_string(),
            style: ButtonStyle::Secondary,
            glyph: Some(Glyph::Folder),
        },
        102,
        54,
    );
    b.card_end(card);

    let card = b.card_begin_danger(Some(Glyph::AlertTriangle), "重置设置");
    b.between_row(
        "恢复全部默认设置",
        "重置壁纸、引擎、图标和快捷键，保存前仍可撤销。",
        BetweenControl::Button {
            target: Target::Button(ButtonId::ResetAll),
            label: "恢复默认".to_string(),
            style: ButtonStyle::Danger,
            glyph: Some(Glyph::RotateCcw),
        },
        98,
        54,
    );
    b.card_end(card);

    let max_scroll = b.max_scroll();
    PageModel {
        widgets: b.widgets,
        hits: b.hits,
        fields: b.fields,
        max_scroll,
        scroll_start: 0,
        scroll_clip: None,
        clip: layout.narrow,
        scroll_rect: layout.narrow,
    }
}

fn build_engines(state: &SettingsState, layout: &Layout) -> PageModel {
    let draft = &state.draft;
    let card = layout.engine_list_card;
    let editor = layout.engine_editor;
    let pad = layout.px(14);
    let header_h = layout.px(24);

    // Fixed widgets of the left list card: header, search box, footer actions.
    let mut fixed = Builder::new_clipped(
        layout,
        card,
        card.left + pad,
        card.right - pad,
        card.top + pad,
        0,
    );
    let header_rect = RECT {
        left: card.left + pad,
        top: card.top + pad,
        right: card.right - pad,
        bottom: card.top + pad + header_h,
    };
    fixed.push(
        header_rect,
        header_rect,
        "",
        WidgetKind::CardHeader {
            glyph: Some(Glyph::Search),
            title: "引擎列表".to_string(),
            danger: false,
        },
    );
    let add_w = layout.px(88);
    let add_rect = RECT {
        left: header_rect.right - add_w,
        top: header_rect.top - layout.px(3),
        right: header_rect.right,
        bottom: header_rect.bottom + layout.px(3),
    };
    fixed.hit(Target::Button(ButtonId::NewEngine), add_rect);
    fixed.push(
        add_rect,
        add_rect,
        "",
        WidgetKind::Button {
            target: Target::Button(ButtonId::NewEngine),
            label: "添加引擎".to_string(),
            style: ButtonStyle::Primary,
            glyph: Some(Glyph::Plus),
            small: true,
            disabled: false,
        },
    );
    let enabled_count = draft.engines.iter().filter(|engine| engine.enabled).count();
    let pill_w = layout.px(66);
    let pill_rect = RECT {
        left: add_rect.left - layout.px(8) - pill_w,
        top: header_rect.top,
        right: add_rect.left - layout.px(8),
        bottom: header_rect.bottom,
    };
    fixed.push(
        pill_rect,
        pill_rect,
        "",
        WidgetKind::Pill { text: format!("{enabled_count} 已启用"), tone: PillTone::Neutral },
    );
    fixed.y = header_rect.bottom + layout.px(12);
    fixed.field_block("", FieldId::EngineSearch, Some(Glyph::Search));

    let footer_h = layout.px(32);
    fixed.y = layout.engine_list_footer.top;
    fixed.action_row(
        &[
            ButtonSpec {
                target: Target::Button(ButtonId::ResetEngines),
                label: "恢复默认".to_string(),
                style: ButtonStyle::Secondary,
                glyph: None,
                width: layout.px(88),
                disabled: false,
            },
            ButtonSpec {
                target: Target::Button(ButtonId::ImportLegacy),
                label: "导入旧版…".to_string(),
                style: ButtonStyle::Secondary,
                glyph: None,
                width: layout.px(96),
                disabled: false,
            },
        ],
        None,
        footer_h,
    );

    // Scrolling engine rows.
    let list_view = layout.engine_list_view;
    let mut list = Builder::new_clipped(
        layout,
        list_view,
        list_view.left + layout.px(4),
        list_view.right - layout.px(4),
        list_view.top,
        state.scroll,
    );
    let query = state.engine_search.trim().to_lowercase();
    let mut shown = 0usize;
    for (index, engine) in draft.engines.iter().enumerate() {
        if !query.is_empty() && !engine.searchable().contains(&query) {
            continue;
        }
        list.engine_row(index, state.selected_engine == Some(index), engine.enabled);
        shown += 1;
    }
    if shown == 0 {
        list.empty("没有找到匹配的搜索引擎");
    }
    let max_scroll = list.max_scroll();

    let mut widgets = fixed.widgets;
    let mut hits = fixed.hits;
    let mut fields = fixed.fields;

    // Right column: editor for the selected engine, fixed (no page scroll).
    let mut ed = Builder::new_clipped(
        layout,
        editor,
        editor.left + layout.px(18),
        editor.right - layout.px(18),
        editor.top + layout.px(16),
        0,
    );
    if let Some(engine) = state.selected_engine() {
        ed.editor_header(engine);
        ed.divider();
        ed.field_block("引擎名称", FieldId::EngineName, None);
        ed.field_block("搜索 URL", FieldId::EngineUrl, None);
        ed.hint("使用 %s 作为搜索关键词的占位符。");
        ed.field_block("快捷别名", FieldId::EngineFilters, None);
        ed.hint("多个别名使用空格分隔，输入 @ 即可快速选择。");
        ed.icon_picker(engine.icon.as_deref(), state.fetch_busy.is_some());
        let source_index = WebIconSource::ALL
            .iter()
            .position(|source| *source == draft.icon.source())
            .unwrap_or(0);
        ed.segment_row(
            "获取来源",
            SegmentId::IconSource,
            &ICON_SOURCE_LABELS,
            source_index,
            layout.px(284),
        );
        ed.hint(draft.icon.source().hint());
        ed.divider();
        let count = draft.engines.len();
        let selected = state.selected_engine.unwrap_or(0);
        ed.action_row(
            &[
                ButtonSpec {
                    target: Target::Button(ButtonId::MoveEngineUp),
                    label: "上移".to_string(),
                    style: ButtonStyle::Secondary,
                    glyph: Some(Glyph::ArrowUp),
                    width: layout.px(70),
                    disabled: selected == 0,
                },
                ButtonSpec {
                    target: Target::Button(ButtonId::MoveEngineDown),
                    label: "下移".to_string(),
                    style: ButtonStyle::Secondary,
                    glyph: Some(Glyph::ArrowDown),
                    width: layout.px(70),
                    disabled: selected + 1 >= count,
                },
            ],
            Some(ButtonSpec {
                target: Target::Button(ButtonId::DeleteEngine),
                label: "删除引擎".to_string(),
                style: ButtonStyle::Danger,
                glyph: Some(Glyph::Trash),
                width: layout.px(94),
                disabled: false,
            }),
            layout.px(32),
        );
    } else {
        ed.empty("从左侧选择一个引擎进行编辑，或点击“添加引擎”。");
    }
    widgets.extend(ed.widgets);
    hits.extend(ed.hits);
    fields.extend(ed.fields);
    // Scrolling list widgets go last so only they are clipped to the list view.
    let scroll_start = widgets.len();
    widgets.extend(list.widgets);
    hits.extend(list.hits);
    fields.extend(list.fields);

    PageModel {
        widgets,
        hits,
        fields,
        max_scroll,
        scroll_start,
        scroll_clip: Some(list_view),
        clip: layout.content,
        scroll_rect: list_view,
    }
}

pub fn build_page(state: &SettingsState, layout: &Layout) -> PageModel {
    match state.page {
        0 => build_wallpaper(state, layout),
        1 => build_engines(state, layout),
        2 => build_icons(state, layout),
        3 => build_keys(state, layout),
        _ => build_data(state, layout),
    }
}

/// Computes the preview panel rectangle inside the stage, the preview UI scale
/// and the logical panel size it represents.
pub fn preview_rect(
    layout: &Layout,
    draft: &SearchSettings,
    wallpaper_dims: Option<(u32, u32)>,
) -> (RECT, f32, i32, i32) {
    let pad = layout.px(18);
    let inner = RECT {
        left: layout.stage.left + pad,
        top: layout.stage.top + pad,
        right: layout.stage.right - pad,
        bottom: layout.stage.bottom - pad,
    };
    let (logical_w, logical_h) = if draft.panel.size_mode == "fixed" {
        (draft.panel.width.max(1), draft.panel.height.max(1))
    } else if let Some((width, height)) = wallpaper_dims {
        (width.max(1) as i32, height.max(1) as i32)
    } else {
        (1096, 728)
    };
    let inner_w = (inner.right - inner.left).max(1) as f32;
    let inner_h = (inner.bottom - inner.top).max(1) as f32;
    let factor = (inner_w / logical_w as f32).min(inner_h / logical_h as f32);
    let preview_w = ((logical_w as f32 * factor).round() as i32).clamp(80, (inner.right - inner.left).max(80));
    let preview_h = ((logical_h as f32 * factor).round() as i32).clamp(60, (inner.bottom - inner.top).max(60));
    let left = inner.left + ((inner.right - inner.left) - preview_w) / 2;
    let top = inner.top + ((inner.bottom - inner.top) - preview_h) / 2;
    let preview_scale = (preview_w as f32 / logical_w as f32).max(0.08);
    (
        RECT { left, top, right: left + preview_w, bottom: top + preview_h },
        preview_scale,
        logical_w,
        logical_h,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::settings::model::SettingsState;
    use std::path::PathBuf;

    fn state(page: usize, scale: f32, width: i32, height: i32) -> (SettingsState, Layout) {
        let mut state = SettingsState::new(
            std::ptr::null_mut(),
            SearchSettings::default(),
            false,
            scale,
            width,
            height,
            PathBuf::from("assets"),
            "search.json".into(),
            "assets/search".into(),
        );
        state.page = page;
        state.wallpapers = vec![
            "search/wallpapers/sample.jpg".into(),
            "search/wallpapers/other.png".into(),
        ];
        state.wallpaper_dims = Some((1096, 728));
        let layout = compute(width, height, scale);
        (state, layout)
    }

    #[test]
    fn layout_fits_inside_the_window_and_keeps_stage_and_form_apart() {
        for dpi_scale in [1.0f32, 1.25, 1.5, 2.0] {
            let width = px(dpi_scale, WINDOW_LOGICAL_W);
            let height = px(dpi_scale, WINDOW_LOGICAL_H);
            let layout = compute(width, height, dpi_scale);
            assert!(layout.nav.iter().all(|rect| rect.left >= 0 && rect.right <= layout.sidebar_w));
            assert!(layout.nav.iter().all(|rect| rect.top < layout.side_tip.top));
            assert!(layout.wall_left.right < layout.wall_preview.left);
            assert!(layout.engine_list_card.right < layout.engine_editor.left);
            assert!(layout.engine_editor.right <= width && layout.engine_editor.bottom < layout.footer_top);
            assert!(layout.stage.right <= layout.wall_preview.right && layout.stage.bottom < layout.preview_info.top);
            assert!(layout.preview_note.bottom <= layout.wall_preview.bottom);
            assert!(layout.cancel.right <= layout.save.left && layout.save.right <= width);
            assert!(layout.message.right <= layout.cancel.left);
            assert!(layout.reset_button.right <= width && layout.reset_button.bottom <= layout.body.top);
            let (preview, preview_scale, logical_w, _) =
                preview_rect(&layout, &SearchSettings::default(), Some((1096, 728)));
            assert!(preview.left >= layout.stage.left && preview.right <= layout.stage.right);
            assert!(preview.top >= layout.stage.top && preview.bottom <= layout.stage.bottom);
            assert!(preview_scale > 0.0 && logical_w == 1096);
        }
    }

    #[test]
    fn page_hits_stay_inside_the_content_and_expose_expected_targets() {
        for page in 0..PAGE_COUNT {
            for dpi_scale in [1.0f32, 1.5, 2.0] {
                let width = px(dpi_scale, WINDOW_LOGICAL_W);
                let height = px(dpi_scale, WINDOW_LOGICAL_H);
                let (mut state, layout) = state(page, dpi_scale, width, height);
                if page == 0 {
                    state.draft.panel.size_mode = "fixed".into();
                }
                let model = build_page(&state, &layout);
                assert!(!model.widgets.is_empty(), "page {page} renders widgets");
                for (target, rect) in &model.hits {
                    assert!(
                        rect.left >= layout.content.left && rect.right <= layout.content.right,
                        "{target:?} inside body horizontally"
                    );
                    assert!(
                        rect.top >= layout.content.top && rect.bottom <= layout.content.bottom,
                        "{target:?} clipped to body vertically"
                    );
                    assert!(rect.right > rect.left && rect.bottom > rect.top);
                }
                for (_, rect, visible) in &model.fields {
                    if *visible {
                        assert!(rect.left >= layout.content.left && rect.right <= layout.content.right);
                        assert!(rect.top >= layout.content.top && rect.bottom <= layout.content.bottom);
                    }
                }
                assert!(model.max_scroll >= 0);
            }
        }
    }

    #[test]
    fn engine_page_exposes_rows_editor_fields_and_actions() {
        let scale = 1.0;
        let (mut state, layout) = state(1, scale, WINDOW_LOGICAL_W, WINDOW_LOGICAL_H);
        let first = build_page(&state, &layout);
        let row_count = state.draft.engines.len();
        assert!(first.hits.iter().any(|(target, _)| *target == Target::EngineRow(0)));
        assert!(first.max_scroll > 0, "24 engines overflow the viewport ({row_count})");
        assert!(first.hits.iter().any(|(target, _)| *target == Target::Button(ButtonId::FetchIcon)));
        assert!(first.hits.iter().any(|(target, _)| *target == Target::Button(ButtonId::NewEngine)));
        assert!(first
            .hits
            .iter()
            .any(|(target, _)| *target == Target::Segment(SegmentId::IconSource, 0)));
        for field in [FieldId::EngineName, FieldId::EngineUrl, FieldId::EngineFilters, FieldId::EngineSearch] {
            assert!(first
                .fields
                .iter()
                .any(|(id, rect, visible)| *id == field && *visible && rect.left >= layout.engine_list_card.left));
        }
        for field in [FieldId::EngineName, FieldId::EngineUrl, FieldId::EngineFilters] {
            assert!(first
                .fields
                .iter()
                .any(|(id, rect, visible)| *id == field && *visible && rect.left >= layout.engine_editor.left));
        }
        state.engine_search = "zzzz-no-match".into();
        let filtered = build_page(&state, &layout);
        assert_eq!(filtered.max_scroll, 0);
        assert!(!filtered.hits.iter().any(|(target, _)| matches!(target, Target::EngineRow(_))));
    }

    #[test]
    fn fixed_size_fields_only_appear_in_fixed_mode() {
        let scale = 1.0;
        let (mut state, layout) = state(0, scale, WINDOW_LOGICAL_W, WINDOW_LOGICAL_H);
        let model = build_page(&state, &layout);
        assert!(!model.fields.iter().any(|(id, _, _)| *id == FieldId::PanelWidth));
        state.draft.panel.size_mode = "fixed".into();
        let model = build_page(&state, &layout);
        assert!(model.fields.iter().any(|(id, _, _)| *id == FieldId::PanelWidth));
        assert!(model.fields.iter().any(|(id, _, _)| *id == FieldId::PanelHeight));
    }

    #[test]
    fn wallpaper_grid_exposes_select_and_delete_targets() {
        let scale = 1.0;
        let (state, layout) = state(0, scale, WINDOW_LOGICAL_W, WINDOW_LOGICAL_H);
        let model = build_page(&state, &layout);
        assert!(model.hits.iter().any(|(target, _)| *target == Target::WallpaperThumb(0)));
        assert!(model.hits.iter().any(|(target, _)| *target == Target::DeleteWallpaper(0)));
        assert!(model.hits.iter().any(|(target, _)| *target == Target::Button(ButtonId::PickWallpaper)));
    }
}
