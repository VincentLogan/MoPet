# MoPet 总进度

## 当前已实现功能

- Tauri v2 Linux X11 桌宠。透明置顶、输入区穿透和四边吸附。单宠换位可关闭，主宠顺序持久化并与控制台同步。新增分身按加入顺序追加到队尾，允许跨 Agent 交错换位。
- 本地三层皮肤扫描（随包内置资源 → 开发期 `../assets` → 用户配置目录 `~/.config/mopet/skins/`，后者覆盖前者）、导入及预解码。高 DPI 画布绘制待机、思考、待确认和摸头动效。主宠原地切帧，信息卡和彩蛋气泡保留首开预热。在静止或隐藏时暂停立绘刷新。
- Antigravity、Codex、Claude Code 和 DeepSeek Harness 的本地只读日志适配，包含 Antigravity CLI（`agy`）和 Codex 终端会话。显示顶层会话的思考、待确认、完成、计时和可用的上下文占比。Antigravity 桌面端主动停止时撤下对应任务，主任务等待子 agent 期间保持思考状态。DeepSeek Harness 支持明文 JSONL 和拼接的校验 Zstd 帧。
- 「交互与台词 → 用量与额度展示」可管理 Antigravity 和 Codex 的剩余额度条。默认每两分钟刷新，支持选择 5 小时、每周或两个窗口，也可仅手动刷新。Antigravity 查询偶发超时或失败时显示 30 分钟内的额度缓存，鉴权失败时清除缓存。关闭额度后停止查询。
- 完成时庆祝 2.4 秒。完成卡的底部倒计时条从 8 秒开始，超时自动收起并释放对应桌宠位置。点击卡片正文可提前收起并尝试切回会话，互动台词气泡也可点击跳转。
- Linux X11 的卡片和台词气泡可聚焦桌面客户端。Codex 桌面会话优先走官方会话链接。CLI 任务按日志文件或工作区绑定进程，再定位对应终端与 tmux / kitty 窗格。控制台显示四家适配状态、活跃会话数和回环 HTTP 地址，支持本地上报、移除和模拟任务。Claude 和 DeepSeek 桌宠可按需开启。
- Linux `.deb` 内置多尺寸应用图标和应用菜单入口。支持按配置目录隔离的单实例保护、重复启动唤起总控制台和 XDG 开机自启。
- Windows 10/11 x64 已接入原生透明叠层、鼠标穿透、窗口与终端聚焦、全屏隐身、单实例唤醒和当前用户开机自启。NSIS 交叉安装包已生成，Windows 桌面交互待实机验收。仓库提供 Linux 与 Windows 的构建检查流程。

## 最近一轮更新

**v0.4.1 · Windows 工作区兼容修复 · 2026-12-09**

- Antigravity、Claude Code 和 DeepSeek 在 Windows 上可保留 WSL 路径中的项目名。支持 Windows 盘符及 UNC 路径。
- DeepSeek 的损坏日志恢复测试使用可截断的文件句柄，兼容 Windows。修复基线 `12afd18` 已通过 GitHub Actions 的 Linux 和 Windows 作业。
- 提供 Linux AMD64 与 Windows x64 安装包，均内置四套默认立绘。Windows 桌面交互待实机验收。发布标签为 `v0.4.1`。[当前交接](HANDOFF.md)
