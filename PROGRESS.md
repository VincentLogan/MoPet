# MoPet 总进度

## 当前已实现功能

- Tauri v2 Linux X11 桌宠。透明置顶、输入区穿透和四边吸附。单宠换位可关闭，主宠顺序持久化并与控制台同步。新增分身按加入顺序追加到队尾，允许跨 Agent 交错换位。
- 本地三层皮肤扫描（随包内置资源 → 开发期 `../assets` → 用户配置目录 `~/.config/mopet/skins/`，后者覆盖前者）、导入及预解码。高 DPI 画布绘制待机、思考、待确认和摸头动效。主宠原地切帧，信息卡和彩蛋气泡保留首开预热。在静止或隐藏时暂停立绘刷新。
- Antigravity、Codex、Claude Code 和 DeepSeek Harness 的本地只读日志适配，包含 Antigravity CLI（`agy`）和 Codex 终端会话。显示顶层会话的思考、待确认、完成、计时和可用的上下文占比。Antigravity 优先使用日志上报的上下文占比或容量，缺少容量时按已知模型估算，主动停止时撤下任务，等待子 Agent 或后台任务结束期间保持思考。DeepSeek Harness 支持明文 JSONL 和拼接的校验 Zstd 帧。
- 「交互与台词 → 用量与额度展示」可管理 Antigravity 和 Codex 的剩余额度条。默认每两分钟刷新，支持选择 5 小时、每周或两个窗口，也可仅手动刷新。Antigravity 查询偶发超时或失败时显示 30 分钟内的额度缓存，鉴权失败时清除缓存。关闭额度后停止查询。
- 完成时庆祝 2.4 秒。完成卡的底部倒计时条从 8 秒开始，超时自动收起并释放对应桌宠位置。点击卡片正文可提前收起并尝试切回会话，互动台词气泡也可点击跳转。启用提醒时主动弹出待确认卡，允许手动关闭，跳转成功或确认完成也会收起。
- Linux X11 的卡片和台词气泡可聚焦桌面客户端。Codex 桌面会话优先走官方会话链接。CLI 任务按日志文件或工作区绑定进程，再定位对应终端与 tmux / kitty 窗格。控制台显示四家适配状态、活跃会话数和回环 HTTP 地址，支持本地上报、移除和模拟任务。Claude 和 DeepSeek 桌宠可按需开启。
- Linux `.deb` 内置多尺寸应用图标和应用菜单入口。支持按配置目录隔离的单实例保护、重复启动唤起总控制台和 XDG 开机自启。
- Windows 10/11 x64 已接入原生透明叠层、鼠标穿透、窗口与终端聚焦、全屏隐身、单实例唤醒和当前用户开机自启。NSIS 交叉安装包已生成，Windows 桌面交互待实机验收。仓库提供 Linux 与 Windows 的构建检查流程。
- macOS 已接入菜单栏、透明叠层、局部穿透、桌面应用唤起、终端窗口定位、全屏隐藏和登录自启。提供 Universal DMG 构建流程，桌面交互待实机验收。

## 最近一轮更新

**R014 · v0.5.0 · 2026-12-14**

- 恢复 Antigravity 上下文条，固化任务结束状态，避免迟到的工具记录修改计时。托盘仅响应左键打开控制台，macOS 穿透检测改用 CoreGraphics 和窗口几何缓存。
- 前端构建及测试、61 项 Rust 测试、Linux 与 Windows x64 及 macOS 双架构 Clippy 通过。Linux X11 上下文回放、APT 模拟升级和 Windows 安装器完整性验证通过。Linux 与 Windows 各内置四套立绘，macOS 使用颜文字并支持导入。
- 修复 macOS 架构校验命令的参数顺序。[三平台 CI](https://github.com/VincentLogan/MoPet/actions/runs/49145912695) 全部通过，含双架构和 DMG 完整性校验。已发布 [v0.5.0](https://github.com/VincentLogan/MoPet/releases/tag/v0.5.0)，三个公开安装包均已下载并核对。
- 起点 `8bbf83d`，发布提交 `e72dacf`，轮次标签 `round/R014`。[验收记录](HANDOFF.md)
