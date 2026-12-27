use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::time::{Duration, Instant};

use chrono::Local;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    CreateFontW, CreateRectRgn, DeleteObject, DrawTextW, GetClipRgn, IntersectClipRect, SelectClipRgn,
    SelectObject, SetBkMode, SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DT_BOTTOM, DT_CENTER, DT_END_ELLIPSIS, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE,
    DT_VCENTER, FF_DONTCARE, HDC, HFONT, HGDIOBJ, OUT_TT_PRECIS,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipAddPathArc, GdipAddPathRectangleI, GdipClosePathFigure, GdipCreateBitmapFromFile, GdipCreateFont,
    GdipCreateFontFamilyFromName, GdipCreateFromHDC, GdipCreateLineBrushFromRectI, GdipCreatePath,
    GdipCreatePen1, GdipCreateSolidFill, GdipCreateStringFormat, GdipDeleteBrush, GdipDeleteFont,
    GdipDeleteFontFamily, GdipDeleteGraphics, GdipDeletePath, GdipDeletePen,
    GdipDeleteStringFormat, GdipDisposeImage, GdipDrawImageRectRectI, GdipDrawLine, GdipDrawPath,
    GdipDrawString, GdipFillPath, GdipFillRectangleI, GdipGetDC, GdipGetImageHeight, GdipGetImageWidth,
    GdipMeasureString,
    GdipCreateBitmapFromScan0, GdipGetImageGraphicsContext, GdipDrawImageRectI, GdipReleaseDC,
    GdipRestoreGraphics, GdipSaveGraphics, GdipSetClipRectI, GdipSetCompositingQuality, GdipSetInterpolationMode,
    GdipSetPixelOffsetMode, GdipSetSmoothingMode, GdipSetPenDashStyle, GdipSetStringFormatAlign,
    GdipSetStringFormatFlags, GdipSetStringFormatLineAlign, GdipSetStringFormatTrimming,
    GdipSetTextRenderingHint, GdipScaleWorldTransform, GdipTranslateWorldTransform, GdiplusShutdown, GdiplusStartup, GdiplusStartupInput,
    GdiplusStartupOutput, GpBrush, GpFont, GpFontFamily, GpGraphics, GpImage, GpPath, GpPen,
    GpSolidFill, GpStringFormat, Rect as GpRect, RectF, CombineModeReplace, CombineModeIntersect,
    CompositingQualityHighQuality, DashStyleDash, FillModeWinding, FontStyleBold, FontStyleRegular,
    InterpolationModeHighQualityBicubic, LinearGradientModeForwardDiagonal,
    MatrixOrderAppend, MatrixOrderPrepend, PixelOffsetModeNone, SmoothingModeAntiAlias, StringAlignmentCenter,
    StringAlignmentFar, StringAlignmentNear,     StringFormatFlagsMeasureTrailingSpaces, StringFormatFlagsNoWrap, StringTrimmingEllipsisCharacter,
    TextRenderingHintAntiAliasGridFit, TextRenderingHintClearTypeGridFit, UnitPixel, WrapModeClamp,
};

use crate::desktop::{self, Placement};
use crate::categories::{self, ICON_CHOICES};
use crate::models::{Category, GridPosition, Item, Library, Theme};
use crate::motion::{CardMotion, CardPose, LAND_DURATION, REORDER_DURATION};
use crate::shell_icons::{self, ShellIcon, ShellIconCache};
use crate::storage::AppData;
use crate::web_icons::WebIconSource;

mod group_transition;
mod icon_layer;
mod name_labels;
pub(crate) mod bitmap;
mod search;
pub use search::{SearchAction, SearchLayout};

#[cfg(test)]
const SIDEBAR_WIDTH: i32 = 112;
const SIDEBAR_HOTZONE: i32 = 8;
// A dragged item needs a slightly wider landing strip than a plain mouse
// move, because the pointer travels fast and overshooting the 8 px edge used
// to drop nothing. Kept small so dragging an icon to the first column does not
// open the rail by accident.
const SIDEBAR_DRAG_HOTZONE: i32 = 16;
const SIDEBAR_BUTTON: i32 = 80;
const SIDEBAR_MARGIN: i32 = 16;
const SIDEBAR_TOP: i32 = 28;
const SIDEBAR_GAP: i32 = 14;
const CONTENT_MARGIN: i32 = 24;
const CONTENT_TOP: i32 = 36;
const CACHE_ICON_PIXELS: i32 = 256;
const TRANSPARENT: u32 = 0x00000000;
const HOVER_DURATION: Duration = Duration::from_millis(160);
const SIDEBAR_DURATION: Duration = Duration::from_millis(200);

#[link(name = "gdiplus")]
extern "system" {
    fn GdipCreateImageAttributes(attributes: *mut *mut c_void) -> i32;
    fn GdipDisposeImageAttributes(attributes: *mut c_void) -> i32;
    fn GdipSetImageAttributesColorMatrix(attributes: *mut c_void, kind: i32, enable: i32,
        matrix: *const f32, gray_matrix: *const f32, flags: i32) -> i32;
}

struct ImageOpacity(*mut c_void);
impl ImageOpacity {
    fn new(opacity: f64) -> Self {
        let mut attributes = null_mut();
        if opacity < 0.999 {
            let mut matrix = [0.0f32;25];
            for index in 0..5 { matrix[index*5+index] = 1.0; }
            matrix[18] = opacity.clamp(0.0,1.0) as f32;
            unsafe {
                if GdipCreateImageAttributes(&mut attributes) == 0 && !attributes.is_null() {
                    GdipSetImageAttributesColorMatrix(attributes,1,1,matrix.as_ptr(),std::ptr::null(),0);
                }
            }
        }
        Self(attributes)
    }
}
impl Drop for ImageOpacity {
    fn drop(&mut self) { if !self.0.is_null() { unsafe { GdipDisposeImageAttributes(self.0); } } }
}

#[derive(Clone, Copy)]
struct SidebarAnimation {
    from: f32,
    target: f32,
    started: Instant,
}

impl SidebarAnimation {
    fn duration(&self) -> Duration {
        SIDEBAR_DURATION.mul_f32((self.target - self.from).abs())
    }

    fn value(&self, now: Instant) -> f32 {
        let duration = self.duration();
        if duration.is_zero() { return self.target; }
        let progress = (now.saturating_duration_since(self.started).as_secs_f32()
            / duration.as_secs_f32()).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - progress).powi(3);
        self.from + (self.target - self.from) * eased
    }

    fn active(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) < self.duration()
    }
}

#[derive(Clone, Copy)]
struct HoverAnimation {
    from: f32,
    target: f32,
    started: Instant,
}

impl HoverAnimation {
    fn value(&self, now: Instant) -> f32 {
        let progress = (now.saturating_duration_since(self.started).as_secs_f32()
            / HOVER_DURATION.as_secs_f32()).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - progress).powi(3);
        self.from + (self.target - self.from) * eased
    }

    fn active(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) < HOVER_DURATION
    }
}

#[derive(Clone)]
struct CardHit {
    item_id: String,
    rect: RECT,
}

#[derive(Clone)]
struct CategoryHit {
    category_id: String,
    rect: RECT,
}

#[derive(Clone)]
pub enum CategoryDialogMode {
    Create,
    Edit(String),
    Delete(String),
}

#[derive(Clone)]
pub struct CategoryDialogData {
    pub mode: CategoryDialogMode,
    pub label: String,
    pub icon: String,
    pub target_id: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CategoryDialogTarget { Close, Save, Delete, Icon(usize), Destination }

struct CategoryDialogState {
    data: CategoryDialogData,
    item_count: usize,
    target_label: String,
    error: String,
    hovered: Option<CategoryDialogTarget>,
}

pub enum CategoryDialogEvent { Close, Save, Delete, ChooseDestination(RECT) }

pub struct CategoryDialogLayout {
    pub scale: f32,
    pub name: RECT,
    panel: RECT,
    close: RECT,
    cancel: RECT,
    save: RECT,
    destination: RECT,
    delete: Option<RECT>,
    icons: Vec<RECT>,
}

#[derive(Clone, Copy)]
struct GridGeometry {
    viewport: RECT,
    left: i32,
    columns: u32,
    card_width: i32,
    card_height: i32,
    step_x: i32,
    step_y: i32,
}

impl GridGeometry {
    fn position(&self, x: i32, y: i32, scroll: i32) -> GridPosition {
        GridPosition {
            column: ((x - self.left + (self.step_x - self.card_width) / 2)
                .max(0) / self.step_x).min(self.columns as i32 - 1) as u32,
            row: ((y - self.viewport.top + scroll + (self.step_y - self.card_height) / 2)
                .max(0) / self.step_y).min(desktop::MAX_GRID_ROW as i32) as u32,
        }
    }

    fn card(&self, position: GridPosition, scroll: i32) -> RECT {
        let left = self.left + position.column as i32 * self.step_x;
        let top = self.viewport.top + position.row as i32 * self.step_y - scroll;
        RECT { left, top, right: left + self.card_width, bottom: top + self.card_height }
    }

    fn pose(&self, position: GridPosition) -> CardPose {
        let card = self.card(position, 0);
        CardPose { x: card.left as f32, y: card.top as f32, lift: 0.0 }
    }

    fn drag_target(&self, pose: CardPose, previous: Option<GridPosition>, slop: i32) -> GridPosition {
        let mut target = GridPosition {
            column: (((pose.x - self.left as f32) / self.step_x as f32).round() as i32)
                .clamp(0, self.columns as i32 - 1) as u32,
            row: (((pose.y - self.viewport.top as f32) / self.step_y as f32).round() as i32)
                .clamp(0, desktop::MAX_GRID_ROW as i32) as u32,
        };
        if let Some(previous) = previous {
            let center = self.pose(previous);
            if (pose.x - center.x).abs() < self.step_x as f32 / 2.0 + slop as f32 {
                target.column = previous.column;
            }
            if (pose.y - center.y).abs() < self.step_y as f32 / 2.0 + slop as f32 {
                target.row = previous.row;
            }
        }
        target
    }
}

enum PointerGesture {
    Item {
        anchor: String,
        start: (i32, i32),
        cursor: (i32, i32),
        original_selection: HashSet<String>,
        collapse: bool,
        dragging: bool,
        grab: (f32, f32),
        origins: HashMap<String, CardPose>,
        target_cell: Option<GridPosition>,
        base: Vec<Placement>,
        preview: Option<Vec<Placement>>,
    },
    Marquee {
        start: (i32, i32), // Content coordinates, so scrolling preserves the origin.
        cursor: (i32, i32),
        original_selection: HashSet<String>,
        base: HashSet<String>,
        toggle: bool,
        active: bool,
    },
}

impl PointerGesture {
    fn cursor(&self) -> (i32, i32) {
        match self { Self::Item { cursor, .. } | Self::Marquee { cursor, .. } => *cursor }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum PointerDrop {
    Positions(Vec<Placement>),
    Category { source: String, target: String, item_ids: Vec<String> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionMove {
    Left,
    Right,
    Up,
    Down,
}

const ADD_DIALOG_COLORS: [&str; 12] = [
    "#ef4444", "#f97316", "#f59e0b", "#84cc16", "#10b981", "#06b6d4",
    "#3b82f6", "#6366f1", "#8b5cf6", "#d946ef", "#ec4899", "#64748b",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddItemKind {
    File,
    Folder,
    Url,
}

impl AddItemKind {
    pub fn kind_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Folder => "folder",
            Self::Url => "url",
        }
    }

    pub fn from_item(item: &Item) -> Self {
        match item.kind.as_str() {
            "folder" => Self::Folder,
            "url" => Self::Url,
            _ => Self::File,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::File => "文件",
            Self::Folder => "文件夹",
            Self::Url => "网址",
        }
    }

    fn path_label(self) -> &'static str {
        match self {
            Self::File => "文件路径",
            Self::Folder => "文件夹路径",
            Self::Url => "官网地址（用于获取图标）",
        }
    }

    fn path_action(self) -> &'static str {
        match self {
            Self::File | Self::Folder => "浏览",
            Self::Url => "获取",
        }
    }

    fn auto_icon_label(self) -> &'static str {
        match self {
            Self::File | Self::Folder => "系统图标",
            Self::Url => "官方图标",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddIconChoice {
    Auto,
    Text,
    Custom,
}

#[derive(Clone, Copy)]
pub enum AddDialogEvent {
    Close,
    BrowsePath,
    FetchIcon,
    OpenSourceMenu(RECT),
    PickCustomIcon,
    PickCustomColor,
    Save,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AddDialogTarget {
    Close,
    PathAction,
    Source,
    Color(usize),
    Slider,
    IconChoice(usize),
    Cancel,
    Save,
}

#[derive(Clone, Copy)]
struct AddDialogHit {
    target: AddDialogTarget,
    rect: RECT,
}

#[derive(Clone, Debug)]
pub struct AddDialogData {
    pub kind: AddItemKind,
    pub icon_choice: AddIconChoice,
    pub color: Option<String>,
    pub icon_scale: i32,
    pub icon_url: Option<String>,
    pub custom_icon: Option<String>,
    pub source: WebIconSource,
    pub editing_item: Option<Item>,
}

#[derive(Clone, Copy)]
pub struct AddDialogEditRects {
    pub scale: f32,
    pub path: RECT,
    pub name: RECT,
    pub icon_text: RECT,
}

#[derive(Clone)]
struct AddDialogLayout {
    panel: RECT,
    scale: f32,
    close: RECT,
    path_edit: RECT,
    path_action: RECT,
    source_button: RECT,
    name_edit: RECT,
    color_swatches: Vec<RECT>,
    icon_text_edit: RECT,
    slider: RECT,
    choice_tiles: Vec<RECT>,
    preview_panel: RECT,
    cancel: RECT,
    save: RECT,
    divider_y: i32,
    path_label_y: i32,
    name_label_y: i32,
    color_label_y: i32,
    icon_text_label_y: i32,
    size_label_y: i32,
    choice_label_y: i32,
    hint_y: i32,
    footer_line_y: i32,
}

struct AddDialogState {
    kind: AddItemKind,
    icon_choice: AddIconChoice,
    path: String,
    name: String,
    icon_text: String,
    color: Option<String>,
    icon_scale: i32,
    source: WebIconSource,
    icon_url: Option<String>,
    custom_icon: Option<String>,
    editing_item: Option<Item>,
    error: String,
    hint: String,
    hovered: Option<AddDialogTarget>,
    hits: Vec<AddDialogHit>,
}

impl AddDialogState {
    fn new(kind: AddItemKind) -> Self {
        let source = WebIconSource::FaviconsPage;
        let hint = match kind {
            AddItemKind::File => "选择文件后会优先显示 Windows 系统图标",
            AddItemKind::Folder => "选择文件夹后会优先显示 Windows 系统图标",
            AddItemKind::Url => source.hint(),
        };
        Self {
            kind,
            icon_choice: AddIconChoice::Auto,
            path: String::new(),
            name: String::new(),
            icon_text: String::new(),
            color: None,
            icon_scale: 100,
            source,
            icon_url: None,
            custom_icon: None,
            editing_item: None,
            error: String::new(),
            hint: hint.to_string(),
            hovered: None,
            hits: Vec::new(),
        }
    }

    fn from_item(item: &Item) -> Self {
        let kind = AddItemKind::from_item(item);
        let is_web_icon = item.icon_url.as_deref().is_some_and(|path| {
            item.kind == "url"
                && Path::new(path)
                    .file_name()
                    .and_then(|value| value.to_str())
                    .is_some_and(|name| name.starts_with("web-"))
        });
        let is_custom_icon = item.icon_url.is_some() && !is_web_icon;
        let icon_choice = if item.icon_text.is_some() {
            AddIconChoice::Text
        } else if is_custom_icon {
            AddIconChoice::Custom
        } else {
            AddIconChoice::Auto
        };
        let mut dialog = Self::new(kind);
        dialog.icon_choice = icon_choice;
        dialog.path = item.path.clone();
        dialog.name = item.name.clone();
        dialog.icon_text = item.icon_text.clone().unwrap_or_default();
        dialog.color = item.color.clone();
        dialog.icon_scale = item.icon_scale.clamp(20, 100);
        dialog.icon_url = if is_web_icon || item.icon_url.is_none() {
            item.icon_url.clone()
        } else {
            None
        };
        dialog.custom_icon = if is_custom_icon {
            item.icon_url.clone()
        } else {
            None
        };
        dialog.editing_item = Some(item.clone());
        dialog.hint = "修改后会更新当前项目，原始文件不会被移动".to_string();
        dialog
    }

    fn preview_item(&self) -> Item {
        let icon_url = match self.icon_choice {
            AddIconChoice::Auto => self.icon_url.clone(),
            AddIconChoice::Custom => self.custom_icon.clone(),
            AddIconChoice::Text => None,
        };
        let icon_text = if self.icon_choice == AddIconChoice::Text {
            Some(self.icon_text.trim().chars().take(4).collect())
                .filter(|value: &String| !value.is_empty())
        } else {
            None
        };
        Item {
            id: self
                .editing_item
                .as_ref()
                .map(|item| item.id.clone())
                .unwrap_or_else(|| "dialog-preview".to_string()),
            name: self.name.clone(),
            path: self.path.clone(),
            kind: self.kind.kind_str().to_string(),
            icon_url,
            icon_text,
            icon_scale: self.icon_scale,
            color: self.color.clone(),
            ..Item::default()
        }
    }
}

pub struct LauncherUi {
    current_category: String,
    selected_item: Option<String>,
    selected_items: HashSet<String>,
    selection_anchor: Option<String>,
    grid: Option<GridGeometry>,
    placements: Vec<Placement>,
    pointer: Option<PointerGesture>,
    card_motions: HashMap<String, CardMotion>,
    pending_group: Option<group_transition::OutgoingPage>,
    group_transition: Option<group_transition::GroupTransition>,
    group_pages: group_transition::PageCache,
    name_labels: name_labels::NameLabels,
    hovered_item: Option<String>,
    hovered_category: Option<String>,
    hovered_sidebar_add: bool,
    sidebar_add_rect: Option<RECT>,
    sidebar_settings_rect: Option<RECT>,
    hovered_sidebar_settings: bool,
    sidebar_visible: bool,
    sidebar_width: i32,
    sidebar_animation: Option<SidebarAnimation>,
    sidebar_scroll: usize,
    sidebar_capacity: usize,
    scroll_offset: i32,
    max_scroll: i32,
    card_hits: Vec<CardHit>,
    category_hits: Vec<CategoryHit>,
    gdiplus_token: usize,
    background_image: *mut GpImage,
    background_key: String,
    background_size: (i32, i32),
    ui_face: Vec<u16>,
    clock_face: Vec<u16>,
    text_face: Vec<u16>,
    last_clock_minute: i32,
    grid_top: i32,
    grid_bottom: i32,
    shell_icons: ShellIconCache,
    icon_layers: icon_layer::IconLayerCache,
    hover_animations: HashMap<String, HoverAnimation>,
    missing_paths: HashMap<String, bool>,
    dpi: u32,
    add_dialog: Option<AddDialogState>,
    category_dialog: Option<CategoryDialogState>,
    search: Option<search::SearchState>,
}

impl LauncherUi {
    pub fn new(app_data: &AppData, dpi: u32) -> Self {
        let current_category = if app_data.library.categories.iter().any(|category| category.id == "General") {
            "General".to_string()
        } else {
            app_data.library.categories.first().map(|category| category.id.clone()).unwrap_or_else(|| "General".to_string())
        };

        let mut token = 0usize;
        let startup = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: 0,
            SuppressExternalCodecs: 0,
        };
        let mut output: GdiplusStartupOutput = unsafe { std::mem::zeroed() };
        if unsafe { GdiplusStartup(&mut token, &startup, &mut output) } != 0 {
            token = 0;
        }

        Self {
            current_category,
            selected_item: None,
            selected_items: HashSet::new(),
            selection_anchor: None,
            grid: None,
            placements: Vec::new(),
            pointer: None,
            card_motions: HashMap::new(),
            pending_group: None,
            group_transition: None,
            group_pages: group_transition::PageCache::default(),
            name_labels: name_labels::NameLabels::default(),
            hovered_item: None,
            hovered_category: None,
            hovered_sidebar_add: false,
            sidebar_add_rect: None,
            sidebar_settings_rect: None,
            hovered_sidebar_settings: false,
            sidebar_visible: false,
            sidebar_width: app_data.settings.theme.sidebar_width.clamp(96, 320),
            sidebar_animation: None,
            sidebar_scroll: 0,
            sidebar_capacity: 1,
            scroll_offset: 0,
            max_scroll: 0,
            card_hits: Vec::new(),
            category_hits: Vec::new(),
            gdiplus_token: token,
            background_image: null_mut(),
            background_key: String::new(),
            background_size: (0, 0),
            ui_face: wide("Microsoft YaHei UI"),
            clock_face: wide("Consolas"),
            text_face: wide("Segoe UI"),
            last_clock_minute: -1,
            grid_top: 0,
            grid_bottom: 0,
            shell_icons: ShellIconCache::new(),
            icon_layers: icon_layer::IconLayerCache::default(),
            hover_animations: HashMap::new(),
            missing_paths: HashMap::new(),
            dpi: dpi.max(96),
            add_dialog: None,
            category_dialog: None,
            search: None,
        }
    }

    fn px(&self, value: i32) -> i32 {
        scale_px(value, self.dpi)
    }

    /// Follow the window DPI. Every cached pixel size (fonts, icons, background
    /// bitmap) is derived from `dpi`, so drop the caches and let the next frame
    /// rebuild them at the new scale.
    pub fn set_dpi(&mut self, dpi: u32) {
        let dpi = dpi.max(96);
        if self.dpi == dpi {
            return;
        }
        self.dpi = dpi;
        self.release_resources();
    }

    pub fn apply_theme(&mut self, theme: &Theme) {
        self.sidebar_width = theme.sidebar_width.clamp(96, 320);
        self.release_resources();
    }

    /// Drop transient interaction state when the window is hidden. The
    /// background bitmap and the shell icon cache survive on purpose: rebuilding
    /// them costs a disk decode plus one Shell call per item, which is what made
    /// every Alt+Q wake-up feel like it hung for a second.
    pub fn reset_interaction(&mut self) {
        self.cancel_group_transition();
        self.cancel_pointer();
        self.card_motions.clear();
        self.reset_hover();
        self.hide_sidebar();
        self.missing_paths.clear();
        self.search = None;
    }

    pub fn release_resources(&mut self) {
        self.cancel_group_transition();
        self.cancel_pointer();
        self.card_motions.clear();
        self.search = None;
        if !self.background_image.is_null() {
            unsafe { GdipDisposeImage(self.background_image) };
            self.background_image = null_mut();
        }
        self.background_key.clear();
        self.background_size = (0, 0);
        self.shell_icons.clear();
        self.icon_layers.clear();
        self.name_labels.clear();
        self.reset_hover();
        self.hide_sidebar();
        self.missing_paths.clear();
    }

    pub fn valid_background(&self, path: &Path) -> bool {
        if self.gdiplus_token == 0 { return false; }
        let mut image = null_mut();
        let path = wide(&path.to_string_lossy());
        let result = unsafe { GdipCreateBitmapFromFile(path.as_ptr(),&mut image) };
        if image.is_null() { return false; }
        let mut width = 0; let mut height = 0;
        unsafe {
            GdipGetImageWidth(image as *mut GpImage,&mut width); GdipGetImageHeight(image as *mut GpImage,&mut height);
            GdipDisposeImage(image as *mut GpImage);
        }
        result == 0 && width > 0 && height > 0
    }

    pub fn paint(&mut self, hdc: *mut c_void, client: RECT, app_data: &AppData) {
        if self.gdiplus_token == 0 {
            return;
        }
        self.sync_background(app_data, client);
        self.last_clock_minute = Local::now().format("%H%M").to_string().parse().unwrap_or(0);

        let mut graphics: *mut GpGraphics = null_mut();
        if unsafe { GdipCreateFromHDC(hdc, &mut graphics) } != 0 || graphics.is_null() {
            return;
        }
        unsafe {
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetTextRenderingHint(graphics, TextRenderingHintClearTypeGridFit);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeNone);
            GdipSetCompositingQuality(graphics, CompositingQualityHighQuality);
            GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
        }

        self.paint_background(graphics, client, app_data);
        self.paint_clock(graphics, client, app_data);
        if self.modal_active() {
            let items = visible_items(&app_data.library, &self.current_category);
            self.paint_cards(graphics, client, &app_data.settings.theme, &items,
                &app_data.paths.assets_dir);
        }
        unsafe { GdipDeleteGraphics(graphics); }
    }

    // The launcher is rendered once into the scene buffer. Interaction frames
    // restore only their dirty rectangle before drawing this overlay.
    pub fn paint_interaction(
        &mut self, hdc: *mut c_void, client: RECT, app_data: &AppData,
        dirty: RECT, preview_only: bool, refresh_scene: bool,
    ) {
        let mut graphics = null_mut();
        if self.gdiplus_token == 0
            || unsafe { GdipCreateFromHDC(hdc, &mut graphics) } != 0
            || graphics.is_null() { return; }
        unsafe {
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetTextRenderingHint(graphics, TextRenderingHintClearTypeGridFit);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeNone);
            GdipSetCompositingQuality(graphics, CompositingQualityHighQuality);
            GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
            GdipSetClipRectI(graphics, dirty.left, dirty.top, dirty.right - dirty.left,
                dirty.bottom - dirty.top, CombineModeReplace);
        }
        let saved_clip = push_text_clip(dirty);
        if self.search.is_some() {
            self.paint_search(graphics, client, app_data);
        } else if self.category_dialog.is_some() {
            self.paint_category_dialog(graphics, client);
        } else if self.add_dialog.is_some() {
            self.paint_add_dialog(graphics, client, app_data, preview_only);
        } else {
            if !self.paint_group_transition(graphics, client, app_data, refresh_scene) {
                let items = visible_items(&app_data.library, &self.current_category);
                self.paint_cards_region(graphics, client, &app_data.settings.theme, &items,
                    &app_data.paths.assets_dir, if refresh_scene { None } else { Some(dirty) });
            }
            // Keep the sidebar above cards and out of the cached scene so it
            // can reveal and dismiss without rebuilding the launcher.
            self.paint_sidebar(graphics, client, app_data);
        }
        pop_text_clip(saved_clip);
        unsafe { GdipDeleteGraphics(graphics); }
    }

    fn sync_background(&mut self, app_data: &AppData, client: RECT) {
        let target_w = (client.right - client.left).max(1);
        let target_h = (client.bottom - client.top).max(1);
        let path = background_path(app_data);
        let key = path.as_ref().map(|value| value.to_string_lossy().into_owned()).unwrap_or_default();
        if key == self.background_key && self.background_size == (target_w, target_h) {
            return;
        }
        if !self.background_image.is_null() {
            unsafe { GdipDisposeImage(self.background_image); }
            self.background_image = null_mut();
        }
        self.background_key = key;
        self.background_size = (target_w, target_h);
        let Some(path) = path else { return; };

        let path_wide = wide(&path.to_string_lossy());
        let mut source = null_mut();
        if unsafe { GdipCreateBitmapFromFile(path_wide.as_ptr(), &mut source) } != 0 || source.is_null() {
            return;
        }

        let mut source_w = 0u32;
        let mut source_h = 0u32;
        if unsafe { GdipGetImageWidth(source as *mut GpImage, &mut source_w) } != 0
            || unsafe { GdipGetImageHeight(source as *mut GpImage, &mut source_h) } != 0
            || source_w == 0
            || source_h == 0
        {
            unsafe { GdipDisposeImage(source as *mut GpImage); }
            return;
        }

        let mut scaled = null_mut();
        // PixelFormat32bppPARGB keeps the cached wallpaper at window size.
        if unsafe { GdipCreateBitmapFromScan0(target_w, target_h, 0, 0x000E200B, null_mut(), &mut scaled) } != 0
            || scaled.is_null()
        {
            unsafe { GdipDisposeImage(source as *mut GpImage); }
            return;
        }

        let mut image_graphics: *mut GpGraphics = null_mut();
        if unsafe { GdipGetImageGraphicsContext(scaled as *mut GpImage, &mut image_graphics) } == 0
            && !image_graphics.is_null()
        {
            unsafe {
                GdipSetInterpolationMode(image_graphics, InterpolationModeHighQualityBicubic);
                let (sx, sy, sw, sh) = cover_source(source_w, source_h, target_w, target_h);
                GdipDrawImageRectRectI(
                    image_graphics,
                    source as *mut GpImage,
                    0,
                    0,
                    target_w,
                    target_h,
                    sx,
                    sy,
                    sw,
                    sh,
                    UnitPixel,
                    null_mut(),
                    0,
                    null_mut(),
                );
                GdipDeleteGraphics(image_graphics);
            }
        }

        unsafe { GdipDisposeImage(source as *mut GpImage); }
        self.background_image = scaled as *mut GpImage;
    }

    fn paint_background(&self, graphics: *mut GpGraphics, client: RECT, app_data: &AppData) {
        let dark = app_data.settings.theme.mode == "dark";
        if !self.background_image.is_null() {
            unsafe {
                GdipDrawImageRectI(
                    graphics,
                    self.background_image,
                    client.left,
                    client.top,
                    client.right - client.left,
                    client.bottom - client.top,
                );
            }
            return;
        }
        fill_rect(graphics, client.left, client.top, client.right, client.bottom,
            if dark { argb(15, 23, 42, 255) } else { argb(248, 250, 252, 255) });
        fill_gradient(graphics, client,
            if dark { argb(88, 28, 135, 50) } else { argb(88, 28, 135, 28) },
            TRANSPARENT, LinearGradientModeForwardDiagonal);
    }

    fn paint_sidebar(&mut self, graphics: *mut GpGraphics, client: RECT, app_data: &AppData) {
        self.sidebar_add_rect = None;
        self.sidebar_settings_rect = None;
        let sidebar_width = self.px(self.sidebar_width);
        let now = Instant::now();
        let offset = self.sidebar_offset(now);
        let margin = self.px(SIDEBAR_MARGIN);
        // Square buttons like the Python sidebar, centred in the rail.
        let button_size = self.px(SIDEBAR_BUTTON).min((sidebar_width - margin * 2).max(1));
        let button_left = (sidebar_width - button_size) / 2;
        let top_base = self.px(SIDEBAR_TOP);
        let gap = self.px(SIDEBAR_GAP);
        let line_width = self.dpi as f32 / 96.0;

        // Reserve a fixed footer for the add and settings buttons so they stay
        // reachable while scrolling a long category list.
        let settings_top = (client.bottom-self.px(20)-button_size).max(0);
        let add_top = (settings_top-gap-button_size).max(0);
        let available = (add_top - self.px(24) - gap - top_base).max(0);
        let visible_count = ((available + gap) / (button_size + gap)).max(0) as usize;
        self.sidebar_capacity = visible_count;
        self.sidebar_scroll = self.sidebar_scroll.min(app_data.library.categories.len().saturating_sub(visible_count));
        // Publish the button rectangles before any drawing, and even while the
        // rail is hidden: a fast drag can be released in the same message batch
        // that reveals the rail, before a frame has painted it.
        let mut entries: Vec<(&Category, RECT)> = Vec::with_capacity(visible_count);
        for (index, category) in app_data.library.categories.iter().skip(self.sidebar_scroll)
            .take(visible_count).enumerate() {
            let top = top_base + index as i32 * (button_size + gap);
            entries.push((category, RECT { left: button_left, top,
                right: button_left + button_size, bottom: top + button_size }));
        }
        self.category_hits = entries.iter().map(|(category, rect)| CategoryHit {
            category_id: category.id.clone(), rect: *rect }).collect();
        if sidebar_width + offset <= 0 { return; }

        let drag_cursor = self.item_drag_cursor();
        let drop_target_id = drag_cursor.and_then(|(x, y)| self.drop_category_at(x, y));
        // The rail is a plain translucent sheet. It used to carry a 1 px white
        // edge line, but a stroke on the rail's right edge straddled two
        // columns and the rail already reads as a separate surface without it.
        fill_rect(graphics, offset, 0, sidebar_width + offset, client.bottom, argb(0, 0, 0, 150));

        for (category, hit_rect) in entries {
            let rect = RECT { left: hit_rect.left + offset, right: hit_rect.right + offset, ..hit_rect };
            let selected = category.id == self.current_category;
            // Calculate from this frame's rectangles so a stationary pointer
            // follows the sidebar slide and wheel scrolling while dragging.
            let hovered = if let Some((x, y)) = drag_cursor {
                self.sidebar_visible && self.sidebar_contains_at(x, y, now)
                    && point_in_rect(x-offset, y, hit_rect)
            } else { self.hovered_category.as_deref() == Some(category.id.as_str()) };
            let drop_target = drop_target_id.as_deref() == Some(category.id.as_str());
            if drop_target {
                fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, self.px(20), argb(79,70,229,240));
                stroke_round_rect(graphics, rect.left+1, rect.top+1, rect.right-1, rect.bottom-1, self.px(20),
                    argb(199,210,254,255), 2.0*line_width);
            } else if selected {
                fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, self.px(20), argb(14, 165, 233, 255));
            } else if hovered {
                fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, self.px(20), argb(255, 255, 255, 24));
            }
            let icon_color = if selected || hovered { argb(255,255,255,255) } else { argb(226,232,240,255) };
            let icon_size = (button_size*30/80).min(self.px(30)).max(1);
            let icon_top = rect.top+(button_size-icon_size)*3/10;
            draw_category_icon(graphics, &category.icon, RECT { top: icon_top, ..rect },
                icon_color, selected, self.dpi, icon_size);
            draw_text_cached(graphics, &self.ui_face, self.px(12), selected, &category.label,
                RectF { X: rect.left as f32 + self.px(4) as f32, Y: (rect.top+button_size*47/80) as f32,
                    Width: (rect.right - rect.left) as f32 - self.px(8) as f32,
                    Height: (button_size*25/80) as f32 },
                if selected || hovered { argb(255,255,255,255) } else { argb(226,232,240,255) },
                StringAlignmentCenter, StringAlignmentCenter, true);
            if drop_target {
                let badge = RECT { left: rect.right-self.px(34), top: rect.top+self.px(4),
                    right: rect.right-self.px(4), bottom: rect.top+self.px(23) };
                fill_round_rect(graphics, badge.left, badge.top, badge.right, badge.bottom, self.px(8), argb(238,242,255,255));
                let count = self.selected_items.len();
                let label = if count > 999 { "999+".to_string() } else { count.to_string() };
                draw_text_cached(graphics, &self.ui_face, self.px(10), true, &label,
                    RectF { X: badge.left as f32, Y: badge.top as f32,
                        Width: (badge.right-badge.left) as f32, Height: (badge.bottom-badge.top) as f32 },
                    argb(67,56,202,255), StringAlignmentCenter, StringAlignmentCenter, false);
            }
        }
        if visible_count > 0 && app_data.library.categories.len() > visible_count {
            draw_text_cached(graphics, &self.ui_face, self.px(10), false,
                &format!("{}–{} / {}", self.sidebar_scroll + 1,
                    (self.sidebar_scroll + visible_count).min(app_data.library.categories.len()),
                    app_data.library.categories.len()),
                RectF { X: offset as f32, Y: (add_top - self.px(24)) as f32,
                    Width: sidebar_width as f32, Height: self.px(18) as f32 },
                argb(203, 213, 225, 255), StringAlignmentCenter, StringAlignmentCenter, false);
        }
        let local = RECT { left: button_left, top: add_top, right: button_left + button_size, bottom: add_top + button_size };
        let rect = RECT { left: local.left + offset, right: local.right + offset, ..local };
        let hovered_add = self.hovered_sidebar_add && drag_cursor.is_none();
        let color = if hovered_add { argb(199,210,254,255) } else { argb(226,232,240,255) };
        if hovered_add {
            fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, self.px(20), argb(255,255,255,24));
        }
        unsafe {
            let path = rounded_rect_path(rect.left+1, rect.top+1, rect.right-1, rect.bottom-1, self.px(20));
            if !path.is_null() {
                let mut pen: *mut GpPen = null_mut();
                if GdipCreatePen1(color, 1.5 * line_width, UnitPixel, &mut pen) == 0 && !pen.is_null() {
                    GdipSetPenDashStyle(pen, DashStyleDash);
                    GdipDrawPath(graphics, pen, path);
                    GdipDeletePen(pen);
                }
                GdipDeletePath(path);
            }
        }
        let center_x = (rect.left + rect.right) / 2;
        let plus = (button_size*10/80).max(2);
        let center_y = rect.top + button_size*27/80;
        draw_line(graphics, center_x-plus, center_y, center_x+plus, center_y, color, 2.0*line_width);
        draw_line(graphics, center_x, center_y-plus, center_x, center_y+plus, color, 2.0*line_width);
        draw_text_cached(graphics, &self.ui_face, self.px(12), false, "添加分组",
            RectF { X: rect.left as f32, Y: (rect.top+button_size*47/80) as f32,
                Width: button_size as f32, Height: (button_size*25/80) as f32 },
            color, StringAlignmentCenter, StringAlignmentCenter, false);
        if self.sidebar_visible { self.sidebar_add_rect = Some(local); }
        let local = RECT { left: button_left, top: settings_top, right: button_left+button_size, bottom: settings_top+button_size };
        let rect = RECT { left: local.left+offset, right: local.right+offset, ..local };
        if self.hovered_sidebar_settings && drag_cursor.is_none() {
            fill_round_rect(graphics,rect.left,rect.top,rect.right,rect.bottom,self.px(20),argb(255,255,255,24));
        }
        let color = if self.hovered_sidebar_settings { argb(255,255,255,255) } else { argb(226,232,240,255) };
        let icon_size = (button_size*24/80).min(self.px(24)).max(1);
        let icon_left = (rect.left+rect.right-icon_size)/2;
        let icon_top = rect.top+(button_size-icon_size)*3/10;
        draw_settings_icon(graphics,SettingsGlyph::Gear,RECT { left: icon_left, top: icon_top,
            right: icon_left+icon_size, bottom: icon_top+icon_size },color,self.dpi);
        draw_text_cached(graphics,&self.ui_face,self.px(12),false,"设置",
            RectF { X: rect.left as f32, Y: (rect.top+button_size*47/80) as f32,
                Width: button_size as f32, Height: (button_size*25/80) as f32 },
            color,StringAlignmentCenter,StringAlignmentCenter,false);
        if self.sidebar_visible { self.sidebar_settings_rect = Some(local); }
    }

    fn paint_clock(&self, graphics: *mut GpGraphics, client: RECT, app_data: &AppData) {
        let theme = &app_data.settings.theme;
        if !theme.clock.show { return; }
        let content_left = self.px(CONTENT_MARGIN);
        let content_right = client.right - self.px(CONTENT_MARGIN);
        let now = Local::now();
        let time = now.format("%H:%M").to_string();
        let logical_clock_size = theme.clock.size_px();
        let clock_size = self.px(logical_clock_size);
        let clock_color = parse_hex_argb(&theme.clock.color).unwrap_or_else(|| argb(255,255,255,255));
        let shadow_rgb = parse_hex_argb(&theme.clock.shadow_color).unwrap_or(0xff000000) & 0x00ffffff;
        let shadow_alpha = (theme.clock.shadow_opacity.clamp(0,100) * 255 / 100) as u32;
        let clock_rect = RectF { X: content_left as f32, Y: self.px(CONTENT_TOP) as f32,
            Width: (content_right - content_left).max(1) as f32, Height: clock_size as f32 + self.px(18) as f32 };
        if theme.clock.shadow && theme.clock.shadow_opacity > 0 {
            let shadow_rect = RectF { Y: clock_rect.Y+self.px(theme.clock.shadow_y) as f32, ..clock_rect };
            let blur = self.px(theme.clock.shadow_blur) as f32;
            if blur == 0.0 {
                draw_text_cached(graphics,&self.clock_face,clock_size,true,&time,shadow_rect,
                    (shadow_alpha<<24)|shadow_rgb,StringAlignmentCenter,StringAlignmentCenter,false);
            } else {
                // A fixed, weighted sample kernel avoids work growing with blur radius.
                for (radius,weight) in [(0.0,0.20),(0.22,0.075),(0.48,0.025)] {
                    let samples = if radius == 0.0 { 1 } else { 8 };
                    for index in 0..samples {
                        let angle = index as f32*std::f32::consts::TAU/samples as f32;
                        draw_text_cached(graphics,&self.clock_face,clock_size,true,&time,
                            RectF { X: shadow_rect.X+angle.cos()*blur*radius,
                                Y: shadow_rect.Y+angle.sin()*blur*radius, ..shadow_rect },
                            (((shadow_alpha as f32*weight).round() as u32)<<24)|shadow_rgb,
                            StringAlignmentCenter,StringAlignmentCenter,false);
                    }
                }
            }
        }
        draw_text_cached(graphics, &self.clock_face, clock_size, true, &time, clock_rect,
            clock_color, StringAlignmentCenter, StringAlignmentCenter, false);
    }

    fn paint_cards(
        &mut self, graphics: *mut GpGraphics, client: RECT, theme: &Theme,
        items: &[&Item], assets_dir: &Path,
    ) {
        self.paint_cards_region(graphics, client, theme, items, assets_dir, None);
    }

    fn cards_viewport(&self, client: RECT, theme: &Theme) -> RECT {
        let content_left = self.px(CONTENT_MARGIN);
        let content_right = (client.right - self.px(CONTENT_MARGIN)).max(content_left + 1);
        let content_width = content_right - content_left;
        let usable_width = (content_width * theme.icon.max_width.clamp(40,100) / 100)
            .max(self.px(320))
            .min(content_width);
        let usable_left = content_left + (content_width - usable_width) / 2;
        let usable_right = usable_left + usable_width;
        let clock_size = if theme.clock.show {
            self.px(theme.clock.size_px())
        } else {
            0
        };
        let grid_top = if theme.clock.show {
            self.px(CONTENT_TOP) + clock_size + self.px(38)
        } else {
            self.px(CONTENT_TOP)
        };
        let grid_bottom = client.bottom - self.px(CONTENT_MARGIN);
        RECT { left: usable_left, top: grid_top, right: usable_right, bottom: grid_bottom }
    }

    fn paint_cards_region(
        &mut self,
        graphics: *mut GpGraphics,
        client: RECT,
        theme: &Theme,
        items: &[&Item],
        assets_dir: &Path,
        dirty: Option<RECT>,
    ) {
        let viewport = self.cards_viewport(client, theme);
        let usable_left = viewport.left;
        let usable_right = viewport.right;
        let usable_width = usable_right - usable_left;
        let grid_top = viewport.top;
        let grid_bottom = viewport.bottom;
        let viewport_height = (grid_bottom - grid_top).max(1);
        self.grid_top = grid_top;
        self.grid_bottom = grid_bottom;

        let icon_size = self.px(theme.icon.size.clamp(20, 200));
        let name_size = self.px(theme.icon.name_size.clamp(8, 48));
        let image_opacity = ImageOpacity::new(theme.icon.opacity);
        let show_name = theme.icon.show_name;
        let card_width = icon_size + self.px(32);
        let card_height = icon_size + self.px(16)
            + if show_name { name_size + self.px(14) } else { 0 };
        let gap = self.px(theme.icon.gap.clamp(0, 240));
        let columns = (((usable_width + gap) / (card_width + gap)).max(1)) as usize;
        self.placements = desktop::arrange(items, columns as u32);
        let placements = match self.pointer.as_ref() {
            Some(PointerGesture::Item { preview: Some(preview), .. }) => preview.clone(),
            _ => self.placements.clone(),
        };
        let rows = placements.iter().map(|entry| entry.position.row as i32 + 1).max().unwrap_or(0);
        // Only real content scrolls. A whole spare page after the last row used
        // to keep the wheel busy, so the wheel could never switch groups.
        let content_height = (rows * (card_height + gap) - gap).max(0);
        self.max_scroll = (content_height - viewport_height).max(0);
        if self.pointer.is_some() { self.max_scroll = self.max_scroll.max(self.scroll_offset); }
        self.scroll_offset = self.scroll_offset.clamp(0, self.max_scroll);
        let grid_width = columns as i32 * card_width + columns.saturating_sub(1) as i32 * gap;
        let start_x = usable_left + ((usable_width - grid_width) / 2).max(0);
        let geometry = GridGeometry {
            viewport: RECT { left: usable_left, top: grid_top, right: usable_right, bottom: grid_bottom },
            left: start_x, columns: columns as u32, card_width, card_height,
            step_x: card_width + gap, step_y: card_height + gap,
        };
        if self.grid.is_some_and(|old| old.left != geometry.left || old.columns != geometry.columns
            || old.step_x != geometry.step_x || old.step_y != geometry.step_y
            || old.viewport.top != geometry.viewport.top) {
            self.card_motions.clear();
        }
        self.grid = Some(geometry);
        self.sync_card_motions(Instant::now());
        let name_color = parse_hex_argb(&theme.icon.name_color).unwrap_or_else(||
            if theme.mode == "dark" { argb(255,255,255,255) } else { argb(15,23,42,255) });

        if dirty.is_none() {
            self.missing_paths.clear();
            // Keep every visible icon resident, plus one separate dialog preview.
            let visible_rows = (viewport_height / (card_height + gap)).max(0) as usize + 2;
            self.shell_icons.reserve_visible(items.len().min(visible_rows * columns) + 1);
        }
        self.card_hits.clear();
        let now = Instant::now();
        let viewport = RECT { left: usable_left, top: grid_top, right: usable_right, bottom: grid_bottom };
        let mut grid_state = 0;
        unsafe {
            GdipSaveGraphics(graphics, &mut grid_state);
            GdipSetClipRectI(graphics, usable_left, grid_top, usable_width, viewport_height, CombineModeIntersect);
        }
        let grid_text_clip = push_text_clip(viewport);

        let by_id: HashMap<_, _> = items.iter().map(|item| (item.id.as_str(), *item)).collect();
        if matches!(self.pointer, Some(PointerGesture::Item { preview: Some(_), .. })) {
            let first_row = (self.scroll_offset / geometry.step_y).max(0);
            let last_row = (self.scroll_offset + viewport_height) / geometry.step_y + 1;
            for row in first_row..=last_row {
                for column in 0..geometry.columns {
                    let cell = geometry.card(GridPosition { column, row: row as u32 }, self.scroll_offset);
                    stroke_round_rect(graphics, cell.left, cell.top, cell.right, cell.bottom, 0,
                        argb(129,140,248,28), 1.0);
                }
            }
            for entry in placements.iter().filter(|entry| self.selected_items.contains(&entry.item_id)) {
                let cell = geometry.card(entry.position, self.scroll_offset);
                let inset = self.px(8);
                fill_round_rect(graphics, cell.left + inset, cell.top + inset,
                    cell.right - inset, cell.bottom - inset, self.px(8), argb(99,102,241,18));
                stroke_round_rect(graphics, cell.left + inset, cell.top + inset,
                    cell.right - inset, cell.bottom - inset, self.px(8), argb(129,140,248,135),
                    self.dpi as f32 / 96.0);
            }
        }
        let mut paint_order: Vec<_> = placements.iter().collect();
        // Lifted/landing cards stay above the icons that are making room.
        paint_order.sort_by_key(|entry| self.card_motions.get(&entry.item_id)
            .is_some_and(|motion| motion.value(now).lift > 0.001) || self.drag_pose(&entry.item_id).is_some());
        for entry in paint_order {
            let Some(item) = by_id.get(entry.item_id.as_str()).copied() else { continue; };
            let pose = self.card_motions.get(&entry.item_id).map(|motion| motion.value(now))
                .unwrap_or_else(|| geometry.pose(entry.position));
            let lift = pose.lift.clamp(0.0, 1.0);
            let left = pose.x.round() as i32;
            let top = pose.y.round() as i32 - self.scroll_offset - (self.px(5) as f32 * lift).round() as i32;
            let card = RECT { left, top, right: left + card_width, bottom: top + card_height };
            let paint_bounds = RECT { left: card.left - self.px(12), top: card.top - self.px(12),
                right: card.right + self.px(12), bottom: card.bottom + self.px(16) };
            let Some(visible_paint) = intersect_rect(paint_bounds, viewport) else { continue; };
            if let Some(visible_card) = intersect_rect(card, viewport) {
                self.card_hits.push(CardHit { item_id: item.id.clone(), rect: visible_card });
            }
            if dirty.is_some_and(|rect| intersect_rect(rect, visible_paint).is_none()) {
                continue;
            }
            let selected = self.selected_items.contains(&item.id);
            let hover = if !selected {
                self.hover_animations.get(&item.id).map(|animation| animation.value(now)).unwrap_or(0.0)
            } else { 0.0 };
            let tile_size = icon_size;
            let tile_top = card.top + self.px(8);
            let tile = RECT { left: card.left + (card_width - tile_size)/2, top: tile_top,
                right: card.left + (card_width + tile_size)/2, bottom: tile_top + tile_size };
            let radius = self.px(theme.icon.radius_for(&item.kind));
            let edge = self.px(5);
            let mut tile_state = 0;
            unsafe {
                GdipSaveGraphics(graphics, &mut tile_state);
                let zoom = 1.0 + self.px(6) as f32 / icon_size.max(1) as f32 * hover + 0.055 * lift;
                let center_x = (tile.left + tile.right) as f32 / 2.0;
                let center_y = (tile.top + tile.bottom) as f32 / 2.0;
                if group_transition::capturing() {
                    // Scale in client coordinates before the cropped layer
                    // translation; its origin must not move with hover zoom.
                    GdipTranslateWorldTransform(graphics, center_x, center_y, MatrixOrderPrepend);
                    GdipScaleWorldTransform(graphics, zoom, zoom, MatrixOrderPrepend);
                    GdipTranslateWorldTransform(graphics, -center_x, -center_y, MatrixOrderPrepend);
                } else {
                    GdipTranslateWorldTransform(graphics, -center_x, -center_y, MatrixOrderAppend);
                    GdipScaleWorldTransform(graphics, zoom, zoom, MatrixOrderAppend);
                    GdipTranslateWorldTransform(graphics, center_x, center_y, MatrixOrderAppend);
                }
            }

            if lift > 0.001 {
                let shadow_y = (self.px(7) as f32 * lift).round() as i32;
                for (spread, alpha) in [(self.px(7), 7.0), (self.px(4), 12.0), (self.px(1), 20.0)] {
                    fill_round_rect(graphics, tile.left - spread, tile.top - spread + shadow_y,
                        tile.right + spread, tile.bottom + spread + shadow_y,
                        (radius + spread).min(icon_size / 2), argb(15,23,42,(alpha * lift) as u8));
                }
            }
            if selected {
                fill_rect(graphics, tile.left-edge, tile.top-edge, tile.right+edge, tile.bottom+edge,
                    argb(99,102,241,46));
                stroke_round_rect(graphics, tile.left-self.px(3), tile.top-self.px(3),
                    tile.right+self.px(3), tile.bottom+self.px(3), 0,
                    argb(129,140,248,255), 2.0 * self.dpi as f32 / 96.0);
            }

            let icon_background = item.color.as_deref().and_then(parse_hex_argb);
            let icon = if dirty.is_some() {
                self.shell_icons.cached_icon_for(item, CACHE_ICON_PIXELS, assets_dir)
            } else {
                self.shell_icons.icon_for(item, CACHE_ICON_PIXELS, assets_dir)
            };
            if let Some(icon) = icon {
                if let Some(color) = icon_background {
                    fill_round_rect(graphics, tile.left, tile.top, tile.right, tile.bottom, radius,
                        color_opacity(color,theme.icon.opacity));
                }
                self.paint_icon(graphics, item, icon, tile, radius, &image_opacity,
                    theme.icon.opacity, assets_dir);
            } else {
                fill_round_rect(graphics, tile.left, tile.top+self.px(3), tile.right,
                    tile.bottom+self.px(3), radius, color_opacity(argb(0,0,0,70),theme.icon.opacity));
                fill_round_rect(graphics, tile.left, tile.top, tile.right, tile.bottom, radius,
                    color_opacity(item_tile_color(item),theme.icon.opacity));
                let letter = item_icon_text(item);
                draw_item_letter_opacity(graphics, &self.text_face, tile, &letter, self.dpi,theme.icon.opacity);
            }
            let missing = if dirty.is_some() {
                self.missing_paths.get(&item.id).copied().unwrap_or(false)
            } else {
                let missing = item.kind != "url" && !Path::new(&item.path).exists();
                self.missing_paths.insert(item.id.clone(), missing);
                missing
            };
            if missing {
                let inset = self.px(2);
                stroke_round_rect(graphics, tile.left+inset, tile.top+inset, tile.right-inset, tile.bottom-inset,
                    (radius-inset).max(self.px(2)), argb(245,158,11,255), 2.0 * self.dpi as f32 / 96.0);
            }
            unsafe { GdipRestoreGraphics(graphics, tile_state); }

            if show_name {
                self.name_labels.draw(graphics, &self.text_face, name_size, true, &item.name,
                    RectF { X: card.left as f32 + self.px(2) as f32,
                        Y: tile.bottom as f32 + self.px(8) as f32,
                        Width: card_width as f32 - self.px(4) as f32,
                        Height: (name_size+self.px(10)) as f32 },
                    name_color, true, false);
            }
        }

        if items.is_empty() && self.pointer.is_none() {
            self.name_labels.draw(graphics, &self.ui_face, self.px(14), false, "把文件拖到这里，或右键添加",
                RectF { X: usable_left as f32, Y: grid_top as f32 + self.px(40) as f32,
                    Width: usable_width as f32, Height: self.px(40) as f32 },
                argb(148,163,184,255), false, true);
        }
        if let Some(PointerGesture::Marquee { start, cursor, active: true, .. }) = self.pointer.as_ref() {
            let rect = selection_rect(*start, (cursor.0, cursor.1 + self.scroll_offset));
            let top = rect.top - self.scroll_offset;
            let bottom = rect.bottom - self.scroll_offset;
            fill_rect(graphics, rect.left, top, rect.right, bottom, argb(99,102,241,35));
            stroke_round_rect(graphics, rect.left, top, rect.right, bottom, 0,
                argb(99,102,241,220), self.dpi as f32 / 96.0);
        }
        unsafe { GdipRestoreGraphics(graphics, grid_state); }
        pop_text_clip(grid_text_clip);
    }

    /// Draws a project icon with the tile's rounded corners. GDI+ clips paths
    /// without anti-aliasing, so the corners are already cut into the cached
    /// icon layer and drawing it stays an ordinary image draw: the hover zoom
    /// keeps working as a plain world transform.
    #[allow(clippy::too_many_arguments)]
    fn paint_icon(&mut self, graphics: *mut GpGraphics, item: &Item, icon: ShellIcon, tile: RECT,
        radius: i32, opacity: &ImageOpacity, opacity_value: f64, assets_dir: &Path) {
        let dest = shell_icon_rect(icon, tile, item.icon_scale);
        // An icon that clears the corner squares never touches the rounded
        // edge, so it can be drawn straight into the tile.
        let inset_x = (dest.left - tile.left).min(tile.right - dest.right);
        let inset_y = (dest.top - tile.top).min(tile.bottom - dest.bottom);
        if radius <= 0 || inset_x >= radius || inset_y >= radius {
            draw_shell_icon_opacity(graphics, icon, tile, item.icon_scale, opacity);
            return;
        }
        let key = format!("{}|{}x{}|{}|{}|{}", shell_icons::icon_key(item, CACHE_ICON_PIXELS, assets_dir),
            dest.right - dest.left, dest.bottom - dest.top, radius, item.icon_scale,
            (opacity_value.clamp(0.0, 1.0) * 1000.0).round() as i32);
        if let Some((image, width, height)) = self.icon_layers.get(&key) {
            unsafe { GdipDrawImageRectI(graphics, image, dest.left, dest.top, width, height) };
            return;
        }
        if let Some(layer) = icon_layer::render(icon, dest, tile, radius, opacity) {
            unsafe {
                GdipDrawImageRectI(graphics, layer.image(), dest.left, dest.top,
                    layer.width(), layer.height());
            }
            self.icon_layers.insert(key, layer);
            return;
        }
        draw_shell_icon_opacity(graphics, icon, tile, item.icon_scale, opacity);
    }

    fn add_dialog_layout(&self, kind: AddItemKind, client: RECT) -> AddDialogLayout {
        const BASE_WIDTH: f32 = 640.0;
        const BASE_HEIGHT: f32 = 716.0;

        let client_w = (client.right - client.left).max(1) as f32;
        let client_h = (client.bottom - client.top).max(1) as f32;
        let dpi_scale = self.dpi as f32 / 96.0;
        let available_w = (client_w - 24.0 * dpi_scale).max(1.0);
        let available_h = (client_h - 24.0 * dpi_scale).max(1.0);
        let scale = dpi_scale
            .min(available_w / BASE_WIDTH)
            .min(available_h / BASE_HEIGHT)
            .max(0.01);
        let panel_w = (BASE_WIDTH * scale).round().max(1.0) as i32;
        let panel_h = (BASE_HEIGHT * scale).round().max(1.0) as i32;
        let panel_left = client.left + (client_w.round() as i32 - panel_w) / 2;
        let panel_top = client.top + (client_h.round() as i32 - panel_h) / 2;
        let panel = RECT {
            left: panel_left,
            top: panel_top,
            right: panel_left + panel_w,
            bottom: panel_top + panel_h,
        };
        let px = |value: i32| (value as f32 * scale).round() as i32;
        let y = |value: i32| panel_top + px(value);
        let margin = px(28);
        let content_left = panel.left + margin;
        let content_right = panel.right - margin;
        let content_width = (content_right - content_left).max(1);
        let action_width = px(92);
        let gap = px(10);
        let path_top = y(102);
        let path_bottom = y(142);
        let path_action = RECT {
            left: content_right - action_width,
            top: path_top,
            right: content_right,
            bottom: path_bottom,
        };
        let source_width = px(148);
        let source_button = if kind == AddItemKind::Url {
            RECT {
                left: path_action.left - gap - source_width,
                top: path_top,
                right: path_action.left - gap,
                bottom: path_bottom,
            }
        } else {
            RECT { left: path_action.left, top: path_top, right: path_action.left, bottom: path_bottom }
        };
        let path_edit = RECT {
            left: content_left,
            top: path_top,
            right: if kind == AddItemKind::Url {
                source_button.left - gap
            } else {
                path_action.left - gap
            },
            bottom: path_bottom,
        };
        let name_top = y(184);
        let name_edit = RECT {
            left: content_left,
            top: name_top,
            right: content_right,
            bottom: y(224),
        };
        let color_top = y(266);
        let swatch_count = ADD_DIALOG_COLORS.len() + 2;
        let max_swatch = px(28);
        let swatch_gap = px(8);
        let fitted = (content_width - swatch_gap * (swatch_count as i32 - 1)) / swatch_count as i32;
        let swatch = fitted.clamp(px(20), max_swatch);
        let total_width = swatch * swatch_count as i32 + swatch_gap * (swatch_count as i32 - 1);
        let swatch_left = content_left + (content_width - total_width).max(0) / 2;
        let mut color_swatches = Vec::with_capacity(swatch_count);
        for index in 0..swatch_count {
            let left = swatch_left + index as i32 * (swatch + swatch_gap);
            color_swatches.push(RECT {
                left,
                top: color_top,
                right: left + swatch,
                bottom: color_top + swatch,
            });
        }
        let icon_text_top = y(336);
        let icon_text_edit = RECT {
            left: content_left,
            top: icon_text_top,
            right: content_right,
            bottom: y(376),
        };
        let slider_top = y(430);
        let value_width = px(72);
        let slider = RECT {
            left: content_left,
            top: slider_top,
            right: content_right - value_width - gap,
            bottom: slider_top + px(18),
        };
        let choice_top = y(476);
        let choice_bottom = y(552);
        let tile_gap = px(10);
        let tile_width = (content_width - tile_gap * 2) / 3;
        let mut choice_tiles = Vec::with_capacity(3);
        for index in 0..3 {
            let left = content_left + index as i32 * (tile_width + tile_gap);
            choice_tiles.push(RECT {
                left,
                top: choice_top,
                right: if index == 2 { content_right } else { left + tile_width },
                bottom: choice_bottom,
            });
        }
        let preview_panel = RECT {
            left: content_left,
            top: y(566),
            right: content_right,
            bottom: y(640),
        };
        let footer_line_y = y(656);
        let button_top = y(666);
        let button_bottom = y(698);
        let button_width = px(104);
        let save = RECT {
            left: content_right - button_width,
            top: button_top,
            right: content_right,
            bottom: button_bottom,
        };
        let cancel = RECT {
            left: save.left - gap - button_width,
            top: button_top,
            right: save.left - gap,
            bottom: button_bottom,
        };
        let close_size = px(34);
        let close = RECT {
            left: panel.right - margin - close_size,
            top: panel.top + px(20),
            right: panel.right - margin,
            bottom: panel.top + px(20) + close_size,
        };

        AddDialogLayout {
            panel,
            scale,
            close,
            path_edit,
            path_action,
            source_button,
            name_edit,
            color_swatches,
            icon_text_edit,
            slider,
            choice_tiles,
            preview_panel,
            cancel,
            save,
            divider_y: y(66),
            path_label_y: y(76),
            name_label_y: y(160),
            color_label_y: y(240),
            icon_text_label_y: y(312),
            size_label_y: y(396),
            choice_label_y: y(454),
            hint_y: preview_panel.top + px(49),
            footer_line_y,
        }
    }

    fn paint_add_dialog(&mut self, graphics: *mut GpGraphics, client: RECT, app_data: &AppData, preview_only: bool) {
        let Some(kind) = self.add_dialog.as_ref().map(|dialog| dialog.kind) else {
            return;
        };
        let layout = self.add_dialog_layout(kind, client);
        let ui_face = self.ui_face.clone();
        let dpi = (layout.scale * 96.0).round().max(1.0) as u32;
        let preview_item = self.add_dialog.as_ref().map(AddDialogState::preview_item);
        let should_load_preview_icon = self.add_dialog.as_ref().is_some_and(|dialog| match dialog.icon_choice {
            AddIconChoice::Auto => match dialog.kind {
                AddItemKind::Url => dialog.icon_url.is_some(),
                AddItemKind::File | AddItemKind::Folder => !dialog.path.trim().is_empty(),
            },
            AddIconChoice::Custom => dialog.custom_icon.is_some(),
            AddIconChoice::Text => false,
        });
        let preview_icon = if should_load_preview_icon {
            preview_item.as_ref().and_then(|item| {
                self.shell_icons.cached_icon_for(item, CACHE_ICON_PIXELS, &app_data.paths.assets_dir)
            })
        } else {
            None
        };
        let Some(dialog) = self.add_dialog.as_mut() else {
            return;
        };
        let px = |value: i32| scale_px(value, dpi);

        if !preview_only {
            fill_rect(
                graphics,
                client.left,
                client.top,
                client.right,
                client.bottom,
                argb(15, 23, 42, 118),
            );
            let shadow = px(10);
            fill_round_rect(
                graphics,
                layout.panel.left + shadow,
                layout.panel.top + shadow,
                layout.panel.right + shadow,
                layout.panel.bottom + shadow,
                px(20),
                argb(15, 23, 42, 20),
            );
            fill_round_rect(
                graphics,
                layout.panel.left,
                layout.panel.top,
                layout.panel.right,
                layout.panel.bottom,
                px(18),
                argb(255, 255, 255, 255),
            );
            draw_line(
                graphics,
                layout.panel.left + px(1),
                layout.divider_y,
                layout.panel.right - px(1),
                layout.divider_y,
                argb(226, 232, 240, 255),
                dpi as f32 / 96.0,
            );

            let title = if dialog.editing_item.is_some() {
                format!("编辑{}", kind.label())
            } else {
                format!("添加{}", kind.label())
            };
            draw_text_cached(
                graphics,
                &ui_face,
                px(22),
                true,
                &title,
                RectF {
                    X: (layout.panel.left + px(28)) as f32,
                    Y: (layout.panel.top + px(15)) as f32,
                    Width: px(230) as f32,
                    Height: px(38) as f32,
                },
                argb(15, 23, 42, 255),
                StringAlignmentNear,
                StringAlignmentCenter,
                false,
            );
            let badge_width = px(60);
            let badge = RECT {
                left: layout.close.left - px(12) - badge_width,
                top: layout.panel.top + px(23),
                right: layout.close.left - px(12),
                bottom: layout.panel.top + px(43),
            };
            fill_round_rect(
                graphics,
                badge.left,
                badge.top,
                badge.right,
                badge.bottom,
                px(10),
                argb(238, 242, 255, 255),
            );
            draw_text_cached(
                graphics,
                &ui_face,
                px(11),
                true,
                kind.label(),
                RectF {
                    X: badge.left as f32,
                    Y: badge.top as f32,
                    Width: (badge.right - badge.left) as f32,
                    Height: (badge.bottom - badge.top) as f32,
                },
                argb(79, 70, 229, 255),
                StringAlignmentCenter,
                StringAlignmentCenter,
                false,
            );
            let close_color = if dialog.hovered == Some(AddDialogTarget::Close) {
                argb(71, 85, 105, 255)
            } else {
                argb(100, 116, 139, 255)
            };
            let close_inset = px(10);
            draw_line(
                graphics,
                layout.close.left + close_inset,
                layout.close.top + close_inset,
                layout.close.right - close_inset,
                layout.close.bottom - close_inset,
                close_color,
                px(2) as f32,
            );
            draw_line(
                graphics,
                layout.close.right - close_inset,
                layout.close.top + close_inset,
                layout.close.left + close_inset,
                layout.close.bottom - close_inset,
                close_color,
                px(2) as f32,
            );

            let label_color = argb(51, 65, 85, 255);
            draw_text_cached(graphics, &ui_face, px(12), true, kind.path_label(),
                RectF { X: layout.path_edit.left as f32, Y: (layout.path_label_y - px(2)) as f32,
                    Width: (layout.path_edit.right - layout.path_edit.left) as f32, Height: px(20) as f32 },
                label_color, StringAlignmentNear, StringAlignmentCenter, false);
            paint_dialog_field(graphics, layout.path_edit, false, dpi);
            paint_dialog_action(
                graphics,
                &ui_face,
                layout.path_action,
                kind.path_action(),
                kind == AddItemKind::Url,
                dialog.hovered == Some(AddDialogTarget::PathAction),
                dpi,
            );

            if kind == AddItemKind::Url {
                let source_hovered = dialog.hovered == Some(AddDialogTarget::Source);
                fill_round_rect(graphics, layout.source_button.left, layout.source_button.top,
                    layout.source_button.right, layout.source_button.bottom, px(8),
                    if source_hovered { argb(238, 242, 255, 255) } else { argb(248, 250, 252, 255) });
                stroke_round_rect(graphics, layout.source_button.left, layout.source_button.top,
                    layout.source_button.right, layout.source_button.bottom, px(8),
                    if source_hovered { argb(165, 180, 252, 255) } else { argb(226, 232, 240, 255) },
                    dpi as f32 / 96.0);
                let source_label = dialog.source.label();
                draw_text_cached(graphics, &ui_face, px(13), false, source_label,
                    RectF { X: (layout.source_button.left + px(14)) as f32, Y: layout.source_button.top as f32,
                        Width: (layout.source_button.right - layout.source_button.left - px(38)) as f32,
                        Height: (layout.source_button.bottom - layout.source_button.top) as f32 },
                    argb(51, 65, 85, 255), StringAlignmentNear, StringAlignmentCenter, false);
                let chevron_x = layout.source_button.right - px(20);
                let chevron_y = (layout.source_button.top + layout.source_button.bottom) / 2;
                let chevron_color = argb(100, 116, 139, 255);
                draw_line(graphics, chevron_x - px(4), chevron_y - px(3), chevron_x, chevron_y + px(3),
                    chevron_color, 1.5 * dpi as f32 / 96.0);
                draw_line(graphics, chevron_x, chevron_y + px(3), chevron_x + px(4), chevron_y - px(3),
                    chevron_color, 1.5 * dpi as f32 / 96.0);
            }

            draw_text_cached(graphics, &ui_face, px(12), true, "名称",
                RectF { X: layout.name_edit.left as f32, Y: (layout.name_label_y - px(2)) as f32,
                    Width: (layout.name_edit.right - layout.name_edit.left) as f32, Height: px(20) as f32 },
                label_color, StringAlignmentNear, StringAlignmentCenter, false);
            paint_dialog_field(graphics, layout.name_edit, false, dpi);

            draw_text_cached(graphics, &ui_face, px(12), true, "图标背景颜色",
                RectF { X: layout.path_edit.left as f32, Y: (layout.color_label_y - px(2)) as f32,
                    Width: (layout.name_edit.right - layout.name_edit.left) as f32, Height: px(20) as f32 },
                label_color, StringAlignmentNear, StringAlignmentCenter, false);
            let preset_count = ADD_DIALOG_COLORS.len();
            let matches_preset = dialog
                .color
                .as_deref()
                .is_some_and(|value| ADD_DIALOG_COLORS.iter().any(|preset| value.eq_ignore_ascii_case(preset)));
            for (index, rect) in layout.color_swatches.iter().enumerate() {
                let selected = match index {
                    0 => dialog.color.is_none(),
                    value if value <= preset_count => dialog
                        .color
                        .as_deref()
                        .is_some_and(|color| color.eq_ignore_ascii_case(ADD_DIALOG_COLORS[value - 1])),
                    _ => dialog.color.is_some() && !matches_preset,
                };
                let hovered = dialog.hovered == Some(AddDialogTarget::Color(index));
                if index == 0 {
                    fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom,
                        (rect.right - rect.left) / 2, argb(248, 250, 252, 255));
                    stroke_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom,
                        (rect.right - rect.left) / 2, argb(203, 213, 225, 255), dpi as f32 / 96.0);
                    draw_line(graphics, rect.left + px(8), rect.top + px(8), rect.right - px(8),
                        rect.bottom - px(8), argb(148, 163, 184, 255), px(1) as f32);
                } else if index <= preset_count {
                    fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom,
                        (rect.right - rect.left) / 2,
                        parse_hex_argb(ADD_DIALOG_COLORS[index - 1]).unwrap_or(argb(148, 163, 184, 255)));
                } else if selected {
                    fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom,
                        (rect.right - rect.left) / 2,
                        dialog.color.as_deref().and_then(parse_hex_argb).unwrap_or(argb(99, 102, 241, 255)));
                } else {
                    let path =
                        rounded_rect_path(rect.left, rect.top, rect.right, rect.bottom, (rect.right - rect.left) / 2);
                    if !path.is_null() {
                        // Filling the circle with the gradient brush keeps its
                        // edge anti-aliased; a clip path would stair-step it.
                        fill_gradient_path(graphics, path, *rect, argb(239, 68, 68, 255),
                            argb(59, 130, 246, 255), LinearGradientModeForwardDiagonal);
                        unsafe { GdipDeletePath(path); }
                    }
                }
                if selected {
                    stroke_round_rect(graphics, rect.left - px(3), rect.top - px(3), rect.right + px(3),
                        rect.bottom + px(3), (rect.right - rect.left) / 2 + px(3),
                        argb(99, 102, 241, 255), 2.0 * dpi as f32 / 96.0);
                } else if hovered {
                    stroke_round_rect(graphics, rect.left - px(2), rect.top - px(2), rect.right + px(2),
                        rect.bottom + px(2), (rect.right - rect.left) / 2 + px(2),
                        argb(148, 163, 184, 150), dpi as f32 / 96.0);
                }
            }

            draw_text_cached(graphics, &ui_face, px(12), true, "图标文字（仅用于文字图标）",
                RectF { X: layout.icon_text_edit.left as f32, Y: (layout.icon_text_label_y - px(2)) as f32,
                    Width: (layout.icon_text_edit.right - layout.icon_text_edit.left) as f32, Height: px(20) as f32 },
                label_color, StringAlignmentNear, StringAlignmentCenter, false);
            paint_dialog_field(graphics, layout.icon_text_edit, false, dpi);

            draw_text_cached(graphics, &ui_face, px(12), true, "图标/文字大小",
                RectF { X: layout.slider.left as f32, Y: (layout.size_label_y - px(2)) as f32,
                    Width: px(220) as f32, Height: px(20) as f32 },
                label_color, StringAlignmentNear, StringAlignmentCenter, false);
            let track = RECT { top: layout.slider.top + px(7), bottom: layout.slider.top + px(11), ..layout.slider };
            fill_round_rect(graphics, track.left, track.top, track.right, track.bottom, px(2), argb(226, 232, 240, 255));
            let ratio = (dialog.icon_scale.clamp(20, 100) - 20) as f32 / 80.0;
            let knob_x = layout.slider.left + (ratio * (layout.slider.right - layout.slider.left) as f32) as i32;
            fill_round_rect(graphics, track.left, track.top, knob_x, track.bottom, px(2), argb(99, 102, 241, 255));
            fill_round_rect(graphics, knob_x - px(9), layout.slider.top, knob_x + px(9),
                layout.slider.top + px(18), px(9), argb(99, 102, 241, 255));
            let value_left = layout.slider.right + px(10);
            fill_round_rect(graphics, value_left, layout.slider.top - px(3), layout.name_edit.right,
                layout.slider.bottom + px(3), px(6), argb(248, 250, 252, 255));
            draw_text_cached(graphics, &ui_face, px(12), true, &format!("{}  %", dialog.icon_scale),
                RectF { X: value_left as f32, Y: (layout.slider.top - px(3)) as f32,
                    Width: (layout.name_edit.right - value_left) as f32, Height: (layout.slider.bottom - layout.slider.top + px(6)) as f32 },
                argb(51, 65, 85, 255), StringAlignmentCenter, StringAlignmentCenter, false);

            draw_text_cached(graphics, &ui_face, px(12), true, "选择图标",
                RectF { X: layout.choice_tiles[0].left as f32, Y: (layout.choice_label_y - px(2)) as f32,
                    Width: (layout.name_edit.right - layout.name_edit.left) as f32, Height: px(20) as f32 },
                label_color, StringAlignmentNear, StringAlignmentCenter, false);
        }
        if preview_only {
            fill_rect(graphics, layout.preview_panel.left, layout.choice_tiles[0].top,
                layout.preview_panel.right, layout.preview_panel.bottom, argb(255, 255, 255, 255));
        }
        let choice_labels = ["文字图标", kind.auto_icon_label(), "上传/自定义"];
        let choices = [AddIconChoice::Text, AddIconChoice::Auto, AddIconChoice::Custom];
        for (index, rect) in layout.choice_tiles.iter().enumerate() {
            let selected = dialog.icon_choice == choices[index];
            let hovered = dialog.hovered == Some(AddDialogTarget::IconChoice(index));
            fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, px(11),
                if selected { argb(238, 242, 255, 255) } else if hovered { argb(248, 250, 252, 255) } else { argb(250, 251, 253, 255) });
            if selected {
                stroke_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, px(11),
                    argb(99, 102, 241, 255), 1.6 * dpi as f32 / 96.0);
            }
            let icon_size = px(30);
            let icon_left = (rect.left + rect.right - icon_size) / 2;
            let icon_top = rect.top + px(10);
            let icon_rect = RECT { left: icon_left, top: icon_top, right: icon_left + icon_size, bottom: icon_top + icon_size };
            match index {
                0 => {
                    let tile_text = preview_item
                        .as_ref()
                        .map(item_icon_text)
                        .filter(|value| !value.is_empty())
                        .unwrap_or_else(|| "?".to_string());
                    let tile_color = preview_item
                        .as_ref()
                        .and_then(|item| item.color.as_deref().and_then(parse_hex_argb))
                        .unwrap_or(argb(59, 130, 246, 255));
                    fill_round_rect(graphics, icon_rect.left, icon_rect.top, icon_rect.right, icon_rect.bottom,
                        px(9), tile_color);
                    draw_item_letter(graphics, &ui_face, icon_rect, &tile_text, dpi);
                }
                1 => {
                    fill_round_rect(graphics, icon_rect.left, icon_rect.top, icon_rect.right, icon_rect.bottom,
                        px(9), argb(224, 231, 255, 255));
                    draw_globe_choice_icon(graphics, icon_rect, argb(99, 102, 241, 255), dpi);
                }
                _ => {
                    fill_round_rect(graphics, icon_rect.left, icon_rect.top, icon_rect.right, icon_rect.bottom,
                        px(9), argb(59, 130, 246, 255));
                    let cx = (icon_rect.left + icon_rect.right) / 2;
                    let bottom = icon_rect.bottom - px(8);
                    draw_line(graphics, cx, icon_rect.top + px(17), cx, bottom, argb(255, 255, 255, 255), px(2) as f32);
                    draw_line(graphics, cx, icon_rect.top + px(9), cx - px(5), icon_rect.top + px(15), argb(255, 255, 255, 255), px(2) as f32);
                    draw_line(graphics, cx, icon_rect.top + px(9), cx + px(5), icon_rect.top + px(15), argb(255, 255, 255, 255), px(2) as f32);
                    draw_line(graphics, cx - px(7), bottom, cx + px(7), bottom, argb(255, 255, 255, 255), px(2) as f32);
                }
            }
            draw_text_cached(graphics, &ui_face, px(12), selected, choice_labels[index],
                RectF { X: (rect.left + px(4)) as f32, Y: (rect.bottom - px(24)) as f32,
                    Width: (rect.right - rect.left - px(8)) as f32, Height: px(18) as f32 },
                if selected { argb(67, 56, 202, 255) } else { argb(100, 116, 139, 255) },
                StringAlignmentCenter, StringAlignmentCenter, true);
            if index == 2 && dialog.custom_icon.is_some() {
                fill_round_rect(graphics, rect.right - px(22), rect.top + px(8), rect.right - px(8),
                    rect.top + px(22), px(7), argb(34, 197, 94, 255));
            }
        }
        fill_round_rect(graphics, layout.preview_panel.left, layout.preview_panel.top,
            layout.preview_panel.right, layout.preview_panel.bottom, px(12), argb(248, 250, 252, 255));
        stroke_round_rect(graphics, layout.preview_panel.left, layout.preview_panel.top,
            layout.preview_panel.right, layout.preview_panel.bottom, px(12), argb(226, 232, 240, 255),
            dpi as f32 / 96.0);
        let preview_padding = px(9);
        let preview_tile_size = (layout.preview_panel.bottom - layout.preview_panel.top - preview_padding * 2)
            .min(px(62))
            .max(px(32));
        let preview_tile_top = layout.preview_panel.top + (layout.preview_panel.bottom - layout.preview_panel.top - preview_tile_size) / 2;
        let preview_tile = RECT {
            left: layout.preview_panel.left + preview_padding,
            top: preview_tile_top,
            right: layout.preview_panel.left + preview_padding + preview_tile_size,
            bottom: preview_tile_top + preview_tile_size,
        };
        if let Some(item) = preview_item.as_ref() {
            let tile_color = item.color.as_deref().and_then(parse_hex_argb);
            let uses_image = dialog.icon_choice != AddIconChoice::Text && preview_icon.is_some();
            fill_round_rect(graphics, preview_tile.left, preview_tile.top, preview_tile.right,
                preview_tile.bottom, px(12),
                tile_color.unwrap_or_else(|| if uses_image { argb(241, 245, 249, 255) } else { item_tile_color(item) }));
            if uses_image {
                draw_shell_icon(graphics, preview_icon.unwrap(), preview_tile, item.icon_scale);
            } else if dialog.icon_choice == AddIconChoice::Text {
                draw_item_letter(graphics, &ui_face, preview_tile, &item_icon_text(item), dpi);
            } else if dialog.kind == AddItemKind::Url {
                draw_globe_choice_icon(graphics, preview_tile, argb(255, 255, 255, 255), dpi);
            } else {
                draw_item_letter(graphics, &ui_face, preview_tile, &item_icon_text(item), dpi);
            }
        }
        let preview_text_left = preview_tile.right + px(16);
        let preview_text_width = (layout.preview_panel.right - px(14) - preview_text_left).max(px(40));
        draw_text_cached(graphics, &ui_face, px(13), true, "实时预览",
            RectF { X: preview_text_left as f32, Y: (layout.preview_panel.top + px(8)) as f32,
                Width: preview_text_width as f32, Height: px(18) as f32 },
            argb(15, 23, 42, 255), StringAlignmentNear, StringAlignmentCenter, false);
        let choice_label = match dialog.icon_choice {
            AddIconChoice::Text => "文字图标",
            AddIconChoice::Auto => kind.auto_icon_label(),
            AddIconChoice::Custom => "自定义图标",
        };
        draw_text_cached(graphics, &ui_face, px(11), false,
            &format!("{} · 图标大小 {}%", choice_label, dialog.icon_scale),
            RectF { X: preview_text_left as f32, Y: (layout.preview_panel.top + px(27)) as f32,
                Width: preview_text_width as f32, Height: px(17) as f32 },
            argb(100, 116, 139, 255), StringAlignmentNear, StringAlignmentCenter, false);
        let hint = if dialog.error.is_empty() { dialog.hint.as_str() } else { dialog.error.as_str() };
        draw_text_cached(graphics, &ui_face, px(11), false, hint,
            RectF { X: preview_text_left as f32, Y: layout.hint_y as f32,
                Width: preview_text_width as f32, Height: px(17) as f32 },
            if dialog.error.is_empty() { argb(148, 163, 184, 255) } else { argb(220, 38, 38, 255) },
            StringAlignmentNear, StringAlignmentCenter, true);

        if preview_only { return; }

        draw_line(graphics, layout.panel.left + px(28), layout.footer_line_y,
            layout.panel.right - px(28), layout.footer_line_y, argb(226, 232, 240, 255),
            dpi as f32 / 96.0);
        paint_dialog_button(graphics, &ui_face, layout.cancel, "取消", false,
            dialog.hovered == Some(AddDialogTarget::Cancel), dpi);
        paint_dialog_button(graphics, &ui_face, layout.save, "保存", true,
            dialog.hovered == Some(AddDialogTarget::Save), dpi);

        dialog.hits.clear();
        dialog.hits.push(AddDialogHit { target: AddDialogTarget::Close, rect: layout.close });
        dialog.hits.push(AddDialogHit { target: AddDialogTarget::PathAction, rect: layout.path_action });
        if kind == AddItemKind::Url {
            dialog.hits.push(AddDialogHit { target: AddDialogTarget::Source, rect: layout.source_button });
        }
        for (index, rect) in layout.color_swatches.iter().enumerate() {
            dialog.hits.push(AddDialogHit { target: AddDialogTarget::Color(index), rect: *rect });
        }
        dialog.hits.push(AddDialogHit { target: AddDialogTarget::Slider, rect: layout.slider });
        for (index, rect) in layout.choice_tiles.iter().enumerate() {
            dialog.hits.push(AddDialogHit { target: AddDialogTarget::IconChoice(index), rect: *rect });
        }
        dialog.hits.push(AddDialogHit { target: AddDialogTarget::Cancel, rect: layout.cancel });
        dialog.hits.push(AddDialogHit { target: AddDialogTarget::Save, rect: layout.save });
    }

    pub fn add_dialog_active(&self) -> bool {
        self.add_dialog.is_some()
    }

    pub fn open_add_dialog(&mut self, kind: AddItemKind) {
        self.cancel_group_transition();
        self.reset_hover();
        self.hide_sidebar();
        self.add_dialog = Some(AddDialogState::new(kind));
    }

    pub fn open_edit_dialog(&mut self, item: &Item) {
        self.cancel_group_transition();
        self.reset_hover();
        self.hide_sidebar();
        self.add_dialog = Some(AddDialogState::from_item(item));
    }

    pub fn close_add_dialog(&mut self) {
        self.add_dialog = None;
    }

    pub fn add_dialog_preview_rect(&self, client: RECT) -> Option<RECT> {
        let layout = self.add_dialog_layout(self.add_dialog.as_ref()?.kind, client);
        Some(RECT { top: layout.choice_tiles[0].top, ..layout.preview_panel })
    }

    pub fn prepare_add_dialog_icon(&mut self, app_data: &AppData) {
        let Some(dialog) = self.add_dialog.as_ref() else { return; };
        let item = dialog.preview_item();
        if dialog.icon_choice != AddIconChoice::Text
            && (item.icon_url.is_some() || (dialog.kind != AddItemKind::Url && !item.path.trim().is_empty())) {
            self.shell_icons.icon_for(&item, CACHE_ICON_PIXELS, &app_data.paths.assets_dir);
        }
    }

    pub fn add_dialog_edit_rects(&self, client: RECT) -> Option<AddDialogEditRects> {
        let kind = self.add_dialog.as_ref()?.kind;
        let layout = self.add_dialog_layout(kind, client);
        Some(AddDialogEditRects {
            scale: layout.scale,
            path: layout.path_edit,
            name: layout.name_edit,
            icon_text: layout.icon_text_edit,
        })
    }

    pub fn add_dialog_mouse_move(&mut self, x: i32, y: i32) -> bool {
        let Some(dialog) = self.add_dialog.as_mut() else {
            return false;
        };
        let hovered = dialog.hits.iter().rev().find(|hit| point_in_rect(x, y, hit.rect))
            .map(|hit| hit.target);
        let changed = dialog.hovered != hovered;
        dialog.hovered = hovered;
        changed
    }

    pub fn add_dialog_click(&mut self, x: i32, y: i32, client: RECT) -> Option<AddDialogEvent> {
        let kind = self.add_dialog.as_ref()?.kind;
        let layout = self.add_dialog_layout(kind, client);
        let target = self.add_dialog.as_ref()?.hits.iter().rev()
            .find(|hit| point_in_rect(x, y, hit.rect)).map(|hit| hit.target);
        let dialog = self.add_dialog.as_mut()?;
        let target = target?;
        match target {
            AddDialogTarget::Close | AddDialogTarget::Cancel => return Some(AddDialogEvent::Close),
            AddDialogTarget::Save => return Some(AddDialogEvent::Save),
            AddDialogTarget::PathAction => {
                return Some(if kind == AddItemKind::Url {
                    AddDialogEvent::FetchIcon
                } else {
                    AddDialogEvent::BrowsePath
                });
            }
            AddDialogTarget::Source => {
                return Some(AddDialogEvent::OpenSourceMenu(layout.source_button));
            }
            AddDialogTarget::Color(index) => {
                if index == ADD_DIALOG_COLORS.len() + 1 {
                    return Some(AddDialogEvent::PickCustomColor);
                }
                dialog.color = if index == 0 { None } else { Some(ADD_DIALOG_COLORS[index - 1].to_string()) };
                dialog.error.clear();
            }
            AddDialogTarget::Slider => {
                let width = (layout.slider.right - layout.slider.left).max(1);
                let ratio = ((x - layout.slider.left) as f32 / width as f32).clamp(0.0, 1.0);
                dialog.icon_scale = (20.0 + ratio * 80.0).round() as i32;
            }
            AddDialogTarget::IconChoice(index) => {
                dialog.icon_choice = match index {
                    0 => AddIconChoice::Text,
                    1 => AddIconChoice::Auto,
                    _ => AddIconChoice::Custom,
                };
                dialog.error.clear();
                if index == 2 {
                    return Some(AddDialogEvent::PickCustomIcon);
                }
            }
        }
        None
    }

    pub fn update_add_dialog_text(&mut self, path: String, name: String, icon_text: String) {
        if let Some(dialog) = self.add_dialog.as_mut() {
            if dialog.path == path && dialog.name == name && dialog.icon_text == icon_text { return; }
            dialog.path = path;
            dialog.name = name;
            dialog.icon_text = icon_text;
            dialog.error.clear();
        }
    }

    pub fn set_add_dialog_error(&mut self, message: &str) {
        if let Some(dialog) = self.add_dialog.as_mut() {
            dialog.error = message.to_string();
        }
    }

    pub fn set_add_dialog_hint(&mut self, message: &str) {
        if let Some(dialog) = self.add_dialog.as_mut() {
            dialog.hint = message.to_string();
            dialog.error.clear();
        }
    }

    pub fn set_add_dialog_source(&mut self, source: WebIconSource) {
        if let Some(dialog) = self.add_dialog.as_mut() {
            dialog.source = source;
            dialog.hint = source.hint().to_string();
            dialog.error.clear();
        }
    }

    pub fn set_add_dialog_custom_icon(&mut self, path: String) {
        if let Some(dialog) = self.add_dialog.as_mut() {
            let file_name = path
                .rsplit(|value| value == '/' || value == '\\')
                .next()
                .unwrap_or(path.as_str())
                .to_string();
            dialog.custom_icon = Some(path);
            dialog.icon_choice = AddIconChoice::Custom;
            dialog.hint = format!("已选择自定义图标：{file_name}");
            dialog.error.clear();
        }
    }

    pub fn set_add_dialog_color(&mut self, color: String) {
        if let Some(dialog) = self.add_dialog.as_mut() {
            if parse_hex_argb(&color).is_some() {
                dialog.color = Some(color);
                dialog.error.clear();
            }
        }
    }

    pub fn set_add_dialog_fetched_icon(&mut self, path: String, _name: &str, color: Option<&str>) {
        if let Some(dialog) = self.add_dialog.as_mut() {
            dialog.icon_url = Some(path);
            dialog.icon_choice = AddIconChoice::Auto;
            dialog.hint = "已获取网站图标并保存到本地".to_string();
            dialog.error.clear();
            if let Some(color) = color.map(str::trim).filter(|value| !value.is_empty()) {
                if parse_hex_argb(color).is_some() {
                    dialog.color = Some(color.to_string());
                }
            }
        }
    }

    pub fn add_dialog_data(&self) -> Option<AddDialogData> {
        let dialog = self.add_dialog.as_ref()?;
        Some(AddDialogData {
            kind: dialog.kind,
            icon_choice: dialog.icon_choice,
            color: dialog.color.clone(),
            icon_scale: dialog.icon_scale,
            icon_url: dialog.icon_url.clone(),
            custom_icon: dialog.custom_icon.clone(),
            source: dialog.source,
            editing_item: dialog.editing_item.clone(),
        })
    }

    pub fn modal_active(&self) -> bool {
        self.add_dialog.is_some() || self.category_dialog.is_some() || self.search.is_some()
    }

    pub fn category_dialog_active(&self) -> bool { self.category_dialog.is_some() }

    pub fn open_category_dialog(&mut self, mode: CategoryDialogMode, library: &Library) {
        self.cancel_group_transition();
        self.cancel_pointer();
        self.reset_hover();
        self.hide_sidebar();
        let category = match &mode {
            CategoryDialogMode::Create => None,
            CategoryDialogMode::Edit(id) | CategoryDialogMode::Delete(id) =>
                library.categories.iter().find(|category| &category.id == id),
        };
        let default_target = library.categories.iter().find(|category| category.id == "General")
            .cloned().unwrap_or_else(Category::general);
        let item_count = category.map(|category| library.items.iter()
            .filter(|item| item.category == category.id).count()).unwrap_or(0);
        self.category_dialog = Some(CategoryDialogState {
            data: CategoryDialogData { mode,
                label: category.map(|category| category.label.clone()).unwrap_or_default(),
                icon: category.map(|category| category.icon.clone()).unwrap_or_else(|| "layers".into()),
                target_id: default_target.id,
            },
            target_label: default_target.label, item_count, error: String::new(), hovered: None,
        });
    }

    pub fn close_category_dialog(&mut self) { self.category_dialog = None; }

    pub fn category_dialog_data(&self) -> Option<CategoryDialogData> {
        self.category_dialog.as_ref().map(|dialog| dialog.data.clone())
    }

    pub fn update_category_name(&mut self, label: String) {
        if let Some(dialog) = self.category_dialog.as_mut() {
            if dialog.data.label != label { dialog.data.label = label; dialog.error.clear(); }
        }
    }

    pub fn set_category_dialog_error(&mut self, error: String) {
        if let Some(dialog) = self.category_dialog.as_mut() { dialog.error = error; }
    }

    pub fn set_category_destination(&mut self, category: &Category) {
        if let Some(dialog) = self.category_dialog.as_mut() {
            dialog.data.target_id = category.id.clone();
            dialog.target_label = category.label.clone();
            dialog.error.clear();
        }
    }

    pub fn category_dialog_layout(&self, client: RECT) -> Option<CategoryDialogLayout> {
        let deleting = matches!(&self.category_dialog.as_ref()?.data.mode, CategoryDialogMode::Delete(_));
        let height = if deleting { 306 } else { 442 };
        let scale = (self.dpi as f32 / 96.0)
            .min((client.right - client.left - 24).max(1) as f32 / 536.0)
            .min((client.bottom - client.top - 24).max(1) as f32 / height as f32).max(0.1);
        let px = |value: i32| (value as f32 * scale).round() as i32;
        let left = client.left + (client.right - client.left - px(536)) / 2;
        let top = client.top + (client.bottom - client.top - px(height)) / 2;
        let rect = |x: i32, y: i32, w: i32, h: i32| RECT {
            left: left + px(x), top: top + px(y), right: left + px(x+w), bottom: top + px(y+h),
        };
        Some(CategoryDialogLayout {
            scale, panel: rect(0, 0, 536, height), name: rect(28, 96, 480, 44),
            close: rect(480, 18, 30, 30), cancel: rect(312, height-62, 88, 38),
            save: rect(412, height-62, 96, 38), destination: rect(28, 150, 480, 44),
            delete: if matches!(&self.category_dialog.as_ref()?.data.mode,
                CategoryDialogMode::Edit(id) if id != "General") { Some(rect(28, height-62, 108, 38)) } else { None },
            icons: (0..ICON_CHOICES.len()).map(|index|
                rect(28 + (index % 6) as i32 * 81, 182 + (index / 6) as i32 * 76, 74, 68)).collect(),
        })
    }

    fn category_dialog_target(&self, x: i32, y: i32, client: RECT) -> Option<CategoryDialogTarget> {
        let layout = self.category_dialog_layout(client)?;
        if point_in_rect(x, y, layout.close) || point_in_rect(x, y, layout.cancel) {
            return Some(CategoryDialogTarget::Close);
        }
        if point_in_rect(x, y, layout.save) { return Some(CategoryDialogTarget::Save); }
        if layout.delete.is_some_and(|rect| point_in_rect(x, y, rect)) { return Some(CategoryDialogTarget::Delete); }
        if matches!(&self.category_dialog.as_ref()?.data.mode, CategoryDialogMode::Delete(_)) {
            if point_in_rect(x, y, layout.destination) { return Some(CategoryDialogTarget::Destination); }
        } else {
            return layout.icons.iter().position(|rect| point_in_rect(x, y, *rect))
                .map(CategoryDialogTarget::Icon);
        }
        None
    }

    pub fn category_dialog_mouse_move(&mut self, x: i32, y: i32, client: RECT) -> bool {
        let hovered = self.category_dialog_target(x, y, client);
        let Some(dialog) = self.category_dialog.as_mut() else { return false; };
        let changed = hovered != dialog.hovered;
        dialog.hovered = hovered;
        changed
    }

    pub fn category_dialog_click(&mut self, x: i32, y: i32, client: RECT) -> Option<CategoryDialogEvent> {
        match self.category_dialog_target(x, y, client)? {
            CategoryDialogTarget::Close => Some(CategoryDialogEvent::Close),
            CategoryDialogTarget::Save => Some(CategoryDialogEvent::Save),
            CategoryDialogTarget::Delete => Some(CategoryDialogEvent::Delete),
            CategoryDialogTarget::Destination =>
                Some(CategoryDialogEvent::ChooseDestination(self.category_dialog_layout(client)?.destination)),
            CategoryDialogTarget::Icon(index) => {
                self.category_dialog.as_mut()?.data.icon = ICON_CHOICES[index].0.to_string();
                None
            }
        }
    }

    fn paint_category_dialog(&self, graphics: *mut GpGraphics, client: RECT) {
        let Some(dialog) = self.category_dialog.as_ref() else { return; };
        let Some(layout) = self.category_dialog_layout(client) else { return; };
        let dpi = (layout.scale * 96.0).round().max(1.0) as u32;
        let px = |value| scale_px(value, dpi);
        let panel = layout.panel;
        fill_rect(graphics, client.left, client.top, client.right, client.bottom, argb(15,23,42,118));
        fill_round_rect(graphics, panel.left+px(8), panel.top+px(8), panel.right+px(8), panel.bottom+px(8),
            px(18), argb(15,23,42,24));
        fill_round_rect(graphics, panel.left, panel.top, panel.right, panel.bottom, px(18), argb(255,255,255,255));
        let text = |label: &str, x: i32, y: i32, w: i32, h: i32, size, bold, color| {
            draw_text_cached(graphics, &self.ui_face, px(size), bold, label,
                RectF { X: (panel.left+px(x)) as f32, Y: (panel.top+px(y)) as f32,
                    Width: px(w) as f32, Height: px(h) as f32 },
                color, StringAlignmentNear, StringAlignmentCenter, true);
        };
        let deleting = matches!(&dialog.data.mode, CategoryDialogMode::Delete(_));
        let title = match &dialog.data.mode { CategoryDialogMode::Create => "新增分组",
            CategoryDialogMode::Edit(_) => "编辑分组", CategoryDialogMode::Delete(_) => "删除分组" };
        text(title, 28, 18, 420, 34, 22, true, argb(15,23,42,255));
        paint_dialog_action(graphics, &self.ui_face, layout.close, "×", false,
            dialog.hovered == Some(CategoryDialogTarget::Close), dpi);
        if deleting {
            text(&format!("删除“{}”", dialog.data.label), 28, 64, 480, 28, 15, true, argb(15,23,42,255));
            text(&format!("{} 个项目将移到下方分组，原始文件保留。", dialog.item_count),
                28, 96, 480, 24, 13, false, argb(100,116,139,255));
            text("接收项目的分组", 28, 124, 480, 24, 13, true, argb(71,85,105,255));
            paint_dialog_action(graphics, &self.ui_face, layout.destination,
                &format!("{}   ▾", dialog.target_label), false,
                dialog.hovered == Some(CategoryDialogTarget::Destination), dpi);
        } else {
            text(&format!("分组名称（最多 {} 个字）", categories::MAX_LABEL_LENGTH),
                28, 66, 480, 24, 13, true, argb(71,85,105,255));
            paint_dialog_field(graphics, layout.name, false, dpi);
            text("选择图标", 28, 150, 480, 24, 13, true, argb(71,85,105,255));
            for (index, (key, label)) in ICON_CHOICES.iter().enumerate() {
                let rect = layout.icons[index];
                let selected = dialog.data.icon == *key;
                let hovered = dialog.hovered == Some(CategoryDialogTarget::Icon(index));
                fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, px(10),
                    if selected { argb(99,102,241,255) } else if hovered { argb(238,242,255,255) }
                    else { argb(248,250,252,255) });
                let color = if selected { argb(255,255,255,255) } else { argb(71,85,105,255) };
                draw_category_icon(graphics, key, RECT { top: rect.top+px(10), ..rect },
                    color, selected, dpi, px(30));
                draw_text_cached(graphics, &self.ui_face, px(11), selected, label,
                    RectF { X: rect.left as f32, Y: (rect.top+px(45)) as f32,
                        Width: (rect.right-rect.left) as f32, Height: px(20) as f32 },
                    color, StringAlignmentCenter, StringAlignmentCenter, false);
            }
        }
        let error_y = if deleting { 204 } else { 336 };
        text(&dialog.error, 28, error_y, 480, 32, 12, false, argb(220,38,38,255));
        paint_dialog_button(graphics, &self.ui_face, layout.cancel, "取消", false,
            dialog.hovered == Some(CategoryDialogTarget::Close), dpi);
        paint_dialog_button(graphics, &self.ui_face, layout.save, if deleting { "确认删除" } else { "保存" },
            true, dialog.hovered == Some(CategoryDialogTarget::Save), dpi);
        if let Some(rect) = layout.delete {
            fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, px(9),
                if dialog.hovered == Some(CategoryDialogTarget::Delete) { argb(254,226,226,255) }
                else { argb(254,242,242,255) });
            draw_text_cached(graphics, &self.ui_face, px(13), false, "删除分组…",
                RectF { X: rect.left as f32, Y: rect.top as f32,
                    Width: (rect.right-rect.left) as f32, Height: (rect.bottom-rect.top) as f32 },
                argb(185,28,28,255), StringAlignmentCenter, StringAlignmentCenter, false);
        }
    }

    pub fn select_category(&mut self, id: &str) -> bool {
        if self.current_category == id { return false; }
        self.queue_group_transition();
        self.current_category = id.to_string();
        self.selected_item = None;
        self.selected_items.clear();
        self.selection_anchor = None;
        self.pointer = None;
        self.placements.clear();
        self.card_hits.clear();
        self.grid = None;
        self.card_motions.clear();
        self.reset_hover();
        self.scroll_offset = 0;
        self.max_scroll = 0;
        true
    }

    pub fn reveal_category(&mut self, id: &str, library: &Library) {
        if let Some(index) = library.categories.iter().position(|category| category.id == id) {
            if index < self.sidebar_scroll { self.sidebar_scroll = index; }
            else if index >= self.sidebar_scroll + self.sidebar_capacity {
                self.sidebar_scroll = index + 1 - self.sidebar_capacity;
            }
        }
    }

    pub fn category_at(&self, x: i32, y: i32) -> Option<String> {
        self.sidebar_category_at(x, y, Instant::now()).map(|hit| hit.category_id.clone())
    }

    /// Group a released drag would land in. `category_at` only matches the
    /// exact button rectangle, so letting go in the gap between two groups did
    /// nothing; this snaps to the nearest button instead and keeps the
    /// highlight and the release in agreement. The settled rail geometry is
    /// used on purpose: a quick drag can be released while the rail is still
    /// sliding in.
    fn drop_category_at(&self, x: i32, y: i32) -> Option<String> {
        if !self.sidebar_visible || self.category_hits.is_empty() { return None; }
        if x < 0 || y < 0 || x >= self.px(self.sidebar_width) { return None; }
        if let Some(hit) = self.category_hits.iter().find(|hit| point_in_rect(x, y, hit.rect)) {
            return (hit.category_id != self.current_category).then(|| hit.category_id.clone());
        }
        let first = self.category_hits.iter().map(|hit| hit.rect.top).min()?;
        let last = self.category_hits.iter().map(|hit| hit.rect.bottom).max()?;
        let slack = self.px(SIDEBAR_GAP);
        if y < first - slack || y > last + slack { return None; }
        self.category_hits.iter()
            .filter(|hit| hit.category_id != self.current_category)
            .min_by_key(|hit| ((hit.rect.top + hit.rect.bottom) / 2 - y).abs())
            .map(|hit| hit.category_id.clone())
    }

    pub fn sidebar_at(&self, x: i32, y: i32) -> bool { self.sidebar_contains(x, y) }

    pub fn sidebar_add_at(&self, x: i32, y: i32) -> bool {
        self.sidebar_add_at_time(x, y, Instant::now())
    }

    pub fn sidebar_settings_at(&self, x: i32, y: i32) -> bool {
        !self.modal_active() && self.sidebar_visible && self.sidebar_contains(x,y)
            && self.sidebar_settings_rect.is_some_and(|rect| point_in_rect(x-self.sidebar_offset(Instant::now()),y,rect))
    }

    fn sidebar_add_at_time(&self, x: i32, y: i32, now: Instant) -> bool {
        !self.modal_active() && self.sidebar_visible && self.sidebar_contains_at(x, y, now)
            && self.sidebar_add_rect.is_some_and(|rect| point_in_rect(x-self.sidebar_offset(now), y, rect))
    }

    pub fn sidebar_wheel(&mut self, delta: i32, category_count: usize) -> bool {
        let steps = delta / 120;
        if steps == 0 { return false; }
        let next = (self.sidebar_scroll as i64 - steps as i64)
            .clamp(0, category_count.saturating_sub(self.sidebar_capacity) as i64) as usize;
        if next == self.sidebar_scroll { return false; }
        self.sidebar_scroll = next;
        self.category_hits.clear();
        self.hovered_category = None;
        self.hovered_sidebar_add = false;
        self.hovered_sidebar_settings = false;
        true
    }

    pub fn pointer_over_sidebar(&self) -> bool { self.sidebar_visible }

    pub fn current_category(&self) -> &str {
        &self.current_category
    }

    pub fn dpi(&self) -> u32 {
        self.dpi
    }

    pub fn sidebar_rect(&self, client: RECT) -> RECT {
        RECT { right: (client.left + self.px(self.sidebar_width)).min(client.right), ..client }
    }

    /// The rail plus the one column its fill bleeds into. GDI+ rasterises a
    /// fill over pixel centres, so the rail's right edge tints the column just
    /// past its width. Repainting only `sidebar_rect` left that column
    /// untouched: a full window repaint (switching groups) painted it, and the
    /// local repaints while the rail slid away never erased it, so a hairline
    /// survived after the rail had gone.
    pub fn sidebar_paint_rect(&self, client: RECT) -> RECT {
        let rect = self.sidebar_rect(client);
        RECT { right: (rect.right + 1).min(client.right), ..rect }
    }

    fn sidebar_progress(&self, now: Instant) -> f32 {
        self.sidebar_animation.map(|animation| animation.value(now))
            .unwrap_or(if self.sidebar_visible { 1.0 } else { 0.0 })
    }

    fn sidebar_offset(&self, now: Instant) -> i32 {
        (self.px(self.sidebar_width) as f32 * (self.sidebar_progress(now) - 1.0)).round() as i32
    }

    fn sidebar_contains_at(&self, x: i32, y: i32, now: Instant) -> bool {
        x >= 0 && x < self.px(self.sidebar_width) + self.sidebar_offset(now) && y >= 0
    }

    fn sidebar_contains(&self, x: i32, y: i32) -> bool {
        self.sidebar_contains_at(x, y, Instant::now())
    }

    fn sidebar_category_at(&self, x: i32, y: i32, now: Instant) -> Option<&CategoryHit> {
        if !self.sidebar_visible || !self.sidebar_contains_at(x, y, now) { return None; }
        let local_x = x - self.sidebar_offset(now);
        self.category_hits.iter().find(|hit| point_in_rect(local_x, y, hit.rect))
    }

    fn set_sidebar_visible(&mut self, visible: bool, now: Instant) -> bool {
        if visible == self.sidebar_visible { return false; }
        let from = self.sidebar_progress(now);
        self.sidebar_visible = visible;
        self.sidebar_animation = Some(SidebarAnimation {
            from, target: if visible { 1.0 } else { 0.0 }, started: now,
        });
        self.hovered_category = None;
        self.hovered_sidebar_add = false;
        if !visible { self.category_hits.clear(); self.sidebar_add_rect = None; self.sidebar_settings_rect = None; }
        true
    }

    pub fn sidebar_dirty_rect(&mut self, client: RECT) -> Option<RECT> {
        let animation = self.sidebar_animation?;
        if !animation.active(Instant::now()) { self.sidebar_animation = None; }
        // Include the final frame to restore the background after sliding out.
        Some(self.sidebar_paint_rect(client))
    }

    pub fn hide_sidebar(&mut self) {
        self.sidebar_visible = false;
        self.sidebar_animation = None;
        self.hovered_category = None;
        self.category_hits.clear();
        self.hovered_sidebar_add = false;
        self.sidebar_add_rect = None;
        self.sidebar_settings_rect = None;
        self.hovered_sidebar_settings = false;
    }

    pub fn reset_hover(&mut self) {
        self.hovered_item = None;
        self.hovered_category = None;
        self.hovered_sidebar_add = false;
        self.hovered_sidebar_settings = false;
        self.hover_animations.clear();
    }

    fn set_hovered_item(&mut self, item: Option<String>) {
        if item == self.hovered_item { return; }
        let now = Instant::now();
        for (id, target) in self.hovered_item.iter().map(|id| (id, 0.0))
            .chain(item.iter().map(|id| (id, 1.0))) {
            let from = self.hover_animations.get(id).map(|animation| animation.value(now)).unwrap_or(0.0);
            self.hover_animations.insert(id.clone(), HoverAnimation { from, target, started: now });
        }
        self.hovered_item = item;
    }

    pub fn interaction_animation_active(&self) -> bool {
        let now = Instant::now();
        self.group_transition_blocks_input()
            || self.sidebar_animation.is_some_and(|animation| animation.active(now))
            || self.hover_animations.values().any(|animation| animation.active(now))
            || self.card_motions.values().any(|animation| animation.needs_frame(now))
    }

    pub fn hover_dirty_rects(&mut self) -> Vec<RECT> {
        let now = Instant::now();
        let mut rects: Vec<RECT> = self.card_hits.iter().filter(|hit| self.hover_animations.contains_key(&hit.item_id))
            .map(|hit| hit.rect).collect();
        self.hover_animations.retain(|_, animation| animation.target > 0.0 || animation.active(now));
        let mut moving = false;
        for motion in self.card_motions.values_mut() { moving |= motion.take_redraw(now); }
        if moving {
            if let Some(rect) = self.canvas_rect() { rects.push(rect); }
        }
        // Keep the last frame scheduled until paint has restored the normal
        // renderer; the timer may wake after the transition has already expired.
        if let Some(rect) = self.group_transition_dirty_rect() { rects.push(rect); }
        rects
    }

    fn drag_pose(&self, id: &str) -> Option<CardPose> {
        let PointerGesture::Item { anchor, cursor, grab, origins, dragging: true, .. } = self.pointer.as_ref()? else {
            return None;
        };
        let origin = origins.get(id)?;
        let anchor_origin = origins.get(anchor)?;
        Some(CardPose {
            x: cursor.0 as f32 - grab.0 + origin.x - anchor_origin.x,
            y: (cursor.1 + self.scroll_offset) as f32 - grab.1 + origin.y - anchor_origin.y,
            lift: 1.0,
        })
    }

    fn sync_card_motions(&mut self, now: Instant) {
        let Some(grid) = self.grid else { return; };
        let placements = match self.pointer.as_ref() {
            Some(PointerGesture::Item { preview: Some(preview), .. }) => preview,
            _ => &self.placements,
        };
        let targets: Vec<_> = placements.iter().map(|entry| {
            (entry.item_id.clone(), grid.pose(entry.position), self.drag_pose(&entry.item_id))
        }).collect();
        let ids: HashSet<_> = targets.iter().map(|(id, _, _)| id.clone()).collect();
        self.card_motions.retain(|id, _| ids.contains(id));
        for (id, target, dragged) in targets {
            let motion = self.card_motions.entry(id).or_insert_with(|| CardMotion::resting(target, now));
            if let Some(pose) = dragged {
                motion.follow(pose, now);
            } else {
                let duration = if motion.target.lift > 0.0 { LAND_DURATION } else { REORDER_DURATION };
                motion.retarget(target, duration, now);
            }
        }
    }

    pub fn restore_positions(&mut self, library: &Library) {
        self.placements = desktop::arrange(&desktop::ordered_items(library, &self.current_category), self.columns());
        self.sync_card_motions(Instant::now());
    }

    pub fn reset_card_motions(&mut self) {
        self.cancel_group_transition();
        self.card_motions.clear();
    }

    pub fn mouse_leave(&mut self) -> bool {
        if let Some(dialog) = self.category_dialog.as_mut() {
            return dialog.hovered.take().is_some();
        }
        if let Some(dialog) = self.add_dialog.as_mut() {
            return dialog.hovered.take().is_some();
        }
        let sidebar_changed = self.set_sidebar_visible(false, Instant::now());
        self.set_hovered_item(None);
        sidebar_changed
    }

    fn update_sidebar_pointer(&mut self, x: i32, y: i32, now: Instant, dragging: bool) -> bool {
        let hotzone = self.px(if dragging { SIDEBAR_DRAG_HOTZONE } else { SIDEBAR_HOTZONE });
        let reveal_width = if self.sidebar_visible { self.px(self.sidebar_width) }
            else { (self.px(self.sidebar_width) + self.sidebar_offset(now)).max(hotzone) };
        let sidebar_visible = x >= 0 && y >= 0
            && x < reveal_width;
        let sidebar_changed = self.set_sidebar_visible(sidebar_visible, now);
        let hovered_category = self.sidebar_category_at(x, y, now)
            .map(|hit| hit.category_id.clone());
        let hovered_add = !dragging && self.sidebar_add_at_time(x, y, now);
        let hovered_settings = !dragging && self.sidebar_settings_at(x,y);
        let changed = sidebar_changed || hovered_category != self.hovered_category || hovered_add != self.hovered_sidebar_add
            || hovered_settings != self.hovered_sidebar_settings;
        self.hovered_category = hovered_category;
        self.hovered_sidebar_add = hovered_add;
        self.hovered_sidebar_settings = hovered_settings;
        changed
    }

    pub fn mouse_move(&mut self, x: i32, y: i32) -> bool {
        if self.modal_active() { return false; }
        let now = Instant::now();
        let changed = self.update_sidebar_pointer(x, y, now, false);
        let hovered_item = if !self.group_transition_blocks_input()
            && !self.sidebar_contains_at(x, y, now) && y >= self.grid_top && y < self.grid_bottom {
            self.card_hits.iter().rev().find(|hit| point_in_rect(x,y,hit.rect)).map(|hit| hit.item_id.clone())
        } else { None };
        self.set_hovered_item(hovered_item);
        changed
    }

    pub fn click(&mut self, x: i32, y: i32) -> bool {
        if self.modal_active() { return false; }
        let now = Instant::now();
        if self.sidebar_contains_at(x, y, now) {
            if let Some(category) = self.sidebar_category_at(x, y, now).cloned() {
                return self.select_category(&category.category_id);
            }
            return false;
        }
        if self.group_transition_blocks_input() { return false; }
        let selected = if y >= self.grid_top && y < self.grid_bottom {
            self.card_hits.iter().rev().find(|hit| point_in_rect(x,y,hit.rect)).map(|hit| hit.item_id.clone())
        } else { None };
        let changed = selected != self.selected_item || self.selected_items.len() > 1;
        self.selected_items.clear();
        if let Some(id) = selected.as_ref() { self.selected_items.insert(id.clone()); }
        self.selection_anchor = selected.clone();
        self.selected_item = selected;
        changed
    }

    pub fn pointer_down(&mut self, x: i32, y: i32, ctrl: bool, shift: bool) -> bool {
        if self.modal_active() { return false; }
        if self.pointer.is_some() { self.cancel_pointer(); }
        if self.sidebar_contains(x, y) { return self.click(x, y); }
        if self.group_transition_blocks_input() { return false; }
        let original_selection = self.selected_items.clone();
        if let Some(id) = self.item_at(x, y) {
            let collapse = !ctrl && !shift && self.selected_items.contains(&id);
            if shift {
                let start = self.selection_anchor.as_ref().and_then(|anchor| {
                    self.placements.iter().position(|entry| &entry.item_id == anchor)
                });
                let end = self.placements.iter().position(|entry| entry.item_id == id);
                if !ctrl { self.selected_items.clear(); }
                if let (Some(start), Some(end)) = (start, end) {
                    for entry in &self.placements[start.min(end)..=start.max(end)] {
                        self.selected_items.insert(entry.item_id.clone());
                    }
                } else { self.selected_items.insert(id.clone()); }
            } else if ctrl {
                if !self.selected_items.remove(&id) { self.selected_items.insert(id.clone()); }
                self.selection_anchor = Some(id.clone());
            } else if !collapse {
                self.selected_items.clear();
                self.selected_items.insert(id.clone());
                self.selection_anchor = Some(id.clone());
            }
            self.selected_item = if self.selected_items.contains(&id) { Some(id.clone()) }
                else { self.selected_items.iter().next().cloned() };
            if self.selected_items.contains(&id) {
                let now = Instant::now();
                let origins: HashMap<_, _> = self.placements.iter()
                    .filter(|entry| self.selected_items.contains(&entry.item_id))
                    .filter_map(|entry| self.grid.map(|grid| (entry.item_id.clone(),
                        self.card_motions.get(&entry.item_id).map(|motion| motion.value(now))
                            .unwrap_or_else(|| grid.pose(entry.position)))))
                    .collect();
                let anchor_pose = origins.get(&id).copied().unwrap_or_default();
                let target_cell = self.placements.iter().find(|entry| entry.item_id == id)
                    .map(|entry| entry.position);
                self.pointer = Some(PointerGesture::Item {
                    anchor: id, start: (x, y), cursor: (x, y), original_selection,
                    collapse, dragging: false, base: self.placements.clone(), preview: None,
                    grab: (x as f32 - anchor_pose.x, (y + self.scroll_offset) as f32 - anchor_pose.y),
                    origins, target_cell,
                });
            }
            self.reset_hover();
            return true;
        }
        let Some(grid) = self.grid else { return self.click(x, y); };
        if !point_in_rect(x, y, grid.viewport) { return false; }
        let base = if ctrl || shift { self.selected_items.clone() } else { HashSet::new() };
        self.selected_items = base.clone();
        self.selected_item = self.selected_items.iter().next().cloned();
        self.pointer = Some(PointerGesture::Marquee {
            start: (x, y + self.scroll_offset), cursor: (x, y), original_selection,
            base, toggle: ctrl, active: false,
        });
        self.reset_hover();
        true
    }

    pub fn pointer_active(&self) -> bool { self.pointer.is_some() }

    fn item_drag_cursor(&self) -> Option<(i32, i32)> {
        match self.pointer.as_ref()? {
            PointerGesture::Item { cursor, dragging: true, .. } => Some(*cursor),
            _ => None,
        }
    }

    fn sidebar_blocks_drop(&self, x: i32, y: i32) -> bool {
        self.sidebar_contains(x, y)
            || (self.sidebar_visible && x >= 0 && x < self.px(self.sidebar_width) && y >= 0)
    }

    pub fn pointer_move(&mut self, x: i32, y: i32) -> bool {
        let Some(mut pointer) = self.pointer.take() else { return false; };
        let threshold = self.px(4);
        if let Some(grid) = self.grid {
            match &mut pointer {
                PointerGesture::Item { anchor, start, cursor, base, preview, dragging,
                    grab, target_cell, .. } => {
                    *cursor = (x, y);
                    if (x - start.0).abs() >= threshold || (y - start.1).abs() >= threshold {
                        *dragging = true;
                    }
                    if *dragging {
                        self.update_sidebar_pointer(x, y, Instant::now(), true);
                        let pose = CardPose {
                            x: x as f32 - grab.0, y: (y + self.scroll_offset) as f32 - grab.1, lift: 1.0,
                        };
                        let next_cell = grid.drag_target(pose, *target_cell, self.px(8));
                        *preview = if point_in_rect(x, y, grid.viewport) && !self.sidebar_blocks_drop(x, y) {
                            if target_cell.as_ref() == Some(&next_cell) && preview.is_some() {
                                preview.take()
                            } else {
                                Some(desktop::move_items(base, &self.selected_items, anchor, next_cell, grid.columns))
                            }
                        } else { None };
                        *target_cell = Some(next_cell);
                    }
                }
                PointerGesture::Marquee { start, cursor, base, toggle, active, .. } => {
                    *cursor = (x.clamp(grid.viewport.left, grid.viewport.right),
                        y.clamp(grid.viewport.top, grid.viewport.bottom));
                    let end = (cursor.0, cursor.1 + self.scroll_offset);
                    if (end.0 - start.0).abs() >= threshold || (end.1 - start.1).abs() >= threshold {
                        *active = true;
                    }
                    if *active {
                        let selection = selection_rect(*start, end);
                        self.selected_items = base.clone();
                        for entry in &self.placements {
                            let card = grid.card(entry.position, 0);
                            if rect_intersects(selection, card) {
                                if !*toggle || !self.selected_items.remove(&entry.item_id) {
                                    self.selected_items.insert(entry.item_id.clone());
                                }
                            }
                        }
                        self.selected_item = self.placements.iter()
                            .find(|entry| self.selected_items.contains(&entry.item_id))
                            .map(|entry| entry.item_id.clone());
                    }
                }
            }
        }
        self.pointer = Some(pointer);
        self.sync_card_motions(Instant::now());
        true
    }

    pub fn pointer_up(&mut self, x: i32, y: i32) -> Option<PointerDrop> {
        self.pointer_move(x, y);
        let category = self.drop_category_at(x, y);
        let result = match self.pointer.take()? {
            PointerGesture::Item { anchor, collapse, dragging, base, preview, .. } => {
                if !dragging && collapse { self.select_item(&anchor); }
                if dragging {
                    if let Some(target) = category {
                        let item_ids = base.iter().filter(|entry| self.selected_items.contains(&entry.item_id))
                            .map(|entry| entry.item_id.clone()).collect();
                        self.placements = base;
                        Some(PointerDrop::Category { source: self.current_category.clone(), target, item_ids })
                    } else {
                        self.placements = preview.clone().unwrap_or_else(|| base.clone());
                        preview.filter(|preview| preview != &base).map(PointerDrop::Positions)
                    }
                } else { None }
            }
            PointerGesture::Marquee { .. } => {
                self.selection_anchor = self.selected_item.clone();
                None
            }
        };
        self.sync_card_motions(Instant::now());
        result
    }

    pub fn cancel_pointer(&mut self) -> bool {
        let Some(pointer) = self.pointer.take() else { return false; };
        self.selected_items = match pointer {
            PointerGesture::Item { original_selection, .. }
                | PointerGesture::Marquee { original_selection, .. } => original_selection,
        };
        self.selected_item = self.selected_items.iter().next().cloned();
        self.hovered_category = None;
        self.hovered_sidebar_add = false;
        self.sync_card_motions(Instant::now());
        true
    }

    pub fn pointer_scroll_tick(&mut self) -> bool {
        let Some(pointer) = self.pointer.as_ref() else { return false; };
        let (x, y) = pointer.cursor();
        let dragging = matches!(pointer, PointerGesture::Item { dragging: true, .. }
            | PointerGesture::Marquee { active: true, .. });
        let Some(grid) = self.grid else { return false; };
        if !dragging || self.sidebar_blocks_drop(x, y) || x < grid.viewport.left || x > grid.viewport.right { return false; }
        let edge = self.px(32);
        let step = self.px(18);
        let previous = self.scroll_offset;
        if y < grid.viewport.top + edge {
            self.scroll_offset = (self.scroll_offset - step).max(0);
        } else if y >= grid.viewport.bottom - edge {
            // Dragging may reach new empty rows beyond the current scroll range.
            let limit = desktop::MAX_GRID_ROW as i32 * grid.step_y;
            self.scroll_offset = (self.scroll_offset + step).min(limit);
            self.max_scroll = self.max_scroll.max(self.scroll_offset);
        }
        if previous == self.scroll_offset { return false; }
        self.pointer_move(x, y);
        true
    }

    pub fn columns(&self) -> u32 { self.grid.map(|grid| grid.columns).unwrap_or(1) }

    pub fn placements(&self) -> &[Placement] { &self.placements }

    pub fn canvas_rect(&self) -> Option<RECT> { self.grid.map(|grid| grid.viewport) }

    pub fn drop_position(&self, x: i32, y: i32) -> Option<GridPosition> {
        let grid = self.grid?;
        (point_in_rect(x, y, grid.viewport) && !self.sidebar_contains(x, y))
            .then(|| grid.position(x, y, self.scroll_offset))
    }

    pub fn select_all(&mut self) {
        if self.group_transition_blocks_input() { return; }
        self.selected_items = self.placements.iter().map(|entry| entry.item_id.clone()).collect();
        self.selected_item = self.placements.first().map(|entry| entry.item_id.clone());
        self.selection_anchor = self.selected_item.clone();
    }

    pub fn is_selected(&self, id: &str) -> bool { self.selected_items.contains(id) }

    pub fn selected_ids(&self) -> Vec<String> {
        self.placements.iter().filter(|entry| self.selected_items.contains(&entry.item_id))
            .map(|entry| entry.item_id.clone()).collect()
    }

    pub fn select_ids(&mut self, ids: &[String]) {
        self.selected_items = ids.iter().cloned().collect();
        self.selected_item = ids.first().cloned();
        self.selection_anchor = self.selected_item.clone();
    }

    pub fn item_at(&self, x: i32, y: i32) -> Option<String> {
        if self.group_transition_blocks_input() || self.sidebar_contains(x, y)
            || y < self.grid_top || y >= self.grid_bottom {
            return None;
        }
        self.card_hits
            .iter()
            .rev()
            .find(|hit| point_in_rect(x, y, hit.rect))
            .map(|hit| hit.item_id.clone())
    }

    /// Moves the single selection to the nearest card in `direction`.
    /// Left/right walk the current row and wrap to the nearest row that holds
    /// cards; up/down pick the nearest row and then the closest column. The
    /// selected card is scrolled back into view when it leaves the viewport.
    /// Returns true when the selection or the scroll offset changed.
    pub fn move_selection(&mut self, direction: SelectionMove) -> bool {
        if self.modal_active() || self.pointer.is_some() || self.group_transition_blocks_input() {
            return false;
        }
        let Some(grid) = self.grid else { return false; };
        if self.placements.is_empty() { return false; }
        let current = self.selected_item.as_deref()
            .and_then(|id| self.placements.iter().position(|entry| entry.item_id == id))
            .or_else(|| if self.selected_items.is_empty() { None } else {
                self.placements.iter().position(|entry| self.selected_items.contains(&entry.item_id))
            });
        let index = match current {
            Some(index) => match next_selection(&self.placements, self.placements[index].position, direction) {
                Some(next) => next,
                None => return false,
            },
            None => {
                // Nothing is selected: pick the first card currently on screen
                // so a scrolled view does not jump back to the top row.
                let viewport_height = (grid.viewport.bottom - grid.viewport.top).max(1);
                let scroll = self.scroll_offset;
                self.placements.iter().position(|entry| {
                    let top = entry.position.row as i32 * grid.step_y;
                    top + grid.card_height > scroll && top < scroll + viewport_height
                }).unwrap_or(0)
            }
        };
        let position = self.placements[index].position;
        let item_id = self.placements[index].item_id.clone();
        self.selected_items.clear();
        self.selected_items.insert(item_id.clone());
        self.selection_anchor = Some(item_id.clone());
        self.selected_item = Some(item_id);
        self.scroll_selection_into_view(grid, position);
        true
    }

    fn scroll_selection_into_view(&mut self, grid: GridGeometry, position: GridPosition) -> bool {
        let top = position.row as i32 * grid.step_y;
        let bottom = top + grid.card_height;
        let viewport_height = (grid.viewport.bottom - grid.viewport.top).max(1);
        let mut next = self.scroll_offset;
        if top < next {
            next = top;
        } else if bottom > next + viewport_height {
            next = bottom - viewport_height;
        }
        next = next.clamp(0, self.max_scroll);
        if next == self.scroll_offset { return false; }
        self.scroll_offset = next;
        true
    }

    pub fn select_item(&mut self, item_id: &str) {
        self.selected_items.clear();
        self.selected_items.insert(item_id.to_string());
        self.selection_anchor = Some(item_id.to_string());
        self.selected_item = Some(item_id.to_string());
    }

    pub fn remove_item(&mut self, item_id: &str) {
        self.card_motions.remove(item_id);
        self.selected_items.remove(item_id);
        self.placements.retain(|entry| entry.item_id != item_id);
        if self.selection_anchor.as_deref() == Some(item_id) { self.selection_anchor = None; }
        self.hover_animations.remove(item_id);
        self.card_hits.retain(|hit| hit.item_id != item_id);
        if self.selected_item.as_deref() == Some(item_id) {
            self.selected_item = self.selected_items.iter().next().cloned();
        }
        if self.hovered_item.as_deref() == Some(item_id) {
            self.hovered_item = None;
        }
    }

    pub fn double_click(&self, x: i32, y: i32) -> Option<String> {
        self.item_at(x, y)
    }

    pub fn wheel(&mut self, delta: i32) -> bool {
        if self.max_scroll <= 0 || delta == 0 { return false; }
        let steps = delta / 120;
        let next = (self.scroll_offset - steps * self.px(72)).clamp(0, self.max_scroll);
        if next == self.scroll_offset { false } else {
            self.cancel_group_transition();
            self.reset_hover();
            self.scroll_offset = next;
            if let Some(pointer) = self.pointer.as_ref() {
                let (x, y) = pointer.cursor();
                self.pointer_move(x, y);
            }
            true
        }
    }

    /// The icon area has no scrollbar and most groups fit on one screen, so a
    /// wheel step walks the group rail instead (wrapping at both ends). Groups
    /// that still overflow keep scrolling first; `wheel` reports that case.
    pub fn wheel_category(&mut self, delta: i32, library: &Library) -> bool {
        let steps = delta / 120;
        if steps == 0 || library.categories.len() < 2 { return false; }
        let Some(index) = library.categories.iter()
            .position(|category| category.id == self.current_category) else { return false; };
        let count = library.categories.len() as i64;
        let next = (index as i64 - steps as i64).rem_euclid(count) as usize;
        let id = library.categories[next].id.clone();
        if !self.select_category(&id) { return false; }
        self.set_group_transition_direction(if steps > 0 { -1 } else { 1 });
        self.reveal_category(&id, library);
        true
    }

    pub fn clock_minute_changed(&self) -> bool {
        let current = Local::now().format("%H%M").to_string().parse().unwrap_or(0);
        current != self.last_clock_minute
    }

    pub fn selected_item(&self) -> Option<&str> { self.selected_item.as_deref() }
}

impl Drop for LauncherUi {
    fn drop(&mut self) {
        self.cancel_group_transition();
        self.shell_icons.clear();
        self.icon_layers.clear();
        self.name_labels.clear();
        unsafe {
            if !self.background_image.is_null() { GdipDisposeImage(self.background_image); self.background_image = null_mut(); }
            if self.gdiplus_token != 0 { GdiplusShutdown(self.gdiplus_token); self.gdiplus_token = 0; }
        }
    }
}

fn paint_dialog_field(graphics: *mut GpGraphics, rect: RECT, hovered: bool, dpi: u32) {
    let scale = dpi as f32 / 96.0;
    fill_round_rect(
        graphics,
        rect.left,
        rect.top,
        rect.right,
        rect.bottom,
        scale_px(8, dpi),
        argb(248, 250, 252, 255),
    );
    stroke_round_rect(
        graphics,
        rect.left,
        rect.top,
        rect.right,
        rect.bottom,
        scale_px(8, dpi),
        if hovered { argb(191, 219, 254, 255) } else { argb(226, 232, 240, 255) },
        scale,
    );
}

fn paint_dialog_action(
    graphics: *mut GpGraphics,
    face: &[u16],
    rect: RECT,
    label: &str,
    primary: bool,
    hovered: bool,
    dpi: u32,
) {
    let radius = scale_px(8, dpi);
    let background = if primary {
        if hovered { argb(224, 231, 255, 255) } else { argb(238, 242, 255, 255) }
    } else if hovered {
        argb(241, 245, 249, 255)
    } else {
        argb(248, 250, 252, 255)
    };
    fill_round_rect(graphics, rect.left, rect.top, rect.right, rect.bottom, radius, background);
    stroke_round_rect(
        graphics,
        rect.left,
        rect.top,
        rect.right,
        rect.bottom,
        radius,
        if primary { argb(199, 210, 254, 255) } else { argb(226, 232, 240, 255) },
        dpi as f32 / 96.0,
    );
    draw_text_cached(
        graphics,
        face,
        scale_px(13, dpi),
        true,
        label,
        RectF {
            X: rect.left as f32,
            Y: rect.top as f32,
            Width: (rect.right - rect.left) as f32,
            Height: (rect.bottom - rect.top) as f32,
        },
        if primary { argb(67, 56, 202, 255) } else { argb(71, 85, 105, 255) },
        StringAlignmentCenter,
        StringAlignmentCenter,
        false,
    );
}

fn paint_dialog_button(
    graphics: *mut GpGraphics,
    face: &[u16],
    rect: RECT,
    label: &str,
    primary: bool,
    hovered: bool,
    dpi: u32,
) {
    let radius = scale_px(9, dpi);
    if primary {
        fill_round_rect(
            graphics,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            radius,
            if hovered { argb(79, 70, 229, 255) } else { argb(99, 102, 241, 255) },
        );
    } else {
        fill_round_rect(
            graphics,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            radius,
            if hovered { argb(248, 250, 252, 255) } else { argb(255, 255, 255, 255) },
        );
        stroke_round_rect(
            graphics,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            radius,
            argb(203, 213, 225, 255),
            dpi as f32 / 96.0,
        );
    }
    draw_text_cached(
        graphics,
        face,
        scale_px(13, dpi),
        true,
        label,
        RectF {
            X: rect.left as f32,
            Y: rect.top as f32,
            Width: (rect.right - rect.left) as f32,
            Height: (rect.bottom - rect.top) as f32,
        },
        if primary { argb(255, 255, 255, 255) } else { argb(51, 65, 85, 255) },
        StringAlignmentCenter,
        StringAlignmentCenter,
        false,
    );
}

fn visible_items<'a>(library: &'a Library, category: &str) -> Vec<&'a Item> {
    desktop::ordered_items(library, category)
}

fn background_path(app_data: &AppData) -> Option<PathBuf> {
    let value = app_data.settings.theme.background_image.as_deref()?;
    let path = Path::new(value);
    let resolved = if path.is_absolute() { path.to_path_buf() } else { app_data.paths.assets_dir.join(path) };
    resolved.is_file().then_some(resolved)
}

fn cover_source(source_w: u32, source_h: u32, target_w: i32, target_h: i32) -> (i32, i32, i32, i32) {
    let scale = (target_w as f32 / source_w as f32).max(target_h as f32 / source_h as f32);
    let source_width = (target_w as f32 / scale).round().max(1.0) as u32;
    let source_height = (target_h as f32 / scale).round().max(1.0) as u32;
    (
        source_w.saturating_sub(source_width) as i32 / 2,
        source_h.saturating_sub(source_height) as i32 / 2,
        source_width as i32,
        source_height as i32,
    )
}
pub(crate) fn fill_gradient(graphics: *mut GpGraphics, rect: RECT, color1: u32, color2: u32, mode: i32) {
    let mut brush = null_mut();
    let gp_rect = GpRect { X: rect.left, Y: rect.top, Width: rect.right-rect.left, Height: rect.bottom-rect.top };
    if unsafe { GdipCreateLineBrushFromRectI(&gp_rect, color1, color2, mode, WrapModeClamp, &mut brush) } != 0 || brush.is_null() { return; }
    unsafe {
        GdipFillRectangleI(graphics, brush as *mut GpBrush, rect.left, rect.top, rect.right-rect.left, rect.bottom-rect.top);
        GdipDeleteBrush(brush as *mut GpBrush);
    }
}

fn fill_gradient_path(graphics: *mut GpGraphics, path: *mut GpPath, rect: RECT, color1: u32, color2: u32, mode: i32) {
    let mut brush = null_mut();
    let gp_rect = GpRect { X: rect.left, Y: rect.top, Width: rect.right-rect.left, Height: rect.bottom-rect.top };
    if unsafe { GdipCreateLineBrushFromRectI(&gp_rect, color1, color2, mode, WrapModeClamp, &mut brush) } != 0 || brush.is_null() { return; }
    unsafe {
        GdipFillPath(graphics, brush as *mut GpBrush, path);
        GdipDeleteBrush(brush as *mut GpBrush);
    }
}

pub(crate) fn fill_rect(graphics: *mut GpGraphics, left: i32, top: i32, right: i32, bottom: i32, color: u32) {
    unsafe {
        let brush = solid_brush(color);
        if brush.is_null() { return; }
        GdipFillRectangleI(graphics, brush as *mut GpBrush, left, top, right-left, bottom-top);
        GdipDeleteBrush(brush as *mut GpBrush);
    }
}

fn draw_shell_icon(graphics: *mut GpGraphics, icon: ShellIcon, tile: RECT, scale_percent: i32) {
    draw_shell_icon_opacity(graphics,icon,tile,scale_percent,&ImageOpacity(null_mut()));
}

fn color_opacity(color: u32, opacity: f64) -> u32 {
    (color & 0x00ffffff) | ((((color >> 24) as f64 * opacity.clamp(0.0,1.0)).round() as u32) << 24)
}

fn shell_icon_rect(icon: ShellIcon, tile: RECT, scale_percent: i32) -> RECT {
    let tile_width = (tile.right - tile.left).max(1);
    let tile_height = (tile.bottom - tile.top).max(1);
    let available = (tile_width.min(tile_height) as f32 * scale_percent.clamp(20, 100) as f32 / 100.0)
        .round() as i32;
    let available = available.clamp(1, tile_width.min(tile_height));
    let ratio = available as f32 / icon.width.max(icon.height).max(1) as f32;
    let width = (icon.width as f32 * ratio).round().max(1.0) as i32;
    let height = (icon.height as f32 * ratio).round().max(1.0) as i32;
    let left = tile.left + (tile_width - width) / 2;
    let top = tile.top + (tile_height - height) / 2;
    RECT { left, top, right: left + width, bottom: top + height }
}

fn draw_shell_icon_opacity(graphics: *mut GpGraphics, icon: ShellIcon, tile: RECT, scale_percent: i32, opacity: &ImageOpacity) {
    if icon.image.is_null() || icon.width <= 0 || icon.height <= 0 {
        return;
    }
    let dest = shell_icon_rect(icon, tile, scale_percent);
    let width = dest.right - dest.left;
    let height = dest.bottom - dest.top;
    unsafe {
        if opacity.0.is_null() { GdipDrawImageRectI(graphics, icon.image, dest.left, dest.top, width, height); }
        else { GdipDrawImageRectRectI(graphics,icon.image,dest.left,dest.top,width,height,0,0,icon.width,icon.height,
            UnitPixel,opacity.0 as _,0,null_mut()); }
    }
}

pub(crate) fn fill_round_rect(graphics: *mut GpGraphics, left: i32, top: i32, right: i32, bottom: i32, radius: i32, color: u32) {
    unsafe {
        let path = rounded_rect_path(left, top, right, bottom, radius);
        if path.is_null() { return; }
        let brush = solid_brush(color);
        if !brush.is_null() {
            GdipFillPath(graphics, brush as *mut GpBrush, path);
            GdipDeleteBrush(brush as *mut GpBrush);
        }
        GdipDeletePath(path);
    }
}

pub(crate) fn stroke_round_rect(graphics: *mut GpGraphics, left: i32, top: i32, right: i32, bottom: i32, radius: i32, color: u32, width: f32) {
    unsafe {
        let path = rounded_rect_path(left, top, right, bottom, radius);
        if path.is_null() { return; }
        let mut pen: *mut GpPen = null_mut();
        if GdipCreatePen1(color, width, UnitPixel, &mut pen) == 0 && !pen.is_null() {
            GdipDrawPath(graphics, pen, path);
            GdipDeletePen(pen);
        }
        GdipDeletePath(path);
    }
}

pub(crate) fn draw_line(graphics: *mut GpGraphics, x1: i32, y1: i32, x2: i32, y2: i32, color: u32, width: f32) {
    unsafe {
        let mut pen: *mut GpPen = null_mut();
        if GdipCreatePen1(color, width, UnitPixel, &mut pen) != 0 || pen.is_null() { return; }
        GdipDrawLine(graphics, pen, x1 as f32, y1 as f32, x2 as f32, y2 as f32);
        GdipDeletePen(pen);
    }
}

pub(crate) fn rounded_rect_path(left: i32, top: i32, right: i32, bottom: i32, radius: i32) -> *mut GpPath {
    unsafe {
        let width = (right - left).max(1);
        let height = (bottom - top).max(1);
        let radius = radius.clamp(0, width.min(height)/2).max(0);
        let mut path: *mut GpPath = null_mut();
        if GdipCreatePath(FillModeWinding, &mut path) != 0 || path.is_null() { return null_mut(); }
        if radius == 0 {
            GdipAddPathRectangleI(path, left, top, width, height);
            return path;
        }
        let d = (radius * 2) as f32;
        let left = left as f32;
        let top = top as f32;
        let right = right as f32;
        let bottom = bottom as f32;
        GdipAddPathArc(path, left, top, d, d, 180.0, 90.0);
        GdipAddPathArc(path, right - d, top, d, d, 270.0, 90.0);
        GdipAddPathArc(path, right - d, bottom - d, d, d, 0.0, 90.0);
        GdipAddPathArc(path, left, bottom - d, d, d, 90.0, 90.0);
        GdipClosePathFigure(path);
        path
    }
}
fn solid_brush(color: u32) -> *mut GpSolidFill {
    let mut brush: *mut GpSolidFill = null_mut();
    if unsafe { GdipCreateSolidFill(color, &mut brush) } == 0 { brush } else { null_mut() }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_text_cached(graphics: *mut GpGraphics, face_wide: &[u16], size: i32, bold: bool, text: &str,
    rect: RectF, color: u32, align: i32, line_align: i32, ellipsis: bool) {
    unsafe {
        draw_text_face(graphics, face_wide, size, bold, text, rect, color, align, line_align, ellipsis);
    }
}

thread_local! {
    // GDI keeps the font hinting that GDI+ drops, so opaque text is drawn with
    // DrawTextW and only translucent or transformed text stays on GDI+.
    static TEXT_FONTS: RefCell<HashMap<(Vec<u16>, i32, bool), HFONT>> = RefCell::new(HashMap::new());
    static TEXT_CLIP: Cell<Option<RECT>> = Cell::new(None);
}

/// GDI text is clipped by hand because GDI+ clip state is not guaranteed to
/// reach the device context. Nested regions intersect with the outer one.
pub(crate) fn push_text_clip(clip: RECT) -> Option<RECT> {
    let saved = TEXT_CLIP.with(|cell| cell.get());
    let next = match saved {
        Some(current) => intersect_rect(current, clip)
            .unwrap_or(RECT { left: 0, top: 0, right: 0, bottom: 0 }),
        None => clip,
    };
    TEXT_CLIP.with(|cell| cell.set(Some(next)));
    saved
}

pub(crate) fn pop_text_clip(saved: Option<RECT>) {
    TEXT_CLIP.with(|cell| cell.set(saved));
}

fn text_font(face: &[u16], size: i32, bold: bool) -> HFONT {
    TEXT_FONTS.with(|fonts| {
        let key = (face.to_vec(), size, bold);
        if let Some(font) = fonts.borrow().get(&key).copied() { return font; }
        let weight = if bold { 700 } else { 400 };
        let font = unsafe {
            CreateFontW(-size.max(1), 0, 0, 0, weight, 0, 0, 0,
                DEFAULT_CHARSET as u32, OUT_TT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32, (DEFAULT_PITCH as u32) | (FF_DONTCARE as u32), face.as_ptr())
        };
        fonts.borrow_mut().insert(key, font);
        font
    })
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_text_gdi(graphics: *mut GpGraphics, face: &[u16], size: i32, bold: bool, text: &str,
    rect: RectF, color: u32, align: i32, line_align: i32, ellipsis: bool) -> bool {
    let font = text_font(face, size, bold);
    if font.is_null() { return false; }
    let mut hdc: HDC = null_mut();
    if GdipGetDC(graphics, &mut hdc) != 0 || hdc.is_null() { return false; }
    let clip = TEXT_CLIP.with(|cell| cell.get());
    let saved_region = CreateRectRgn(0, 0, 0, 0);
    let had_region = !saved_region.is_null() && GetClipRgn(hdc, saved_region) == 1;
    let previous = SelectObject(hdc, font as HGDIOBJ);
    SetBkMode(hdc, windows_sys::Win32::Graphics::Gdi::TRANSPARENT as i32);
    SetTextColor(hdc, ((color & 0xff) << 16) | (color & 0xff00) | ((color >> 16) & 0xff));
    let mut area = RECT { left: rect.X.round() as i32, top: rect.Y.round() as i32,
        right: (rect.X + rect.Width).round() as i32, bottom: (rect.Y + rect.Height).round() as i32 };
    if let Some(clip) = clip {
        IntersectClipRect(hdc, clip.left, clip.top, clip.right, clip.bottom);
    }
    let mut flags: u32 = DT_SINGLELINE | DT_NOPREFIX;
    if align == StringAlignmentCenter { flags |= DT_CENTER; }
    else if align == StringAlignmentFar { flags |= DT_RIGHT; }
    if line_align == StringAlignmentCenter { flags |= DT_VCENTER; }
    else if line_align == StringAlignmentFar { flags |= DT_BOTTOM; }
    if ellipsis { flags |= DT_END_ELLIPSIS; }
    let buffer: Vec<u16> = text.encode_utf16().collect();
    DrawTextW(hdc, buffer.as_ptr(), buffer.len() as i32, &mut area, flags);
    // Hand the device context back exactly as GDI+ left it.
    if had_region { SelectClipRgn(hdc, saved_region); }
    else { SelectClipRgn(hdc, null_mut()); }
    if !saved_region.is_null() { DeleteObject(saved_region as HGDIOBJ); }
    SelectObject(hdc, previous);
    GdipReleaseDC(graphics, hdc);
    true
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_text_face(graphics: *mut GpGraphics, face_wide: &[u16], size: i32, bold: bool, text: &str,
    rect: RectF, color: u32, align: i32, line_align: i32, ellipsis: bool) {
    if color >> 24 == 255 && !group_transition::capturing()
        && draw_text_gdi(graphics, face_wide, size, bold, text, rect, color, align, line_align, ellipsis) {
        return;
    }
    draw_text_plus(graphics, face_wide, size, bold, text, rect, color, align, line_align, ellipsis);
}

/// GDI+ fallback for translucent text and for text drawn inside a world
/// transform, where native GDI output cannot follow.
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn draw_text_plus(graphics: *mut GpGraphics, face_wide: &[u16], size: i32, bold: bool, text: &str,
    rect: RectF, color: u32, align: i32, line_align: i32, ellipsis: bool) {
    GdipSetTextRenderingHint(graphics, TextRenderingHintAntiAliasGridFit);
    let mut family: *mut GpFontFamily = null_mut();
    if GdipCreateFontFamilyFromName(face_wide.as_ptr(), null_mut(), &mut family) != 0 || family.is_null() { return; }
    let mut font: *mut GpFont = null_mut();
    let style = if bold { FontStyleBold } else { FontStyleRegular };
    if GdipCreateFont(family, size.max(1) as f32, style, UnitPixel, &mut font) != 0 || font.is_null() {
        GdipDeleteFontFamily(family); return;
    }
    let mut format: *mut GpStringFormat = null_mut();
    if GdipCreateStringFormat(0, 0, &mut format) != 0 || format.is_null() {
        GdipDeleteFont(font); GdipDeleteFontFamily(family); return;
    }
    GdipSetStringFormatAlign(format, align);
    GdipSetStringFormatLineAlign(format, line_align);
    GdipSetStringFormatFlags(format, StringFormatFlagsNoWrap);
    if ellipsis { GdipSetStringFormatTrimming(format, StringTrimmingEllipsisCharacter); }
    let brush = solid_brush(color);
    if !brush.is_null() {
        let buffer: Vec<u16> = text.encode_utf16().collect();
        GdipDrawString(graphics, buffer.as_ptr(), buffer.len() as i32, font, &rect, format, brush as *const GpBrush);
        GdipDeleteBrush(brush as *mut GpBrush);
    }
    GdipDeleteStringFormat(format);
    GdipDeleteFont(font);
    GdipDeleteFontFamily(family);
}

/// Draws a single line of text with its *ink* (visible glyph bounds) vertically
/// centred in `rect`. GDI+'s StringAlignmentCenter centres the font's line box
/// (ascent + descent + line gap), which is the same for every glyph, so Latin
/// lower-case letters (x-height only), capitals and CJK squares end up on
/// different visual centres. Measuring the real ink box removes that bias so
/// names of any script line up on the same axis as their icons.
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn draw_text_ink_center(
    graphics: *mut GpGraphics, face_wide: &[u16], size: i32, bold: bool, text: &str,
    rect: RectF, color: u32, ellipsis: bool) {
    GdipSetTextRenderingHint(graphics, TextRenderingHintAntiAliasGridFit);
    let mut family: *mut GpFontFamily = null_mut();
    if GdipCreateFontFamilyFromName(face_wide.as_ptr(), null_mut(), &mut family) != 0 || family.is_null() { return; }
    let mut font: *mut GpFont = null_mut();
    let style = if bold { FontStyleBold } else { FontStyleRegular };
    if GdipCreateFont(family, size.max(1) as f32, style, UnitPixel, &mut font) != 0 || font.is_null() {
        GdipDeleteFontFamily(family); return;
    }
    let mut format: *mut GpStringFormat = null_mut();
    if GdipCreateStringFormat(0, 0, &mut format) != 0 || format.is_null() {
        GdipDeleteFont(font); GdipDeleteFontFamily(family); return;
    }
    // Top-aligned layout: the measured ink rect then reports its offset from
    // the text's top, which we use to nudge the ink centre onto rect's centre.
    GdipSetStringFormatAlign(format, StringAlignmentNear);
    GdipSetStringFormatLineAlign(format, StringAlignmentNear);
    GdipSetStringFormatFlags(format, StringFormatFlagsNoWrap | StringFormatFlagsMeasureTrailingSpaces);
    if ellipsis { GdipSetStringFormatTrimming(format, StringTrimmingEllipsisCharacter); }

    let buffer: Vec<u16> = text.encode_utf16().collect();
    let mut ink: RectF = std::mem::zeroed();
    let measured = GdipMeasureString(
        graphics, buffer.as_ptr(), buffer.len() as i32, font, &rect, format,
        &mut ink, null_mut(), null_mut(),
    ) == 0 && ink.Height > 0.0;
    let dy = if measured {
        let rect_center = rect.Y + rect.Height / 2.0;
        rect_center - (ink.Y + ink.Height / 2.0)
    } else {
        0.0
    };
    let layout = RectF { Y: rect.Y + dy, ..rect };
    let brush = solid_brush(color);
    if !brush.is_null() {
        GdipDrawString(graphics, buffer.as_ptr(), buffer.len() as i32, font, &layout, format, brush as *const GpBrush);
        GdipDeleteBrush(brush as *mut GpBrush);
    }
    GdipDeleteStringFormat(format);
    GdipDeleteFont(font);
    GdipDeleteFontFamily(family);
}
fn draw_globe_choice_icon(graphics: *mut GpGraphics, rect: RECT, color: u32, dpi: u32) {
    let inset = scale_px(6, dpi);
    let left = rect.left + inset;
    let top = rect.top + inset;
    let right = rect.right - inset;
    let bottom = rect.bottom - inset;
    if right <= left || bottom <= top {
        return;
    }
    let center_x = (left + right) / 2;
    let center_y = (top + bottom) / 2;
    let width = 1.8 * dpi as f32 / 96.0;
    let radius = (right - left).min(bottom - top) / 2;
    let band_inset = ((right - left) as f32 * 0.16).round() as i32;
    let upper_y = top + (bottom - top) / 4;
    let lower_y = top + (bottom - top) * 3 / 4;
    stroke_round_rect(graphics, left, top, right, bottom, radius, color, width);
    draw_line(graphics, center_x, top, center_x, bottom, color, width);
    draw_line(graphics, left, center_y, right, center_y, color, width);
    draw_line(graphics, left + band_inset, upper_y, right - band_inset, upper_y, color, width);
    draw_line(graphics, left + band_inset, lower_y, right - band_inset, lower_y, color, width);
}
#[derive(Clone, Copy)]
enum SettingsGlyph { Gear, Appearance, Clock, Icons, Data }

fn draw_settings_icon(graphics: *mut GpGraphics, glyph: SettingsGlyph, rect: RECT, color: u32, dpi: u32) {
    let size = (rect.right-rect.left).min(rect.bottom-rect.top).max(1);
    let left = (rect.left+rect.right-size)/2;
    let top = (rect.top+rect.bottom-size)/2;
    let x = |value: i32| left+value*size/24;
    let y = |value: i32| top+value*size/24;
    let stroke = (1.6*dpi as f32/96.0).max(1.0);
    let line = |x1,y1,x2,y2| draw_line(graphics,x(x1),y(y1),x(x2),y(y2),color,stroke);
    let outline = |l,t,r,b,radius| stroke_round_rect(graphics,x(l),y(t),x(r),y(b),radius*size/24,color,stroke);
    match glyph {
        SettingsGlyph::Gear => {
            let point = |index: usize| {
                let angle = (index as f32-0.5)*std::f32::consts::TAU/32.0;
                let radius = if index%4 == 0 || index%4 == 3 { 8.0 } else { 10.5 };
                (left+((12.0+angle.cos()*radius)*size as f32/24.0).round() as i32,
                    top+((12.0+angle.sin()*radius)*size as f32/24.0).round() as i32)
            };
            for index in 0..32 {
                let (x1,y1) = point(index); let (x2,y2) = point((index+1)%32);
                draw_line(graphics,x1,y1,x2,y2,color,stroke);
            }
            outline(8,8,16,16,4);
        }
        SettingsGlyph::Appearance => {
            outline(7,7,17,17,5);
            for (x1,y1,x2,y2) in [(12,1,12,4),(12,20,12,23),(1,12,4,12),(20,12,23,12),
                (4,4,6,6),(18,18,20,20),(4,20,6,18),(18,6,20,4)] { line(x1,y1,x2,y2); }
        }
        SettingsGlyph::Clock => {
            outline(2,2,22,22,10); line(12,6,12,12); line(12,12,17,15);
        }
        SettingsGlyph::Icons => {
            for (l,t) in [(3,3),(14,3),(3,14),(14,14)] { outline(l,t,l+7,t+7,1); }
        }
        SettingsGlyph::Data => {
            for t in [3,10,17] { outline(3,t,21,t+5,1); line(6,t+2,7,t+2); }
        }
    }
}

fn draw_category_icon(
    graphics: *mut GpGraphics,
    kind: &str,
    rect: RECT,
    color: u32,
    selected: bool,
    dpi: u32,
    size: i32,
) {
    let scale = dpi as f32 / 96.0;
    // Glyph geometry is authored in a 30 px box anchored at `rect.top`.
    let factor = size as f32 / 30.0;
    let p = |value: i32| (value as f32 * factor).round() as i32;
    let center_x = (rect.left + rect.right) / 2;
    let top = rect.top;
    let width = if selected { 2.5 * scale } else { 2.0 * scale };
    let left = center_x - p(15);
    let right = center_x + p(15);
    match kind {
        "folder" => {
            draw_line(graphics, left, top+p(7), left+p(12), top+p(7), color, width);
            draw_line(graphics, left+p(12), top+p(7), left+p(16), top+p(12), color, width);
            draw_line(graphics, left+p(16), top+p(12), right, top+p(12), color, width);
            draw_line(graphics, right, top+p(12), right, top+p(28), color, width);
            draw_line(graphics, right, top+p(28), left, top+p(28), color, width);
            draw_line(graphics, left, top+p(28), left, top+p(7), color, width);
        }
        "briefcase" => {
            stroke_round_rect(graphics, left, top+p(9), right, top+p(29), p(3), color, width);
            stroke_round_rect(graphics, center_x-p(7), top+p(3), center_x+p(7), top+p(10), p(2), color, width);
            draw_line(graphics, left, top+p(18), right, top+p(18), color, width);
            draw_line(graphics, center_x, top+p(16), center_x, top+p(21), color, width);
        }
        "code" => {
            draw_line(graphics, left+p(8), top+p(7), left, top+p(16), color, width);
            draw_line(graphics, left, top+p(16), left+p(8), top+p(25), color, width);
            draw_line(graphics, right-p(8), top+p(7), right, top+p(16), color, width);
            draw_line(graphics, right, top+p(16), right-p(8), top+p(25), color, width);
            draw_line(graphics, center_x+p(3), top+p(4), center_x-p(3), top+p(28), color, width);
        }
        "star" => {
            let points = [(0,1),(4,11),(15,12),(7,19),(9,30),(0,24),(-9,30),(-7,19),(-15,12),(-4,11)];
            for index in 0..points.len() {
                let (x1,y1) = points[index]; let (x2,y2) = points[(index+1)%points.len()];
                draw_line(graphics, center_x+p(x1), top+p(y1), center_x+p(x2), top+p(y2), color, width);
            }
        }
        "heart" => {
            let points = [(0,29),(-14,15),(-14,8),(-9,4),(-4,4),(0,9),(4,4),(9,4),(14,8),(14,15)];
            for index in 0..points.len() {
                let (x1,y1) = points[index]; let (x2,y2) = points[(index+1)%points.len()];
                draw_line(graphics, center_x+p(x1), top+p(y1), center_x+p(x2), top+p(y2), color, width);
            }
        }
        "music" => {
            draw_line(graphics, center_x-p(5), top+p(24), center_x-p(5), top+p(6), color, width);
            draw_line(graphics, center_x-p(5), top+p(6), right-p(2), top+p(2), color, width);
            draw_line(graphics, right-p(2), top+p(2), right-p(2), top+p(23), color, width);
            stroke_round_rect(graphics, left, top+p(22), center_x-p(5), top+p(29), p(3), color, width);
            stroke_round_rect(graphics, center_x+p(3), top+p(21), right-p(2), top+p(28), p(3), color, width);
        }
        "gamepad" => {
            stroke_round_rect(graphics, left, top+p(8), right, top+p(27), p(7), color, width);
            draw_line(graphics, left+p(5), top+p(17), center_x-p(2), top+p(17), color, width);
            draw_line(graphics, left+p(9), top+p(13), left+p(9), top+p(21), color, width);
            draw_line(graphics, right-p(8), top+p(14), right-p(6), top+p(14), color, width*1.5);
            draw_line(graphics, right-p(5), top+p(20), right-p(3), top+p(20), color, width*1.5);
        }
        "book" => {
            stroke_round_rect(graphics, left+p(2), top+p(3), right-p(2), top+p(29), p(2), color, width);
            draw_line(graphics, center_x-p(6), top+p(3), center_x-p(6), top+p(29), color, width);
            draw_line(graphics, center_x-p(1), top+p(10), right-p(7), top+p(10), color, width);
            draw_line(graphics, center_x-p(1), top+p(16), right-p(7), top+p(16), color, width);
        }
        "tools" => {
            draw_line(graphics, left+p(3), top+p(29), right-p(5), top+p(7), color, width*2.0);
            draw_line(graphics, left+p(4), top+p(5), right-p(3), top+p(28), color, width*2.0);
            draw_line(graphics, right-p(11), top+p(3), right-p(5), top+p(9), color, width*2.0);
            draw_line(graphics, left+p(1), top+p(9), left+p(8), top+p(2), color, width);
        }
        "home" => {
            draw_line(graphics, left+p(2), top+p(14), center_x, top+p(3), color, width);
            draw_line(graphics, center_x, top+p(3), right-p(2), top+p(14), color, width);
            draw_line(graphics, left+p(5), top+p(13), left+p(5), top+p(27), color, width);
            draw_line(graphics, right-p(5), top+p(13), right-p(5), top+p(27), color, width);
            draw_line(graphics, left+p(5), top+p(27), right-p(5), top+p(27), color, width);
            draw_line(graphics, center_x-p(3), top+p(27), center_x-p(3), top+p(18), color, width);
            draw_line(graphics, center_x-p(3), top+p(18), center_x+p(4), top+p(18), color, width);
            draw_line(graphics, center_x+p(4), top+p(18), center_x+p(4), top+p(27), color, width);
        }
        "globe" => {
            stroke_round_rect(graphics, left+p(2), top+p(2), right-p(2), top+p(28), p(13), color, width);
            draw_line(graphics, left+p(2), top+p(15), right-p(2), top+p(15), color, width);
            draw_line(graphics, center_x, top+p(2), center_x, top+p(28), color, width);
            draw_line(graphics, left+p(8), top+p(8), right-p(8), top+p(8), color, width);
            draw_line(graphics, left+p(8), top+p(22), right-p(8), top+p(22), color, width);
        }
        _ => {
            // Same three layers as the Python SVG: a closed top diamond and
            // two independent downward chevrons, without crossing diagonals.
            let unit = |value: i32| (value as f32 * 32.0 / 24.0 * factor).round() as i32;
            for points in [
                &[(12,2),(2,7),(12,12),(22,7),(12,2)][..],
                &[(2,12),(12,17),(22,12)][..],
                &[(2,17),(12,22),(22,17)][..],
            ] {
                for segment in points.windows(2) {
                    let (x1,y1) = segment[0]; let (x2,y2) = segment[1];
                    draw_line(graphics, center_x-p(16)+unit(x1), top+unit(y1),
                        center_x-p(16)+unit(x2), top+unit(y2), color, width);
                }
            }
        }
    }
}

fn item_icon_text(item: &Item) -> String {
    let explicit = item.icon_text.as_deref().unwrap_or_default().trim();
    if !explicit.is_empty() {
        return explicit.chars().take(4).collect::<String>();
    }
    item.name
        .chars()
        .next()
        .map(|value| value.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_string())
}

fn draw_item_letter(graphics: *mut GpGraphics, face: &[u16], rect: RECT, text: &str, dpi: u32) {
    draw_item_letter_opacity(graphics,face,rect,text,dpi,1.0);
}

fn draw_item_letter_opacity(graphics: *mut GpGraphics, face: &[u16], rect: RECT, text: &str, dpi: u32, opacity: f64) {
    let text = text.trim();
    let text = if text.is_empty() { "?" } else { text };
    let length = text.chars().count().max(1);
    let factor = match length {
        1 => 0.62,
        2 => 0.44,
        3 => 0.34,
        _ => 0.28,
    };
    let size = (((rect.right - rect.left).min(rect.bottom - rect.top)) as f32 * factor)
        .round()
        .max(scale_px(10, dpi) as f32) as i32;
    // Drawn inside the tile's world transform, which native GDI cannot follow.
    unsafe { draw_text_plus(
        graphics,
        face,
        size,
        true,
        text,
        RectF {
            X: rect.left as f32,
            Y: rect.top as f32,
            Width: (rect.right - rect.left) as f32,
            Height: (rect.bottom - rect.top) as f32,
        },
        color_opacity(argb(255, 255, 255, 255),opacity),
        StringAlignmentCenter,
        StringAlignmentCenter,
        false,
    ) };
}

fn item_tile_color(item: &Item) -> u32 {
    if let Some(color) = item.color.as_deref().and_then(parse_hex_argb) { return color; }
    let mut value = 0i64;
    let seed = if item.id.is_empty() { item.name.as_str() } else { item.id.as_str() };
    for ch in seed.chars() {
        value = (ch as i64).wrapping_add((value << 5).wrapping_sub(value));
    }
    hsl_to_argb((value.abs() % 360) as f32, 178.0/255.0, 128.0/255.0)
}

fn hsl_to_argb(hue: f32, saturation: f32, lightness: f32) -> u32 {
    let chroma = (1.0 - (2.0*lightness - 1.0).abs()) * saturation;
    let segment = hue / 60.0;
    let x = chroma * (1.0 - (segment % 2.0 - 1.0).abs());
    let (r,g,b) = match segment as i32 {
        0 => (chroma,x,0.0), 1 => (x,chroma,0.0), 2 => (0.0,chroma,x),
        3 => (0.0,x,chroma), 4 => (x,0.0,chroma), _ => (chroma,0.0,x),
    };
    let m = lightness - chroma/2.0;
    argb(((r+m)*255.0).round() as u8, ((g+m)*255.0).round() as u8, ((b+m)*255.0).round() as u8, 255)
}

pub(crate) fn argb(red: u8, green: u8, blue: u8, alpha: u8) -> u32 {
    (alpha as u32) << 24 | (red as u32) << 16 | (green as u32) << 8 | blue as u32
}

fn parse_hex_argb(value: &str) -> Option<u32> {
    let value = value.trim().trim_start_matches('#');
    if value.len() != 6 { return None; }
    let number = u32::from_str_radix(value,16).ok()?;
    Some(argb(((number>>16)&0xFF) as u8, ((number>>8)&0xFF) as u8, (number&0xFF) as u8, 255))
}

fn scale_px(value: i32, dpi: u32) -> i32 {
    (value as f64 * dpi as f64 / 96.0).round() as i32
}

pub(crate) fn wide(value: &str) -> Vec<u16> { value.encode_utf16().chain(std::iter::once(0)).collect() }

fn next_selection(placements: &[Placement], from: GridPosition, direction: SelectionMove) -> Option<usize> {
    let distance = |column: u32| (column as i64 - from.column as i64).abs();
    match direction {
        SelectionMove::Left => placements.iter().enumerate()
            .filter(|(_, entry)| entry.position.row == from.row && entry.position.column < from.column)
            .max_by_key(|(_, entry)| entry.position.column)
            .or_else(|| placements.iter().enumerate()
                .filter(|(_, entry)| entry.position.row < from.row)
                .max_by_key(|(_, entry)| (entry.position.row, entry.position.column)))
            .map(|(index, _)| index),
        SelectionMove::Right => placements.iter().enumerate()
            .filter(|(_, entry)| entry.position.row == from.row && entry.position.column > from.column)
            .min_by_key(|(_, entry)| entry.position.column)
            .or_else(|| placements.iter().enumerate()
                .filter(|(_, entry)| entry.position.row > from.row)
                .min_by_key(|(_, entry)| (entry.position.row, entry.position.column)))
            .map(|(index, _)| index),
        SelectionMove::Up | SelectionMove::Down => {
            let up = direction == SelectionMove::Up;
            let row = if up {
                placements.iter().filter(|entry| entry.position.row < from.row)
                    .map(|entry| entry.position.row).max()?
            } else {
                placements.iter().filter(|entry| entry.position.row > from.row)
                    .map(|entry| entry.position.row).min()?
            };
            placements.iter().enumerate()
                .filter(|(_, entry)| entry.position.row == row)
                .min_by_key(|(_, entry)| (distance(entry.position.column), entry.position.column))
                .map(|(index, _)| index)
        }
    }
}

fn selection_rect(start: (i32, i32), end: (i32, i32)) -> RECT {
    RECT { left: start.0.min(end.0), top: start.1.min(end.1),
        right: start.0.max(end.0), bottom: start.1.max(end.1) }
}

fn point_in_rect(x:i32,y:i32,rect:RECT)->bool { x>=rect.left && x<rect.right && y>=rect.top && y<rect.bottom }
fn rect_intersects(left:RECT,right:RECT)->bool { left.left<right.right && left.right>right.left && left.top<right.bottom && left.bottom>right.top }
fn intersect_rect(left:RECT,right:RECT)->Option<RECT> {
    if !rect_intersects(left,right) { return None; }
    Some(RECT { left:left.left.max(right.left), top:left.top.max(right.top), right:left.right.min(right.right), bottom:left.bottom.min(right.bottom) })
}

#[cfg(test)]
mod tests {
    use super::{item_tile_color, AddItemKind, CardHit, CategoryHit, GridGeometry, HoverAnimation, LauncherUi,
        PointerDrop, SelectionMove, SidebarAnimation, HOVER_DURATION, SIDEBAR_DURATION, SIDEBAR_HOTZONE,
        SIDEBAR_WIDTH};
    use crate::desktop::{position_at, Placement};
    use crate::motion::{CardMotion, CardPose, LAND_DURATION, REORDER_DURATION};
    use crate::models::{Category, GridPosition, Item, Library, Settings};
    use crate::storage::{AppData, StoragePaths};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::RECT;

    fn launcher(dpi: u32) -> LauncherUi {
        let data = AppData {
            settings: Settings::default(),
            library: Library::default(),
            paths: StoragePaths::discover().expect("storage locations"),
        };
        LauncherUi::new(&data, dpi)
    }

    fn finish_sidebar_animation(ui: &mut LauncherUi) {
        if let Some(animation) = ui.sidebar_animation.as_mut() {
            animation.started = Instant::now() - SIDEBAR_DURATION;
        }
        ui.sidebar_dirty_rect(RECT { left: 0, top: 0, right: 800, bottom: 600 });
    }

    #[test]
    fn category_dialog_layout_and_icon_clicks_follow_window_size_and_dpi() {
        for dpi in [96, 144, 192] {
            for (width, height) in [(800, 600), (620, 420), (1200, 900)] {
                let mut ui = launcher(dpi);
                ui.open_category_dialog(super::CategoryDialogMode::Create, &Library::default());
                let client = RECT { left: 0, top: 0, right: width, bottom: height };
                let layout = ui.category_dialog_layout(client).unwrap();
                assert!(layout.panel.left >= 0 && layout.panel.top >= 0);
                assert!(layout.panel.right <= width && layout.panel.bottom <= height);
                assert!(layout.name.bottom < layout.icons[0].top);
                assert!(layout.icons.last().unwrap().bottom < layout.save.top);
                for (index, rect) in layout.icons.iter().enumerate() {
                    ui.category_dialog_click((rect.left+rect.right)/2, (rect.top+rect.bottom)/2, client);
                    assert_eq!(ui.category_dialog_data().unwrap().icon, super::ICON_CHOICES[index].0);
                }
            }
        }
    }

    #[test]
    fn sidebar_add_button_follows_slide_and_cannot_start_desktop_gestures() {
        for dpi in [96, 144, 192] {
            let mut ui = desktop_launcher(dpi);
            let now = Instant::now();
            ui.set_sidebar_visible(true, now);
            let rect = RECT { left: ui.px(16), top: ui.px(500),
                right: ui.px(96), bottom: ui.px(580) };
            ui.sidebar_add_rect = Some(rect);
            let halfway = now + SIDEBAR_DURATION / 2;
            let x = ui.px(56) + ui.sidebar_offset(halfway);
            let y = ui.px(540);
            assert!(ui.sidebar_add_at_time(x, y, halfway));
            assert!(!ui.sidebar_add_at_time(ui.px(96) + ui.sidebar_offset(halfway), y, halfway));
            assert!(!ui.sidebar_add_at_time(-1, y, halfway));
            assert!(ui.category_at(x, y).is_none());
            finish_sidebar_animation(&mut ui);
            assert!(!ui.pointer_down(ui.px(56), y, false, false));
            assert!(!ui.pointer_active());
            ui.mouse_move(ui.px(56), y);
            assert!(ui.hovered_sidebar_add);
            ui.mouse_leave();
            assert!(!ui.hovered_sidebar_add);
            assert!(!ui.sidebar_add_at_time(x, y, halfway));
        }
    }

    #[test]
    fn deletion_is_reached_through_custom_group_editor_only() {
        let mut ui = launcher(96);
        let mut library = Library::default();
        library.categories.push(Category { id: "work".into(), ..Category::default() });
        let client = RECT { left: 0, top: 0, right: 800, bottom: 600 };
        for mode in [super::CategoryDialogMode::Create, super::CategoryDialogMode::Edit("General".into()),
            super::CategoryDialogMode::Delete("work".into())] {
            ui.open_category_dialog(mode, &library);
            assert!(ui.category_dialog_layout(client).unwrap().delete.is_none());
        }
        ui.open_category_dialog(super::CategoryDialogMode::Edit("work".into()), &library);
        let rect = ui.category_dialog_layout(client).unwrap().delete.unwrap();
        assert!(matches!(ui.category_dialog_click((rect.left+rect.right)/2, (rect.top+rect.bottom)/2, client),
            Some(super::CategoryDialogEvent::Delete)));
    }

    #[test]
    fn category_modal_blocks_desktop_gestures_and_cancel_preserves_library() {
        let mut ui = desktop_launcher(96);
        let library = Library::default();
        let before = serde_json::to_value(&library).unwrap();
        ui.select_item("a");
        ui.open_category_dialog(super::CategoryDialogMode::Edit("General".into()), &library);
        ui.update_category_name("尚未保存".into());
        assert!(ui.modal_active());
        assert!(!ui.pointer_down(100, 250, false, false));
        assert!(!ui.pointer_active());
        assert!(!ui.click(100, 250));
        ui.close_category_dialog();
        assert!(!ui.modal_active());
        assert_eq!(ui.selected_item(), Some("a"));
        assert_eq!(serde_json::to_value(&library).unwrap(), before);
    }

    #[test]
    fn category_changes_clear_old_hits_selection_and_scroll() {
        let mut ui = desktop_launcher(96);
        ui.select_item("a");
        ui.scroll_offset = 100;
        ui.select_category("work");
        assert_eq!(ui.current_category(), "work");
        assert!(ui.selected_ids().is_empty());
        assert!(ui.card_hits.is_empty());
        assert_eq!(ui.scroll_offset, 0);
        assert!(ui.grid.is_none());
    }

    #[test]
    fn wheel_walks_the_group_rail_and_wraps_at_both_ends() {
        let mut ui = launcher(96);
        let mut library = Library::default();
        library.categories.extend((1..4).map(|index| Category {
            id: format!("group-{index}"), ..Category::default() }));
        assert_eq!(ui.current_category(), "General");
        // No overflow, so the wheel never scrolls the icon area.
        assert!(!ui.wheel(-120));
        assert!(ui.wheel_category(-120, &library));
        assert_eq!(ui.current_category(), "group-1");
        assert!(ui.wheel_category(-120, &library));
        assert!(ui.wheel_category(-120, &library));
        assert_eq!(ui.current_category(), "group-3");
        assert!(ui.wheel_category(-120, &library));
        assert_eq!(ui.current_category(), "General");
        assert!(ui.wheel_category(120, &library));
        assert_eq!(ui.current_category(), "group-3");
        assert!(!ui.wheel_category(0, &library));
        // A single group has nowhere to go.
        let mut single = launcher(96);
        assert!(!single.wheel_category(-120, &Library::default()));
    }

    #[test]
    fn sidebar_scrolling_reaches_new_groups_and_clamps_after_removal() {
        let mut ui = launcher(96);
        let mut library = Library::default();
        library.categories.extend((1..12).map(|index| Category { id: format!("group-{index}"),
            ..Category::default() }));
        ui.sidebar_capacity = 4;
        ui.reveal_category("group-11", &library);
        assert_eq!(ui.sidebar_scroll, 8);
        assert!(!ui.sidebar_wheel(-120, library.categories.len()));
        assert!(ui.sidebar_wheel(120, library.categories.len()));
        assert_eq!(ui.sidebar_scroll, 7);
        ui.reveal_category("General", &library);
        assert_eq!(ui.sidebar_scroll, 0);
        assert!(!ui.sidebar_wheel(120, library.categories.len()));
        ui.sidebar_scroll = 8;
        assert!(ui.sidebar_wheel(-120, 2));
        assert_eq!(ui.sidebar_scroll, 0);
    }

    fn desktop_launcher(dpi: u32) -> LauncherUi {
        let mut ui = launcher(dpi);
        let grid = GridGeometry {
            viewport: RECT { left: ui.px(24), top: ui.px(180), right: ui.px(700), bottom: ui.px(600) },
            left: ui.px(30), columns: 4, card_width: ui.px(90), card_height: ui.px(100),
            step_x: ui.px(140), step_y: ui.px(150),
        };
        ui.grid_top = grid.viewport.top;
        ui.grid_bottom = grid.viewport.bottom;
        ui.placements = ["a", "b", "c", "d", "e"].iter().enumerate().map(|(index, id)| Placement {
            item_id: id.to_string(), position: position_at(index, 4),
        }).collect();
        ui.card_hits = ui.placements.iter().map(|entry| CardHit {
            item_id: entry.item_id.clone(), rect: grid.card(entry.position, 0),
        }).collect();
        ui.grid = Some(grid);
        ui.sync_card_motions(Instant::now());
        ui
    }

    fn drop_positions(result: Option<PointerDrop>) -> Vec<Placement> {
        match result {
            Some(PointerDrop::Positions(positions)) => positions,
            other => panic!("expected changed positions, got {other:?}"),
        }
    }

    fn reveal_drag_sidebar(ui: &mut LauncherUi) {
        ui.pointer_move(ui.px(1), ui.px(160));
        assert!(ui.sidebar_visible);
        finish_sidebar_animation(ui);
        ui.category_hits = [("General", 28), ("work", 122)].iter().map(|(id, top)| CategoryHit {
            category_id: id.to_string(),
            rect: RECT { left: ui.px(16), top: ui.px(*top), right: ui.px(96), bottom: ui.px(*top+80) },
        }).collect();
        ui.sidebar_add_rect = Some(RECT { left: ui.px(16), top: ui.px(500),
            right: ui.px(96), bottom: ui.px(580) });
    }

    #[test]
    fn single_and_multi_drag_release_on_a_group_at_each_dpi() {
        for dpi in [96, 144, 192] {
            for ids in [vec!["b".to_string()], vec!["a".to_string(), "b".to_string()]] {
                let mut ui = desktop_launcher(dpi);
                ui.select_ids(&ids);
                let original = ui.placements.clone();
                ui.pointer_down(ui.px(200), ui.px(220), false, false);
                ui.pointer_move(ui.px(340), ui.px(370));
                reveal_drag_sidebar(&mut ui);
                ui.pointer_move(ui.px(56), ui.px(160));
                assert_eq!(ui.current_category(), "General");
                assert_eq!(ui.hovered_category.as_deref(), Some("work"));
                assert_eq!(ui.placements, original);
                assert_eq!(ui.selected_ids(), ids);
                assert_eq!(ui.pointer_up(ui.px(56), ui.px(160)), Some(PointerDrop::Category {
                    source: "General".into(), target: "work".into(), item_ids: ids.clone(),
                }));
                assert_eq!(ui.placements, original);
                assert_eq!(ui.selected_ids(), ids);
                assert!(!ui.pointer_active());
            }
        }
    }

    #[test]
    fn current_group_footer_blank_and_outside_drops_do_not_reorder() {
        for (x, y) in [(56, 65), (56, 400), (56, 540), (-10, 160), (56, 700)] {
            let mut ui = desktop_launcher(96);
            ui.select_ids(&["a".into(), "b".into()]);
            let original = ui.placements.clone();
            ui.pointer_down(200, 220, false, false);
            ui.pointer_move(340, 370);
            reveal_drag_sidebar(&mut ui);
            assert!(ui.pointer_up(x, y).is_none(), "drop at {x},{y}");
            assert_eq!(ui.placements, original);
            assert_eq!(ui.selected_ids(), ["a", "b"]);
            assert!(!ui.modal_active());
            assert!(!ui.pointer_active());
        }
    }

    #[test]
    fn releasing_in_the_gap_between_groups_still_lands_on_the_nearest_group() {
        for dpi in [96, 144, 192] {
            let mut ui = desktop_launcher(dpi);
            ui.select_item("b");
            let original = ui.placements.clone();
            ui.pointer_down(ui.px(200), ui.px(220), false, false);
            ui.pointer_move(ui.px(340), ui.px(370));
            reveal_drag_sidebar(&mut ui);
            // Halfway between "General" (28..108) and "work" (122..202).
            let x = ui.px(56);
            let y = ui.px(115);
            ui.pointer_move(x, y);
            assert_eq!(ui.pointer_up(x, y), Some(PointerDrop::Category {
                source: "General".into(), target: "work".into(), item_ids: vec!["b".into()],
            }));
            assert_eq!(ui.placements, original);
            assert_eq!(ui.selected_ids(), ["b"]);
        }
    }

    #[test]
    fn cancelling_group_drop_restores_selection_and_returning_to_canvas_can_reorder() {
        let mut ui = desktop_launcher(96);
        ui.select_item("a");
        let original = ui.placements.clone();
        ui.pointer_down(200, 220, false, false);
        reveal_drag_sidebar(&mut ui);
        ui.pointer_move(56, 160);
        assert!(ui.cancel_pointer());
        assert_eq!(ui.selected_ids(), ["a"]);
        assert_eq!(ui.placements, original);
        assert!(ui.pointer_up(56, 160).is_none());
        assert!(ui.hovered_category.is_none());

        ui.hide_sidebar();
        ui.pointer_down(200, 220, false, false);
        reveal_drag_sidebar(&mut ui);
        ui.pointer_move(56, 160);
        ui.pointer_move(340, 370);
        assert!(!ui.sidebar_visible);
        assert!(matches!(ui.pointer_up(340, 370), Some(PointerDrop::Positions(_))));
        assert_eq!(ui.current_category(), "General");
    }

    #[test]
    fn group_hit_follows_slide_and_scroll_and_sidebar_blocks_canvas_autoscroll() {
        for dpi in [96, 144, 192] {
            let mut ui = desktop_launcher(dpi);
            ui.pointer_down(ui.px(200), ui.px(220), false, false);
            reveal_drag_sidebar(&mut ui);
            ui.pointer_move(ui.px(56), ui.px(160));
            ui.sidebar_capacity = 2;
            assert!(ui.sidebar_wheel(-120, 6));
            assert!(ui.pointer_active());
            assert!(ui.category_at(ui.px(56), ui.px(160)).is_none());
            ui.category_hits.push(CategoryHit { category_id: "scrolled".into(),
                rect: RECT { left: ui.px(16), top: ui.px(122), right: ui.px(96), bottom: ui.px(202) } });
            let now = Instant::now();
            ui.sidebar_animation = Some(SidebarAnimation { from: 0.5, target: 1.0, started: now });
            let x = ui.px(56) + ui.sidebar_offset(now);
            ui.pointer_move(x, ui.px(160));
            assert_eq!(ui.pointer_up(x, ui.px(160)), Some(PointerDrop::Category {
                source: "General".into(), target: "scrolled".into(), item_ids: vec!["b".into()],
            }));

            ui.hide_sidebar();
            ui.pointer_down(ui.px(200), ui.px(220), false, false);
            reveal_drag_sidebar(&mut ui);
            ui.scroll_offset = ui.px(150);
            for y in [160, 599] {
                ui.pointer_move(ui.px(56), ui.px(y));
                assert!(!ui.pointer_scroll_tick());
                assert_eq!(ui.scroll_offset, ui.px(150));
            }
            ui.cancel_pointer();
        }
    }

    #[test]
    fn drag_preserves_grab_offset_and_multi_selection_spacing_at_each_dpi() {
        for dpi in [96, 144, 192] {
            let mut ui = desktop_launcher(dpi);
            ui.select_ids(&["a".into(), "b".into()]);
            let grid = ui.grid.unwrap();
            let origin = grid.pose(position_at(0, 4));
            ui.pointer_down(ui.px(105), ui.px(260), false, false);
            ui.pointer_move(ui.px(245), ui.px(410));
            let pose = ui.drag_pose("a").unwrap();
            assert_eq!(pose.x, origin.x + ui.px(140) as f32);
            assert_eq!(pose.y, origin.y + ui.px(150) as f32);
            let second = ui.drag_pose("b").unwrap();
            assert_eq!(second.x - pose.x, grid.step_x as f32);
            assert_eq!(second.y, pose.y);
            let moved = drop_positions(ui.pointer_up(ui.px(245), ui.px(410)));
            assert_eq!(moved.iter().find(|entry| entry.item_id == "a").unwrap().position, position_at(5, 4));
        }
    }

    #[test]
    fn occupied_cells_ease_away_and_retarget_without_a_position_jump() {
        let mut ui = desktop_launcher(96);
        let start = ui.card_motions["b"].value(Instant::now());
        ui.pointer_down(60, 220, false, false);
        ui.pointer_move(200, 220);
        let motion = ui.card_motions["b"];
        assert_eq!(motion.from, start);
        assert_eq!(motion.target, ui.grid.unwrap().pose(position_at(2, 4)));
        assert!(motion.active(Instant::now()));
        let later = Instant::now() + REORDER_DURATION / 2;
        ui.sync_card_motions(later);
        assert_eq!(ui.card_motions["b"].value(later), motion.value(later));
        ui.pointer_move(340, 220);
        let redirected = ui.card_motions["b"];
        assert_eq!(redirected.target, start);
        assert!(redirected.from.x >= start.x && redirected.from.x <= motion.target.x);
    }

    #[test]
    fn cell_boundary_hysteresis_prevents_repeated_neighbor_shuffling() {
        let ui = desktop_launcher(96);
        let grid = ui.grid.unwrap();
        let a = position_at(0, 4);
        let b = position_at(1, 4);
        let origin = grid.pose(a);
        let pose = |dx| CardPose { x: origin.x + dx, ..origin };
        assert_eq!(grid.drag_target(pose(74.0), Some(a), 8), a);
        assert_eq!(grid.drag_target(pose(80.0), Some(a), 8), b);
        assert_eq!(grid.drag_target(pose(68.0), Some(b), 8), b);
        assert_eq!(grid.drag_target(pose(60.0), Some(b), 8), a);
    }

    #[test]
    fn release_animates_from_hand_to_cell_and_cancellation_returns_every_icon() {
        let mut ui = desktop_launcher(96);
        ui.pointer_down(60, 220, false, false);
        ui.pointer_move(220, 240);
        let hand = ui.drag_pose("a").unwrap();
        let moved = drop_positions(ui.pointer_up(220, 240));
        let landing = ui.card_motions["a"];
        assert_eq!(landing.from.x, hand.x);
        assert_eq!(landing.from.y, hand.y);
        assert_eq!(landing.target, ui.grid.unwrap().pose(position_at(1, 4)));
        assert_eq!(ui.placements, moved);
        assert!(ui.interaction_animation_active());
        assert!(!ui.hover_dirty_rects().is_empty());

        let mut ui = desktop_launcher(96);
        ui.pointer_down(60, 220, false, false);
        ui.pointer_move(220, 240);
        ui.cancel_pointer();
        assert_eq!(ui.card_motions["a"].target, ui.grid.unwrap().pose(position_at(0, 4)));
        assert_eq!(ui.card_motions["b"].target, ui.grid.unwrap().pose(position_at(1, 4)));
    }

    #[test]
    fn scrolling_keeps_the_dragged_icon_at_the_same_screen_position() {
        let mut ui = desktop_launcher(96);
        ui.pointer_down(60, 220, false, false);
        ui.pointer_move(60, 599);
        let before = ui.drag_pose("a").unwrap();
        assert!(ui.pointer_scroll_tick());
        let after = ui.drag_pose("a").unwrap();
        assert_eq!(after.y - ui.scroll_offset as f32, before.y);
        assert_eq!(after.x, before.x);
    }

    #[test]
    fn completed_card_animation_stops_and_hidden_windows_release_motion_state() {
        let mut ui = desktop_launcher(96);
        let now = Instant::now();
        let mut motion = CardMotion::resting(CardPose { x: 10.0, y: 20.0, lift: 1.0 }, now - LAND_DURATION);
        motion.retarget(CardPose { x: 140.0, y: 180.0, lift: 0.0 }, LAND_DURATION, now - LAND_DURATION);
        ui.card_motions.insert("a".into(), motion);
        assert!(ui.interaction_animation_active());
        assert!(!ui.hover_dirty_rects().is_empty());
        assert!(!ui.interaction_animation_active());
        assert!(ui.hover_dirty_rects().is_empty());
        ui.release_resources();
        assert!(ui.card_motions.is_empty());
        assert!(!ui.interaction_animation_active());
    }

    #[test]
    fn ctrl_shift_select_all_and_plain_click_follow_desktop_selection() {
        let mut ui = desktop_launcher(96);
        ui.pointer_down(60, 220, false, false);
        ui.pointer_up(60, 220);
        ui.pointer_down(200, 220, true, false);
        ui.pointer_up(200, 220);
        assert_eq!(ui.selected_ids(), ["a", "b"]);
        ui.pointer_down(340, 220, true, false);
        ui.pointer_up(340, 220);
        ui.pointer_down(200, 220, true, false);
        ui.pointer_up(200, 220);
        assert_eq!(ui.selected_ids(), ["a", "c"]);
        ui.pointer_down(60, 220, false, true);
        ui.pointer_up(60, 220);
        assert_eq!(ui.selected_ids(), ["a", "b"]);
        ui.select_all();
        assert_eq!(ui.selected_ids().len(), 5);
        ui.pointer_down(200, 220, false, false);
        assert_eq!(ui.selected_ids().len(), 5);
        ui.pointer_up(200, 220);
        assert_eq!(ui.selected_ids(), ["b"]);
    }

    fn keyboard_launcher(dpi: u32, placements: &[(&str, u32, u32)]) -> LauncherUi {
        let mut ui = desktop_launcher(dpi);
        let grid = ui.grid.unwrap();
        ui.placements = placements.iter().map(|(id, column, row)| Placement {
            item_id: id.to_string(),
            position: GridPosition { column: *column, row: *row },
        }).collect();
        ui.card_hits = ui.placements.iter().map(|entry| CardHit {
            item_id: entry.item_id.clone(), rect: grid.card(entry.position, 0),
        }).collect();
        ui.sync_card_motions(Instant::now());
        ui
    }

    #[test]
    fn arrow_keys_walk_cards_and_wrap_between_rows() {
        let mut ui = desktop_launcher(96);
        assert!(ui.move_selection(SelectionMove::Right));
        assert_eq!(ui.selected_ids(), ["a"]);
        assert_eq!(ui.selected_item(), Some("a"));
        assert_eq!(ui.selection_anchor.as_deref(), Some("a"));
        for expected in ["b", "c", "d", "e"] {
            assert!(ui.move_selection(SelectionMove::Right));
            assert_eq!(ui.selected_ids(), [expected]);
        }
        // The last card has nowhere to go to the right.
        assert!(!ui.move_selection(SelectionMove::Right));
        assert_eq!(ui.selected_ids(), ["e"]);
        // Up from the second row returns to the nearest column in the first row.
        assert!(ui.move_selection(SelectionMove::Up));
        assert_eq!(ui.selected_ids(), ["a"]);
        assert!(!ui.move_selection(SelectionMove::Left));
        assert_eq!(ui.selected_ids(), ["a"]);
        // Left wraps to the last card of the row above.
        ui.select_item("e");
        assert!(ui.move_selection(SelectionMove::Left));
        assert_eq!(ui.selected_ids(), ["d"]);
        // Down picks the nearest column in the row below.
        ui.select_item("d");
        assert!(ui.move_selection(SelectionMove::Down));
        assert_eq!(ui.selected_ids(), ["e"]);
        assert!(!ui.move_selection(SelectionMove::Down));
        assert_eq!(ui.selected_ids(), ["e"]);
    }

    #[test]
    fn arrow_keys_collapse_multi_selection_from_the_active_card() {
        let mut ui = desktop_launcher(96);
        ui.select_ids(&["b".into(), "c".into()]);
        assert!(ui.move_selection(SelectionMove::Right));
        assert_eq!(ui.selected_ids(), ["c"]);
        assert_eq!(ui.selection_anchor.as_deref(), Some("c"));
        ui.select_all();
        assert!(ui.move_selection(SelectionMove::Down));
        assert_eq!(ui.selected_ids(), ["e"]);
    }

    #[test]
    fn arrow_keys_skip_empty_cells_and_keep_the_nearest_column() {
        let mut ui = keyboard_launcher(96, &[
            ("a", 0, 0), ("b", 3, 0), ("c", 1, 1), ("d", 0, 3), ("e", 3, 3),
        ]);
        ui.select_item("a");
        assert!(ui.move_selection(SelectionMove::Right));
        assert_eq!(ui.selected_ids(), ["b"]);
        assert!(ui.move_selection(SelectionMove::Right));
        assert_eq!(ui.selected_ids(), ["c"]);
        assert!(ui.move_selection(SelectionMove::Left));
        assert_eq!(ui.selected_ids(), ["b"]);
        assert!(ui.move_selection(SelectionMove::Down));
        assert_eq!(ui.selected_ids(), ["c"]);
        assert!(ui.move_selection(SelectionMove::Down));
        assert_eq!(ui.selected_ids(), ["d"]);
        assert!(ui.move_selection(SelectionMove::Right));
        assert_eq!(ui.selected_ids(), ["e"]);
        assert!(ui.move_selection(SelectionMove::Up));
        assert_eq!(ui.selected_ids(), ["c"]);

        // Equal distance on the target row resolves to the left-most column.
        let mut tie = keyboard_launcher(96, &[("left", 0, 0), ("right", 2, 0), ("from", 1, 1)]);
        tie.select_item("from");
        assert!(tie.move_selection(SelectionMove::Up));
        assert_eq!(tie.selected_ids(), ["left"]);
    }

    #[test]
    fn arrow_keys_scroll_the_selected_card_into_view() {
        for dpi in [96, 144, 192] {
            let mut ui = desktop_launcher(dpi);
            let grid = ui.grid.unwrap();
            let rows = 4u32;
            let viewport_height = grid.viewport.bottom - grid.viewport.top;
            ui.placements = (0..rows).flat_map(|row| (0..2).map(move |column| Placement {
                item_id: format!("r{row}c{column}"),
                position: GridPosition { column, row },
            })).collect();
            ui.card_hits = ui.placements.iter().map(|entry| CardHit {
                item_id: entry.item_id.clone(), rect: grid.card(entry.position, 0),
            }).collect();
            ui.max_scroll = ((rows as i32 - 1) * grid.step_y + grid.card_height - viewport_height).max(0);
            assert!(ui.max_scroll > 0);
            ui.select_item("r0c0");
            for expected in ["r1c0", "r2c0", "r3c0"] {
                assert!(ui.move_selection(SelectionMove::Down));
                assert_eq!(ui.selected_ids(), [expected]);
            }
            assert_eq!(ui.scroll_offset, ui.max_scroll);
            assert!(!ui.move_selection(SelectionMove::Down));
            assert_eq!(ui.selected_ids(), ["r3c0"]);
            for expected in ["r2c0", "r1c0", "r0c0"] {
                assert!(ui.move_selection(SelectionMove::Up));
                assert_eq!(ui.selected_ids(), [expected]);
            }
            assert_eq!(ui.scroll_offset, 0);
        }
    }

    #[test]
    fn arrow_keys_wait_for_dialogs_and_pointer_gestures() {
        let mut fresh = launcher(96);
        assert!(!fresh.move_selection(SelectionMove::Right));
        let mut ui = desktop_launcher(96);
        ui.select_item("a");
        ui.open_add_dialog(AddItemKind::Url);
        assert!(!ui.move_selection(SelectionMove::Right));
        assert_eq!(ui.selected_ids(), ["a"]);
        ui.close_add_dialog();
        ui.pointer_down(60, 220, false, false);
        assert!(ui.pointer_active());
        assert!(!ui.move_selection(SelectionMove::Right));
        assert_eq!(ui.selected_ids(), ["a"]);
        ui.cancel_pointer();
        assert!(ui.move_selection(SelectionMove::Right));
        assert_eq!(ui.selected_ids(), ["b"]);
    }

    #[test]
    fn marquee_works_in_both_directions_and_ctrl_toggles_from_original_selection() {
        for dpi in [96, 144, 192] {
            let mut ui = desktop_launcher(dpi);
            ui.pointer_down(ui.px(300), ui.px(300), false, false);
            ui.pointer_move(ui.px(25), ui.px(185));
            assert_eq!(ui.selected_ids(), ["a", "b"]);
            ui.pointer_up(ui.px(25), ui.px(185));
            ui.pointer_down(ui.px(25), ui.px(185), true, false);
            ui.pointer_move(ui.px(300), ui.px(300));
            assert!(ui.selected_ids().is_empty());
            ui.pointer_move(ui.px(300), ui.px(300));
            assert!(ui.selected_ids().is_empty());
            ui.pointer_up(ui.px(300), ui.px(300));
        }
    }

    #[test]
    fn dragging_selected_items_keeps_the_selection_and_does_not_save_until_release() {
        let mut ui = desktop_launcher(96);
        ui.select_ids(&["a".into(), "b".into()]);
        let original = ui.placements.clone();
        ui.pointer_down(60, 220, false, false);
        ui.pointer_move(60, 370);
        assert_eq!(ui.placements, original);
        assert_eq!(ui.selected_ids(), ["a", "b"]);
        let result = drop_positions(ui.pointer_up(60, 370));
        assert_eq!(result.iter().find(|entry| entry.item_id == "a").unwrap().position, position_at(4, 4));
        assert_eq!(result.iter().find(|entry| entry.item_id == "b").unwrap().position, position_at(5, 4));
        assert_eq!(result.iter().find(|entry| entry.item_id == "e").unwrap().position, position_at(6, 4));
        assert!(!ui.pointer_active());
    }

    #[test]
    fn outside_drop_and_cancel_preserve_positions_and_release_the_gesture() {
        let mut ui = desktop_launcher(96);
        ui.select_item("b");
        let original = ui.placements.clone();
        ui.pointer_down(60, 220, false, false);
        ui.pointer_move(500, 400);
        assert!(ui.cancel_pointer());
        assert_eq!(ui.selected_ids(), ["b"]);
        assert_eq!(ui.placements, original);
        ui.pointer_down(60, 220, false, false);
        assert!(ui.pointer_up(-10, 220).is_none());
        assert_eq!(ui.placements, original);
        assert!(!ui.pointer_active());
    }

    #[test]
    fn marquee_and_item_drag_scroll_without_moving_the_content_origin() {
        let mut ui = desktop_launcher(96);
        ui.pointer_down(25, 185, false, false);
        ui.pointer_move(300, 599);
        assert!(ui.pointer_scroll_tick());
        assert!(ui.scroll_offset > 0);
        assert!(ui.selected_ids().contains(&"e".to_string()));
        ui.pointer_up(300, 599);
        ui.scroll_offset = 0;
        ui.select_item("a");
        ui.pointer_down(60, 220, false, false);
        ui.pointer_move(60, 599);
        for _ in 0..100 { ui.pointer_scroll_tick(); }
        assert!(ui.scroll_offset > 1000);
        let moved = drop_positions(ui.pointer_up(60, 599));
        assert!(moved.iter().find(|entry| entry.item_id == "a").unwrap().position.row > 5);
    }

    #[test]
    fn selecting_or_dragging_under_sidebar_cannot_capture_a_covered_item() {
        let mut ui = desktop_launcher(96);
        ui.mouse_move(0, 220);
        finish_sidebar_animation(&mut ui);
        assert!(!ui.pointer_down(60, 220, false, false));
        assert!(!ui.pointer_active());
        assert!(ui.selected_ids().is_empty());
    }

    #[test]
    fn sidebar_only_reveals_at_the_edge_and_hides_on_exit_at_each_dpi() {
        for dpi in [96, 144, 192] {
            let mut ui = launcher(dpi);
            let edge = ui.px(SIDEBAR_HOTZONE);
            let width = ui.px(SIDEBAR_WIDTH);
            assert!(!ui.sidebar_visible);
            assert!(!ui.mouse_move(width / 2, 60));
            assert!(!ui.mouse_move(edge, 60));
            assert!(ui.mouse_move(edge - 1, 60));
            assert!(ui.sidebar_visible);
            finish_sidebar_animation(&mut ui);
            assert!(!ui.mouse_move(width - 1, 60));
            assert!(ui.sidebar_visible);
            assert!(ui.mouse_move(width, 60));
            assert!(!ui.sidebar_visible);
            finish_sidebar_animation(&mut ui);
            assert!(!ui.mouse_move(width / 2, 60));
            assert!(!ui.mouse_move(-1, 60));
            assert!(!ui.mouse_move(0, -1));
            assert!(ui.mouse_move(0, 60));
            assert!(ui.mouse_leave());
            assert!(!ui.sidebar_visible);
            assert!(!ui.mouse_leave());
        }
    }

    #[test]
    fn sidebar_blocks_hover_selection_and_opening_of_covered_items() {
        let mut ui = launcher(96);
        ui.grid_top = 180;
        ui.grid_bottom = 600;
        ui.card_hits.push(CardHit {
            item_id: "covered".to_string(),
            rect: RECT { left: 24, top: 200, right: 100, bottom: 280 },
        });
        ui.select_item("previous");
        assert!(ui.mouse_move(0, 240));
        finish_sidebar_animation(&mut ui);
        ui.mouse_move(40, 240);
        assert!(ui.hovered_item.is_none());
        assert!(!ui.click(40, 240));
        assert_eq!(ui.selected_item(), Some("previous"));
        assert!(ui.item_at(40, 240).is_none());
        assert!(ui.double_click(40, 240).is_none());

        assert!(ui.mouse_leave());
        finish_sidebar_animation(&mut ui);
        ui.mouse_move(40, 240);
        assert_eq!(ui.hovered_item.as_deref(), Some("covered"));
        assert!(ui.click(40, 240));
        assert_eq!(ui.selected_item(), Some("covered"));
        assert_eq!(ui.double_click(40, 240).as_deref(), Some("covered"));
    }

    #[test]
    fn sidebar_stays_open_for_category_changes_and_resets_for_dialogs_and_hiding() {
        let mut ui = launcher(96);
        assert!(ui.mouse_move(0, 60));
        finish_sidebar_animation(&mut ui);
        ui.category_hits.push(CategoryHit {
            category_id: "other".to_string(),
            rect: RECT { left: 16, top: 28, right: 96, bottom: 108 },
        });
        assert!(ui.click(40, 60));
        assert_eq!(ui.current_category(), "other");
        assert!(ui.sidebar_visible);
        ui.mouse_move(80, 60);
        assert!(ui.sidebar_visible);

        ui.open_add_dialog(AddItemKind::Url);
        assert!(!ui.sidebar_visible);
        assert!(ui.sidebar_animation.is_none());
        assert!(ui.category_hits.is_empty());
        assert!(!ui.mouse_move(0, 60));
        ui.close_add_dialog();
        assert!(!ui.sidebar_visible);
        assert!(ui.mouse_move(0, 60));
        ui.release_resources();
        assert!(!ui.sidebar_visible);
        assert!(ui.sidebar_animation.is_none());
        assert!(ui.category_hits.is_empty());
    }

    #[test]
    fn sidebar_slide_eases_to_each_target_without_overshoot() {
        let now = Instant::now();
        for (from, target) in [(0.0, 1.0), (1.0, 0.0)] {
            let animation = SidebarAnimation { from, target, started: now };
            assert_eq!(animation.value(now), from);
            assert!(animation.active(now));
            let mut previous = from;
            for millis in 0..=240 {
                let value = animation.value(now + Duration::from_millis(millis));
                assert!((0.0..=1.0).contains(&value));
                assert!((value - previous) * (target - from) >= 0.0);
                previous = value;
            }
            assert_eq!(animation.value(now + SIDEBAR_DURATION), target);
            assert!(!animation.active(now + SIDEBAR_DURATION));
        }
    }

    #[test]
    fn sidebar_reverses_from_its_current_position_and_shortens_the_return() {
        let mut ui = launcher(96);
        let now = Instant::now();
        assert!(ui.set_sidebar_visible(true, now));
        let reversed_at = now + Duration::from_millis(60);
        let visible = ui.sidebar_progress(reversed_at);
        assert!(visible > 0.0 && visible < 1.0);
        assert!(ui.set_sidebar_visible(false, reversed_at));
        assert_eq!(ui.sidebar_progress(reversed_at), visible);
        let leaving = ui.sidebar_animation.unwrap();
        assert!(leaving.duration() < SIDEBAR_DURATION);
        let reentered_at = reversed_at + Duration::from_millis(30);
        let remaining = ui.sidebar_progress(reentered_at);
        assert!(remaining > 0.0 && remaining < visible);
        assert!(ui.set_sidebar_visible(true, reentered_at));
        assert_eq!(ui.sidebar_progress(reentered_at), remaining);
        let entering = ui.sidebar_animation.unwrap();
        assert_eq!(ui.sidebar_progress(reentered_at + entering.duration()), 1.0);
    }

    #[test]
    fn sidebar_clicks_follow_the_sliding_buttons_at_each_dpi() {
        for dpi in [96, 144, 192] {
            let mut ui = launcher(dpi);
            let now = Instant::now();
            ui.set_sidebar_visible(true, now);
            ui.category_hits.push(CategoryHit {
                category_id: "moving".to_string(),
                rect: RECT { left: ui.px(16), top: ui.px(28), right: ui.px(96), bottom: ui.px(108) },
            });
            let halfway = now + Duration::from_millis(40);
            let offset = ui.sidebar_offset(halfway);
            let x = ui.px(80) + offset;
            let y = ui.px(60);
            assert!(offset < 0 && x >= 0);
            assert_eq!(ui.sidebar_category_at(x, y, halfway).unwrap().category_id, "moving");
            assert!(ui.sidebar_category_at(ui.px(96) + offset, y, halfway).is_none());
            assert!(ui.sidebar_category_at(-1, y, halfway).is_none());
            assert!(ui.sidebar_category_at(ui.px(SIDEBAR_WIDTH), y, halfway).is_none());
        }
    }

    #[test]
    fn closing_sidebar_blocks_covered_items_until_the_final_frame_and_then_stops() {
        let mut ui = launcher(96);
        ui.grid_top = 180;
        ui.grid_bottom = 600;
        ui.card_hits.push(CardHit {
            item_id: "covered".to_string(),
            rect: RECT { left: 24, top: 200, right: 100, bottom: 280 },
        });
        ui.mouse_move(0, 240);
        finish_sidebar_animation(&mut ui);
        assert!(ui.mouse_leave());
        assert!(!ui.sidebar_visible);
        assert!(ui.interaction_animation_active());
        assert!(ui.item_at(40, 240).is_none());
        assert!(ui.double_click(40, 240).is_none());
        assert!(!ui.click(40, 240));
        let client = RECT { left: 0, top: 0, right: 800, bottom: 600 };
        let animation = ui.sidebar_animation.as_mut().unwrap();
        animation.started = Instant::now() - SIDEBAR_DURATION;
        let dirty = ui.sidebar_dirty_rect(client).expect("final cleanup frame");
        // The rail's translucent fill bleeds one column past its width, so the
        // cleanup frame has to cover that column too.
        assert_eq!(dirty.right, SIDEBAR_WIDTH + 1);
        assert_eq!(dirty.bottom, client.bottom);
        assert!(ui.sidebar_dirty_rect(client).is_none());
        assert!(!ui.interaction_animation_active());
        assert_eq!(ui.item_at(40, 240).as_deref(), Some("covered"));
    }

    #[test]
    fn rail_repaint_covers_the_column_the_fill_bleeds_into() {
        let mut ui = launcher(96);
        let client = RECT { left: 0, top: 0, right: 800, bottom: 600 };
        assert_eq!(ui.sidebar_rect(client).right, SIDEBAR_WIDTH);
        assert_eq!(ui.sidebar_paint_rect(client).right, SIDEBAR_WIDTH + 1);
        // A narrow client clamps the extra column instead of invalidating
        // outside the window.
        let narrow = RECT { left: 0, top: 0, right: SIDEBAR_WIDTH, bottom: 600 };
        assert_eq!(ui.sidebar_paint_rect(narrow).right, SIDEBAR_WIDTH);
        ui.mouse_move(0, 240);
        finish_sidebar_animation(&mut ui);
        assert!(ui.mouse_leave());
        let animation = ui.sidebar_animation.as_mut().unwrap();
        animation.started = Instant::now() - SIDEBAR_DURATION;
        assert_eq!(ui.sidebar_dirty_rect(client).unwrap().right, SIDEBAR_WIDTH + 1);
    }

    #[test]
    fn pointer_can_reopen_the_visible_part_of_a_closing_sidebar() {
        let mut ui = launcher(96);
        ui.mouse_move(0, 60);
        finish_sidebar_animation(&mut ui);
        ui.mouse_leave();
        assert!(ui.mouse_move(40, 60));
        assert!(ui.sidebar_visible);
    }

    #[test]
    fn hover_reaches_target_without_overshoot() {
        let now = Instant::now();
        let animation = HoverAnimation { from: 0.0, target: 1.0, started: now };
        assert_eq!(animation.value(now), 0.0);
        let mut previous = 0.0;
        for millis in 0..=240 {
            let value = animation.value(now + Duration::from_millis(millis));
            assert!(value >= previous && value <= 1.0);
            previous = value;
        }
        assert_eq!(animation.value(now + HOVER_DURATION), 1.0);
        assert!(!animation.active(now + HOVER_DURATION));
    }

    #[test]
    fn reversing_hover_starts_at_the_displayed_size() {
        let now = Instant::now();
        let entering = HoverAnimation { from: 0.0, target: 1.0, started: now };
        let reversed_at = now + Duration::from_millis(60);
        let leaving = HoverAnimation { from: entering.value(reversed_at), target: 0.0, started: reversed_at };
        assert_eq!(leaving.value(reversed_at), entering.value(reversed_at));
        assert!(leaving.value(reversed_at + Duration::from_millis(30)) < leaving.from);
        assert_eq!(leaving.value(reversed_at + HOVER_DURATION), 0.0);
    }

    #[test]
    fn generated_tile_color_is_stable_when_name_changes() {
        let mut item = Item { id: "stable-id".to_string(), ..Item::default() };
        let before = item_tile_color(&item);
        item.name = "renamed".to_string();
        assert_eq!(item_tile_color(&item), before);
    }
}
