use windows_sys::Win32::Foundation::RECT;

use crate::search::model::SearchSettings;
use crate::search::panel::px;
use crate::search::settings::model::{FieldId, SettingsState};
use crate::web_icons::WebIconSource;

pub const PAGE_COUNT: usize = 5;
pub const NAV_LABELS: [&str; PAGE_COUNT] = ["壁纸", "搜索引擎", "图标", "快捷键", "数据"];
pub const PAGE_TITLES: [&str; PAGE_COUNT] = ["壁纸", "搜索引擎", "图标", "快捷键", "数据"];
pub const PAGE_HINTS: [&str; PAGE_COUNT] = [
    "选一张图作为面板的底，调整圆角、压暗与尺寸。",
    "维护搜索引擎、别名与图标，面板会按这里的顺序排列。",
    "调整引擎图标的显示大小、圆角与自动获取来源。",
    "设置唤出搜索面板的全局快捷键，以及唤出时的行为。",
    "恢复默认设置，或查看搜索配置与资源保存的位置。",
];
pub const FIT_OPTIONS: [&str; 3] = ["填充", "适应", "拉伸"];
pub const FIT_KEYS: [&str; 3] = ["cover", "contain", "stretch"];
pub const SIZE_MODE_OPTIONS: [&str; 2] = ["跟随壁纸", "固定尺寸"];
pub const SIZE_MODE_KEYS: [&str; 2] = ["wallpaper", "fixed"];
pub const ICON_SOURCE_LABELS: [&str; 3] = ["Favicons.page", "Twenty Icons", "Google"];

pub const WINDOW_LOGICAL_W: i32 = 1280;
pub const WINDOW_LOGICAL_H: i32 = 720;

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
    ResetAll,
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
    Field(FieldId),
}

pub struct Layout {
    pub scale: f32,
    pub client_w: i32,
    pub client_h: i32,
    pub nav_header: RECT,
    pub nav: [RECT; PAGE_COUNT],
    pub title: RECT,
    pub hint: RECT,
    /// Full body area to the right of the navigation column.
    pub content: RECT,
    /// Left column (wallpaper presets, or the engine list).
    pub form: RECT,
    /// Centered column used by pages that have no preview stage.
    pub simple_form: RECT,
    /// Right column of the engine page: editor for the selected engine.
    pub engine_editor: RECT,
    pub stage: RECT,
    pub spec: RECT,
    pub footer_top: i32,
    pub cancel: RECT,
    pub save: RECT,
    pub message: RECT,
    pub row_h: i32,
}

impl Layout {
    pub fn px(&self, value: i32) -> i32 {
        px(self.scale, value)
    }
}

pub fn compute(client_w: i32, client_h: i32, scale: f32) -> Layout {
    let p = |value: i32| px(scale, value);
    let margin = p(24);
    let nav_w = p(196);
    let gap = p(18);
    let form_w = p(420);
    let footer_h = p(64);
    let footer_top = client_h - footer_h;

    let nav_x = margin;
    let nav_header = RECT { left: nav_x, top: p(22), right: nav_x + nav_w, bottom: p(54) };
    let nav_top = p(96);
    let nav_step = p(52);
    let nav_h = p(44);
    let nav = std::array::from_fn(|index| {
        let top = nav_top + index as i32 * nav_step;
        RECT { left: nav_x, top, right: nav_x + nav_w, bottom: top + nav_h }
    });

    let form_left = margin + nav_w + gap;
    let form_right = form_left + form_w;
    let title = RECT { left: form_left, top: p(22), right: client_w - margin, bottom: p(56) };
    let hint = RECT { left: form_left, top: p(58), right: client_w - margin, bottom: p(80) };
    let content = RECT { left: form_left, top: p(92), right: client_w - margin, bottom: footer_top - p(12) };
    let form = RECT { left: content.left, top: content.top, right: form_right, bottom: content.bottom };
    let engine_editor = RECT { left: form_right + gap, top: content.top, right: content.right, bottom: content.bottom };
    let simple_w = (content.right - content.left).min(p(760));
    let simple_left = content.left + ((content.right - content.left) - simple_w) / 2;
    let simple_form = RECT { left: simple_left, top: content.top, right: simple_left + simple_w, bottom: content.bottom };

    let stage_left = form_right + gap;
    let stage_right = client_w - margin;
    let stage_top = p(92);
    let spec_h = p(44);
    let stage_bottom = footer_top - p(12) - spec_h - p(8);
    let stage = RECT { left: stage_left, top: stage_top, right: stage_right, bottom: stage_bottom };
    let spec = RECT {
        left: stage_left,
        top: stage_bottom + p(8),
        right: stage_right,
        bottom: stage_bottom + p(8) + spec_h,
    };

    let button_w = p(96);
    let button_h = p(34);
    let button_top = footer_top + (footer_h - button_h) / 2;
    let save = RECT {
        left: client_w - margin - button_w,
        top: button_top,
        right: client_w - margin,
        bottom: button_top + button_h,
    };
    let cancel = RECT {
        left: save.left - p(10) - button_w,
        top: button_top,
        right: save.left - p(10),
        bottom: button_top + button_h,
    };
    let message = RECT {
        left: margin,
        top: footer_top + p(12),
        right: cancel.left - p(12),
        bottom: client_h - p(10),
    };

    Layout {
        scale,
        client_w,
        client_h,
        nav_header,
        nav,
        title,
        hint,
        content,
        form,
        simple_form,
        engine_editor,
        stage,
        spec,
        footer_top,
        cancel,
        save,
        message,
        row_h: p(58),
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
        right: (control.right - px(scale, 62)).max(control.left + px(scale, 20)),
        top: control.top,
        bottom: control.bottom,
    }
}

/// Preview tile and the three buttons of the engine icon picker.
pub fn icon_picker_rects(control: RECT, scale: f32) -> (RECT, [RECT; 3]) {
    let size = px(scale, 38).min((control.bottom - control.top).max(1));
    let tile_top = control.top + ((control.bottom - control.top) - size) / 2;
    let tile = RECT { left: control.left, top: tile_top, right: control.left + size, bottom: tile_top + size };
    let button_h = px(scale, 32).min((control.bottom - control.top).max(1));
    let button_top = control.top + ((control.bottom - control.top) - button_h) / 2;
    let button_w = px(scale, 76);
    let gap = px(scale, 6);
    let mut start = tile.right + px(scale, 10);
    let buttons = std::array::from_fn(|_| {
        let rect = RECT {
            left: start,
            top: button_top,
            right: start + button_w,
            bottom: button_top + button_h,
        };
        start += button_w + gap;
        rect
    });
    (tile, buttons)
}

pub enum WidgetKind {
    Toggle { target: Target, on: bool },
    Slider { target: Target, value: i32, min: i32, max: i32, display: String },
    Segment { segment: SegmentId, options: &'static [&'static str], selected: usize },
    Button { target: Target, label: String, primary: bool },
    Buttons { items: Vec<(Target, String)> },
    Note { text: String },
    Subheading { text: String },
    Field { id: FieldId },
    EngineRow { index: usize, selected: bool, enabled: bool },
    IconPicker { icon: Option<String>, busy: bool },
    WallpaperGrid { items: Vec<WallpaperItem> },
    IconSamples,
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
}

struct Builder {
    scale: f32,
    form: RECT,
    form_left: i32,
    form_right: i32,
    y: i32,
    start_y: i32,
    row_h: i32,
    widgets: Vec<Widget>,
    hits: Vec<(Target, RECT)>,
    fields: Vec<(FieldId, RECT, bool)>,
}

impl Builder {
    fn new(layout: &Layout, body: RECT, scroll: i32) -> Builder {
        let y = body.top - scroll + px(layout.scale, 8);
        Builder {
            scale: layout.scale,
            form: body,
            form_left: body.left,
            form_right: body.right - px(layout.scale, 12),
            y,
            start_y: y,
            row_h: layout.row_h,
            widgets: Vec::new(),
            hits: Vec::new(),
            fields: Vec::new(),
        }
    }

    fn max_scroll(&self) -> i32 {
        let content_height = self.y - self.start_y;
        let view_height = (self.form.bottom - self.form.top).max(1);
        (content_height - view_height).max(0)
    }

    fn px(&self, value: i32) -> i32 {
        px(self.scale, value)
    }

    fn clip(&self, rect: RECT) -> Option<RECT> {
        intersect(rect, self.form)
    }

    fn hit(&mut self, target: Target, rect: RECT) {
        if let Some(clipped) = self.clip(rect) {
            self.hits.push((target, clipped));
        }
    }

    fn subheading(&mut self, text: &str) {
        let height = self.px(34);
        let rect = RECT {
            left: self.form_left,
            top: self.y + self.px(6),
            right: self.form_right,
            bottom: self.y + height,
        };
        self.widgets.push(Widget {
            rect,
            control: rect,
            label: String::new(),
            kind: WidgetKind::Subheading { text: text.to_string() },
        });
        self.y += height;
    }

    fn note(&mut self, text: &str) {
        let height = self.px(34);
        let rect = RECT {
            left: self.form_left,
            top: self.y,
            right: self.form_right,
            bottom: self.y + height,
        };
        self.widgets.push(Widget {
            rect,
            control: rect,
            label: String::new(),
            kind: WidgetKind::Note { text: text.to_string() },
        });
        self.y += height;
    }

    fn row_rects(&mut self, control_w: i32, height: i32) -> (RECT, RECT) {
        let top = self.y;
        let bottom = top + height;
        let rect = RECT { left: self.form_left, top, right: self.form_right, bottom };
        let control = RECT {
            left: self.form_right - control_w,
            top: top + self.px(10),
            right: self.form_right,
            bottom: bottom - self.px(10),
        };
        self.y = bottom;
        (rect, control)
    }

    fn toggle_row(&mut self, label: &str, target: Target, on: bool) {
        let height = self.row_h;
        let (rect, control) = self.row_rects(self.px(46), height);
        self.hit(target, control);
        self.widgets.push(Widget {
            rect,
            control,
            label: label.to_string(),
            kind: WidgetKind::Toggle { target, on },
        });
    }

    fn slider_row(
        &mut self,
        label: &str,
        target: Target,
        value: i32,
        min: i32,
        max: i32,
        display: String,
    ) {
        let height = self.row_h;
        let (rect, control) = self.row_rects(self.px(190), height);
        let track = slider_track(control, self.scale);
        self.hit(target, track);
        self.widgets.push(Widget {
            rect,
            control,
            label: label.to_string(),
            kind: WidgetKind::Slider { target, value, min, max, display },
        });
    }

    fn segment_row(
        &mut self,
        label: &str,
        segment: SegmentId,
        options: &'static [&'static str],
        selected: usize,
    ) {
        let height = self.row_h;
        let (rect, control) = self.row_rects(self.px(250), height);
        let count = options.len().max(1) as i32;
        let width = (control.right - control.left) / count;
        for index in 0..options.len() {
            let option = RECT {
                left: control.left + index as i32 * width,
                top: control.top,
                right: if index + 1 == options.len() {
                    control.right
                } else {
                    control.left + (index as i32 + 1) * width
                },
                bottom: control.bottom,
            };
            self.hit(Target::Segment(segment, index), option);
        }
        self.widgets.push(Widget {
            rect,
            control,
            label: label.to_string(),
            kind: WidgetKind::Segment { segment, options, selected },
        });
    }

    fn button_row(&mut self, label: &str, target: Target, text: &str) {
        let height = self.row_h;
        let (rect, control) = self.row_rects(self.px(190), height);
        self.hit(target, control);
        self.widgets.push(Widget {
            rect,
            control,
            label: label.to_string(),
            kind: WidgetKind::Button { target, label: text.to_string(), primary: false },
        });
    }

    fn buttons_row(&mut self, items: &[(Target, &str)]) {
        let height = self.row_h;
        let (rect, control) = self.row_rects(self.form_right - self.form_left, height);
        let count = items.len().max(1) as i32;
        let gap = self.px(8);
        let total = control.right - control.left;
        let button_w = ((total - gap * (count - 1)) / count).min(self.px(160)).max(1);
        let mut left = control.left;
        for (target, _) in items {
            let button = RECT {
                left,
                top: control.top,
                right: left + button_w,
                bottom: control.bottom,
            };
            self.hit(*target, button);
            left += button_w + gap;
        }
        self.widgets.push(Widget {
            rect,
            control,
            label: String::new(),
            kind: WidgetKind::Buttons {
                items: items.iter().map(|(target, text)| (*target, (*text).to_string())).collect(),
            },
        });
    }

    fn field_row(&mut self, label: &str, id: FieldId) {
        let height = self.row_h;
        let (rect, control) = self.row_rects(self.px(268), height);
        let inset_x = self.px(10);
        let inset_y = self.px(7);
        let edit_rect = RECT {
            left: control.left + inset_x,
            top: control.top + inset_y,
            right: control.right - inset_x,
            bottom: control.bottom - inset_y,
        };
        let (clipped, visible) = match self.clip(edit_rect) {
            Some(clipped) if clipped.bottom - clipped.top >= edit_rect.bottom - edit_rect.top - self.px(2) => {
                (clipped, true)
            }
            _ => (edit_rect, false),
        };
        self.fields.push((id, clipped, visible));
        self.widgets.push(Widget {
            rect,
            control,
            label: label.to_string(),
            kind: WidgetKind::Field { id },
        });
    }

    fn icon_picker_row(&mut self, icon: Option<&str>, busy: bool) {
        let height = self.row_h;
        let control_w = (self.form_right - self.form_left - self.px(110)).max(self.px(160));
        let (rect, control) = self.row_rects(control_w, height);
        let (_tile, buttons) = icon_picker_rects(control, self.scale);
        self.hit(Target::Button(ButtonId::FetchIcon), buttons[0]);
        self.hit(Target::Button(ButtonId::PickIcon), buttons[1]);
        self.hit(Target::Button(ButtonId::ClearIcon), buttons[2]);
        self.widgets.push(Widget {
            rect,
            control,
            label: "图标".to_string(),
            kind: WidgetKind::IconPicker { icon: icon.map(|value| value.to_string()), busy },
        });
    }

    fn engine_row(&mut self, index: usize, selected: bool, enabled: bool) {
        let height = self.px(46);
        let rect = RECT {
            left: self.form_left,
            top: self.y,
            right: self.form_right,
            bottom: self.y + height,
        };
        self.hit(Target::EngineRow(index), rect);
        self.widgets.push(Widget {
            rect,
            control: rect,
            label: String::new(),
            kind: WidgetKind::EngineRow { index, selected, enabled },
        });
        self.y += height + self.px(2);
    }

    fn wallpaper_grid(&mut self, items: Vec<WallpaperItem>) {
        let gap = self.px(8);
        let inner_w = self.form_right - self.form_left;
        let cell_w = ((inner_w - gap * 2) / 3).max(1);
        let cell_h = self.px(58);
        let rows = items.len().div_ceil(3).max(1) as i32;
        let total_h = rows * cell_h + (rows - 1) * gap;
        let rect = RECT {
            left: self.form_left,
            top: self.y,
            right: self.form_right,
            bottom: self.y + total_h,
        };
        for index in 0..items.len() {
            let row = (index / 3) as i32;
            let column = (index % 3) as i32;
            let left = self.form_left + column * (cell_w + gap);
            let top = self.y + row * (cell_h + gap);
            let cell = RECT { left, top, right: left + cell_w, bottom: top + cell_h };
            self.hit(Target::WallpaperThumb(index), cell);
        }
        self.widgets.push(Widget {
            rect,
            control: rect,
            label: String::new(),
            kind: WidgetKind::WallpaperGrid { items },
        });
        self.y += total_h + self.px(6);
    }
}

pub fn build_page(state: &SettingsState, layout: &Layout) -> PageModel {
    // Only the wallpaper page keeps a preview stage; other pages use the full
    // width. The engine page additionally splits into a list and an editor.
    let body = match state.page {
        0 | 1 => layout.form,
        _ => layout.simple_form,
    };
    let mut main = Builder::new(layout, body, state.scroll);
    let mut side = if state.page == 1 {
        Some(Builder::new(layout, layout.engine_editor, 0))
    } else {
        None
    };
    let draft = &state.draft;
    match state.page {
        0 => {
            main.subheading("画布");
            main.buttons_row(&[
                (Target::Button(ButtonId::PickWallpaper), "更换图片"),
                (Target::Button(ButtonId::ClearWallpaper), "清除壁纸"),
            ]);
            let current = match draft.wallpaper.image.as_deref() {
                Some(reference) => format!(
                    "当前壁纸：{}",
                    std::path::Path::new(reference)
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or(reference)
                ),
                None => "当前未设置壁纸，面板使用内置渐变底。".to_string(),
            };
            main.note(&current);
            main.subheading("壁纸库");
            if state.wallpapers.is_empty() {
                main.note("壁纸目录里还没有图片，点击“更换图片”添加。");
            } else {
                let items: Vec<WallpaperItem> = state
                    .wallpapers
                    .iter()
                    .take(6)
                    .map(|reference| WallpaperItem {
                        reference: reference.clone(),
                        selected: draft.wallpaper.image.as_deref() == Some(reference.as_str()),
                    })
                    .collect();
                main.wallpaper_grid(items);
            }
            let fit_index = FIT_KEYS
                .iter()
                .position(|key| *key == draft.wallpaper.fit)
                .unwrap_or(0);
            main.segment_row(
                "适应方式",
                SegmentId::Fit,
                &FIT_OPTIONS,
                fit_index,
            );
            main.slider_row(
                "面板圆角",
                Target::Slider(SliderId::CornerRadius),
                draft.panel.corner_radius,
                0,
                48,
                format!("{} px", draft.panel.corner_radius),
            );
            main.slider_row(
                "壁纸压暗",
                Target::Slider(SliderId::Dim),
                draft.panel.dim,
                0,
                80,
                format!("{}%", draft.panel.dim),
            );
            let size_index = if draft.panel.size_mode == "fixed" { 1 } else { 0 };
            main.segment_row(
                "面板尺寸",
                SegmentId::SizeMode,
                &SIZE_MODE_OPTIONS,
                size_index,
            );
            if draft.panel.size_mode == "fixed" {
                main.field_row("面板宽度", FieldId::PanelWidth);
                main.field_row("面板高度", FieldId::PanelHeight);
                main.note("单位为逻辑像素，保存后按系统缩放生效。");
            }
        }
        1 => {
            // Left column: the full engine list plus list-level actions.
            main.subheading("引擎列表");
            for (index, engine) in draft.engines.iter().enumerate() {
                main.engine_row(
                    index,
                    state.selected_engine == Some(index),
                    engine.enabled,
                );
            }
            main.buttons_row(&[
                (Target::Button(ButtonId::NewEngine), "添加引擎"),
                (Target::Button(ButtonId::ResetEngines), "恢复默认"),
                (Target::Button(ButtonId::ImportLegacy), "导入旧版…"),
            ]);
            main.note("面板里输入 @别名 可筛选引擎；Ctrl+点击可多选。");

            // Right column: editor for the selected engine, always visible.
            if let Some(editor) = side.as_mut() {
                editor.subheading("编辑所选引擎");
                if let Some(engine) = state.selected_engine() {
                    editor.field_row("名称", FieldId::EngineName);
                    editor.field_row("搜索 URL", FieldId::EngineUrl);
                    editor.field_row("别名", FieldId::EngineFilters);
                    editor.icon_picker_row(
                        engine.icon.as_deref(),
                        state.fetch_busy.is_some(),
                    );
                    let toggle_label = if engine.enabled { "停用" } else { "启用" };
                    editor.buttons_row(&[
                        (Target::Button(ButtonId::ToggleEngineEnabled), toggle_label),
                        (Target::Button(ButtonId::MoveEngineUp), "上移"),
                        (Target::Button(ButtonId::MoveEngineDown), "下移"),
                        (Target::Button(ButtonId::DeleteEngine), "删除"),
                    ]);
                    editor.note("搜索 URL 里的 %s 会被替换为关键词；别名用空格分隔。");
                } else {
                    editor.note("从左侧选择一个引擎进行编辑，或点击“添加引擎”。");
                }
            }
        }
        2 => {
            main.subheading("图标外观");
            main.slider_row(
                "图标大小",
                Target::Slider(SliderId::IconSize),
                draft.icon.size,
                24,
                64,
                format!("{} px", draft.icon.size),
            );
            main.slider_row(
                "图标圆角",
                Target::Slider(SliderId::IconRadius),
                draft.icon.radius,
                0,
                32,
                format!("{} px", draft.icon.radius),
            );
            main.subheading("预览");
            let sample_rect = RECT {
                left: main.form_left,
                top: main.y + main.px(26),
                right: main.form_right,
                bottom: main.y + main.px(92),
            };
            let rect = RECT {
                left: main.form_left,
                top: main.y,
                right: main.form_right,
                bottom: main.y + main.px(96),
            };
            main.widgets.push(Widget {
                rect,
                control: sample_rect,
                label: "前 6 个启用的引擎".to_string(),
                kind: WidgetKind::IconSamples,
            });
            main.y += main.px(98);
            main.subheading("图标来源");
            let source_index = WebIconSource::ALL
                .iter()
                .position(|source| *source == draft.icon.source())
                .unwrap_or(0);
            main.segment_row(
                "获取来源",
                SegmentId::IconSource,
                &ICON_SOURCE_LABELS,
                source_index,
            );
            main.note(draft.icon.source().hint());
            main.buttons_row(&[(Target::Button(ButtonId::FillMissingIcons), "补全缺失图标")]);
            main.note("在引擎编辑页点击“自动获取”可单独抓取当前引擎的图标。");
        }
        3 => {
            main.subheading("唤出");
            let hotkey_label = if state.capturing {
                "请按组合键…".to_string()
            } else {
                draft.hotkey.label()
            };
            main.button_row(
                "唤出快捷键",
                Target::Button(ButtonId::CaptureHotkey),
                &hotkey_label,
            );
            main.note("点击按钮后按下新的组合键，Esc 取消捕获；需要包含 Ctrl 或 Alt。");
            main.toggle_row(
                "唤出时自动复制选中文本",
                Target::Toggle(ToggleId::AutoCopy),
                draft.auto_copy_selection,
            );
            main.note("开启后会向前台窗口发送一次 Ctrl+C 并带入选中文本，在终端或游戏中可关闭。");
        }
        _ => {
            main.subheading("存储位置");
            main.note(&format!("配置文件：{}", state.search_file_text));
            main.note(&format!("资源目录：{}", state.assets_dir_text));
            main.note("配置改动在点击“保存设置”后写入，自动保留最近 3 份备份。");
            main.buttons_row(&[(Target::Button(ButtonId::OpenDataDir), "打开数据目录")]);
            main.subheading("重置");
            main.note("恢复默认会重置壁纸、引擎、图标与快捷键，保存设置后生效。");
            main.buttons_row(&[(Target::Button(ButtonId::ResetAll), "恢复默认设置")]);
        }
    }
    let max_scroll = main.max_scroll();
    let mut widgets = main.widgets;
    let mut hits = main.hits;
    let mut fields = main.fields;
    if let Some(editor) = side {
        widgets.extend(editor.widgets);
        hits.extend(editor.hits);
        fields.extend(editor.fields);
    }
    PageModel {
        widgets,
        hits,
        fields,
        max_scroll,
    }
}

/// Computes the preview panel rectangle inside the stage, the preview UI scale
/// and the logical panel size it represents.
pub fn preview_rect(
    layout: &Layout,
    draft: &SearchSettings,
    wallpaper_dims: Option<(u32, u32)>,
) -> (RECT, f32, i32, i32) {
    let pad = layout.px(16);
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
            "search/wallpapers/default.jpg".into(),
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
            assert!(layout.nav.iter().all(|rect| rect.left >= 0 && rect.right <= width));
            assert!(layout.nav.windows(2).all(|pair| pair[0].bottom <= pair[1].top));
            assert!(layout.form.right < layout.stage.left);
            assert!(layout.content.left <= layout.form.left && layout.form.right < layout.engine_editor.left);
            assert!(layout.engine_editor.right <= width && layout.engine_editor.bottom < layout.footer_top);
            assert!(layout.stage.right <= width && layout.stage.bottom < layout.spec.top);
            assert!(layout.spec.bottom < layout.footer_top);
            assert!(layout.cancel.right <= layout.save.left && layout.save.right <= width);
            assert!(layout.message.right <= layout.cancel.left);
            let (preview, preview_scale, logical_w, _) =
                preview_rect(&layout, &SearchSettings::default(), Some((1096, 728)));
            assert!(preview.left >= layout.stage.left && preview.right <= layout.stage.right);
            assert!(preview.top >= layout.stage.top && preview.bottom <= layout.stage.bottom);
            assert!(preview_scale > 0.0 && logical_w == 1096);
        }
    }

    #[test]
    fn page_hits_stay_inside_the_form_and_expose_expected_targets() {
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
                    assert!(rect.left >= layout.content.left && rect.right <= layout.content.right, "{target:?} inside body horizontally");
                    assert!(rect.top >= layout.content.top && rect.bottom <= layout.content.bottom, "{target:?} clipped to body vertically");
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
        // The list overflows and scrolls independently; the editor column on
        // the right is always visible without scrolling.
        assert!(first.max_scroll > 0, "24 engines overflow the viewport ({row_count})");
        assert!(first.hits.iter().any(|(target, _)| *target == Target::Button(ButtonId::FetchIcon)));
        for field in [FieldId::EngineName, FieldId::EngineUrl, FieldId::EngineFilters] {
            assert!(first
                .fields
                .iter()
                .any(|(id, rect, visible)| *id == field && *visible && rect.left >= layout.engine_editor.left));
        }
        state.scroll = first.max_scroll;
        let model = build_page(&state, &layout);
        assert!(model
            .hits
            .iter()
            .any(|(target, _)| *target == Target::Button(ButtonId::NewEngine)));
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
}
