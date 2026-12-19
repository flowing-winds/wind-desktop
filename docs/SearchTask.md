# 搜索面板模块规划（SearchTask）

> 最后更新：2026-12-19
>
> 状态：M1–M5 已实现，GitHub Actions 运行 #98 测试、release 构建与 EXE 上传全部通过（提交 a4cc03f），待新版 EXE 实机验收（`[x]` 已完成，`[ ]` 未完成）
>
> 关联：`docs/task.md` 第 7 节、`src/search/`、`src/background_image/`、旧版参考 `D:\python_workspace\wind-launcher\wind-search`

## 1. 目标与范围

把 `wind-search` 的搜索组件重写为 `wind_desktop_rs` 的原生子模块 `src/search/`：

- 默认 `Ctrl + \`` 全局热键唤出独立搜索面板（不在启动器窗口内，而是自己的顶层浮窗）。
- 不再读取项目根目录的 `search-engine.json`；配置与资源全部走 `wind_desktop_rs` 的存储体系：
  `%APPDATA%\WindDesktop\search.json`、`%LOCALAPPDATA%\WindDesktop\assets\search\`，带 `schemaVersion`、原子写、3 份备份、未知字段保留、相对资源路径。
- 托盘右键菜单新增「搜索面板设置…」，打开独立的搜索面板设置窗口：维护壁纸、搜索引擎、图标与圆角等外观、快捷键；保存后立即生效。
- 图标获取复用现有能力：`web_icons`（Favicons.page / Twenty Icons / Google）、`storage::import_icon`、`svg_icons`、`ui/icon_layer` 的圆角 SDF 遮罩思路。
- 在 `src/` 下建立两个子模块目录：`src/search/`（本轮实现）与 `src/background_image/`（仅占位，暂缓）。

**不在本轮范围**

- `BackgroundImage` 子模块（纯背景浮窗）——后续单独立项（见 M6）。
- 启动器内 `Ctrl+F` 全局搜索浮层（`src/ui/search.rs`）保持原样，不改不复用；新模块路径 `crate::search` 与 `crate::ui::search` 互不依赖。
- 壁纸实时高斯模糊、搜索配置导入/导出包、开机自启、设置窗口内切换主题。

## 2. 目录与模块划分

```text
wind_desktop_rs/src/
├── main.rs                    # 仅做接入：托盘菜单项、AppState 持有 SearchModule、主题同步、退出清理
├── search/                    # 子模块 1：搜索面板（本轮）
│   ├── mod.rs                 # SearchModule：生命周期、配置装载、对外接口、窗口指针分发
│   ├── model.rs               # SearchSettings / SearchEngine / WallpaperSettings / PanelSettings / SearchHotkey
│   ├── store.rs               # search.json 读写、资源导入、默认资源释放、旧版 search-engine.json 一次性导入
│   ├── hotkey.rs              # 搜索热键注册/替换（独立 id 2/3，冲突回滚）
│   ├── engine.rs              # 查询解析（@ 别名）、%s 替换、UTF-8 百分号编码、ShellExecuteW 打开
│   ├── clipboard.rs           # 唤出时抓取前台选中文本（SendInput Ctrl+C + 剪贴板序列号轮询）
│   ├── panel.rs               # 面板状态机（纯逻辑，可单测）：过滤、网格导航、多选、滚动、命中矩形
│   ├── window.rs              # 面板窗口：注册类、分层窗口、输入 EDIT 覆盖层、显示/隐藏/焦点
│   ├── render.rs              # 面板 GDI+ 绘制：圆角壁纸/阴影/压暗、输入条、引擎网格、图标圆角（不绘制滚动条）
│   ├── icons.rs               # 引擎图标加载与缓存、首字母占位块、后台抓取
│   └── settings/              # 搜索面板设置窗口（托盘进入）
│       ├── mod.rs             # SettingsWindow：独立顶层窗口类、消息处理、子 EDIT 控件
│       ├── model.rs           # 设置草稿：当前页、滚动、焦点、选中引擎、错误信息、抓取状态
│       ├── layout.rs          # 三栏布局与命中矩形（纯函数，多 DPI 单测）
│       ├── paint.rs           # 设置窗口绘制（深色预览舞台 + 导航 + 表单 + 规格条）
│       └── actions.rs         # 保存/取消、选文件、抓取图标、热键捕获、恢复默认、导入旧版
└── background_image/          # 子模块 2：暂缓
    └── mod.rs                 # 仅占位注释，不在 main.rs 声明
```

模块边界：

```rust
// search/mod.rs
pub struct SearchModule { /* Box 内部状态，地址稳定，供窗口 GWLP_USERDATA 使用 */ }

impl SearchModule {
    /// 读取 search.json（损坏时回退备份/默认值，不阻塞启动器启动），
    /// 注册窗口类、创建隐藏的面板窗口并注册搜索热键。
    pub fn new(paths: &StoragePaths, dark: bool) -> Self;
    /// 托盘「搜索面板设置…」入口；窗口已打开则置前。
    pub fn open_settings(&mut self);
    /// 启动器主题切换时同步面板配色。
    pub fn sync_theme(&mut self, dark: bool);
    /// 退出时注销热键并销毁面板/设置窗口。
    pub fn shutdown(&mut self);
}
```

`AppState` 增加 `search: Box<search::SearchModule>`。面板窗口和设置窗口各自注册窗口类与 `WndProc`，`GWLP_USERDATA` 存 `*mut SearchModule`；两个窗口都在自己的过程里处理消息，不往 `main.rs` 的 `window_proc` 里堆分支。

## 3. 存储设计

### 3.1 路径（扩展 `StoragePaths`，`src/storage.rs`）

| 字段 | 路径 | 说明 |
| --- | --- | --- |
| `search_file` | `%APPDATA%\WindDesktop\search.json` | 搜索面板独立配置 |
| `search_assets_dir` | `%LOCALAPPDATA%\WindDesktop\assets\search` | 搜索资源根目录 |
| `search_wallpapers_dir` | `...\assets\search\wallpapers` | 壁纸文件 |
| `search_icons_dir` | `...\assets\search\icons` | 引擎图标文件 |

- `ensure_directories` 一并创建新目录；`WIND_DESKTOP_HOME` 便携覆盖沿用现有逻辑。
- 配置中的资源引用一律相对 `assets_dir`：`search/wallpapers/<文件名>`、`search/icons/<文件名>`。
- 复用现有 `backups_dir`，前缀 `search` → `backups/search-<timestamp>.json`，同样只保留最近 3 份。

### 3.2 `search.json` 结构（`schemaVersion: 1`）

```json
{
  "schemaVersion": 1,
  "hotkey": { "modifiers": 2, "key": 192 },
  "autoCopySelection": true,
  "panel": {
    "sizeMode": "wallpaper",
    "width": 1096,
    "height": 728,
    "cornerRadius": 16,
    "dim": 35
  },
  "wallpaper": {
    "image": null,
    "fit": "cover"
  },
  "icon": {
    "size": 40,
    "radius": 8,
    "source": "faviconsPage"
  },
  "engines": [
    {
      "id": "google",
      "name": "Google",
      "url": "https://www.google.com/search?q=%s",
      "filters": "gg 搜索",
      "icon": null,
      "enabled": true
    }
  ],
  "extra": {}
}
```

约定（全部 `#[serde(rename_all = "camelCase", default)]`，带 `#[serde(flatten)] extra` 保留未知字段）：

- `hotkey.modifiers` 沿用 `models::HotkeySettings` 的位定义：`1=Alt`、`2=Ctrl`、`4=Shift`。默认 `Ctrl + \`` = `modifiers 2`、`key 0xC0`（`VK_OEM_3`）。
- `SearchHotkey::valid`：`modifiers & !7 == 0` 且必须含 Ctrl 或 Alt；`key` 允许 `0-9`、`A-Z`、`F1–F11` 以及 `` ` ``(0xC0)、`-`(0xBD)、`=`(0xBB)、`[`(0xDB)、`]`(0xDD)、`;`(0xBA)、`'`(0xDE)、`,`(0xBC)、`.`(0xBE)、`/`(0xBF)。**不放宽**启动器 `HotkeySettings::valid`，搜索热键用独立类型。`label()` 把 0xC0 显示为 `` ` ``。
- `panel.sizeMode`：`wallpaper`（默认，面板尺寸跟随壁纸原始宽高比，按工作区等比收缩）或 `fixed`（使用 `width × height` **实际像素**，不再按 DPI 放大）。`cornerRadius` 0–48，`dim` 0–80，`width` 480–1600，`height` 320–1200。`shadow` 控制柔和阴影开关，`shadowOpacity` 0–100，`shadowBlur` 0–32 px，`shadowY` 0–40 px；关闭阴影时分层窗口尺寸等于面板内容尺寸。
- `wallpaper.fit`：`cover`（默认，等比铺满裁切）/ `contain`（等比完整显示）/ `stretch`（拉伸铺满）。
- `icon.size` 24–64 px，`icon.radius` 0–32 px，`icon.source` 为 `faviconsPage | twentyIcons | google`（对应 `WebIconSource`，给该枚举补 `key()` / `from_key()`）。
- `engines[].filters` 保留旧版空格分隔字符串语义（名称 + filters 一起做小写子串匹配）；`id` 首次生成后不变，用于选中态与图标归属，改名不丢图标；`enabled=false` 的引擎在设置里可见、面板里隐藏；上限 64 个。
- `normalize()` 负责全部范围裁剪、非法值回默认、清空缺失图标引用；`extra` 原样保留。

### 3.3 复用与新增的存储能力（`src/storage.rs`）

- 把 `load_json_with_backups`、`write_json_atomic`、`unique_destination` 提升为 `pub(crate)`；`load_json_with_backups` 增加标签参数（`settings`→「设置文件」、`library`→「数据文件」、`search`→「搜索面板配置」），报错文案沿用现有格式。
- 新增 `SearchStore`（或 `StoragePaths` 上的方法）：
  - `load_search_settings() -> SearchLoad { settings, recovered_from_backup, error: Option<String> }`。`search.json` 缺失 → 默认值并立即落盘；损坏 → 尝试备份；备份也不可用 → **不阻塞启动**，记录错误日志并使用默认值，设置窗口顶部显示提示与文件路径。
  - `save_search_settings(&SearchSettings) -> Result<(), String>`：`normalize()` 后原子写 + 轮换备份；失败时调用方回滚内存草稿（与 `AppData::apply_settings` 相同语义）。
  - `import_search_wallpaper(source) -> Result<String, String>`：复用 `background_extension` 规则（PNG/JPG/BMP/WebP，≤16 MB，非空），复制到 `search_wallpapers_dir`，返回 `search/wallpapers/<唯一文件名>`。
  - `import_search_icon(source) -> Result<String, String>`：复用 `import_icon` 规则（SVG/PNG/JPG/BMP/GIF/ICO/WebP，≤4 MB，SVG 先 `validate_file`），复制到 `search_icons_dir`，返回 `search/icons/<唯一文件名>`。

### 3.4 默认资源

- **默认壁纸**：不随 exe 内嵌或释放默认壁纸。默认配置 `wallpaper.image = null`，面板使用按主题生成的柔和渐变底；用户可在设置页选择壁纸，清除后回到渐变底。
- **默认引擎**：内嵌 `wind-search/search-engine.json` 的 24 个引擎作为 `SearchSettings::default()`（见 5.3），`icon: null`；首次显示用首字母占位块，不内嵌旧 `.ico`（避免无谓增大 exe），需要时由设置页按 `icon.source` 自动抓取。

### 3.5 旧版数据迁移（一次性、显式）

- 不自动读取项目根目录或 `wind-search` 目录。设置窗口「搜索引擎」页提供「导入旧版配置…」：
  1. 用文件选择框选一个 `search-engine.json`；
  2. 解析 `[{ name, url, filters }]`，校验名称/URL；
  3. 尝试把同目录 `image/search-engine-icon/{name}.ico`（找不到再试 `.png`）复制进 `assets/search/icons/` 并写入 `icon`；
  4. 弹框确认「替换当前搜索引擎列表？」，确认后写入草稿（仍需点「保存设置」才落盘）。
- 解析与复制失败给出具体文件名和原因，部分成功时列出跳过的条目。

## 4. 搜索面板功能规格

### 4.1 唤出、隐藏与焦点

- 面板窗口在启动时创建并隐藏，注册 `Ctrl + \``（`RegisterHotKey(panel_hwnd, id, modifiers | MOD_NOREPEAT, key)`，id 用 `2/3` 交替，与启动器 `HOTKEY_ID=1` 独立）。启动注册失败写 WARN 日志，不阻塞启动。
- 热键触发：不可见 → 若开启 `autoCopySelection` 先抓取前台选中文本，再定位到**鼠标所在显示器的工作区居中**、置前、显示、聚焦输入框；已可见 → 拉回焦点，不隐藏（避免输入中误触关闭）。
- 置前流程复用 `main.rs::bring_to_foreground` 的 `SetForegroundWindow` + 短暂 `AttachThreadInput` 回退；`WM_ACTIVATE(WA_INACTIVE)` 且前台既不是面板也不是输入框时隐藏（等价旧版 `WindowDeactivate`）。
- 隐藏时清空输入、停止防抖计时器、恢复全部引擎、清空多选、当前项与滚动归零（等价旧版 `hideEvent`）。
- 失焦处理：输入 EDIT 被点击面板空白处夺走焦点时重新聚焦 EDIT，不触发隐藏。

### 4.2 唤出时抓取选中文本（`clipboard.rs`）

- 顺序：`GetForegroundWindow` 属于自己（启动器/面板/设置窗口）则跳过 → `GetClipboardSequenceNumber` 记下序号 → `SendInput` 发送 Ctrl 按下、C 按下/抬起、Ctrl 抬起（间隔约 20 ms，扫描码 + 虚拟键）→ 轮询序号变化，上限 250 ms → `OpenClipboard` 失败时短暂重试 → 读取 `CF_UNICODETEXT` → `split_whitespace().join(" ")` 折叠为单行。
- 任一步失败返回 `None`，面板照常打开空输入框；`autoCopySelection` 可在设置里关闭。

### 4.3 查询解析与打开（`engine.rs`）

与旧版 `search.py` 行为一致：

- 提交时 `text = 输入.trim()`；空文本不动作。
- `at = text.rfind('@')`：
  - 无 `@` → 关键词 = 全文，目标 = 多选项（若有）否则当前项；
  - `@` 在末尾 → 关键词 = `@` 之前的内容；
  - `@` 后有内容：若 `tail`（小写）命中任一启用引擎的 `name + " " + filters` → 关键词 = `@` 之前；否则（例如邮箱 `a@b.com`）→ 关键词 = 全文并恢复全部引擎显示；
  - 关键词为空（只输入 `@xxx`）→ 保持面板打开等待输入。
- URL 生成：`engine.url.replace("%s", &percent_encode(query))`，百分号编码按 UTF-8 字节，保留字符集与 Python `urllib.parse.quote` 默认一致（`A-Z a-z 0-9 - _ . ~ /`）。
- 打开方式：`ShellExecuteW(null, "open", url, null, null, SW_SHOWNORMAL)`，返回值 ≤ 32 视为失败并写日志；多选时依次打开所有目标 URL；随后隐藏面板。

### 4.4 过滤与列表状态机（`panel.rs`，纯逻辑）

- 可见列表 = 所有 `enabled` 引擎；输入变化启动 150 ms 单次计时器（`SetTimer`），到点执行过滤；`Ctrl+F` 立即过滤；回车提交前若过滤未执行先同步执行。
- 过滤规则：`at = text.rfind('@')`；无 `@` 或 `@` 后为空 → 显示全部并恢复；否则 `visible = 引擎中 name+filters 小写包含 tail 的项`（保持原顺序），并清空多选、当前项归零、滚动归零。没有 `@` 且当前未处于过滤态时保持现状（不打断多选）。
- 状态字段：`query`、`visible: Vec<usize>`（引擎下标）、`current: usize`（可见下标）、`selected: BTreeSet<usize>`（可见下标）、`scroll: i32`、`hover: Option<usize>`、`filter_pending`。
- 网格导航：`columns = clamp((内容宽 / (tile_min + gap)), 2, 6)`；`↑/↓` 在可见引擎中按阅读顺序线性 `±1` 并环绕（`←/→` 保留给原生 EDIT 移动光标，不拦截）；移动后把当前项滚入可视区。
- 鼠标：悬停高亮；普通点击 = 清空多选并立即打开该引擎；`Ctrl+点击` = 切换多选（不打开）；滚轮按行高滚动并夹紧范围；点击面板外由失焦逻辑隐藏。
- 空态：没有启用引擎时显示「没有启用的搜索引擎，请在托盘的“搜索面板设置”中添加。」；过滤无结果时显示「没有匹配的引擎」。

### 4.5 键盘与鼠标

| 输入 | 行为 |
| --- | --- |
| `Ctrl + \``（可改） | 显示/拉回焦点搜索面板 |
| 字符输入 | 原生 EDIT 输入，含中文 IME、粘贴、选区 |
| `@别名` | 实时过滤引擎网格；`@` 后为空显示全部 |
| `↑ ↓` | 在当前可见引擎间线性切换并自动滚动（`← →` 留给输入框光标） |
| `Enter` | 打开多选项（若有）否则当前项；关键词为空则保持打开 |
| `Ctrl+点击` | 切换引擎多选 |
| 点击引擎块 | 立即打开该引擎 |
| `Ctrl+F` | 立即执行一次过滤 |
| 滚轮 | 滚动引擎网格 |
| `Esc` | 有多选先清空多选，否则隐藏面板 |
| 点击面板外 | 隐藏面板 |

### 4.6 窗口与渲染技术（`window.rs` / `render.rs`）

- **面板窗口**：`WS_POPUP` + `WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`，不进任务栏与 Alt+Tab。用 `UpdateLayeredWindow(ULW_ALPHA)` 提交 32 位 PARGB 位图，从而支持任意圆角、柔和阴影和圆角壁纸（与旧版 `RoundedLabel` 不同，边缘平滑）。
- **输入框**：分层窗口不能绘制子控件，输入框用**拥有者弹出式原生 EDIT**覆盖在面板输入条上：`WS_POPUP`、`WS_EX_TOOLWINDOW`、无边框，所有者 = 面板窗口；背景画刷与输入条**不透明**底色完全一致，文字/光标/选区/IME 候选窗/右键粘贴均由系统处理；`SetWindowSubclass` 把 `Esc`/`Enter`/方向键/`Ctrl+F`/`Tab`/滚轮转发给面板，`WM_CHAR` 吞掉 13/27；`WM_KILLFOCUS` 时若前台不是面板则请求隐藏。显示/隐藏/移动面板时同步 `ShowWindow`/`SetWindowPos` EDIT。
- 备选方案（若拥有者 EDIT 的焦点/层级在实机上不稳定）：改为窗口内自绘输入 + IMM32 组合串，列为风险项（见第 12 节）。
- **绘制分层**：
  1. 静态层缓存：按 `(壁纸引用, 文件大小与修改时间, 面板像素尺寸, 圆角, 压暗, fit, 主题)` 缓存「壁纸画布 + 圆角 SDF alpha 遮罩 + 压暗 + 外扩 24 px 投影」的 PARGB 位图，只在设置变化/换屏时重绘；
  2. 每帧（输入、悬停、选中、滚动、过滤时）：复制静态层 → 绘制输入条底板与搜索图标、引擎网格（仅绘制可视行）、选中/多选/悬停态、底部提示条与滚动条 → `UpdateLayeredWindow`。无事件不重绘。
- **文字**：复用 `ui.rs` 的 GDI 文本缓存（`text_font` / `draw_text_gdi` / `draw_text_cached`，提升为 `pub(crate)`），保证与启动器一致的字重和清晰度；分层表面使用灰阶抗锯齿。
- **尺寸与 DPI**：`wallpaper` 模式取壁纸原始宽高，等比缩到工作区 85% 以内（上限不超过原生像素）；`fixed` 模式为逻辑尺寸 × DPI 缩放。UI 比例 `scale = (dpi / 96).clamp(1.0, 2.0)`。多显示器跟随鼠标所在屏工作区居中（`monitor_rect_at_cursor` 同款逻辑，取 `rcWork`）。
- **图标绘制**：引擎图标按 `icon.size × scale` 目标尺寸缩放后，用与 `ui/icon_layer.rs` 相同的圆角 SDF 遮罩乘 alpha（1 px 抗锯齿斜坡）；圆角为 0 时跳过遮罩。占位块为圆角方形 + 由名称哈希选色的主题色 + 首字符（沿用启动器首字母图标观感）。

## 5. 图标与资源复用

### 5.1 复用 `web_icons` 获取

- 在 `src/web_icons.rs` 抽出 `fetch_website_icon_into(paths, dest_dir, relative_prefix, raw_url, source)`；现有 `fetch_website_icon` 改为委托（`paths.icons_dir` / `"icons"`），行为与现有单测不变。搜索图标调用 `search_icons_dir` / `"search/icons"`。
- `WebIconSource` 增加 `key()`（`faviconsPage` / `twentyIcons` / `google`）与 `from_key()`，写入 `icon.source`。
- 站点地址由引擎 URL 推导：取 `scheme://authority`（如 `https://www.baidu.com/s?wd=%s` → `https://www.baidu.com`），交给 `normalize_site_url`。
- 抓取流程：设置页点击「自动获取图标」→ 工作线程（`CoInitializeEx` 后调用下载）→ 成功后 `PostMessageW(settings_hwnd, WM_APP + 10, 引擎下标, 0)` 回到 UI 线程更新草稿图标并重绘；失败同样回传错误文案。抓取期间按钮显示「获取中…」，窗口关闭后消息自然丢弃；用代号计数避免旧请求覆盖新编辑。

### 5.2 本地图标与加载缓存（`icons.rs`）

- 本地选择：`storage::import_icon_into(source, search_icons_dir, "search/icons")`（把现有 `import_icon` 泛化为带目标目录/前缀的内部实现）。
- 加载：`.svg` 走 `svg_icons::render_bitmap_file(path, 256)`；其它格式走 GDI+ `Bitmap::FromFile`；按目标像素尺寸做圆角图层并缓存（键含路径、尺寸、圆角、DPI；上限约 128 项 / 4 MiB）。缺失/损坏文件回退占位块并写日志。
- 旧版 `.ico`（含多尺寸帧）可直接由 GDI+ 加载，无需额外解析。

### 5.3 内置默认引擎（来自 `wind-search/search-engine.json`）

`SearchSettings::default()` 内嵌以下 24 项（`id` 由名称生成小写 slug，重复时追加序号；`enabled: true`、`icon: null`）：

```json
[
  { "name": "Google", "url": "https://www.google.com/search?q=%s", "filters": "gg 搜索" },
  { "name": "百度", "url": "https://www.baidu.com/s?wd=%s", "filters": "bd 搜索" },
  { "name": "bilibili", "url": "https://search.bilibili.com/all?keyword=%s", "filters": "bilibili 视频" },
  { "name": "知乎", "url": "https://www.zhihu.com/search?type=content&q=%s", "filters": "zh 搜索" },
  { "name": "小红书", "url": "https://www.xiaohongshu.com/search_result?keyword=%s&source=unknown", "filters": "xhs 搜索" },
  { "name": "必应", "url": "https://www.bing.com/search?q=%s", "filters": "by 搜索" },
  { "name": "谷歌图片", "url": "https://www.google.com/search?q=%s&tbm=isch", "filters": "ggtp 图片" },
  { "name": "阿里云盘", "url": "https://www.aliyundrive.com/drive/search?query=%s", "filters": "alyp 网盘" },
  { "name": "Github", "url": "https://github.com/search?q=%s", "filters": "github 编程" },
  { "name": "Gitee", "url": "https://search.gitee.com/?skin=rec&type=repository&q=%s", "filters": "gitee 编程" },
  { "name": "Civitai", "url": "https://civitai.com/search/models?sortBy=models_v9&query=%s", "filters": "civitai" },
  { "name": "liblib", "url": "https://www.liblib.art/search?keyword=%s&type=text", "filters": "liblib" },
  { "name": "shakker", "url": "https://www.shakker.ai/zh-TW/search?keyword=%s", "filters": "shakker" },
  { "name": "Pinterest", "url": "https://www.pinterest.com/search/pins/?q=%s&rs=typed", "filters": "pinterest 图片" },
  { "name": "搜狗", "url": "https://www.sogou.com/web?query=%s", "filters": "sg 搜索" },
  { "name": "linux do", "url": "https://linux.do/search?q=%s", "filters": "ld 搜索" },
  { "name": "豆瓣", "url": "https://www.douban.com/search?q=%s", "filters": "db 搜索" },
  { "name": "豆瓣读书", "url": "https://book.douban.com/subject_search?search_text=%s", "filters": "dbds 图书" },
  { "name": "StackOverflow", "url": "https://stackoverflow.com/search?q=%s", "filters": "stackoverflow 编程" },
  { "name": "CSDN", "url": "https://so.csdn.net/so/search/?q=%s&t=bolg", "filters": "csdn 编程" },
  { "name": "zlibrary", "url": "https://book.starorigin.net/s/%s", "filters": "图书" },
  { "name": "微信", "url": "http://weixin.sogou.com/weixin?type=2&query=%s", "filters": "wx 搜索" },
  { "name": "维基百科", "url": "https://zh.wikipedia.org/w/index.php?search=%s", "filters": "wjbk 搜索" },
  { "name": "Youtube", "url": "https://www.youtube.com/results?search_query=%s", "filters": "yt 视频" }
]
```

## 6. 托盘入口与模块接入（`main.rs` 改动点）

| 位置 | 改动 |
| --- | --- |
| 常量区 | 新增 `ID_TRAY_SEARCH_SETTINGS: usize = 1005` |
| `show_tray_menu` | 在「设置」之后插入「搜索面板设置…」；`match` 分支调用 `(*state).search.open_settings()` |
| `AppState` | 增加 `search: Box<search::SearchModule>` |
| `run()` | `AppData::load()` 之后创建 `SearchModule::new(&app_data.paths, dark)` 并放入 `state` |
| 设置保存（启动器主题变化） | `save_settings_window` 成功后调用 `(*state).search.sync_theme(dark)` |
| `WM_DESTROY` 清理 | 调用 `(*state).search.shutdown()`，注销热键并销毁面板/设置窗口 |
| `Cargo.toml` | `windows-sys` 增加 feature `Win32_System_DataExchange`（剪贴板 API）；其余 GDI/GDI+/Shell/KeyboardAndMouse 已具备 |

托盘菜单顺序：显示/隐藏 Wind Desktop、设置、搜索面板设置…、──、重启、退出。

## 7. 视觉设计（frontend-design）

### 7.1 设计简报

- 对象：Wind Desktop 的独立搜索面板与它的设置窗口。
- 使用者：用键盘唤出搜索、会自己换壁纸、维护冷门搜索引擎和别名的人（中文界面）。
- 设置窗口唯一职责：让人**一眼看到改完后面板真实长什么样**，并放心地维护壁纸、引擎、图标、快捷键。
- 面板气质：安静、快、有个人壁纸的存在感；不要旧版「透明列表贴在整张图上」的松散感。

### 7.2 搜索面板重新设计（对比旧版）

旧版是 70 px 高的单列列表铺满 1096 px 宽的壁纸，右侧大面积留白，信息密度低。新版改为「壁纸画布 + 透镜输入条 + 引擎网格」：

```text
╭─ 圆角壁纸画布（圆角可配，外投影，压暗可配）──────────────────────────╮
│  ╭──────────────────────────────────────────────────────────────╮  │
│  │  ⌕  搜索，或输入 @ 选择引擎                          @ 过滤   │  │  ← 不透明主题色输入条 + 原生 EDIT
│  ╰──────────────────────────────────────────────────────────────╯  │
│  ╭────────────────╮ ╭────────────────╮ ╭────────────────╮          │
│  │ ▣  Google      │ │ ▣  百度        │ │ ▣  bilibili    │          │  ← 4 列引擎块
│  │   gg · 搜索    │ │   bd · 搜索    │ │   bilibili·视频│          │     选中：主题面 + 2px 强调色描边 + ↵
│  ╰────────────────╯ ╰────────────────╯ ╰────────────────╯          │     多选：右上角强调色 ✓ 徽标
│  ╭────────────────╮ ╭────────────────╮ ╭────────────────╮          │
│  │ ▣  知乎        │ │ ▣  小红书      │ │ ▣  必应        │          │
│  ╰────────────────╯ ╰────────────────╯ ╰────────────────╯          │
│  ↑↓←→ 选择 · Ctrl+点击 多选 · Enter 搜索 · Esc 关闭    1 / 24      │  ← 等宽字体提示条（半透明遮罩底）
╰────────────────────────────────────────────────────────────────────╯
```

- 引擎块：`icon.size` 方形圆角图标 + 名称（YaHei UI 15 px 半粗）+ 别名行（等宽 11 px，取 `filters` 词元，最多 2 个，超出以 `+N` 表示）。
- 配色跟随启动器主题（`settings.theme.mode`）：浅色 `surface #FFFFFF` / 文字 `#121826` / 强调 `#4F46E5`；深色 `surface #182030` / 文字 `#E9EEF8` / 强调 `#A5B4FC`。输入条与引擎块用 94% 不透明的主题面色，压暗遮罩保证壁纸不抢文字。
- 网格列数随面板宽度自适应 2–6 列；过滤后网格重排，不保留空位。

### 7.3 设置窗口：方向「Night Stage（夜间展台）」

设置界面本体是安静的浅色/深色纸面，**预览舞台始终是深墨色**：真实搜索面板按比例摆在被灯照亮的展台上，下方一条等宽字体的「规格条」实时读出当前数值。整个窗口只有这一处用力，其余控件克制、无渐变装饰。

**色彩令牌**

| 令牌 | 浅色 | 深色 | 用途 |
| --- | --- | --- | --- |
| `paper` | `#F5F6F8` | `#0F141E` | 窗口底 |
| `surface` | `#FFFFFF` | `#171F2E` | 表单、列表、输入框底 |
| `ink` | `#121826` | `#E9EEF8` | 主文字 |
| `muted` | `#667085` | `#93A1B6` | 说明、占位 |
| `line` | `#E3E7EE` | `#263145` | 分隔线、描边 |
| `accent` | `#4F46E5` | `#A5B4FC` | 选中导航、主按钮、滑块填充、焦点环 |
| `accent-wash` | `#EEF1FF` | `#222B42` | 选中导航底、悬停底 |
| `stage` | `#0D1220` | `#090D16` | 预览舞台底（两套主题都保持深色） |
| `stage-dot` | `#1B2436` | `#161E2E` | 舞台点阵 |
| `mono-ink` | `#A7B4CC` | `#8FA0BD` | 舞台规格条文字 |

**字体角色**

- 标题：Microsoft YaHei UI Semibold，页面标题 22 px、分区标题 15 px、主按钮 13 px。
- 正文：Microsoft YaHei UI Regular 13 px；标签/列表行 13 px，说明 12 px。
- 工具字：Consolas 12 px，仅用于纯 ASCII 的快捷键组合、滑块数值与计数（`1 / 24`）；中文说明、别名与规格条使用 YaHei UI，避免缺少中文字形。

**布局**

```text
┌────────────────────────────────────────────────────────────────────────────────┐
│ 搜索面板设置                                                             ─ □ × │  原生标题栏
├──────────────┬──────────────────────────────────┬──────────────────────────────┤
│              │ 壁纸                             │ ╭── 预览舞台（恒深色）─────╮ │
│ ● 壁纸       │ 选一张图作为面板的底。           │ │ ·  ·  ·  ·  ·  ·  ·  ·  │ │
│   搜索引擎   │                                  │ │   ╭──────────────────╮   │ │
│   图标       │ 当前壁纸                         │ │   │ ⌕ 搜索…      @  │   │ │
│   快捷键     │ search-bg.jpg   [更换] [清除]    │ │   │ ▣ gg  ▣ bd  ▣ zh│   │ │
│   数据       │ ──────────────────────────────── │ │   │ ▣ yt  ▣ gh  ▣ db│   │ │
│              │ 圆角                   16 px     │ │   ╰──────────────────╯   │ │
│              │ ──────●──────────────────        │ │ ·  ·  ·  ·  ·  ·  ·  ·  │ │
│              │ 压暗                   35%       │ ╰──────────────────────────╯ │
│              │ ────────●────────────────        │ 1096×728 · 圆角16 · 压暗35% │
│              │ 适应方式  [填充] 适应  拉伸      │ 图标40/8px · 填充 · 24 引擎  │
│              │ 面板尺寸  [跟随壁纸] 固定        │                              │
│              │                                  │                              │
├──────────────┴──────────────────────────────────┴──────────────────────────────┤
│ 校验/保存提示（错误红）                              [ 取消 ]   [ 保存设置 ]   │
└────────────────────────────────────────────────────────────────────────────────┘
   ← 208 px 导航 →   ← 约 440 px 表单 →           ← 约 380 px 舞台 →
```

- 窗口逻辑尺寸 1280×720（左导航 196、中表单 420、右舞台约 580，预览面板约 0.5 倍真实大小），按 DPI 缩放（并扣除标题栏高度）居中于鼠标所在屏工作区；标准可拖动标题栏（原生 caption），内容区 GDI+ 双缓冲自绘。
- 导航项：图标 + 文字，选中态 `accent-wash` 圆角底 + 左侧 2 px 强调竖条；无编号、无多余装饰。
- 滑块：细轨道 + 实心圆点，数值在右侧用等宽字显示；分段控件为 2–4 个等宽胶囊，选中项 `surface` + 描边。
- 签名元素：**实时预览舞台 + 规格条**——预览由面板同一个 `render` 函数按缩放绘制（真实壁纸、圆角、压暗、图标圆角、选中态、示例数据），任何改动即时反映，保存前即可确认效果。
- 自我检查：否掉了「普通纵向表单 + 静态壁纸缩略图」（看不到真实面板效果）、「顶部标签页 + 通栏表单」（没有预览位置）和通用卡片仪表盘；舞台是唯一强视觉，控件全部保持低对比中性色，强调色只出现在激活/主操作/焦点。

### 7.4 文案语气

- 动词直白：「选择图片」「清除」「自动获取图标」「保存设置」「取消」「恢复默认」；动作名贯穿按钮与结果提示（「保存设置」→「设置已保存」）。
- 空态是邀请：「还没有自定义壁纸，面板会使用内置渐变底。」「没有匹配的引擎，试试其它别名。」
- 错误说清原因与下一步：「搜索 URL 必须包含 `%s`，搜索时会被替换为关键词。」「热键 Ctrl + \` 已被占用，请换一个组合。」不道歉、不模糊。

## 8. 设置窗口功能规格（`src/search/settings/`）

### 8.1 窗口与状态

- 顶层普通窗口（`WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU`，无 `WS_THICKFRAME`），自有窗口类 `WindDesktop.SearchSettings` 与图标，独立出现在任务栏；单实例，托盘再次点击置前。关闭按钮等同「取消」（丢弃草稿）。
- 草稿 `SearchSettings` 在打开时克隆；所有编辑只改草稿，`保存设置` 才校验、注册热键、落盘、应用并关闭；`取消`/`Esc` 丢弃。
- 原生子 EDIT 控件承载文本输入：引擎名称（3201）、搜索 URL（3202）、别名（3203）、固定宽（3204）、固定高（3205）；`EN_CHANGE` 实时写回草稿并重绘；`WM_CTLCOLOREDIT` 按主题着色；`SetWindowSubclass` 转发 `Esc`/`Enter`/`Tab`/滚轮。其它控件（按钮、开关、分段、滑块、引擎列表、壁纸缩略图）自绘 + 命中测试。
- 键盘：`Tab`/`Shift+Tab` 在可聚焦控件间循环，`Space`/`Enter` 激活按钮与开关，滑块 `←→/↑↓/Home/End` 微调（与启动器设置面板一致的交互习惯），`Esc` 取消并关闭。
- 图标抓取在工作线程执行，结果通过 `PostMessageW(WM_APP + 10)` 回到 UI 线程；仅 UI 线程读写草稿。

### 8.2 页面

| 页面 | 内容 |
| --- | --- |
| 壁纸 | 当前壁纸文件名 + 「更换」（文件框选图 → 立即 `import_search_wallpaper` 复制进资源目录并写入草稿）+「清除」；壁纸库缩略图网格（`search_wallpapers_dir` 中全部图片，点击切换；当前项强调描边）；适应方式分段 `填充/适应/拉伸`；面板圆角滑块 0–48 px；压暗滑块 0–80%；面板阴影开关 + 浓度/模糊/下移滑块；面板尺寸分段 `跟随壁纸/固定`，固定时显示宽高输入（480–1600 × 320–1200，实际像素） |
| 搜索引擎 | 左侧/上方引擎列表（图标 + 名称 + 别名 + 启用开关；选中高亮；「上移」「下移」调整顺序；「添加搜索引擎」；「恢复默认引擎」；「导入旧版配置…」）；选中项的编辑区：名称、搜索 URL、别名（空格分隔）、图标预览块 + 「自动获取图标」「选择文件」「清除」；删除按钮（带确认）。新建引擎先入草稿并选中，保存时统一校验 |
| 图标 | 图标大小滑块 24–64 px；图标圆角滑块 0–32 px；一行示例块（用前 6 个启用引擎的真实图标/占位块实时预览大小与圆角）；图标获取来源分段 `Favicons.page / Twenty Icons / Google`，下方显示对应 `WebIconSource::hint()` 说明；「补全缺失图标」按钮（对启用且无图标的引擎排队抓取） |
| 快捷键 | 唤出快捷键捕获按钮（点击后显示「请按组合键…」，捕获下一个合法组合，`Esc` 取消捕获，单独修饰键忽略；非法组合就地提示）；「唤出时自动复制选中文本」开关与说明（会向前台窗口发送一次 Ctrl+C，终端/游戏中可关闭）；当前生效值等宽显示 |
| 数据 | 恢复默认设置（确认框，重置壁纸外的全部搜索设置并保留未知字段）；「打开数据目录」（`explorer.exe` 打开 `local_root`）；只读说明：`search.json` 与 `assets/search` 路径、备份保留 3 份 |

### 8.3 保存流程与校验

1. 克隆草稿 → `normalize()`。
2. 校验（失败则在底部提示区显示首条错误并把焦点移到对应控件，不关闭窗口）：
   - 至少启用 1 个搜索引擎；
   - 引擎名称非空、≤ 40 字符、忽略大小写不重复；
   - URL 以 `http://` 或 `https://` 开头、不含空白、包含 `%s`；
   - 每个别名词元 ≤ 24 字符、去重；引擎总数 ≤ 64；
   - 固定尺寸宽高在范围内（`normalize` 已裁剪，仅作兜底）；
   - 草稿中指向不存在文件的图标引用清空并记录 WARN。
3. 热键变更时，按启动器同款「交替 id 预留」策略：先在面板窗口上 `RegisterHotKey(next_id, ...)`；失败 → 提示「热键 X 已被占用，请换一个组合」，保留旧热键与窗口不关闭。
4. `save_search_settings(&draft)` 原子写；失败 → 回滚草稿、注销新热键、提示保存失败原因，窗口保持打开。
5. 成功：注销旧热键并切换 `hotkey_id`；`SearchModule` 应用新设置（重载图标缓存、失效静态层缓存、若面板可见则按新外观重排重绘）；写 INFO 日志；关闭窗口。
6. 取消：直接销毁窗口与子 EDIT 控件，草稿丢弃；已复制进资源目录的孤立文件不回收（下次保存时不做清理）。

## 9. 现有文件改动清单

| 文件 | 改动 |
| --- | --- |
| `src/main.rs` | `mod search;`；托盘菜单项与常量；`AppState.search`；`run()` 初始化；`save_settings_window` 主题同步；`WM_DESTROY` 调用 `shutdown` |
| `src/storage.rs` | `StoragePaths` 新字段与目录创建；`pub(crate)` 化通用读写/备份/唯一文件名；搜索配置读写、壁纸/图标导入；备份标签参数；单测 |
| `src/web_icons.rs` | `fetch_website_icon_into` 抽取；`WebIconSource::key/from_key`；单测 |
| `src/svg_icons.rs` | 无改动（复用 `render_bitmap_file` / `validate_file`） |
| `src/ui.rs` | 将文本/圆角/线条等绘制原语提升为 `pub(crate)` 供 `search::render`、`search::settings::paint` 复用；不改启动器绘制行为 |
| `src/ui/icon_layer.rs` | 把圆角 SDF alpha 遮罩抽成可复用函数（或复制同一实现到 `search/render.rs`，以最小侵入为准） |
| `Cargo.toml` | `windows-sys` features 增加 `Win32_System_DataExchange` |
| `README.md` | 功能列表补充：`Ctrl+\`` 搜索面板、托盘「搜索面板设置…」 |
| `docs/task.md` | 第 7 节记录本轮规划与后续状态 |

## 10. 测试计划

全部通过 GitHub Actions Windows Runner 执行（`cargo test --target x86_64-pc-windows-msvc`），本地不运行 cargo。

**单元/回归测试（按模块）**

- `search::model`：默认 24 个引擎且 URL 均含 `%s`；`normalize` 裁剪与非法值回退；未知字段 `extra` 保留；`SearchHotkey` 合法/非法组合与标签（`Ctrl + \``、`Alt + Shift + K`、`F12` 拒绝）；`WebIconSource::key/from_key` 往返。
- `search::store`：`search.json` 原子写 + 备份轮换；损坏时从备份恢复；备份也损坏时返回可读错误且不阻塞（`SearchLoad.error`）；旧版 `search-engine.json` 导入解析与同名 `.ico/.png` 复制；壁纸/图标导入扩展名、大小上限与相对路径。
- `search::engine`：百分号编码与 Python `quote` 一致（中文、空格、`/`、emoji）；`%s` 多处替换；`@` 解析各分支（邮箱、末尾 `@`、有效/无效别名、仅 `@xxx`）；多选提交返回全部 URL。
- `search::panel`：过滤防抖（标记待过滤 → 执行后可见列表正确、大小写不敏感、`@` 空尾显示全部）；网格四向导航环绕与滚动入视口；`Ctrl+点击` 多选切换与过滤时清空；隐藏重置；禁用引擎不出现；96/144/192 DPI 与多种面板尺寸下命中矩形与布局。
- `search::render`：离屏 GDI+ 像素校验——圆角 0 与 16 的角部 alpha（角点透明、中心不透明、边缘过渡值介于 0–255）；投影外扩区；深/浅主题输入条与文字色；图标圆角 SDF 抗锯齿；预览绘制与面板绘制使用同一布局（同输入同矩形）。
- `search::settings`：1080×700 及多 DPI 下导航/表单/舞台/按钮命中矩形均在客户区内且不重叠；草稿取消不污染源设置；校验错误文案与触发条件（无启用引擎、重复名称、URL 缺 `%s`、非法别名）；热键捕获 `Esc` 取消；保存失败回滚内存草稿并保留旧热键（沿用启动器 `settings_save_failure_*` 测试手法）。
- 既有测试保持通过：`web_icons`（含新增 `*_into` 目标目录断言）、`storage`、`ui::search`（启动器 Ctrl+F 浮层）。

**CI**

- 沿用 `.github/workflows/windows-build.yml`：测试、release 构建、既有基准与 EXE 上传；不新增依赖。

**手工验收（新版 EXE）**

- 浏览器/记事本/VSCode 选中文字后按 `Ctrl+\``：面板在鼠标所在屏居中弹出、输入框带入选中文字、光标在末尾；关闭后再次唤出为空。
- 微软拼音/搜狗输入法输入中文，候选窗跟随输入框；粘贴、选区替换、右键粘贴正常。
- `@` 过滤、`@` 末尾、邮箱样文本回车；`Ctrl+点击` 多选后回车打开多个标签页。
- 点击面板外、按 `Esc`（先清多选再关闭）、点击引擎块；`Ctrl+\`` 在面板可见时拉回焦点不隐藏。
- 托盘「搜索面板设置…」：改壁纸/圆角/压暗/尺寸、增删改排序引擎、自动获取图标（三种来源）、选择本地 SVG/ICO 图标、改快捷键并测试冲突提示；保存后面板立即生效；取消不生效。
- 100%/125%/150%/200% 缩放与双屏不同 DPI；重启后配置保留；手工破坏 `search.json` 验证备份恢复与提示。

## 11. 里程碑

- **M0 规划**
  - [x] 调研 `wind-search` 与 `wind_desktop_rs` 现有实现（托盘、存储、热键、图标、设置面板）
  - [x] 建立 `src/search/`、`src/background_image/` 目录与占位 `mod.rs`
  - [x] 编写 `docs/SearchTask.md` 并同步 `docs/task.md` 第 7 节
  - [x] 评审本规划并确认第 12 节待定项（用户确认后开始实现）
- **M1 骨架与存储**
  - [x] `StoragePaths` 扩展与 `storage.rs` 通用能力 `pub(crate)` 化（`search.json`、`assets/search`、备份标签）
  - [x] `search/model.rs`、`search/store.rs`、`search/engine.rs` 与单测
  - [x] `main.rs` 接入 `mod search;` 与 `SearchModule`
- **M2 面板逻辑与渲染**
  - [x] `search/panel.rs` 状态机与布局 + 单测
  - [x] `search/icons.rs`（本地加载、占位块、圆角遮罩、缓存）
  - [x] `search/render.rs` 静态层与每帧绘制 + 离屏像素测试
- **M3 面板窗口、热键与剪贴板**
  - [x] `search/window.rs` 分层窗口 + 拥有者 EDIT 输入 + 失焦隐藏
  - [x] `search/hotkey.rs`、`search/clipboard.rs`
  - [ ] 新版 EXE 实机验证（IME、焦点、失焦隐藏、多显示器与 DPI）
- **M4 设置窗口**
  - [x] `search/settings/{mod,model,layout,paint,actions}.rs`
  - [x] 五个页面、实时预览舞台与规格条、引擎编辑与校验
  - [x] 后台抓取图标线程与消息回传
- **M5 集成与收尾**
  - [x] 托盘「搜索面板设置…」、主题同步、退出清理
  - [x] `README.md`、`docs/task.md` 更新
  - [x] 推送并通过 GitHub Actions 测试/构建（运行 #98，提交 a4cc03f：全部测试、release 构建、三项基准与 EXE 上传通过）
  - [ ] 完成第 13 节验收清单
- **M6 BackgroundImage（暂缓，后续单独立项）**
  - [ ] 参考 `wind-search/BackgroundImage.py`：458×874 纯背景浮窗、`Alt+-` 在鼠标处呼出、左键/进入即隐藏、置顶不抢焦点、`src/background_image/` 模块与存储

## 12. 决策与风险

| 项 | 决策 | 备注 / 风险 |
| --- | --- | --- |
| 搜索配置落点 | 独立 `search.json`（Roaming）+ `assets/search/`（Local），不写进 `settings.json` | 搜索配置损坏不阻塞启动器启动；导入/导出启动器设置时不包含搜索配置 |
| 面板窗口形态 | 分层窗口（`UpdateLayeredWindow`）+ 拥有者弹出式原生 EDIT | 兼顾像素级圆角/阴影与原生 IME；风险是 EDIT 与面板的焦点/层级在个别输入法下异常，回退方案为窗口内自绘输入 + IMM32 |
| 面板布局 | 与旧版 `search.py` 一致：壁纸铺满圆角面板，无边框搜索框（上 20 / 左 50），1 px 分割线，单列引擎列表（行高 70、图标 40、名称 20 px、悬停/多选半透明遮罩、右侧细滚动条） | 原生 EDIT 用壁纸裁剪生成的图案画刷作背景，视觉上透明；`↑↓` 线性切换引擎，`←→` 留给输入框光标 |
| 热键默认值 | `Ctrl + \``（`modifiers=2, key=0xC0`） | `VK_OEM_3` 在常见中文键盘布局可用；`SearchHotkey` 独立校验，不影响启动器 `Alt+Q` |
| 默认资源 | 不内嵌默认壁纸（面板默认渐变底）；内嵌 24 个旧版引擎 `.ico` 图标（释放到 `assets/search/icons/{id}.ico`），旧配置中 `icon: null` 自动补齐 | 图标缺失时仍显示首字母占位块 |
| 主题 | 面板与设置窗口跟随启动器 `theme.mode` | 搜索设置窗口内不提供主题切换；舞台恒深色属于设计选择 |
| 引擎标识 | 稳定 `id` + 显式 `icon` 路径 | 改名不丢图标；旧版按名称找图标的约定只在导入时使用 |
| 图标抓取时机 | 仅设置页手动触发（单个/补全缺失），不在启动时联网 | 避免后台静默请求与离线等待 |

## 13. 验收清单

- [ ] `Ctrl + \`` 在任意前台应用（含面板已打开时）按预期显示/拉回焦点；`Esc` 与点击面板外隐藏
- [ ] 唤出自动复制选中文本、多行折叠、关闭开关后不发送 Ctrl+C
- [ ] 中文 IME、粘贴、选区、`Ctrl+F`、方向键、`Enter`、`Ctrl+点击` 多选、滚轮全部正常
- [ ] 引擎网格在 96/144/192 DPI、不同壁纸宽高比与固定尺寸下布局与圆角边缘正常
- [ ] 托盘菜单出现「搜索面板设置…」，打开设置窗口后五个页面可完整键盘/鼠标操作
- [ ] 壁纸更换/清除/适应方式/圆角/压暗/尺寸与图标大小/圆角/来源修改在预览舞台即时反映，保存后面板立即生效
- [ ] 引擎增删改、排序、启用开关、自动获取图标（三来源）、本地图标、导入旧版 `search-engine.json` 与校验提示正确
- [ ] 快捷键捕获、冲突提示保留旧值、保存失败回滚
- [ ] `search.json` 原子写、备份轮换与损坏恢复；重启后配置与资源保持
- [ ] GitHub Actions 测试、release 构建与 EXE 上传全部通过

## 14. 实现记录（2026-12-19）

- **新增文件**：`src/search/{mod,model,store,engine,hotkey,clipboard,panel,window,render,icons}.rs`、`src/search/settings/{mod,model,layout,paint,actions}.rs`；`src/background_image/mod.rs` 仍为占位。
- **改动文件**：`src/main.rs`（`mod search;`、托盘 `ID_TRAY_SEARCH_SETTINGS = 1005`、`AppState.search`、主题同步、退出清理，`bring_to_foreground`/`pick_file` 提升为 `pub(crate)`）、`src/storage.rs`（搜索路径、`pub(crate)` 通用读写/备份/唯一文件名、`import_icon_into`、备份标签）、`src/web_icons.rs`（`fetch_website_icon_into`、`WebIconSource::key/from_key`）、`src/ui.rs` 与 `src/ui/bitmap.rs`（绘制原语与 DIB 位图 `pub(crate)` 化）、`Cargo.toml`（`Win32_System_DataExchange`、`Win32_System_Memory`）。
- **与规划的差异**：
  - 面板键盘导航：`↑/↓` 线性切换（`←/→` 保留给原生 EDIT 光标），见 4.4 / 4.5。
  - 设置窗口逻辑尺寸 1280×720，`Consolas` 仅用于纯 ASCII 数值，中文统一 YaHei UI，见 7.3。
  - 面板分层窗口 + 拥有者弹出式原生 EDIT 按规划实现；`bring_to_foreground` 复用启动器逻辑。
  - 设置窗口加载时若 `search.json` 损坏且无可用备份，以默认值启动并把错误文案留在 `SearchModule.load_error`，不阻塞启动。
- **CI 修复记录**：首轮提交 df9123c 后经 8 次运行（#91–#98）迭代修正：windows-sys 模块归属（Monitor*/ClientToScreen/InvalidateRect/UpdateWindow 在 Gdi，SetFocus/SetCapture/ReleaseCapture/TrackMouseEvent 在 KeyboardAndMouse，WM_MOUSELEAVE 在 Controls，GetClipboardSequenceNumber 在 DataExchange）；`ES_AUTOHSCROLL` 在 windows-sys 为 i32，改为本地 `const u32`；`PanelLayout` 不能 derive `Debug`（RECT 无 Debug）；`RECT` 无 `PartialEq` 改手写 `rect_eq`；`EM_SETSEL` 的 lParam 需 `LPARAM`；`settings::actions::sync_edits` 改为 `pub`；子 EDIT 创建补全 12 个参数；无壁纸时的渐变与压暗改为软件像素填充（避免 GDI+ 渐变在 PARGB 画布上的 alpha 不确定性）；两处单测期望修正（`@bd` 同时命中「豆瓣读书 dbds」改用 `@百度`；圆角测试分别断言画布遮罩 alpha 0 与窗口缓冲中透出的阴影）。
- **CI 可观测性**：`.github/workflows/windows-build.yml` 的测试步骤改用 `--message-format=short`，失败注解直接带 `文件:行:列`。
- **待验证**：本地无 Rust 工具链，未执行 `cargo test`；CI 运行 #98 已全绿，仍需用新版 EXE 完成第 13 节实机验收。

## 15. 界面回归旧版 `search.py` 与白框修复（2026-12-19 下午）

- **问题**：修复 EDIT 创建后，面板只弹出一个白色输入框，分层窗口内容不可见；同时新界面为「白色输入条 + 引擎网格卡片 + 底部提示」的改版，与旧版 `search.py` 差异过大。
- **白框原因**：`repaint_panel` 在隐藏窗口上用 `UpdateLayeredWindow(..., NULL, NULL, ...)` 更新分层表面，且 `bring_to_foreground` 在更新后又调用 `SetWindowPos(..., SWP_SHOWWINDOW)`；现改为先 `SWP_SHOWWINDOW` + 置前，再用显式目标位置/尺寸调用 `UpdateLayeredWindow`，并在失败时写 ERROR 日志；`hide_panel`/`show_panel` 增加几何与隐藏日志便于排查。
- **界面改回旧版风格**：
  - `panel.rs`：`layout_at` 改为单列布局（搜索框 top 20/left 50、高 40，分割线在 y=70，列表行高 70，图标 40，左右边距 50）；`content_size` 改为按壁纸原尺寸铺满并仅在超出工作区时等比缩小（不再留 15% 边距）。
  - `render.rs`：`paint_panel` 移除输入条、网格卡片、底部提示，改为无边框输入文字 + 1 px 分割线（rgba(0,0,0,0.2)）+ 单列引擎行（40 px 图标、微软雅黑 20 px 黑色名称、悬停 0.10 / 当前 0.18 / 多选 0.30 黑色遮罩、右侧 8 px 细滚动条）。
  - `window.rs`：原生 EDIT 字体改为微软雅黑 27 px（20 pt）黑色文字；用 `bg_pixels` 中输入框区域生成 DDB 图案画刷，经 `WM_CTLCOLOREDIT` 返回并 `SetBrushOrgEx(0,0)`，使 EDIT 背景与壁纸无缝衔接（视觉透明）。
  - 默认资源：内嵌旧版 24 个 `.ico` 图标到 `assets/search/icons/{id}.ico`，`load_search_settings` 释放并给 `icon: null` 的默认引擎自动补路径；`default_engines()` 直接带图标。
  - 配置迁移：`schemaVersion` 1→2，旧默认值 `dim=35→0`、`cornerRadius=16→10`，默认面板恢复旧版无压暗、10 px 圆角。
- **待验证**：推送后等 CI 结果；实机按 `Ctrl+\`` 检查壁纸、搜索框透明背景、分割线、24 个引擎图标与列表滚动，并查看日志中 `show ...` / `UpdateLayeredWindow 失败` 行。

## 16. 搜索框黑色修复（2026-12-19 下午）

- **问题**：新版面板弹出后原生搜索输入框背景是纯黑色，没有透出壁纸。
- **根因**：`window.rs` 的 `rebuild_edit_pattern` 用 `CreateCompatibleBitmap(CreateCompatibleDC(NULL), ...)` 生成 DDB。内存 DC 默认选中 1bpp 单色位图，`CreateCompatibleBitmap` 随之返回 1bpp 单色位图，BitBlt 后的 DDB 全黑，`CreatePatternBrush` 把它作为 EDIT 背景画刷就涂成了黑色。
- **修复**：
  - 不再走 DDB + BitBlt，直接把裁剪好的 32bpp `CreateDIBSection` 位图交给 `CreatePatternBrush`（已用脚本验证可直接正确上色；`WM_CTLCOLOREDIT` + `SetBkMode(TRANSPARENT)` 下背景能正常绘制）。
  - 修正裁剪偏移：`layout.edit` 已包含阴影边距 `pad`，去掉重复加的 `panel.pad`。
  - 图案画刷创建失败时写入 ERROR 日志并回退白色实心画刷。
- **说明**：旧版 `search.py` 用 `Qt.WA_TranslucentBackground` + `background-color: rgba(0,0,0,0)` 实现真透明；Rust 版面板是 `UpdateLayeredWindow` 分层窗口，无法承载透明子控件，因此 EDIT 仍用「壁纸裁剪图案画刷」模拟透明，视觉上与壁纸无缝衔接。

## 17. 搜索面板设置窗口按原型美化（2026-12-19 晚）

- **布局重构**：`settings/layout.rs` 改为侧栏 + 主工作区 + 底栏结构，新增 `Glyph`/`ButtonStyle`/`PillTone`/`BetweenControl` 等描述类型与卡片式 `WidgetKind`（Card、CardHeader、Between、Slider、Segment、Field、IconPicker、WallpaperGrid、IconShowcase、KeyStage、InfoBox、DataRow、EngineRow、EditorHeader、ButtonRow 等）；`settings/paint.rs` 按原型实现浅/深两套配色（`#F6F7FA` 纸面、`#FFFFFF` 卡片、`#635BDF` 强调色、圆角 16 卡片与四个圆角控件）。
- **品牌与导航**：侧栏使用 Wind Desktop 名称与自绘风形图标，分区为「个性化（壁纸与外观 / 图标样式）」「功能设置（搜索引擎 / 快捷键）」「系统（数据管理）」，底部为唤出快捷键提示卡与版本号。
- **壁纸页**：左侧三张卡片（面板壁纸网格 + 添加图片 + 清除壁纸 + 适应方式；面板外观圆角/压暗滑块；面板尺寸模式与宽高输入），右侧实时预览卡片含实时同步徽标、舞台、三列规格信息与提示。壁纸库每张缩略图右上角新增删除徽标（确认后释放 GDI+ 缩略图并删除 `assets/search/wallpapers` 文件，若为当前壁纸则同步清除选中态）。
- **搜索引擎页**：左侧引擎列表卡片（启用计数胶囊、添加引擎、搜索框实时过滤、行内图标/别名标签/启用圆点、底部恢复默认与导入旧版），右侧固定编辑器（图标 + 名称 + 状态 + 启用开关、名称/搜索 URL/别名输入、引擎图标预览与自动获取/选择文件/清除、**获取来源分段选择器**、上移/下移/删除引擎）。图标获取来源已从「图标样式」页移除。
- **图标样式页**：居中栏「图标外观」卡片（6 个启用引擎图标展示 + 图标大小/圆角滑块）与「图标补全」卡片（自动补全缺失图标，沿用引擎页选定的来源）。
- **快捷键页**：键帽舞台（录制时显示提示）、修改快捷键按钮、自动带入选中文本开关与桌面端说明。
- **数据管理页**：本地存储卡片显示真实 `search.json` 路径与体积、`assets/search` 路径与资源数量（忽略原型中的浏览器本地存储文案）；备份与迁移卡片提供导出配置 JSON 与打开数据目录；重置设置卡片提供恢复全部默认。
- **其他**：底栏实时显示「暂无未保存的更改 / 有尚未保存的更改」；页头新增页面级「恢复默认」；`FieldId` 新增 `EngineSearch`（原生 EDIT 实时过滤引擎列表）；`store::delete_wallpaper` 新增；`main.rs` 的 `pick_save_file` 提升为 `pub(crate)` 供导出配置使用；`layout.rs` 单测同步更新并新增壁纸删除命中测试。
- **验证**：提交 015e219 已推送，GitHub Actions 运行 50473483976（Run tests / Build release / 三项基准 / EXE 上传）全部通过；实机检查设置窗口各页视觉、原生输入框位置、壁纸删除与导出。

## 18. 设置窗口合并到统一设置中心（2026-12-19）

- 搜索面板设置从 `src/search/settings/` 迁移到顶层 `src/settings/`，与桌面设置合并为一个顶层设置窗口（窗口类 `WindDesktop.Settings`）。
- 导航改为三级路由：`设置 / 分区（桌面设置、搜索面板设置）/ 页面`；搜索页面内容与交互保持不变，桌面页面按同一卡片视觉风格新增。
- 托盘菜单移除单独的「搜索面板设置…」，统一为「设置…」；启动器右侧边栏设置已删除，侧栏设置按钮打开统一设置窗口。
- 设置窗口标题栏新增最小化/最大化/还原按钮，保存时同时校验并保存 `settings.json` 与 `search.json`。

## 19. 搜索面板细节修复（2026-12-19 晚）

- **去掉右侧滚动条**：`render::paint_panel` 删除右侧 8 px 细滚动条的自绘代码；滚轮与 `↑/↓` 仍可滚动引擎列表，只是不再显示滚动条。
- **阴影可配置**：`PanelSettings` 新增 `shadow`（开关）、`shadowOpacity`（0–100%）、`shadowBlur`（0–32 px）、`shadowY`（0–40 px），默认 36% / 9 px / 6 px 保持原视觉效果；`panel::shadow_enabled/shadow_padding` 统一决定分层窗口外边距，`render::build_window_background` 按配置生成阴影；关闭阴影或浓度为 0 时外边距为 0。设置中心「搜索面板设置 → 壁纸与外观」新增开关与三个滑块，开关关闭时滑块隐藏，页面恢复默认同步重置。
- **固定尺寸按实际像素**：`panel::content_size` 在 `fixed` 模式不再乘 `px(scale, …)`；125% 缩放下配置 1080×607 现在得到 1080×607 的内容区域（原为 1350×759），仅在超出工作区时等比缩小；设置提示文案同步更正。
- **字体与居中**：面板绘制与原生 EDIT 统一使用微软雅黑（`render::PANEL_FONT_FACE = "Microsoft YaHei"`）；引擎名称的绘制矩形改为与图标相同的垂直区间，文字中心与图标中心严格重合。
- **验证**：新增/更新 4 组单测（阴影开关与外边距、阴影像素透明度、固定尺寸不随 DPI 放大、阴影控件出现条件）；本机无 Rust 工具链，按项目约定推送后由 GitHub Actions 验证。
