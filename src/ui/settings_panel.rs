use super::*;
use crate::models::{HotkeySettings, IconSettings, Settings};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsColor { Clock, Shadow, Name }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsAction { Close, Save, PickBackground, PickColor(SettingsColor), Import, Export, ExportDiagnostics, Reset }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Number { SidebarWidth, ClockSize, Blur, ShadowY, ShadowOpacity, Size, Radius, Opacity, Gap, NameSize, Width }

impl Number {
    fn range(self) -> (i32, i32) {
        match self {
            Self::SidebarWidth => (96, 320), Self::ClockSize => (16, 320), Self::Blur => (0, 80), Self::ShadowY => (0, 40),
            Self::ShadowOpacity | Self::Opacity => (0, 100), Self::Size => (20, 200),
            Self::Radius => (0, 100), Self::Gap => (0, 240), Self::NameSize => (8, 48), Self::Width => (40, 100),
        }
    }
    fn value(self, s: &Settings) -> i32 {
        let c = &s.theme.clock; let i = &s.theme.icon;
        match self {
            Self::SidebarWidth => s.theme.sidebar_width, Self::ClockSize => c.size_px(), Self::Blur => c.shadow_blur,
            Self::ShadowY => c.shadow_y, Self::ShadowOpacity => c.shadow_opacity, Self::Size => i.size,
            Self::Radius => i.radius, Self::Opacity => (i.opacity * 100.0).round() as i32,
            Self::Gap => i.gap, Self::NameSize => i.name_size, Self::Width => i.max_width,
        }
    }
    fn set(self, s: &mut Settings, value: i32) {
        let (min, max) = self.range(); let value = value.clamp(min, max);
        let c = &mut s.theme.clock; let i = &mut s.theme.icon;
        match self {
            Self::SidebarWidth => s.theme.sidebar_width = value, Self::ClockSize => c.set_size_px(value), Self::Blur => c.shadow_blur = value,
            Self::ShadowY => c.shadow_y = value, Self::ShadowOpacity => c.shadow_opacity = value,
            Self::Size => i.size = value, Self::Radius => i.radius = value,
            Self::Opacity => i.opacity = value as f64 / 100.0, Self::Gap => i.gap = value,
            Self::NameSize => i.name_size = value, Self::Width => i.max_width = value,
        }
    }
    fn label(self, s: &Settings) -> String {
        let value = self.value(s);
        match self {
            Self::Opacity | Self::ShadowOpacity | Self::Width => format!("{value}%"),
            _ => format!("{value} px"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launcher(dpi: u32) -> LauncherUi {
        let data = AppData { settings: Settings::default(), library: Library::default(),
            paths: crate::storage::StoragePaths::discover().unwrap() };
        LauncherUi::new(&data,dpi)
    }

    #[test]
    fn setting_drafts_isolate_desktop_gestures_and_cancel_without_modifying_source() {
        let source = Settings::default();
        let mut ui = launcher(96);
        ui.open_settings(&source);
        ui.activate_settings_target(Target::Dark);
        assert_eq!(ui.settings_draft().unwrap().theme.mode,"dark");
        assert_eq!(source.theme.mode,"light");
        assert!(ui.modal_active());
        assert!(!ui.pointer_down(100,250,false,false));
        assert!(!ui.pointer_active());
        ui.close_settings();
        assert!(!ui.modal_active());
        ui.open_settings(&source);
        assert_eq!(ui.settings_draft().unwrap().theme.mode,"light");
    }

    #[test]
    fn settings_layout_scrolling_and_keyboard_reach_all_controls_at_multiple_dpi() {
        for dpi in [96,144,192] {
            for (width,height) in [(480,360),(620,420),(800,600),(1200,900),(3840,2160)] {
                let mut ui = launcher(dpi);
                ui.open_settings(&Settings::default());
                ui.activate_settings_target(Target::Page(2));
                let client = RECT { left: 0, top: 0, right: width, bottom: height };
                let layout = ui.settings_layout(client);
                assert!(layout.panel.left >= 0);
                let panel_width = layout.panel.right-layout.panel.left;
                assert!(panel_width >= width*33/100 && panel_width <= width);
                assert!(layout.viewport.top < layout.viewport.bottom);
                assert!(layout.cancel.left >= layout.panel.left);
                assert!(layout.save.bottom <= height);
                assert!(layout.nav.iter().all(|r| r.bottom < layout.viewport.bottom));
                // Pages stack in one column, left of the scrolling content.
                assert!(layout.nav.windows(2).all(|pair| pair[0].left == pair[1].left
                    && pair[0].right == pair[1].right && pair[0].bottom <= pair[1].top));
                assert!(layout.nav.iter().all(|r| r.right < layout.viewport.left));
                for page in 0..4 {
                    for (index,row) in rows(page).iter().enumerate() {
                        let rect = ui.settings_row_rect(&layout,index);
                        let control = ui.settings_control(rect,row.target);
                        assert!(control.left >= rect.left && control.right <= rect.right);
                        assert!(control.top >= rect.top && control.bottom < rect.bottom);
                        if rect.right-rect.left < ui.px(460) {
                            assert!(control.top >= rect.top+ui.px(30));
                        }
                        if let Target::Number(_) = row.target {
                            let track = ui.settings_slider_track(control);
                            assert!(track.left < track.right && track.right < control.right);
                        }
                    }
                }
                ui.settings_wheel(-12000,client);
                let max = ui.settings_max_scroll(&layout);
                assert_eq!(ui.settings_panel.as_ref().unwrap().scroll,max);
                let targets = ui.settings_targets(&layout);
                assert!(targets.iter().any(|(t,_)| *t == Target::ResetIcons));
                ui.settings_panel.as_mut().unwrap().focus = Some(Target::Number(Number::Size));
                ui.settings_key(0x23,0,client);
                assert_eq!(ui.settings_draft().unwrap().theme.icon.size,200);
                ui.settings_key(0x24,0,client);
                assert_eq!(ui.settings_draft().unwrap().theme.icon.size,20);
                for _ in 0..16 { ui.settings_key(9,0,client); }
                assert!(ui.settings_panel.as_ref().unwrap().focus.is_some());
            }
        }
    }

    #[test]
    fn clock_controls_preserve_legacy_size_and_adjust_one_pixel_per_keypress() {
        let mut source = Settings::default();
        source.theme.clock.size = 4.5;
        let mut ui = launcher(144);
        ui.open_settings(&source);
        ui.activate_settings_target(Target::Page(1));
        ui.settings_panel.as_mut().unwrap().focus = Some(Target::Number(Number::ClockSize));
        let client = RECT { left: 0, top: 0, right: 1800, bottom: 1200 };
        assert_eq!(Number::ClockSize.label(&ui.settings_draft().unwrap()),"72 px");
        ui.settings_key(0x27,0,client);
        assert_eq!(ui.settings_draft().unwrap().theme.clock.size_px(),73);
        ui.settings_key(0x25,0,client);
        assert_eq!(ui.settings_draft().unwrap().theme.clock.size,4.5);
        ui.settings_key(0x23,0,client);
        assert_eq!(ui.settings_draft().unwrap().theme.clock.size_px(),320);
        ui.settings_key(0x24,0,client);
        assert_eq!(ui.settings_draft().unwrap().theme.clock.size_px(),16);
        assert_eq!(source.theme.clock.size,4.5);
    }

    #[test]
    fn sidebar_width_draft_cancel_and_apply_keep_slide_and_hits_in_sync() {
        for dpi in [96,144,192] {
            let mut ui = launcher(dpi);
            let source = Settings::default();
            ui.open_settings(&source);
            Number::SidebarWidth.set(&mut ui.settings_panel.as_mut().unwrap().draft,240);
            assert_eq!(ui.sidebar_width,112);
            ui.close_settings();
            assert_eq!(ui.sidebar_width,112);
            ui.open_settings(&source);
            assert_eq!(Number::SidebarWidth.value(&ui.settings_draft().unwrap()),112);
            Number::SidebarWidth.set(&mut ui.settings_panel.as_mut().unwrap().draft,240);
            let draft = ui.settings_draft().unwrap();
            ui.apply_theme(&draft.theme);
            ui.close_settings();
            let client = RECT { left: 0, top: 0, right: 1200, bottom: 900 };
            assert_eq!(ui.sidebar_rect(client).right,ui.px(240));
            assert_eq!(ui.sidebar_offset(Instant::now()),-ui.px(240));
            let now = Instant::now();
            ui.set_sidebar_visible(true,now);
            let visible = now+SIDEBAR_DURATION;
            assert_eq!(ui.sidebar_offset(visible),0);
            assert!(ui.sidebar_contains_at(ui.px(239),10,visible));
            assert!(!ui.sidebar_contains_at(ui.px(240),10,visible));
            assert!(ui.sidebar_blocks_drop(ui.px(239),10));
            assert!(!ui.sidebar_blocks_drop(ui.px(240),10));
            ui.hide_sidebar();
            assert!(!ui.sidebar_contains_at(0,10,Instant::now()));
        }
    }

    #[test]
    fn slider_capture_and_hotkey_recording_handle_bounds_and_escape() {
        let mut ui = launcher(96);
        ui.open_settings(&Settings::default());
        let client = RECT { left: 0, top: 0, right: 900, bottom: 700 };
        ui.activate_settings_target(Target::Page(2));
        let layout = ui.settings_layout(client);
        let rect = ui.settings_control(ui.settings_row_rect(&layout,0),Target::Number(Number::Size));
        ui.settings_click(rect.left+10,(rect.top+rect.bottom)/2,client);
        assert!(ui.settings_dragging());
        ui.settings_mouse_move(-100,0,client);
        assert_eq!(ui.settings_draft().unwrap().theme.icon.size,20);
        ui.settings_mouse_move(2000,0,client);
        assert_eq!(ui.settings_draft().unwrap().theme.icon.size,200);
        ui.settings_pointer_up();
        assert!(!ui.settings_dragging());
        ui.activate_settings_target(Target::Capture);
        ui.settings_key(0x41,0,client);
        assert!(ui.settings_capturing());
        ui.settings_key(0x4b,6,client);
        assert!(!ui.settings_capturing());
        assert_eq!(ui.settings_draft().unwrap().hotkey.label(),"Ctrl + Shift + K");
        ui.activate_settings_target(Target::Capture);
        assert_eq!(ui.settings_key(0x1b,0,client),None);
        assert!(ui.settings_active());
        assert_eq!(ui.settings_key(0x1b,0,client),Some(SettingsAction::Close));
    }

    #[test]
    fn radius_scope_can_limit_rounding_to_website_icons() {
        let mut ui = launcher(96);
        ui.open_settings(&Settings::default());
        ui.activate_settings_target(Target::Page(2));
        let icon = ui.settings_draft().unwrap().theme.icon;
        assert_eq!(icon.radius_for("file"),16);
        assert_eq!(icon.radius_for("url"),16);
        ui.activate_settings_target(Target::RadiusWebOnly);
        let icon = ui.settings_draft().unwrap().theme.icon;
        assert_eq!(icon.radius_scope,"web");
        assert_eq!(icon.radius_for("file"),0);
        assert_eq!(icon.radius_for("folder"),0);
        assert_eq!(icon.radius_for("url"),16);
        ui.activate_settings_target(Target::RadiusWebOnly);
        assert_eq!(ui.settings_draft().unwrap().theme.icon.radius_for("file"),16);
    }

    #[test]
    fn data_page_offers_diagnostics_export() {
        let mut ui = launcher(96);
        ui.open_settings(&Settings::default());
        ui.activate_settings_target(Target::Page(3));
        let client = RECT { left: 0, top: 0, right: 1200, bottom: 900 };
        let layout = ui.settings_layout(client);
        let targets = ui.settings_targets(&layout);
        let (_, rect) = targets.iter()
            .find(|(target, _)| *target == Target::Action(SettingsAction::ExportDiagnostics))
            .expect("diagnostics export button");
        assert_eq!(
            ui.settings_click((rect.left+rect.right)/2, (rect.top+rect.bottom)/2, client),
            Some(SettingsAction::ExportDiagnostics)
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target { Page(usize), Action(SettingsAction), Dark, Clock, Shadow, Names, RadiusWebOnly, Number(Number),
    ClearBackground, DefaultNames, ResetIcons, Capture }
struct Row { label: &'static str, target: Target }

fn rows(page: usize) -> Vec<Row> {
    use self::Number::{SidebarWidth, ClockSize, Blur, ShadowY, ShadowOpacity, Size, Radius, Opacity, Gap, NameSize, Width};
    use SettingsAction::*; use Target::*;
    let entries = match page {
        0 => vec![("深色模式", Dark), ("背景图片", Action(PickBackground)),
            ("当前背景", ClearBackground), ("左侧栏宽度", Number(SidebarWidth)), ("显示 / 隐藏热键", Capture)],
        1 => vec![("显示时钟", Clock), ("时钟大小", Number(ClockSize)),
            ("时钟颜色", Action(PickColor(SettingsColor::Clock))), ("显示阴影", Shadow),
            ("阴影模糊", Number(Blur)), ("阴影下移", Number(ShadowY)),
            ("阴影不透明度", Number(ShadowOpacity)), ("阴影颜色", Action(PickColor(SettingsColor::Shadow)))],
        2 => vec![("图标大小", Number(Size)), ("图标圆角", Number(Radius)), ("圆角仅用于网页图标", RadiusWebOnly),
            ("图标不透明度", Number(Opacity)),
            ("图标间距", Number(Gap)), ("网格最大宽度", Number(Width)), ("显示项目名称", Names),
            ("名称字号", Number(NameSize)), ("名称颜色", Action(PickColor(SettingsColor::Name))),
            ("名称颜色跟随主题", DefaultNames), ("恢复默认图标设置", ResetIcons)],
        _ => vec![("导出设置和背景", Action(Export)), ("导入设置和背景", Action(Import)),
            ("导出诊断信息", Action(ExportDiagnostics)), ("恢复默认设置", Action(Reset))],
    };
    entries.into_iter().map(|(label, target)| Row { label, target }).collect()
}

struct Layout { panel: RECT, nav: Vec<RECT>, viewport: RECT, cancel: RECT, save: RECT, close: RECT, row_height: i32 }
pub(super) struct SettingsPanel {
    pub draft: Settings,
    page: usize, scroll: i32, focus: Option<Target>, hover: Option<Target>,
    drag: Option<(Number, RECT)>, capturing: bool, pub error: String,
}
impl SettingsPanel {
    fn new(draft: Settings) -> Self {
        Self { draft, page: 0, scroll: 0, focus: Some(Target::Page(0)), hover: None,
            drag: None, capturing: false, error: String::new() }
    }
}

impl LauncherUi {
    pub fn settings_active(&self) -> bool { self.settings_panel.is_some() }
    pub fn settings_capturing(&self) -> bool { self.settings_panel.as_ref().is_some_and(|p| p.capturing) }
    pub fn settings_mouse_leave(&mut self) -> bool {
        self.settings_panel.as_mut().is_some_and(|p| p.hover.take().is_some())
    }
    pub fn open_settings(&mut self, settings: &Settings) {
        self.cancel_group_transition();
        self.cancel_pointer(); self.reset_hover(); self.hide_sidebar();
        self.settings_panel = Some(SettingsPanel::new(settings.clone()));
    }
    pub fn close_settings(&mut self) { self.settings_panel = None; }
    pub fn settings_draft(&self) -> Option<Settings> { self.settings_panel.as_ref().map(|p| p.draft.clone()) }
    pub fn replace_settings_draft(&mut self, settings: Settings) {
        if let Some(p) = self.settings_panel.as_mut() { p.draft = settings; p.error.clear(); p.capturing = false; }
    }
    pub fn settings_message(&mut self, message: String) {
        if let Some(p) = self.settings_panel.as_mut() { p.error = message; }
    }
    pub fn settings_color(&self, color: SettingsColor) -> String {
        let Some(p) = self.settings_panel.as_ref() else { return String::new(); };
        match color { SettingsColor::Clock => p.draft.theme.clock.color.clone(),
            SettingsColor::Shadow => p.draft.theme.clock.shadow_color.clone(),
            SettingsColor::Name => p.draft.theme.icon.name_color.clone() }
    }
    pub fn set_settings_color(&mut self, color: SettingsColor, value: String) {
        if let Some(p) = self.settings_panel.as_mut() {
            match color { SettingsColor::Clock => p.draft.theme.clock.color = value,
                SettingsColor::Shadow => p.draft.theme.clock.shadow_color = value,
                SettingsColor::Name => p.draft.theme.icon.name_color = value }
        }
    }
    pub fn set_settings_background(&mut self, path: String) {
        if let Some(p) = self.settings_panel.as_mut() { p.draft.theme.background_image = Some(path); p.error.clear(); }
    }
    fn settings_layout(&self, client: RECT) -> Layout {
        // 33% of the window, widened only when the vertical navigation would
        // squeeze the controls, and never past 60% so the desktop stays visible.
        let client_width = (client.right-client.left).max(1);
        let width = (client_width*33/100).max(self.px(680).min(client_width*6/10)).min(client_width);
        let panel = RECT { left: client.right - width, top: 0, right: client.right, bottom: client.bottom };
        let margin = self.px(22).min(width / 20);
        let header = self.px(76).min(client.bottom/6);
        let footer_height = self.px(92).min(client.bottom/4);
        let footer = client.bottom-footer_height;
        let button_gap = self.px(12);
        let button_width = self.px(100).min((width-margin*2-button_gap).max(2)/2);
        // The four pages keep a single vertical column left of the content.
        let nav_width = self.px(152).min((width-margin*2).max(1)*42/100);
        let content_left = panel.left+nav_width+margin;
        let content_right = client.right-margin;
        let stacked_rows = content_right-content_left-self.px(12) < self.px(460);
        let viewport_bottom = footer-self.px(6);
        let nav_top = header+self.px(18);
        let nav_step = ((viewport_bottom-nav_top).max(4)/4).min(self.px(52)).max(1);
        let nav_height = (nav_step-self.px(8)).min(self.px(44)).max(1);
        let nav = (0..4).map(|index| RECT { left: panel.left+margin,
            top: nav_top+index*nav_step, right: panel.left+nav_width-self.px(12),
            bottom: nav_top+index*nav_step+nav_height }).collect();
        Layout { panel, nav,
            viewport: RECT { left: content_left, top: nav_top, right: content_right, bottom: viewport_bottom },
            cancel: RECT { left: client.right-margin-button_width*2-button_gap, top: footer+footer_height*44/100,
                right: client.right-margin-button_width-button_gap, bottom: footer+footer_height*86/100 },
            save: RECT { left: client.right-margin-button_width, top: footer+footer_height*44/100,
                right: client.right-margin, bottom: footer+footer_height*86/100 },
            close: RECT { left: client.right-margin-self.px(36), top: header/4,
                right: client.right-margin, bottom: header*3/4 },
            row_height: self.px(if stacked_rows { 86 } else { 68 }) }
    }
    fn settings_max_scroll(&self, layout: &Layout) -> i32 {
        let count = self.settings_panel.as_ref().map(|p| rows(p.page).len()).unwrap_or(0);
        (self.px(78) + count as i32 * layout.row_height - (layout.viewport.bottom-layout.viewport.top)).max(0)
    }
    fn settings_row_rect(&self, layout: &Layout, index: usize) -> RECT {
        let scroll = self.settings_panel.as_ref().map(|p| p.scroll).unwrap_or(0);
        let top = layout.viewport.top+self.px(78)+index as i32*layout.row_height-scroll;
        RECT { left: layout.viewport.left, top, right: layout.viewport.right-self.px(12), bottom: top+layout.row_height }
    }
    fn settings_control(&self, rect: RECT, target: Target) -> RECT {
        let width = rect.right-rect.left;
        if width < self.px(460) {
            return RECT { left: if matches!(target,Target::Dark | Target::Clock | Target::Shadow | Target::Names
                    | Target::RadiusWebOnly) {
                    rect.right-self.px(46).min(width)
                } else { rect.left }, right: rect.right,
                top: rect.top+self.px(34), bottom: rect.top+self.px(70) };
        }
        let control_width = match target { Target::Number(_) => width*48/100,
            Target::Dark | Target::Clock | Target::Shadow | Target::Names | Target::RadiusWebOnly => self.px(46),
            _ => self.px(182).min(width*52/100) };
        RECT { left: rect.right-control_width, right: rect.right, top: rect.top+self.px(13), bottom: rect.top+self.px(49) }
    }
    fn settings_targets(&self, layout: &Layout) -> Vec<(Target, RECT)> {
        let mut targets: Vec<_> = layout.nav.iter().enumerate().map(|(i,r)| (Target::Page(i), *r)).collect();
        if let Some(p) = self.settings_panel.as_ref() {
            for (index,row) in rows(p.page).iter().enumerate() {
                let rect = self.settings_row_rect(layout, index);
                if let Some(visible) = intersect_rect(self.settings_control(rect,row.target), layout.viewport) {
                    targets.push((row.target,visible));
                }
            }
        }
        targets.push((Target::Action(SettingsAction::Close), layout.cancel));
        targets.push((Target::Action(SettingsAction::Save), layout.save));
        targets
    }
    pub fn settings_wheel(&mut self, delta: i32, client: RECT) -> bool {
        let layout = self.settings_layout(client); let max = self.settings_max_scroll(&layout);
        let amount = self.px(48) * delta / 120;
        let Some(p) = self.settings_panel.as_mut() else { return false; };
        let next = (p.scroll-amount).clamp(0,max);
        if next == p.scroll { return false; } p.scroll = next; p.hover = None; true
    }
    pub fn settings_dragging(&self) -> bool { self.settings_panel.as_ref().is_some_and(|p| p.drag.is_some()) }
    pub fn settings_pointer_up(&mut self) { if let Some(p) = self.settings_panel.as_mut() { p.drag = None; } }
    pub fn settings_mouse_move(&mut self, x: i32, y: i32, client: RECT) -> bool {
        if let Some((number, track)) = self.settings_panel.as_ref().and_then(|p| p.drag) {
            self.settings_set_slider(number,track,x); return true;
        }
        let layout = self.settings_layout(client);
        let hover = self.settings_targets(&layout).iter().find(|(_,r)| point_in_rect(x,y,*r)).map(|(t,_)| *t);
        let Some(p) = self.settings_panel.as_mut() else { return false; };
        if p.hover == hover { return false; } p.hover = hover; true
    }
    fn settings_slider_track(&self, control: RECT) -> RECT {
        RECT { right: control.right-self.px(76).min((control.right-control.left)*55/100), ..control }
    }
    fn settings_set_slider(&mut self, number: Number, track: RECT, x: i32) {
        let (min,max) = number.range();
        let fraction = (x-track.left) as f64 / (track.right-track.left).max(1) as f64;
        let value = min + (fraction.clamp(0.0,1.0)*(max-min) as f64).round() as i32;
        if let Some(p) = self.settings_panel.as_mut() { number.set(&mut p.draft,value); }
    }
    pub fn settings_click(&mut self, x: i32, y: i32, client: RECT) -> Option<SettingsAction> {
        let layout = self.settings_layout(client);
        if point_in_rect(x,y,layout.close) { return Some(SettingsAction::Close); }
        let (target,rect) = self.settings_targets(&layout).into_iter().find(|(_,r)| point_in_rect(x,y,*r))?;
        self.settings_panel.as_mut()?.focus = Some(target);
        if let Target::Number(number) = target {
            let track = self.settings_slider_track(rect);
            self.settings_panel.as_mut()?.drag = Some((number,track));
            self.settings_set_slider(number,track,x); return None;
        }
        self.activate_settings_target(target)
    }
    fn activate_settings_target(&mut self, target: Target) -> Option<SettingsAction> {
        let p = self.settings_panel.as_mut()?;
        p.capturing = false; p.error.clear();
        match target {
            Target::Action(action) => return Some(action),
            Target::Page(page) => { p.page = page; p.scroll = 0; p.hover = None; }
            Target::Dark => p.draft.theme.mode = if p.draft.theme.mode == "dark" { "light" } else { "dark" }.into(),
            Target::Clock => p.draft.theme.clock.show = !p.draft.theme.clock.show,
            Target::Shadow => p.draft.theme.clock.shadow = !p.draft.theme.clock.shadow,
            Target::Names => p.draft.theme.icon.show_name = !p.draft.theme.icon.show_name,
            Target::RadiusWebOnly => p.draft.theme.icon.radius_scope =
                if p.draft.theme.icon.radius_scope == "web" { "all" } else { "web" }.into(),
            Target::ClearBackground => p.draft.theme.background_image = None,
            Target::DefaultNames => p.draft.theme.icon.name_color.clear(),
            Target::ResetIcons => {
                let extra = p.draft.theme.icon.extra.clone();
                p.draft.theme.icon = IconSettings { extra, ..IconSettings::default() };
            }
            Target::Capture => p.capturing = true,
            Target::Number(_) => {}
        }
        None
    }
    pub fn settings_key(&mut self, key: u32, modifiers: u32, client: RECT) -> Option<SettingsAction> {
        if self.settings_panel.as_ref()?.capturing {
            let p = self.settings_panel.as_mut()?;
            if key == 0x1b { p.capturing = false; return None; }
            if matches!(key, 0x10..=0x12 | 0xa0..=0xa5) { return None; }
            if HotkeySettings::valid(modifiers,key) {
                p.draft.hotkey.modifiers = modifiers; p.draft.hotkey.key = key; p.capturing = false; p.error.clear();
            } else { p.error = "请按 Ctrl 或 Alt，加字母、数字或 F1–F11。".into(); }
            return None;
        }
        if key == 0x1b { return Some(SettingsAction::Close); }
        let layout = self.settings_layout(client);
        if key == 9 {
            let p = self.settings_panel.as_ref()?;
            let mut targets = vec![Target::Page(0),Target::Page(1),Target::Page(2),Target::Page(3)];
            targets.extend(rows(p.page).iter().map(|r| r.target));
            targets.extend([Target::Action(SettingsAction::Close),Target::Action(SettingsAction::Save)]);
            let index = p.focus.and_then(|t| targets.iter().position(|v| *v == t)).unwrap_or(0);
            let next = if modifiers & 4 != 0 { (index+targets.len()-1)%targets.len() } else { (index+1)%targets.len() };
            let target = targets[next];
            if let Some(index) = rows(p.page).iter().position(|r| r.target == target) {
                let top = self.px(78)+index as i32*layout.row_height;
                let height = layout.viewport.bottom-layout.viewport.top;
                let max = self.settings_max_scroll(&layout);
                let p = self.settings_panel.as_mut()?;
                if top < p.scroll { p.scroll = top; }
                else if top+layout.row_height > p.scroll+height { p.scroll = (top+layout.row_height-height).min(max); }
            }
            self.settings_panel.as_mut()?.focus = Some(target); return None;
        }
        let target = self.settings_panel.as_ref()?.focus?;
        if let Target::Number(number) = target {
            let p = self.settings_panel.as_mut()?;
            let value = number.value(&p.draft); let (min,max) = number.range();
            let next = match key { 0x25 | 0x28 | 0xbd | 0x6d => value-1, 0x26 | 0x27 | 0xbb | 0x6b => value+1,
                0x24 => min, 0x23 => max, _ => value };
            number.set(&mut p.draft,next);
        } else if key == 0x20 || key == 0x0d { return self.activate_settings_target(target); }
        None
    }
    pub(super) fn paint_settings_panel(&mut self, graphics: *mut GpGraphics, client: RECT) {
        let layout = self.settings_layout(client); let max = self.settings_max_scroll(&layout);
        if let Some(p) = self.settings_panel.as_mut() { p.scroll = p.scroll.min(max); }
        let Some(p) = self.settings_panel.as_ref() else { return; };
        let dark = p.draft.theme.mode == "dark";
        let bg = if dark { 0xff181e2a } else { 0xffffffff };
        let fg = if dark { 0xffeef2ff } else { 0xff0f172a };
        let muted = if dark { 0xffa4b0c4 } else { 0xff64748b };
        let line = if dark { 0xff323c4e } else { 0xffe2e8f0 };
        let accent = if dark { 0xffa5b4fc } else { 0xff4f46e5 };
        // The desktop stays at full brightness; only the panel edge separates
        // the settings surface from the launcher underneath.
        fill_rect(graphics,layout.panel.left,0,layout.panel.right,client.bottom,bg);
        draw_line(graphics,layout.panel.left,0,layout.panel.left,client.bottom,line,1.0);
        let text = |label: &str, rect: RECT, size: i32, bold: bool, color: u32, align: i32| {
            draw_text_cached(graphics,&self.ui_face,self.px(size),bold,label,
                RectF { X: rect.left as f32, Y: rect.top as f32, Width: (rect.right-rect.left).max(1) as f32,
                    Height: (rect.bottom-rect.top).max(1) as f32 },color,align,StringAlignmentCenter,true);
        };
        text("设置",RECT { left: layout.panel.left+self.px(24), top: layout.close.top,
            right: layout.close.left, bottom: layout.close.bottom },20,true,fg,StringAlignmentNear);
        text("×",layout.close,24,false,muted,StringAlignmentCenter);
        let header_bottom = layout.close.bottom*4/3;
        draw_line(graphics,layout.panel.left,header_bottom,client.right,header_bottom,line,1.0);
        let labels = ["外观", "时钟", "图标", "数据管理"];
        let glyphs = [SettingsGlyph::Appearance,SettingsGlyph::Clock,SettingsGlyph::Icons,SettingsGlyph::Data];
        for (index, rect) in layout.nav.iter().enumerate() {
            if p.page == index || p.hover == Some(Target::Page(index)) {
                fill_round_rect(graphics,rect.left,rect.top,rect.right,rect.bottom,self.px(8),
                    if dark { 0xff303650 } else { 0xffeef2ff });
            }
            let color = if p.page == index { accent } else { muted };
            let stacked = rect.right-rect.left < self.px(96);
            let height = rect.bottom-rect.top;
            let icon_size = self.px(18).min(height*if stacked { 45 } else { 60 }/100).max(1);
            let icon_left = if stacked { (rect.left+rect.right-icon_size)/2 }
                else { rect.left+self.px(14) };
            let icon_top = if stacked { rect.top+self.px(4).min(height/12) } else { (rect.top+rect.bottom-icon_size)/2 };
            draw_settings_icon(graphics,glyphs[index],RECT { left: icon_left, top: icon_top,
                right: icon_left+icon_size, bottom: icon_top+icon_size },color,self.dpi);
            let label = if stacked { RECT { top: icon_top+icon_size+self.px(1), ..*rect } }
                else { RECT { left: icon_left+icon_size+self.px(9), right: rect.right-self.px(8), ..*rect } };
            let font_size = ((label.bottom-label.top)*96/self.dpi as i32).clamp(8,12);
            text(labels[index],label,font_size,p.page == index,color,if stacked { StringAlignmentCenter } else { StringAlignmentNear });
        }
        let mut state = 0;
        unsafe { GdipSaveGraphics(graphics,&mut state);
            GdipSetClipRectI(graphics,layout.viewport.left,layout.viewport.top,layout.viewport.right-layout.viewport.left,
                (layout.viewport.bottom-layout.viewport.top).max(1),CombineModeIntersect); }
        let saved_text_clip = push_text_clip(layout.viewport);
        let heading = RECT { top: layout.viewport.top-p.scroll, bottom: layout.viewport.top+self.px(30)-p.scroll, ..layout.viewport };
        text(["外观与快捷键","时钟","图标与名称","数据管理"][p.page],heading,20,true,fg,StringAlignmentNear);
        text(["主题、背景、侧栏和热键。","调整时钟的显示效果。","调整图标布局和名称。","导入、导出、诊断与恢复设置。"][p.page],
            RECT { top: heading.bottom+self.px(4), bottom: heading.bottom+self.px(32), ..heading },12,false,muted,StringAlignmentNear);
        for (index,row) in rows(p.page).iter().enumerate() {
            let rect = self.settings_row_rect(&layout,index);
            let control = self.settings_control(rect,row.target);
            let stacked = rect.right-rect.left < self.px(460);
            let label_rect = if stacked { RECT { bottom: rect.top+self.px(30), ..rect } }
                else { RECT { right: control.left-self.px(12), bottom: rect.top+self.px(52), ..rect } };
            text(row.label,label_rect,13,false,fg,StringAlignmentNear);
            draw_line(graphics,rect.left,rect.bottom-self.px(3),rect.right,rect.bottom-self.px(3),line,1.0);
            match row.target {
                Target::Number(number) => {
                    let track = self.settings_slider_track(control);
                    let (min,max) = number.range(); let value = number.value(&p.draft);
                    let x = track.left+(track.right-track.left)*(value-min).clamp(0,max-min)/(max-min);
                    let y = (control.top+control.bottom)/2;
                    draw_line(graphics,track.left,y,track.right,y,line,self.px(4) as f32);
                    draw_line(graphics,track.left,y,x,y,accent,self.px(4) as f32);
                    fill_round_rect(graphics,x-self.px(6),y-self.px(6),x+self.px(6),y+self.px(6),self.px(6),accent);
                    text(&number.label(&p.draft),RECT { left: track.right+self.px(5), ..control },12,false,fg,StringAlignmentCenter);
                }
                Target::Dark | Target::Clock | Target::Shadow | Target::Names | Target::RadiusWebOnly => {
                    let checked = match row.target { Target::Dark => dark, Target::Clock => p.draft.theme.clock.show,
                        Target::Shadow => p.draft.theme.clock.shadow, Target::Names => p.draft.theme.icon.show_name,
                        _ => p.draft.theme.icon.radius_scope == "web" };
                    let top = control.top+self.px(5); let bottom = control.bottom-self.px(5);
                    fill_round_rect(graphics,control.left,top,control.right,bottom,self.px(14),if checked { 0xff6366f1 } else { line });
                    let cx = if checked { control.right-self.px(13) } else { control.left+self.px(13) };
                    fill_round_rect(graphics,cx-self.px(9),top+self.px(4),cx+self.px(9),bottom-self.px(4),self.px(9),0xffffffff);
                }
                _ => {
                    let label: String = match row.target {
                        Target::Action(SettingsAction::PickBackground) => "选择图片".into(),
                        Target::ClearBackground => if p.draft.theme.background_image.is_some() { "清除背景".into() } else { "无背景图片".into() },
                        Target::Capture => if p.capturing { "请按组合键…".into() } else { p.draft.hotkey.label() },
                        Target::Action(SettingsAction::PickColor(color)) => { let value = self.settings_color(color);
                            if value.is_empty() { "跟随主题".into() } else { value } },
                        Target::DefaultNames => "使用默认颜色".into(), Target::ResetIcons => "重置图标".into(),
                        Target::Action(SettingsAction::Export) => "导出 JSON".into(),
                        Target::Action(SettingsAction::Import) => "导入 JSON".into(),
                        Target::Action(SettingsAction::ExportDiagnostics) => "导出诊断信息".into(),
                        Target::Action(SettingsAction::Reset) => "恢复默认".into(), _ => String::new(),
                    };
                    fill_round_rect(graphics,control.left,control.top,control.right,control.bottom,self.px(7),
                        if p.hover == Some(row.target) { if dark { 0xff363e56 } else { 0xffeef2ff } }
                        else if dark { 0xff252e40 } else { 0xfff8fafc });
                    stroke_round_rect(graphics,control.left,control.top,control.right,control.bottom,self.px(7),line,1.0);
                    text(&label,control,12,true,accent,StringAlignmentCenter);
                    if row.target == Target::ClearBackground {
                        if let Some(path) = p.draft.theme.background_image.as_ref() {
                            text(Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or(path),
                                if stacked { RECT { top: control.bottom+self.px(1), bottom: rect.bottom-self.px(2), ..rect } }
                                else { RECT { top: label_rect.bottom-self.px(10), bottom: rect.bottom-self.px(4), ..label_rect } },
                                10,false,muted,StringAlignmentNear);
                        }
                    }
                }
            }
        }
        unsafe { GdipRestoreGraphics(graphics,state); }
        pop_text_clip(saved_text_clip);
        if max > 0 {
            let height = (layout.viewport.bottom-layout.viewport.top).max(1);
            let thumb = (height*height/(height+max)).max(self.px(24)).min(height);
            let top = layout.viewport.top+(height-thumb)*p.scroll/max;
            fill_round_rect(graphics,layout.viewport.right-self.px(4),top,layout.viewport.right,top+thumb,self.px(2),line);
        }
        let footer_top = layout.viewport.bottom+self.px(6);
        draw_line(graphics,layout.panel.left,footer_top,client.right,footer_top,line,1.0);
        if !p.error.is_empty() {
            text(&p.error,RECT { left: layout.viewport.left, top: footer_top+self.px(5), right: layout.viewport.right,
                bottom: layout.cancel.top-self.px(3) },11,false,0xffe57373,StringAlignmentNear);
        }
        for (rect,label,primary) in [(layout.cancel,"取消",false),(layout.save,"保存设置",true)] {
            fill_round_rect(graphics,rect.left,rect.top,rect.right,rect.bottom,self.px(8),if primary { 0xff6366f1 } else { bg });
            if !primary { stroke_round_rect(graphics,rect.left,rect.top,rect.right,rect.bottom,self.px(8),line,1.0); }
            text(label,rect,13,true,if primary { 0xffffffff } else { fg },StringAlignmentCenter);
        }
        if let Some((_,rect)) = self.settings_targets(&layout).iter().find(|(t,_)| Some(*t) == p.focus) {
            stroke_round_rect(graphics,rect.left-self.px(2),rect.top-self.px(2),rect.right+self.px(2),rect.bottom+self.px(2),
                self.px(8),accent,self.dpi as f32/96.0);
        }
    }
}
