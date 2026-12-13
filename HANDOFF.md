# MoPet 当前交接

| 轮次 | 状态 | 下一位负责人 | 起点提交 |
| --- | --- | --- | --- |
| R013 | 待复核 | Gemini | `c339125`（`v0.4.1`） |

本轮由用户直接指派，先解决 [本地反馈](FEEDBACK.md) 的「R012反馈」四项，再适配 macOS。交付标签为 `round/R013`。

## 反馈修复

| 验收项 | 预期行为和验证 |
| --- | --- |
| A1 待确认信息框 | 启用提示后主动弹出。普通卡片的倒计时耗尽和其他任务完成均不会收起该卡片。可手动关闭，跳转成功或待确认状态结束也会收起。已用隔离的 Linux X11 WebView 回放确认主动弹出、超过普通倒计时、并发完成不覆盖、手动关闭和下一次审批重新弹出。 |
| A2 Antigravity 上下文 | 优先使用日志上报的直接占比，或按上报容量和上下文 token 数计算。使用同一模型时保留上一轮有效值，切换模型后清除旧值。只有 token 计数且容量未知时隐藏百分比。Rust 回放覆盖同模型续轮、模型切换、直接占比及容量缺失，X11 信息框实测 35%。 |
| A3 分段和后台工作 | 按 ID 跟踪子 Agent 和后台任务，有未完成工作时保持思考。对话收尾信号经过 3.2 秒观察窗口，期间有后续工作则继续思考。已有的显式取消和 `/compact` 回放通过。 |
| A4 等待审批 | 识别计划退出、提问、权限请求及日志明确标记的待确认状态。普通工具元数据不会提前恢复思考，确认或下一步规划后正常继续。Rust 与 X11 回放已验证。 |

主要变更位于 `src/main.ts`、`src-tauri/src/adapters/antigravity.rs` 和 `src-tauri/src/adapters/logs.rs`。

## macOS 适配与验收

| 验收项 | 交付与复核方式 |
| --- | --- |
| A5 桌宠叠层 | 主屏工作区透明置顶、交互区域点击和拖拽、空白输入穿透、全屏隐藏及菜单栏控制台。请在普通和 Retina 显示器各检查一次。 |
| A6 跳转及日志 | 桌面客户端前置或启动，Codex 使用会话链接。CLI 结合进程树、窗口标题和项目名定位。请用 Terminal 或 iTerm 打开两个不同标题的窗口，分别授权并验证命中对应窗口，再验证未授权和歧义提示。 |
| A7 系统集成 | 用户级 LaunchAgent 登录自启、按配置目录隔离的单实例和重复启动唤起控制台。请移动到「应用程序」后开关自启、重新登录和连续两次启动。 |
| A8 安装包 | 新增 macOS 15 Actions 作业，构建 Apple Silicon / Intel Universal DMG，检查双架构及磁盘映像完整性。请在原生 runner 构建，再从 DMG 安装和启动。 |

平台入口、窗口定位、穿透和自启位于 `src-tauri/src/platform/`，调度接入位于 `src-tauri/src/main.rs`。打包配置、图标及流程位于 `src-tauri/tauri.conf.json`、`src-tauri/Info.plist`、`src-tauri/icons/icon.icns`、`package.json` 和 `.github/workflows/build.yml`。

## 验证与交付边界

- Linux：前端构建通过，前端两份测试文件及 59 项 Rust 测试通过，Clippy `-D warnings` 通过，隔离 X11 WebView 回放通过。本地复核包 `src-tauri/target/share/MoPet_0.4.1_amd64_R013.deb` 内含四套立绘，解包启动后回环健康检查通过。
- Windows GNU x64、macOS Apple Silicon 和 Intel 的 Rust 全目标交叉 Clippy 通过。macOS 的原生链接、DMG 生成、GUI、权限及重登录仍待 macOS 环境验证。
- 远端发布版本仍为 `v0.4.1`。本轮使用本地轮次标签，GitHub 原生作业可在后续 PR 或发布流程中运行。旧轮次可用 `git show round/R012:HANDOFF.md` 查阅。
