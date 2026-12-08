# Wind Desktop

使用 Rust 和原生 Windows API 构建的轻量桌面启动器，目标是保持低内存占用，并兼容现有 Wind Desktop 配置数据。

## 当前能力

- 原生 Windows 窗口和实时时钟
- 系统托盘常驻
- `Alt+Q` 显示或隐藏窗口
- 单实例唤醒
- 关闭窗口时隐藏到托盘
- 旧版 `data.json` 首次启动自动迁移

## 数据存储

小型设置与机器相关的启动器数据分开存放：

```text
%APPDATA%\WindDesktop\settings.json
%LOCALAPPDATA%\WindDesktop\library.json
%LOCALAPPDATA%\WindDesktop\assets\icons
%LOCALAPPDATA%\WindDesktop\assets\backgrounds
%LOCALAPPDATA%\WindDesktop\backups
%LOCALAPPDATA%\WindDesktop\logs
%LOCALAPPDATA%\WindDesktop\cache
```

旧版 `%APPDATA%\WindDesktop\data.json` 只作为迁移来源，不会被删除。设置 `WIND_DESKTOP_HOME` 可使用同一目录下的便携布局。

## 设计方向

- 单进程、原生渲染，不使用 WebView
- 窗口隐藏时停止无效绘制和刷新
- 使用 Windows Known Folder API 获取用户目录
- JSON 文件采用版本号、原子替换和轮换备份
- 用户资源使用相对路径，不绑定具体机器上的数据目录
- 优先使用系统原生能力处理托盘、全局热键和文件图标
- 使用 Rust 自身的所有权和资源管理方式，不照搬旧实现的补丁式逻辑
