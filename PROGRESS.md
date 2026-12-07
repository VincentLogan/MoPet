# MoPet 总进度

## 当前已实现功能

- Tauri v2 Linux X11 桌宠。透明置顶、输入区穿透、四边吸附、单宠换位。跨 Agent 顺序持久化，并与控制台同步。
- 本地三层皮肤扫描（随包内置资源 → 开发期 `../assets` → 用户配置目录 `~/.config/mopet/skins/`，后者覆盖前者）、导入及预解码。高 DPI 画布绘制待机、思考、待确认和摸头动效。主宠原地切帧，信息卡和彩蛋气泡保留首开预热。在静止或隐藏时暂停立绘刷新。
- Antigravity、Codex、Claude Code 和 DeepSeek Harness 的本地只读日志适配，包含 Antigravity CLI（`agy`）和 Codex 终端会话。显示顶层会话的思考、待确认、完成、计时和可用的上下文占比。DeepSeek Harness 支持明文 JSONL 和拼接的校验 Zstd 帧。分身可独立换位，已关闭的完成任务在同一轮内保持退场。
- 完成时庆祝 2.4 秒，随后恢复待机立绘。未读任务保留完成卡片、定格耗时和绿光晕。通过完成卡成功切窗 3 秒后收起仍在显示的提醒并让分身退场，原有浮层停留设置照常生效。
- Linux X11 的待机卡和任务卡可聚焦桌面客户端。无窗口时按配置命令或系统入口启动。Antigravity、Codex、Claude Code 和 DeepSeek Harness 的 CLI 任务按日志文件或工作区绑定进程，再定位终端与 tmux / kitty 窗格。控制台实时显示四家适配状态、活跃会话数和回环 HTTP 地址，支持本地上报、移除和模拟任务。Claude 和 DeepSeek 桌宠可按需开启。
- Linux `.deb` 安装包包含多尺寸应用图标和应用菜单入口。测试包内置八套立绘，轻量包使用内置颜文字。支持按配置目录隔离的单实例保护、重复启动唤起总控制台和 XDG 开机自启。

## 最近一轮更新

**v0.1.0 · Linux 八套皮肤测试包 · 2026-12-07**

- 从 `v0.1.0` 源码构建带立绘的 `.deb`，包含 Antigravity 五套、Codex 一套、Claude Code 一套和 DeepSeek Harness 一套。安装、同版本覆盖与皮肤导入见 [README](README.md)。
- 测试包附加到既有 [v0.1.0 发布页](https://github.com/VincentLogan/MoPet/releases/tag/v0.1.0)，原轻量包可继续下载。
