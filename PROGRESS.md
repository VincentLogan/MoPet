# MoPet 总进度

## 当前已实现功能

- Tauri v2 Linux X11 桌宠。透明置顶、输入区穿透、四边吸附、单宠换位。跨 Agent 顺序持久化，并与控制台同步。
- 本地五帧皮肤扫描、导入及预解码。高 DPI 画布绘制待机、思考、待确认和摸头动效。主宠原地切帧，信息卡和彩蛋气泡保留首开预热。在静止或隐藏时暂停立绘刷新。
- Antigravity、Codex、Claude Code 和 DeepSeek Harness 的本地只读日志适配。显示顶层会话的思考、待确认、完成、计时和可用的上下文占比。DeepSeek Harness 支持明文 JSONL 和拼接的校验 Zstd 帧。分身可独立换位，已关闭的完成任务在同一轮内保持退场。
- 完成时庆祝 2.4 秒，随后恢复待机立绘。已完成卡片、定格耗时及绿光晕随未读任务继续保留。
- Linux X11 的待机卡和任务卡可聚焦桌面客户端。无窗口时按配置命令或系统入口启动。Codex、Claude Code 和 DeepSeek Harness 的 CLI 任务按日志文件或工作区绑定进程，再定位终端与 tmux / kitty 窗格。控制台实时显示四家适配状态、活跃会话数和回环 HTTP 地址，支持本地上报、移除和模拟任务。Claude 和 DeepSeek 桌宠可按需开启。

## 最近一轮更新

**R005 · Claude Code 与 DeepSeek Harness 适配 · 2026-12-06**

- 增加 Claude Code 与 DSH 的会话解析、子代理过滤、审批状态和上下文占比。四家适配器独立轮询，三家 CLI 共用 `/proc` 定位。
- GNOME X11 使用隔离会话日志、真实终端窗口及模拟桌面客户端联调。六个会话并发时画布采样约 62 FPS。验证两家新适配器的状态流转、完成分身退场及回环 HTTP 上报。
- 前端构建、Cargo 检查、Clippy 和 39 项单测通过。起点为 `4f1007e`（`round/R004`），交付标记为 `round/R005`。[逐项复核记录](HANDOFF.md#codex-执行与验证)
