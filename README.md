# Wind Desktop

使用 Rust 和原生 Windows API 构建的轻量桌面启动器。

## 当前阶段

- 原生 Windows 窗口和时钟
- 系统托盘常驻
- `Alt+Q` 显示或隐藏窗口
- 单实例唤醒
- 关闭窗口时隐藏到托盘
- 分组侧栏和项目卡片网格
- Windows Shell 原生文件、文件夹和快捷方式图标
- 右键添加文件、文件夹或网址，并配置名称、颜色、文字和图标缩放
- Favicons.page / Twenty Icons / Google 网站图标获取，失败时自动回退
- 单击选择、双击打开、滚轮滚动
- `Enter` 打开选中项目，`Esc` 隐藏窗口

## 开发方向

- 原生渲染，不使用 WebView
- 窗口隐藏时停止无效绘制
- 优先使用 Windows 原生能力
- 使用 Rust 的所有权和资源管理方式，不照搬旧实现中的补丁式逻辑
