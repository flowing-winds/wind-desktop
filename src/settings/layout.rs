use std::path::Path;

use windows_sys::Win32::Foundation::RECT;

use crate::models::ClockSettings;
use crate::search::model::{SearchEngine, SearchSettings};
use crate::search::panel::px;
use crate::settings::model::{CaptureTarget, FieldId, SettingsState};
use crate::web_icons::WebIconSource;

pub const DESKTOP_PAGE_COUNT: usize = 5;
pub const PAGE_COUNT: usize = 5;
pub const SYSTEM_PAGE_COUNT: usize = 1;
pub const SECTION_COUNT: usize = 3;
pub const NAV_ITEM_COUNT: usize = DESKTOP_PAGE_COUNT + PAGE_COUNT + SYSTEM_PAGE_COUNT;
/// Sidebar section labels.
pub const NAV_SECTIONS: [&str; SECTION_COUNT] = ["桌面", "搜索面板", "系统"];
/// Desktop page labels (indexed by desktop page id).
pub const DESKTOP_NAV_LABELS: [&str; DESKTOP_PAGE_COUNT] = ["外观", "时钟", "图标", "快捷键", "数据管理"];
/// Search page labels (indexed by search page id).
pub const NAV_LABELS: [&str; PAGE_COUNT] = ["壁纸与外观", "搜索引擎", "图标样式", "快捷键", "数据管理"];
pub const SYSTEM_NAV_LABELS: [&str; SYSTEM_PAGE_COUNT] = ["启动设置"];
pub const DESKTOP_PAGE_TITLES: [&str; DESKTOP_PAGE_COUNT] = ["外观", "时钟", "图标", "快捷键", "数据管理"];
pub const PAGE_TITLES: [&str; PAGE_COUNT] = ["壁纸与外观", "搜索引擎", "图标样式", "快捷键", "数据管理"];
pub const FIT_OPTIONS: [&str; 3] = ["填充", "适应", "拉伸"];
pub const FIT_KEYS: [&str; 3] = ["cover", "contain", "stretch"];
pub const SIZE_MODE_OPTIONS: [&str; 2] = ["跟随壁纸", "固定尺寸"];
pub const SIZE_MODE_KEYS: [&str; 2] = ["wallpaper", "fixed"];
pub const RADIUS_SCOPE_OPTIONS: [&str; 2] = ["全部图标", "仅网页图标"];
pub const ICON_SOURCE_LABELS: [&str; 3] = ["Favicons.page", "Twenty Icons", "Google"];
pub const THEME_LABELS: [&str; 2] = ["浅色", "深色"];
pub const THEME_KEYS: [&str; 2] = ["light", "dark"];

pub const WINDOW_LOGICAL_W: i32 = 1130;
pub const WINDOW_LOGICAL_H: i32 = 820;
pub const TITLEBAR_LOGICAL_H: i32 = 40;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CaptionButton {
    Minimize,
    Maximize,
    Close,
}

impl CaptionButton {
    pub const ALL: [Self; 3] = [Self::Minimize, Self::Maximize, Self::Close];
}

/// First navigation level: desktop, search panel and system settings.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Section {
    Desktop,
    Search,
    System,
}

impl Section {
    pub const ALL: [Section; SECTION_COUNT] = [Section::Desktop, Section::Search, Section::System];

    pub fn index(self) -> usize {
        match self {
            Section::Desktop => 0,
            Section::Search => 1,
            Section::System => 2,
        }
    }

    pub fn page_count(self) -> usize {
        match self {
            Section::Desktop => DESKTOP_PAGE_COUNT,
            Section::Search => PAGE_COUNT,
            Section::System => SYSTEM_PAGE_COUNT,
        }
    }

    pub fn label(self) -> &'static str {
        NAV_SECTIONS[self.index()]
    }

    pub fn glyph(self) -> Glyph {
        match self {
            Section::Desktop => Glyph::Monitor,
            Section::Search => Glyph::Search,
            Section::System => Glyph::Sliders,
        }
    }

    pub fn nav_offset(self) -> usize {
        match self {
            Section::Desktop => 0,
            Section::Search => DESKTOP_PAGE_COUNT,
            Section::System => DESKTOP_PAGE_COUNT + PAGE_COUNT,
        }
    }

    pub fn nav_index(self, page: usize) -> usize {
        self.nav_offset() + page
    }
}

/// Three-level route: 设置 / 分区（桌面设置、搜索面板设置）/ 页面（外观、搜索引擎…）。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Route {
    pub section: Section,
    pub page: usize,
}

impl Route {
    pub fn new(section: Section, page: usize) -> Self {
        let page = if page >= section.page_count() { 0 } else { page };
        Self { section, page }
    }

    pub fn nav_index(self) -> usize {
        self.section.nav_index(self.page)
    }

    pub fn page_label(self) -> &'static str {
        match self.section {
            Section::Desktop => DESKTOP_NAV_LABELS[self.page],
            Section::Search => NAV_LABELS[self.page],
            Section::System => SYSTEM_NAV_LABELS[self.page],
        }
    }

    pub fn title(self) -> &'static str {
        match self.section {
            Section::Desktop => DESKTOP_PAGE_TITLES[self.page],
            Section::Search => PAGE_TITLES[self.page],
            Section::System => SYSTEM_NAV_LABELS[self.page],
        }
    }

    pub fn is_data(self) -> bool {
        match self.section {
            Section::Desktop => self.page + 1 >= DESKTOP_PAGE_COUNT,
            Section::Search => self.page + 1 >= PAGE_COUNT,
            Section::System => false,
        }
    }

    pub fn can_reset(self) -> bool {
        !self.is_data() && self.section != Section::System
    }
}

pub fn nav_route(index: usize) -> Option<Route> {
    if index < DESKTOP_PAGE_COUNT {
        Some(Route::new(Section::Desktop, index))
    } else if index < DESKTOP_PAGE_COUNT + PAGE_COUNT {
        Some(Route::new(Section::Search, index - DESKTOP_PAGE_COUNT))
    } else if index < NAV_ITEM_COUNT {
        Some(Route::new(Section::System, index - DESKTOP_PAGE_COUNT - PAGE_COUNT))
    } else {
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Glyph {
    Contrast,
    Monitor,
    Clock,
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
    Autostart,
    AutoCopy,
    ThemeSync,
    ClockShow,
    ClockShadow,
    ShowNames,
    PanelShadow,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SegmentId {
    ThemeMode,
    Fit,
    SizeMode,
    IconSource,
    RadiusScope,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SliderId {
    CornerRadius,
    Dim,
    PanelShadowOpacity,
    PanelShadowBlur,
    PanelShadowY,
    IconSize,
    IconRadius,
    ClockSize,
    ShadowBlur,
    ShadowY,
    ShadowOpacity,
    DesktopIconSize,
    DesktopIconRadius,
    IconOpacity,
    IconGap,
    NameSize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum ButtonId {
    PickWallpaper,
    ClearWallpaper,
    NewEngine,
    ResetEngines,
    ImportLegacy,
    ToggleEngineEnabled,
    DeleteEngine,
    FetchIcon,
    PickIcon,
    ClearIcon,
    FillMissingIcons,
    CaptureHotkey,
    OpenDataDir,
    ExportConfig,
    ImportConfig,
    ResetAll,
    ResetPage,
    PickBackground,
    ClearBackground,
    PickPageDotColor,
    CaptureDesktopHotkey,
    PickClockColor,
    PickShadowColor,
    ExportSettings,
    ImportSettings,
    ExportDiagnostics,
    ResetDesktop,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Target {
    Page(Route),
    Section(Section),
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
    pub caption: RECT,
    pub caption_buttons: [RECT; 3],
    pub nav: [RECT; NAV_ITEM_COUNT],
    pub nav_sections: [RECT; SECTION_COUNT],
    pub nav_seps: [i32; SECTION_COUNT - 1],
    pub version: RECT,
    pub content: RECT,
    pub breadcrumb: RECT,
    pub title: RECT,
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
    pub message: RECT,
    pub row_h: i32,
}

impl Layout {
    pub fn px(&self, value: i32) -> i32 {
        px(self.scale, value)
    }

    pub fn caption_button_at(&self, x: i32, y: i32) -> Option<CaptionButton> {
        self.caption_buttons.iter().position(|rect|
            x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom)
            .map(|index| CaptionButton::ALL[index])
    }
}

fn zero_rect() -> RECT {
    RECT { left: 0, top: 0, right: 0, bottom: 0 }
}

pub fn compute(client_w: i32, client_h: i32, scale: f32) -> Layout {
    let p = |value: i32| px(scale, value);
    let sidebar_w = p(244);
    let caption_h = p(TITLEBAR_LOGICAL_H);
    let caption_right = client_w - p(30);
    let caption = RECT { left: caption_right - p(46) * 3, top: p(6), right: caption_right, bottom: caption_h };
    let caption_buttons = std::array::from_fn(|index| RECT {
        left: caption_right - p(46) * (3 - index as i32),
        top: caption.top,
        right: caption_right - p(46) * (2 - index as i32),
        bottom: caption_h,
    });

    // Sidebar navigation: each section has its own nested pages.
    let nav_left = p(14);
    let nav_right = sidebar_w - p(14);
    let section_h = p(24);
    let item_h = p(40);
    let item_gap = p(3);
    let mut nav_sections = [zero_rect(); SECTION_COUNT];
    let mut nav = [zero_rect(); NAV_ITEM_COUNT];
    let mut nav_seps = [0i32; SECTION_COUNT - 1];
    let mut y = p(18);
    for (section_index, section) in Section::ALL.iter().enumerate() {
        nav_sections[section_index] =
            RECT { left: nav_left, top: y, right: nav_right, bottom: y + section_h };
        y += section_h + p(2);
        for page in 0..section.page_count() {
            let index = section.nav_index(page);
            nav[index] = RECT {
                left: nav_left,
                top: y,
                right: nav_right,
                bottom: y + item_h,
            };
            y += item_h + item_gap;
        }
        y += p(8);
        if section_index + 1 < SECTION_COUNT {
            nav_seps[section_index] = y;
            y += p(10);
        }
    }

    // Sidebar bottom version row
    let version = RECT {
        left: nav_left + p(8),
        top: client_h - p(32),
        right: nav_right - p(4),
        bottom: client_h - p(14),
    };

    // Workspace header
    let content = RECT { left: sidebar_w, top: 0, right: client_w, bottom: client_h };
    let pad_x = p(30);
    let inner_left = sidebar_w + pad_x;
    let inner_right = client_w - pad_x;
    let breadcrumb = RECT {
        left: inner_left,
        top: p(16),
        right: caption.left - p(12),
        bottom: p(16) + p(16),
    };
    let title = RECT {
        left: inner_left,
        top: breadcrumb.bottom + p(10),
        right: breadcrumb.right,
        bottom: breadcrumb.bottom + p(10) + p(32),
    };
    let reset_button = RECT {
        left: inner_right - p(104),
        top: caption.bottom + p(8),
        right: inner_right,
        bottom: caption.bottom + p(8) + p(28),
    };
    let header_bottom = title.bottom + p(32);
    let message = RECT { left: inner_left, top: client_h - p(28), right: inner_right, bottom: client_h - p(4) };
    let body = RECT {
        left: inner_left,
        top: header_bottom,
        right: inner_right,
        bottom: message.top - p(6),
    };
    let body_w = (body.right - body.left).max(1);
    let gap = p(18);

    // Wallpaper page columns
    let wall_left_w = (((body_w - gap).max(1) as f32) * 0.43).round() as i32;
    let wall_left_max = (body_w - gap - p(360)).max(p(300));
    let wall_left_w = wall_left_w.clamp(p(340).min(wall_left_max), wall_left_max);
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
    let engine_left_max = (body_w - gap - p(380)).max(p(300));
    let engine_left_w = engine_left_w.clamp(p(330).min(engine_left_max), engine_left_max);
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
    let narrow_w = body_w.min(p(840));
    let narrow_left = body.left + (body_w - narrow_w) / 2;
    let narrow = RECT { left: narrow_left, top: body.top, right: narrow_left + narrow_w, bottom: body.bottom };

    Layout {
        scale,
        client_w,
        client_h,
        sidebar_w,
        caption,
        caption_buttons,
        nav,
        nav_sections,
        nav_seps,
        version,
        content,
        breadcrumb,
        title,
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
        message,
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
    BackgroundPreview { reference: Option<String> },
    ClockPreview,
    ThemeCard { index: usize, selected: bool, reference: Option<String> },
    ColorButton { target: Target, value: String },
    PageDotsPreview,
    WallpaperGrid { items: Vec<WallpaperItem> },
    IconShowcase,
    KeyStage { label: String, capturing: bool },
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
    /// Full control bounds, including controls outside the current scroll viewport.
    pub focus_targets: Vec<(Target, RECT)>,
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
    focus_targets: Vec<(Target, RECT)>,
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
            focus_targets: Vec::new(),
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
        self.focus_targets.push((target, rect));
        if let Some(clipped) = self.clip(rect) {
            self.hits.push((target, clipped));
        }
    }

    fn push(&mut self, rect: RECT, control: RECT, label: &str, kind: WidgetKind) {
        self.widgets.push(Widget { rect, control, label: label.to_string(), kind });
    }

    fn card_begin_ex(&mut self, glyph: Option<Glyph>, title: &str, danger: bool) -> usize {
        self.card_begin_sized(glyph, title, danger, 18, 14)
    }

    fn card_begin_compact(&mut self, glyph: Option<Glyph>, title: &str) -> usize {
        self.card_begin_sized(glyph, title, false, 13, 10)
    }

    fn card_begin_sized(
        &mut self,
        glyph: Option<Glyph>,
        title: &str,
        danger: bool,
        padding: i32,
        header_gap: i32,
    ) -> usize {
        let index = self.widgets.len();
        let pad = self.px(padding);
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
            self.y = header_rect.bottom + self.px(header_gap);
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
        let width = self.px(width);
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
        let width = self.px(width);
        let h = self.px(26);
        let center = (header.top + header.bottom) / 2;
        let rect = RECT { left: header.right - width, top: center - h / 2, right: header.right, bottom: center + h / 2 };
        self.hit(target, rect);
        self.push(rect, rect, "", WidgetKind::Link { target, label: label.to_string(), glyph });
        rect
    }

    fn header_pill_right(&mut self, right: i32, text: &str, tone: PillTone, width: i32) -> RECT {
        let header = self.card_header_rect;
        let width = self.px(width);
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

    fn compact_divider(&mut self) {
        let height = self.px(6);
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
        self.focus_targets.push((Target::Field(id), control));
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
        self.slider_row_sized(label, target, value, min, max, display, 42);
    }

    fn slider_row_compact(&mut self, label: &str, target: Target, value: i32, min: i32, max: i32, display: String) {
        self.slider_row_sized(label, target, value, min, max, display, 36);
    }

    fn slider_row_sized(&mut self, label: &str, target: Target, value: i32, min: i32, max: i32, display: String, row_height: i32) {
        let height = self.px(row_height);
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
            let w = self.px(width).min(self.right - self.left);
            RECT { left: self.right - w, top: self.y, right: self.right, bottom: self.y + height }
        };
        for (index, option) in segment_option_rects(control, self.scale, options.len()).into_iter().enumerate() {
            self.hit(Target::Segment(segment, index), option);
        }
        self.push(rect, control, label, WidgetKind::Segment { segment, options, selected });
        self.y += height + self.px(8);
    }

    fn between_row(&mut self, title: &str, desc: &str, control: BetweenControl, control_w: i32, height: i32) {
        let control_w = self.px(control_w);
        let height = self.px(height);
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

    fn key_stage(&mut self, label: &str, capturing: bool) {
        let height = self.px(112);
        let rect = RECT { left: self.left, top: self.y, right: self.right, bottom: self.y + height };
        self.push(rect, rect, "", WidgetKind::KeyStage { label: label.to_string(), capturing });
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

/// Page-level scrollbars live on the far right edge of the workspace rather
/// than on the right edge of the centered content column.
fn page_scroll_rect(layout: &Layout, body: RECT) -> RECT {
    RECT {
        left: layout.content.right - layout.px(12),
        top: body.top,
        right: layout.content.right,
        bottom: body.bottom,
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
    b.between_row(
        "面板阴影",
        "关闭后窗口尺寸与面板内容完全一致。",
        BetweenControl::Toggle {
            target: Target::Toggle(ToggleId::PanelShadow),
            on: draft.panel.shadow,
        },
        44,
        54,
    );
    if draft.panel.shadow {
        b.slider_row(
            "阴影浓度",
            Target::Slider(SliderId::PanelShadowOpacity),
            draft.panel.shadow_opacity,
            0,
            100,
            format!("{}%", draft.panel.shadow_opacity),
        );
        b.slider_row(
            "阴影模糊",
            Target::Slider(SliderId::PanelShadowBlur),
            draft.panel.shadow_blur,
            0,
            32,
            format!("{} px", draft.panel.shadow_blur),
        );
        b.slider_row(
            "阴影下移",
            Target::Slider(SliderId::PanelShadowY),
            draft.panel.shadow_y,
            0,
            40,
            format!("{} px", draft.panel.shadow_y),
        );
    }
    b.card_end(card);

    let card = b.card_begin(Some(Glyph::Scan), "面板尺寸");
    let size_index = if draft.panel.size_mode == "fixed" { 1 } else { 0 };
    b.segment_row("尺寸模式", SegmentId::SizeMode, &SIZE_MODE_OPTIONS, size_index, 196);
    if draft.panel.size_mode == "fixed" {
        b.dimension_fields();
        b.hint("单位为实际像素；按此尺寸显示，超出屏幕时自动等比缩小。");
    }
    b.card_end(card);

    let max_scroll = b.max_scroll();
    PageModel {
        widgets: b.widgets,
        hits: b.hits,
        focus_targets: b.focus_targets,
        fields: b.fields,
        max_scroll,
        scroll_start: 0,
        scroll_clip: None,
        clip: layout.wall_left,
        scroll_rect: page_scroll_rect(layout, layout.wall_left),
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
        "使用搜索引擎页选定的来源。",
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
        focus_targets: b.focus_targets,
        fields: b.fields,
        max_scroll,
        scroll_start: 0,
        scroll_clip: None,
        clip: layout.narrow,
        scroll_rect: page_scroll_rect(layout, layout.narrow),
    }
}

fn build_keys(state: &SettingsState, layout: &Layout) -> PageModel {
    let draft = &state.draft;
    let mut b = Builder::new(layout, layout.narrow, state.scroll);

    let card = b.card_begin(Some(Glyph::Keyboard), "唤出快捷键");
    b.header_pill("全局快捷键", PillTone::Neutral, 78);
    b.key_stage(&draft.hotkey.label(), state.capturing == Some(CaptureTarget::Search));
    let label = if state.capturing == Some(CaptureTarget::Search) { "取消录制" } else { "修改快捷键" };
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
        "",
        BetweenControl::Toggle { target: Target::Toggle(ToggleId::AutoCopy), on: draft.auto_copy_selection },
        44,
        54,
    );
    b.card_end(card);

    b.info_box(
        vec![
            "通过 Ctrl+C 获取选中文本，终端或游戏中可关闭。".to_string(),
        ],
        Glyph::Info,
    );

    let max_scroll = b.max_scroll();
    PageModel {
        widgets: b.widgets,
        hits: b.hits,
        focus_targets: b.focus_targets,
        fields: b.fields,
        max_scroll,
        scroll_start: 0,
        scroll_clip: None,
        clip: layout.narrow,
        scroll_rect: page_scroll_rect(layout, layout.narrow),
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
        "导出数据",
        "将当前搜索面板设置导出为 JSON 文件。",
        BetweenControl::Button {
            target: Target::Button(ButtonId::ExportConfig),
            label: "导出数据".to_string(),
            style: ButtonStyle::Secondary,
            glyph: Some(Glyph::Download),
        },
        98,
        54,
    );
    b.divider();
    b.between_row(
        "导入数据",
        "从 JSON 文件载入搜索面板设置。",
        BetweenControl::Button {
            target: Target::Button(ButtonId::ImportConfig),
            label: "导入数据".to_string(),
            style: ButtonStyle::Secondary,
            glyph: Some(Glyph::Upload),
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
        "重置壁纸、引擎、图标和快捷键。",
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
        focus_targets: b.focus_targets,
        fields: b.fields,
        max_scroll,
        scroll_start: 0,
        scroll_clip: None,
        clip: layout.narrow,
        scroll_rect: page_scroll_rect(layout, layout.narrow),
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
                glyph: Some(Glyph::RotateCcw),
                width: layout.px(104),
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
    let mut focus_targets = fixed.focus_targets;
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
            284,
        );
        ed.hint(draft.icon.source().hint());
        ed.divider();
        ed.action_row(
            &[],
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
    focus_targets.extend(ed.focus_targets);
    fields.extend(ed.fields);
    // Scrolling list widgets go last so only they are clipped to the list view.
    let scroll_start = widgets.len();
    widgets.extend(list.widgets);
    hits.extend(list.hits);
    focus_targets.extend(list.focus_targets);
    fields.extend(list.fields);

    PageModel {
        widgets,
        hits,
        focus_targets,
        fields,
        max_scroll,
        scroll_start,
        scroll_clip: Some(list_view),
        clip: layout.content,
        scroll_rect: list_view,
    }
}

fn desktop_color_label(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        "跟随主题".to_string()
    } else {
        trimmed.to_string()
    }
}

fn desktop_wallpaper_preview_height(width: i32, dims: Option<(u32, u32)>, scale: f32) -> i32 {
    let Some((image_width, image_height)) =
        dims.filter(|(width, height)| *width > 0 && *height > 0)
    else {
        return px(scale, 220);
    };
    ((width.max(1) as f64 * image_height as f64 / image_width as f64).round())
        .clamp(1.0, i32::MAX as f64) as i32
}

fn build_desktop_appearance(state: &SettingsState, layout: &Layout) -> PageModel {
    let draft = &state.desktop;
    // Keep the theme choices at their readable narrow width while letting the
    // wallpaper preview and its controls use the full settings content width.
    let mut b = Builder::new(layout, layout.body, state.scroll);
    b.column_left = layout.narrow.left;
    b.column_right = layout.narrow.right;

    let card = b.card_begin(None, "主题模式");
    let gap = b.px(14);
    let count = THEME_KEYS.len() as i32;
    let width = (b.right - b.left - gap * (count - 1)) / count;
    let height = b.px(166);
    for (index, key) in THEME_KEYS.iter().enumerate() {
        let left = b.left + index as i32 * (width + gap);
        let rect = RECT {
            left,
            top: b.y,
            right: if index + 1 == THEME_KEYS.len() { b.right } else { left + width },
            bottom: b.y + height,
        };
        b.hit(Target::Segment(SegmentId::ThemeMode, index), rect);
        b.push(
            rect,
            rect,
            "",
            WidgetKind::ThemeCard {
                index,
                selected: draft.theme.mode == *key,
                reference: draft.theme.background_image.clone(),
            },
        );
    }
    b.y += height + b.px(10);
    b.divider();
    b.between_row(
        "设置窗口跟随桌面主题",
        "",
        BetweenControl::Toggle {
            target: Target::Toggle(ToggleId::ThemeSync),
            on: draft.theme.sync_settings_theme,
        },
        48,
        44,
    );
    b.card_end(card);

    b.column_left = layout.body.left;
    b.column_right = layout.body.right;

    let card = b.card_begin(None, "桌面背景壁纸");
    let preview_width = b.right - b.left;
    let preview_height =
        desktop_wallpaper_preview_height(preview_width, state.desktop_wallpaper_dims, b.scale);
    let preview = RECT {
        left: b.left,
        top: b.y,
        right: b.right,
        bottom: b.y + preview_height,
    };
    b.push(
        preview,
        preview,
        "",
        WidgetKind::BackgroundPreview { reference: draft.theme.background_image.clone() },
    );
    let button_top = preview.bottom + b.px(12);
    let mut button_left = b.right - b.px(108) * 2 - b.px(10);
    for (id, label, style, glyph) in [
        (ButtonId::PickBackground, "选择图片", ButtonStyle::Primary, Glyph::Upload),
        (ButtonId::ClearBackground, "清除背景", ButtonStyle::Secondary, Glyph::Eraser),
    ] {
        let rect = RECT {
            left: button_left,
            top: button_top,
            right: button_left + b.px(108),
            bottom: button_top + b.px(34),
        };
        let target = Target::Button(id);
        let disabled = id == ButtonId::ClearBackground && draft.theme.background_image.is_none();
        if !disabled {
            b.hit(target, rect);
        }
        b.push(
            rect,
            rect,
            "",
            WidgetKind::Button { target, label: label.to_string(), style, glyph: Some(glyph), small: false, disabled },
        );
        button_left = rect.right + b.px(10);
    }
    b.y = button_top + b.px(34);
    b.divider();
    let title = RECT { left: b.left, top: b.y, right: b.right - b.px(150), bottom: b.y + b.px(24) };
    b.push(
        title,
        title,
        "",
        WidgetKind::CardHeader { glyph: None, title: "分页圆点颜色".to_string(), danger: false },
    );
    let dots = RECT { left: b.left, top: title.bottom + b.px(4), right: b.right - b.px(150), bottom: title.bottom + b.px(24) };
    b.push(dots, dots, "", WidgetKind::PageDotsPreview);
    let color = RECT { left: b.right - b.px(126), top: b.y + b.px(6), right: b.right, bottom: b.y + b.px(40) };
    let target = Target::Button(ButtonId::PickPageDotColor);
    b.hit(target, color);
    b.push(color, color, "", WidgetKind::ColorButton { target, value: draft.theme.page_dot_color.clone() });
    b.y = dots.bottom;
    b.card_end(card);

    let max_scroll = (b.max_scroll() - b.px(14)).max(0);
    PageModel {
        widgets: b.widgets,
        hits: b.hits,
        focus_targets: b.focus_targets,
        fields: b.fields,
        max_scroll,
        scroll_start: 0,
        scroll_clip: None,
        clip: layout.body,
        scroll_rect: page_scroll_rect(layout, layout.body),
    }
}

fn build_desktop_hotkeys(state: &SettingsState, layout: &Layout) -> PageModel {
    let draft = &state.desktop;
    let mut b = Builder::new(layout, layout.narrow, state.scroll);
    let capturing = state.capturing == Some(CaptureTarget::Desktop);

    let card = b.card_begin(Some(Glyph::Keyboard), "全局快捷键");
    b.header_pill("全局快捷键", PillTone::Neutral, 78);
    b.key_stage(&draft.hotkey.label(), capturing);
    b.between_row(
        "显示或隐藏桌面",
        "组合键需包含 Ctrl 或 Alt，按 Esc 取消录制。",
        BetweenControl::Button {
            target: Target::Button(ButtonId::CaptureDesktopHotkey),
            label: if capturing { "取消录制" } else { "修改快捷键" }.to_string(),
            style: ButtonStyle::Secondary,
            glyph: Some(Glyph::Pencil),
        },
        104,
        54,
    );
    b.card_end(card);

    b.info_box(
        vec![
            "快捷键冲突时保留原设置。".to_string(),
        ],
        Glyph::Info,
    );

    let max_scroll = b.max_scroll();
    PageModel {
        widgets: b.widgets,
        hits: b.hits,
        focus_targets: b.focus_targets,
        fields: b.fields,
        max_scroll,
        scroll_start: 0,
        scroll_clip: None,
        clip: layout.narrow,
        scroll_rect: page_scroll_rect(layout, layout.narrow),
    }
}

fn build_desktop_clock(state: &SettingsState, layout: &Layout) -> PageModel {
    let clock = &state.desktop.theme.clock;
    let mut preview_builder = Builder::new(layout, layout.narrow, state.scroll);
    let preview_h = preview_builder.px(160);
    let preview = RECT {
        left: preview_builder.left,
        top: preview_builder.y,
        right: preview_builder.right,
        bottom: preview_builder.y + preview_h,
    };
    preview_builder.push(preview, preview, "", WidgetKind::ClockPreview);

    let gap = preview_builder.px(10);
    let controls_top = preview.bottom + state.scroll + gap;
    let left = preview_builder.left;
    let right = preview_builder.right;
    let mut display = Builder::new_clipped(
        layout,
        layout.narrow,
        left,
        right,
        controls_top,
        state.scroll,
    );
    let card = display.card_begin_compact(Some(Glyph::Clock), "时钟显示");
    display.between_row(
        "显示时钟",
        "",
        BetweenControl::Toggle {
            target: Target::Toggle(ToggleId::ClockShow),
            on: clock.show,
        },
        44,
        44,
    );
    display.compact_divider();
    display.slider_row_compact(
        "时钟大小",
        Target::Slider(SliderId::ClockSize),
        clock.size_px(),
        ClockSettings::MIN_SIZE_PX,
        ClockSettings::MAX_SIZE_PX,
        format!("{} px", clock.size_px()),
    );
    display.compact_divider();
    display.between_row(
        "时钟颜色",
        "",
        BetweenControl::Button {
            target: Target::Button(ButtonId::PickClockColor),
            label: desktop_color_label(&clock.color),
            style: ButtonStyle::Secondary,
            glyph: Some(Glyph::Sparkles),
        },
        104,
        44,
    );
    display.card_end(card);

    let shadow_top = display.y + state.scroll;
    let mut shadow = Builder::new_clipped(
        layout,
        layout.narrow,
        left,
        right,
        shadow_top,
        state.scroll,
    );
    let card = shadow.card_begin_compact(Some(Glyph::Sparkles), "文字阴影");
    shadow.between_row(
        "显示阴影",
        "",
        BetweenControl::Toggle {
            target: Target::Toggle(ToggleId::ClockShadow),
            on: clock.shadow,
        },
        44,
        44,
    );
    shadow.compact_divider();
    shadow.slider_row_compact(
        "阴影模糊",
        Target::Slider(SliderId::ShadowBlur),
        clock.shadow_blur,
        0,
        80,
        format!("{} px", clock.shadow_blur),
    );
    shadow.slider_row_compact(
        "阴影下移",
        Target::Slider(SliderId::ShadowY),
        clock.shadow_y,
        0,
        40,
        format!("{} px", clock.shadow_y),
    );
    shadow.slider_row_compact(
        "阴影不透明度",
        Target::Slider(SliderId::ShadowOpacity),
        clock.shadow_opacity,
        0,
        100,
        format!("{}%", clock.shadow_opacity),
    );
    shadow.compact_divider();
    shadow.between_row(
        "阴影颜色",
        "",
        BetweenControl::Button {
            target: Target::Button(ButtonId::PickShadowColor),
            label: desktop_color_label(&clock.shadow_color),
            style: ButtonStyle::Secondary,
            glyph: Some(Glyph::Sparkles),
        },
        104,
        44,
    );
    shadow.card_end(card);

    let content_bottom = shadow.y + state.scroll - shadow.px(14);
    let max_scroll = (content_bottom - layout.narrow.bottom).max(0);
    let mut widgets = preview_builder.widgets;
    widgets.extend(display.widgets);
    widgets.extend(shadow.widgets);
    let mut hits = display.hits;
    hits.extend(shadow.hits);
    let mut focus_targets = display.focus_targets;
    focus_targets.extend(shadow.focus_targets);
    PageModel {
        widgets,
        hits,
        focus_targets,
        fields: Vec::new(),
        max_scroll,
        scroll_start: 0,
        scroll_clip: None,
        clip: layout.narrow,
        scroll_rect: page_scroll_rect(layout, layout.narrow),
    }
}

fn build_desktop_icons(state: &SettingsState, layout: &Layout) -> PageModel {
    let icon = &state.desktop.theme.icon;
    let opacity = (icon.opacity * 100.0).round().clamp(0.0, 100.0) as i32;
    let mut b = Builder::new(layout, layout.narrow, state.scroll);

    let card = b.card_begin_compact(None, "");
    b.slider_row_compact(
        "图标大小",
        Target::Slider(SliderId::DesktopIconSize),
        icon.size,
        20,
        200,
        format!("{} px", icon.size),
    );
    b.slider_row_compact(
        "图标圆角",
        Target::Slider(SliderId::DesktopIconRadius),
        icon.radius,
        0,
        100,
        format!("{} px", icon.radius),
    );
    b.slider_row_compact(
        "图标不透明度",
        Target::Slider(SliderId::IconOpacity),
        opacity,
        0,
        100,
        format!("{opacity}%"),
    );
    b.slider_row_compact(
        "图标间距",
        Target::Slider(SliderId::IconGap),
        icon.gap,
        0,
        240,
        format!("{} px", icon.gap),
    );
    b.divider();
    b.segment_row(
        "圆角范围",
        SegmentId::RadiusScope,
        &RADIUS_SCOPE_OPTIONS,
        if icon.radius_scope == "web" { 1 } else { 0 },
        186,
    );
    b.card_end(card);

    let card = b.card_begin_compact(None, "");
    b.between_row(
        "显示项目名称",
        "",
        BetweenControl::Toggle {
            target: Target::Toggle(ToggleId::ShowNames),
            on: icon.show_name,
        },
        44,
        44,
    );
    b.divider();
    b.slider_row_compact(
        "名称字号",
        Target::Slider(SliderId::NameSize),
        icon.name_size,
        8,
        48,
        format!("{} px", icon.name_size),
    );
    b.card_end(card);

    let max_scroll = b.max_scroll();
    PageModel {
        widgets: b.widgets,
        hits: b.hits,
        focus_targets: b.focus_targets,
        fields: b.fields,
        max_scroll,
        scroll_start: 0,
        scroll_clip: None,
        clip: layout.narrow,
        scroll_rect: page_scroll_rect(layout, layout.narrow),
    }
}

fn file_size_text(path: &str) -> String {
    std::fs::metadata(path)
        .map(|metadata| format!("{:.1} KB", metadata.len() as f64 / 1024.0))
        .unwrap_or_else(|_| "0 KB".to_string())
}

fn build_desktop_data(state: &SettingsState, layout: &Layout) -> PageModel {
    let mut b = Builder::new(layout, layout.narrow, state.scroll);

    let card = b.card_begin(Some(Glyph::Archive), "备份与迁移");
    b.between_row(
        "导出设置和背景",
        "将桌面设置与背景图片打包导出为 JSON 文件。",
        BetweenControl::Button {
            target: Target::Button(ButtonId::ExportSettings),
            label: "导出数据".to_string(),
            style: ButtonStyle::Secondary,
            glyph: Some(Glyph::Download),
        },
        104,
        54,
    );
    b.divider();
    b.between_row(
        "导入设置和背景",
        "从 JSON 文件载入桌面设置。",
        BetweenControl::Button {
            target: Target::Button(ButtonId::ImportSettings),
            label: "导入数据".to_string(),
            style: ButtonStyle::Secondary,
            glyph: Some(Glyph::Upload),
        },
        104,
        54,
    );
    b.card_end(card);

    let card = b.card_begin(Some(Glyph::FileJson), "本地存储");
    b.header_pill("本地配置", PillTone::Green, 74);
    b.data_row(
        Glyph::FileJson,
        "桌面设置",
        &state.settings_file_text,
        &file_size_text(&state.settings_file_text),
        true,
    );
    b.data_row(
        Glyph::Database,
        "项目数据",
        &state.data_file_text,
        &file_size_text(&state.data_file_text),
        false,
    );
    b.info_box(
        vec!["桌面设置只保存在本机，不会上传到网络。".to_string()],
        Glyph::Lock,
    );
    b.card_end(card);

    let card = b.card_begin(Some(Glyph::HardDrive), "诊断");
    b.between_row(
        "导出诊断信息",
        "导出环境、路径、设置概况与最近日志，便于排查问题。",
        BetweenControl::Button {
            target: Target::Button(ButtonId::ExportDiagnostics),
            label: "导出诊断".to_string(),
            style: ButtonStyle::Secondary,
            glyph: Some(Glyph::Download),
        },
        104,
        54,
    );
    b.card_end(card);

    let card = b.card_begin_danger(Some(Glyph::AlertTriangle), "重置设置");
    b.between_row(
        "恢复默认设置",
        "重置桌面外观、时钟、图标和全局热键。",
        BetweenControl::Button {
            target: Target::Button(ButtonId::ResetDesktop),
            label: "恢复默认".to_string(),
            style: ButtonStyle::Danger,
            glyph: Some(Glyph::RotateCcw),
        },
        104,
        54,
    );
    b.card_end(card);

    let max_scroll = b.max_scroll();
    PageModel {
        widgets: b.widgets,
        hits: b.hits,
        focus_targets: b.focus_targets,
        fields: b.fields,
        max_scroll,
        scroll_start: 0,
        scroll_clip: None,
        clip: layout.narrow,
        scroll_rect: page_scroll_rect(layout, layout.narrow),
    }
}

fn build_system(state: &SettingsState, layout: &Layout) -> PageModel {
    let mut b = Builder::new(layout, layout.narrow, state.scroll);
    let card = b.card_begin(Some(Glyph::Monitor), "启动");
    b.between_row(
        "开机自动启动",
        "登录 Windows 时自动启动 Wind Desktop。",
        BetweenControl::Toggle {
            target: Target::Toggle(ToggleId::Autostart),
            on: state.autostart_enabled,
        },
        44,
        54,
    );
    b.note("启动后驻留系统托盘，使用快捷键或托盘图标唤出桌面。");
    b.card_end(card);
    let max_scroll = b.max_scroll();
    PageModel {
        widgets: b.widgets,
        hits: b.hits,
        focus_targets: b.focus_targets,
        fields: b.fields,
        max_scroll,
        scroll_start: 0,
        scroll_clip: None,
        clip: layout.narrow,
        scroll_rect: page_scroll_rect(layout, layout.narrow),
    }
}

pub fn build_page(state: &SettingsState, layout: &Layout) -> PageModel {
    match (state.section, state.page) {
        (Section::Desktop, 0) => build_desktop_appearance(state, layout),
        (Section::Desktop, 1) => build_desktop_clock(state, layout),
        (Section::Desktop, 2) => build_desktop_icons(state, layout),
        (Section::Desktop, 3) => build_desktop_hotkeys(state, layout),
        (Section::Desktop, _) => build_desktop_data(state, layout),
        (Section::Search, 0) => build_wallpaper(state, layout),
        (Section::Search, 1) => build_engines(state, layout),
        (Section::Search, 2) => build_icons(state, layout),
        (Section::Search, 3) => build_keys(state, layout),
        (Section::Search, _) => build_data(state, layout),
        (Section::System, _) => build_system(state, layout),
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
    use crate::models::Settings;
    use crate::storage::StoragePaths;

    fn state(page: usize, scale: f32, width: i32, height: i32) -> (SettingsState, Layout) {
        state_route(Section::Search, page, scale, width, height)
    }

    fn state_route(
        section: Section,
        page: usize,
        scale: f32,
        width: i32,
        height: i32,
    ) -> (SettingsState, Layout) {
        let paths = StoragePaths::discover().unwrap();
        let mut state = SettingsState::new(
            std::ptr::null_mut(),
            Settings::default(),
            SearchSettings::default(),
            false,
            scale,
            width,
            height,
            &paths,
            Route::new(section, page),
        );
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
            assert!(layout.nav.iter().all(|rect| rect.bottom < layout.version.top));
            assert!(layout.wall_left.right < layout.wall_preview.left);
            assert!(layout.engine_list_card.right < layout.engine_editor.left);
            assert!(layout.engine_editor.right <= width && layout.engine_editor.bottom < layout.client_h);
            assert!(layout.stage.right <= layout.wall_preview.right && layout.stage.bottom < layout.preview_info.top);
            assert!(layout.preview_note.bottom <= layout.wall_preview.bottom);
            assert!(layout.message.right <= width);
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
        assert!(first
            .hits
            .iter()
            .any(|(target, _)| *target == Target::Button(ButtonId::DeleteEngine)));
    }

    #[test]
    fn scaled_fixed_width_controls_scale_with_dpi() {
        let scale = 1.5;
        let width = px(scale, WINDOW_LOGICAL_W);
        let height = px(scale, WINDOW_LOGICAL_H);
        let (state, layout) = state_route(Section::Desktop, 4, scale, width, height);
        let model = build_page(&state, &layout);
        let (_, export_rect) = model
            .hits
            .iter()
            .find(|(target, _)| *target == Target::Button(ButtonId::ExportSettings))
            .expect("export button present");
        assert_eq!(export_rect.right - export_rect.left, px(scale, 104));
        let (_, import_rect) = model
            .hits
            .iter()
            .find(|(target, _)| *target == Target::Button(ButtonId::ImportSettings))
            .expect("import button present");
        assert_eq!(import_rect.right - import_rect.left, px(scale, 104));
        // Page scrollbar sits on the workspace's right edge, not the narrow column.
        assert_eq!(model.scroll_rect.right, layout.content.right);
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
    fn shadow_controls_appear_only_when_the_shadow_is_enabled() {
        let scale = 1.0;
        let (mut state, layout) = state(0, scale, WINDOW_LOGICAL_W, WINDOW_LOGICAL_H);
        // Widgets are kept even when they scroll out of the viewport.
        let has_slider = |page: &PageModel, id: SliderId| {
            page.widgets.iter().any(|widget| {
                matches!(
                    &widget.kind,
                    WidgetKind::Slider { target: Target::Slider(slider), .. } if *slider == id
                )
            })
        };
        let has_toggle = |page: &PageModel| {
            page.widgets.iter().any(|widget| {
                matches!(
                    &widget.kind,
                    WidgetKind::Between {
                        control: BetweenControl::Toggle {
                            target: Target::Toggle(ToggleId::PanelShadow),
                            ..
                        },
                        ..
                    }
                )
            })
        };
        let page = build_page(&state, &layout);
        assert!(has_toggle(&page));
        for id in [SliderId::PanelShadowOpacity, SliderId::PanelShadowBlur, SliderId::PanelShadowY] {
            assert!(has_slider(&page, id));
        }
        state.draft.panel.shadow = false;
        let page = build_page(&state, &layout);
        assert!(!has_slider(&page, SliderId::PanelShadowBlur));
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

    #[test]
    fn desktop_wallpaper_preview_height_follows_the_image_aspect_ratio() {
        assert_eq!(desktop_wallpaper_preview_height(1200, Some((1920, 1080)), 1.0), 675);
        assert_eq!(desktop_wallpaper_preview_height(1200, Some((600, 1200)), 1.0), 2400);
        assert_eq!(desktop_wallpaper_preview_height(1200, None, 1.5), px(1.5, 220));
        assert_eq!(desktop_wallpaper_preview_height(1200, Some((0, 1080)), 1.25), px(1.25, 220));
    }

    #[test]
    fn desktop_pages_expose_controls_and_stay_inside_content() {
        for page in 0..DESKTOP_PAGE_COUNT {
            for dpi_scale in [1.0f32, 1.5, 2.0] {
                let width = px(dpi_scale, WINDOW_LOGICAL_W);
                let height = px(dpi_scale, WINDOW_LOGICAL_H);
                let (state, layout) =
                    state_route(Section::Desktop, page, dpi_scale, width, height);
                let model = build_page(&state, &layout);
                assert!(!model.widgets.is_empty(), "desktop page {page} renders widgets");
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
                assert!(model.max_scroll >= 0);
            }
        }
        let (state, layout) =
            state_route(Section::Desktop, 0, 1.0, WINDOW_LOGICAL_W, WINDOW_LOGICAL_H);
        let appearance = build_page(&state, &layout);
        assert!(appearance.hits.iter().any(|(target, _)| *target == Target::Toggle(ToggleId::ThemeSync)));
        for index in 0..THEME_KEYS.len() {
            assert!(appearance.hits.iter().any(|(target, _)| *target == Target::Segment(SegmentId::ThemeMode, index)));
        }
        assert_eq!(appearance.widgets.iter().filter(|widget| matches!(widget.kind, WidgetKind::ThemeCard { .. })).count(), 2);
        assert!(!appearance.hits.iter().any(|(target, _)| *target == Target::Segment(SegmentId::ThemeMode, 2)));
        assert_eq!(appearance.widgets.iter().filter(|widget| matches!(widget.kind, WidgetKind::Card { .. })).count(), 2);
        assert_eq!(appearance.widgets.iter().filter(|widget| matches!(widget.kind, WidgetKind::ThemeCard { selected: true, .. })).count(), 1);
        assert!(!appearance.hits.iter().any(|(target, _)| *target == Target::Button(ButtonId::ClearBackground)));
        assert!(appearance.hits.iter().any(|(target, _)| *target == Target::Button(ButtonId::PickBackground)));
        assert!(appearance
            .widgets
            .iter()
            .any(|widget| matches!(widget.kind, WidgetKind::BackgroundPreview { .. })));
        // Hotkeys moved out of the appearance page into their own page.
        assert!(!appearance
            .hits
            .iter()
            .any(|(target, _)| *target == Target::Button(ButtonId::CaptureDesktopHotkey)));
        assert_eq!(appearance.clip.left, layout.body.left);
        assert_eq!(appearance.clip.right, layout.body.right);
        assert_eq!(appearance.scroll_rect.right, layout.content.right);
        let (mut state, layout) = state_route(Section::Desktop, 0, 1.0, 1440, 900);
        state.desktop.theme.mode = "frosted".into();
        state.desktop.normalize();
        state.desktop.theme.background_image = Some("backgrounds/sample.png".into());
        state.desktop_wallpaper_dims = Some((1920, 1080));
        let appearance = build_page(&state, &layout);
        assert!(appearance.max_scroll > 0, "full-width wallpaper preview can scroll to the remaining controls");
        let preview = appearance.widgets.iter().find_map(|widget| {
            matches!(widget.kind, WidgetKind::BackgroundPreview { .. }).then_some(widget.rect)
        }).expect("desktop wallpaper preview");
        assert_eq!(preview.left, layout.body.left + layout.px(18));
        assert_eq!(preview.right, layout.body.right - layout.px(18));
        assert!(preview.right - preview.left > layout.narrow.right - layout.narrow.left);
        assert_eq!(
            preview.bottom - preview.top,
            ((preview.right - preview.left) as f64 * 1080.0 / 1920.0).round() as i32
        );
        let theme_card = appearance.widgets.iter().find_map(|widget| {
            matches!(widget.kind, WidgetKind::ThemeCard { index: 0, .. }).then_some(widget.rect)
        }).expect("light theme choice");
        assert!(theme_card.left >= layout.narrow.left && theme_card.right <= layout.narrow.right);
        state.scroll = appearance.max_scroll;
        let scrolled = build_page(&state, &layout);
        assert!(scrolled.hits.iter().any(|(target, _)| *target == Target::Button(ButtonId::PickPageDotColor)));
        state.scroll = 0;
        assert!(appearance.widgets.iter().any(|widget| matches!(widget.kind, WidgetKind::ThemeCard { index: 0, selected: true, .. })));
        state.desktop.theme.mode = "dark".into();
        let dark_appearance = build_page(&state, &layout);
        assert!(dark_appearance.widgets.iter().any(|widget| matches!(widget.kind, WidgetKind::ThemeCard { index: 1, selected: true, .. })));
        assert!(appearance.focus_targets.iter().any(|(target, _)| *target == Target::Button(ButtonId::ClearBackground)),
            "an existing wallpaper enables the clear action even below the viewport");
        for button in [ButtonId::PickBackground, ButtonId::ClearBackground] {
            assert!(scrolled.hits.iter().any(|(target, _)| *target == Target::Button(button)),
                "{button:?} is visible after scrolling past the full wallpaper preview");
        }
        let (state, layout) =
            state_route(Section::Desktop, 3, 1.0, WINDOW_LOGICAL_W, WINDOW_LOGICAL_H);
        let hotkeys = build_page(&state, &layout);
        assert_eq!(Route::new(Section::Desktop, 3).title(), "快捷键");
        assert!(hotkeys
            .hits
            .iter()
            .any(|(target, _)| *target == Target::Button(ButtonId::CaptureDesktopHotkey)));
        let (state, layout) =
            state_route(Section::Desktop, 2, 1.0, WINDOW_LOGICAL_W, WINDOW_LOGICAL_H);
        let model = build_page(&state, &layout);
        assert!(model.hits.iter().any(|(target, _)| *target == Target::Segment(SegmentId::RadiusScope, 0)));
        assert_eq!(model.widgets.iter().filter(|widget| matches!(widget.kind, WidgetKind::Card { .. })).count(), 2);
        assert!(model.hits.iter().any(|(target, _)| *target == Target::Slider(SliderId::DesktopIconSize)));
        assert!(model.hits.iter().any(|(target, _)| *target == Target::Slider(SliderId::IconOpacity)));
        assert!(model.hits.iter().any(|(target, _)| *target == Target::Toggle(ToggleId::ShowNames)));
        assert!(model.hits.iter().any(|(target, _)| *target == Target::Slider(SliderId::NameSize)));
    }

    #[test]
    fn desktop_clock_preview_and_control_cards_follow_the_prototype_layout() {
        for dpi_scale in [1.0f32, 1.5, 2.0] {
            let width = px(dpi_scale, WINDOW_LOGICAL_W);
            let height = px(dpi_scale, WINDOW_LOGICAL_H);
            let (state, layout) =
                state_route(Section::Desktop, 1, dpi_scale, width, height);
            let page = build_page(&state, &layout);
            let preview = page.widgets.iter().find_map(|widget| {
                matches!(widget.kind, WidgetKind::ClockPreview).then_some(widget.rect)
            }).expect("clock preview widget");
            let cards: Vec<RECT> = page.widgets.iter().filter_map(|widget| {
                matches!(widget.kind, WidgetKind::Card { .. }).then_some(widget.rect)
            }).collect();
            assert_eq!(cards.len(), 2, "display and shadow keep separate control cards");
            assert!(preview.left >= layout.narrow.left && preview.right <= layout.narrow.right);
            assert!(preview.right - preview.left >= (layout.narrow.right - layout.narrow.left) * 9 / 10);
            assert!(preview.bottom < cards[0].top);
            assert!(cards[1].top >= cards[0].bottom, "clock controls stack vertically");
            assert!(cards.iter().all(|rect| rect.left == cards[0].left && rect.right == cards[0].right));
            assert!(cards.iter().all(|rect| rect.bottom <= layout.narrow.bottom));
            assert_eq!(page.max_scroll, 0, "preview and controls remain visible together");
            assert!(page.hits.iter().any(|(target, _)| *target == Target::Toggle(ToggleId::ClockShow)));
            assert!(page.hits.iter().any(|(target, _)| *target == Target::Slider(SliderId::ClockSize)));
            assert!(page.hits.iter().any(|(target, _)| *target == Target::Button(ButtonId::PickClockColor)));
            assert!(page.hits.iter().any(|(target, _)| *target == Target::Toggle(ToggleId::ClockShadow)));
            assert!(page.hits.iter().any(|(target, _)| *target == Target::Slider(SliderId::ShadowBlur)));
            assert!(page.hits.iter().any(|(target, _)| *target == Target::Slider(SliderId::ShadowY)));
            assert!(page.hits.iter().any(|(target, _)| *target == Target::Slider(SliderId::ShadowOpacity)));
            assert!(page.hits.iter().any(|(target, _)| *target == Target::Button(ButtonId::PickShadowColor)));
        }

        let (state, layout) = state_route(Section::Desktop, 1, 1.0, 900, WINDOW_LOGICAL_H);
        let page = build_page(&state, &layout);
        let cards: Vec<RECT> = page.widgets.iter().filter_map(|widget| {
            matches!(widget.kind, WidgetKind::Card { .. }).then_some(widget.rect)
        }).collect();
        assert_eq!(cards.len(), 2);
        assert!(cards[1].top >= cards[0].bottom, "narrow windows stack the control cards");
        assert_eq!(cards[0].left, layout.narrow.left);
        assert_eq!(cards[1].right, layout.narrow.right);
        assert_eq!(page.max_scroll, 0, "the compact single-column page fits the window");
    }

    #[test]
    fn three_level_routes_map_to_sidebar_sections_and_pages() {
        assert_eq!(Route::new(Section::Desktop, 0).title(), "外观");
        assert_eq!(Route::new(Section::Search, 1).title(), "搜索引擎");
        assert_eq!(Route::new(Section::Desktop, 0).nav_index(), 0);
        assert_eq!(Route::new(Section::Search, 0).nav_index(), DESKTOP_PAGE_COUNT);
        assert_eq!(nav_route(DESKTOP_PAGE_COUNT), Some(Route::new(Section::Search, 0)));
        assert_eq!(nav_route(DESKTOP_PAGE_COUNT + PAGE_COUNT), Some(Route::new(Section::System, 0)));
        assert_eq!(Route::new(Section::System, 0).title(), "启动设置");
        assert_eq!(Section::System.label(), "系统");
        assert!(!Route::new(Section::System, 0).is_data());
        assert!(!Route::new(Section::System, 0).can_reset());
        assert_eq!(nav_route(NAV_ITEM_COUNT), None);
        assert!(Route::new(Section::Desktop, 4).is_data());
        assert!(!Route::new(Section::Desktop, 3).is_data());
        assert!(Route::new(Section::Search, 4).is_data());
        assert!(!Route::new(Section::Desktop, 0).is_data());
    }

    #[test]
    fn system_startup_toggle_fits_and_tracks_the_windows_registration_state() {
        for scale in [1.0f32, 1.25, 1.5, 2.0] {
            let (mut state, layout) = state_route(Section::System, 0, scale,
                px(scale, WINDOW_LOGICAL_W), px(scale, WINDOW_LOGICAL_H));
            for enabled in [false, true] {
                state.autostart_enabled = enabled;
                let page = build_page(&state, &layout);
                let target = Target::Toggle(ToggleId::Autostart);
                let (_, rect) = page.hits.iter().find(|(hit, _)| *hit == target).unwrap();
                assert!(rect.left >= layout.body.left && rect.right <= layout.body.right);
                assert!(rect.top >= layout.body.top && rect.bottom <= layout.body.bottom);
                assert!(page.widgets.iter().any(|widget| matches!(&widget.kind,
                    WidgetKind::Between { control: BetweenControl::Toggle { target: hit, on }, .. }
                        if *hit == target && *on == enabled)));
            }
        }
    }

    #[test]
    fn search_data_page_has_import_and_export_buttons() {
        let (state, layout) = state_route(Section::Search, 4, 1.0, 1280, 720);
        let model = build_page(&state, &layout);
        assert!(model
            .hits
            .iter()
            .any(|(target, _)| *target == Target::Button(ButtonId::ExportConfig)));
        assert!(model
            .hits
            .iter()
            .any(|(target, _)| *target == Target::Button(ButtonId::ImportConfig)));
    }
}
