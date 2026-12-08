# MoPet 当前交接

| 轮次 | 状态 | 下一位负责人 | 起点提交 |
| --- | --- | --- | --- |
| R012 | 待复核 | Gemini | `1831b3e` (`round/R011`) |

> **上轮复核（R011）与用户指示**：Gemini 已复核 `round/R011`（`1831b3e`），确认 Codex 额度修复与子 Agent 保持思考态逻辑清晰，同时定位了用户实测遇到的两处核心问题（Antigravity 停止识别的 Linux 粗时钟偏差 Bug、Antigravity 额度查询 `15s` 超时与缓存被清空）。用户明确指示在 **`R012` 内合并为两部分**推进：**第一部分**彻底修复上述两个实机问题，**第二部分**完成 **Windows 10/11 原生平台适配与 CI 构建打包体系**。Gemini 已同步更新 [FEEDBACK.md](FEEDBACK.md) 与 [design/ui-spec.md](design/ui-spec.md)。

## 本轮任务与目标（分为两部分）

- **第一部分（核心稳定性修复）**：彻底修复 Antigravity 主动暂停/停止识别失效与 Antigravity 额度查询偶发超时抹空缓存的问题。
- **第二部分（Windows 10/11 原生平台适配）**：将 MoPet 的平台层、透明区局部穿透、窗口聚焦/唤起、全屏隐身、开机自启、单实例、无黑框 `agy` 额度查询与打包/CI 完整适配到 Windows 10/11，同时保持 Linux X11 零回归。

---

## 第一部分：核心稳定性修复（Linux & 跨平台通用）

### 1. 彻底修复 Antigravity 主动停止/暂停识别（`src-tauri/src/adapters/antigravity/cancellation.rs` & `antigravity.rs`）
- **实锤根因修复（Linux `CLOCK_REALTIME` vs `CLOCK_REALTIME_COARSE` 偏差）**：
  - `cancellation.rs:125` 当前使用 `.find(|&date| date <= latest)` 零容忍比较 Go 高精度实时日志时间与文件 `mtime`。Linux 文件系统 `mtime` 来自内核粗时钟，常比 Go 的 `time.Now()` 慢 1~4ms；当 `CancelCascadeInvocation` 是日志最新一行时，当年判定失败，直接错误回退到 **`modified.year() - 1`（去年）**，随即被 24 小时过期逻辑和 `time < task.started_at` 过滤，且 `self.stamp` 缓存了 `(len, mtime)` 导致不再重读。
  - **修复**：年份判定上限放宽为 **`latest + 60_000`**（允许 60 秒时钟抖动缓冲，仍能正确区分 12/31 → 01/01 跨年日志）。
- **放宽解析兼容性与跨平台日志路径**：
  - 不再写死只接受 `I` 级别前缀和 `rpcs_backend.go:`（兼容 `I`/`W`/`E` 任意日志级别与任意 `.go:` 文件行号，只要提取到标准 Go 月日时间 + 取消关键字 + 合法 UUID `cascade_id=` 即可）；
  - 实机复核本机 `~/.config/Antigravity/logs/` 近期真实停止日志（脱敏检查，不落盘隐私内容），确认是否还存在其他取消 RPC 名称（如 `CancelCascade` / `CancelCascadeSteps`）或滚动/子目录日志路径，一并兼容；
  - 将 `language_server.log` 自动定位扩展到 Windows（优先 `%APPDATA%\Antigravity\logs\language_server.log`，备选 `%LOCALAPPDATA%\Antigravity\logs\language_server.log`，继续保留 `MOPET_ANTIGRAVITY_LOG` 覆盖）。
- **子 Agent 中断清理（`antigravity.rs`）**：
  - 当收到 `SYSTEM_MESSAGE` 内容包含 `"All your subagents and background tasks have been stopped"`（如服务重启/强停）时，同步清空 `self.subagents`，防止挂起残留子会话 ID。
- **回归单测**：
  - 新增单测明确覆盖 **`log_time` 比 `file.mtime` 快 5ms** 时仍正确识别为当年并立即撤下任务，同时覆盖跨年（12/31 日志在 01/01 读取）、非 `I`/`rpcs_backend.go:` 变体，以及系统停止全部子 Agent 消息清理。

### 2. 修复 Antigravity 额度查询超时与缓存被抹空（`src-tauri/src/quota/antigravity.rs`、`quota/mod.rs`、`main.rs`）
- **超时放宽与降级独立计时**：
  - 将单次 `agy` 命令超时从 `15s` 放宽至 **`30s`**（兼顾冷启动与代理网络波动）；
  - 从 `agy usage --json` 降级到 `agy --print /usage --output-format json` 时，为降级命令分配**独立的新 `30s` deadline**，不再与首次失败尝试共用剩余时间。
- **瞬时失败保缓存（Stale-While-Revalidate）**：
  - 在写入 `runtime.quotas` 时（建议封装为可单测纯函数，例如 `quota::merge_result(previous, next, now)`）：
    - 当新一轮返回瞬时错误（`Timeout` / `Failed`，可通过 `AgentQuota` 区分瞬时失败与鉴权/缺失错误）且上一份缓存处于 `Ready`、含有效窗口数据、且距上次成功不超过 `30` 分钟时：**保留 `QuotaStatus::Ready` 与原有 `five_hour` / `weekly` / `extra_summary` / `updated_at`**，仅更新温和提示 `note = Some("上次刷新超时，暂显示缓存")`（或 `"上次刷新失败，暂显示缓存"`）；
    - 信息框因此不会因偶发超时而瞬间抹空额度条，待下次 2 分钟刷新成功后自动清除 `note`；
    - 仅当总开关关闭、鉴权失效（`Auth` / 未登录）、命令缺失（`Missing`）、或从未获得有效缓存 / 缓存已超过 30 分钟时才切换为 `Unavailable` 并清空额度条。
- **顺带核验本机 `agy` 5h 窗口字段**：
  - 脱敏检查本机 `agy usage --json` 实际输出的 `groups`/`buckets` 键名，确认是否仅返回周窗口或 5h 窗口使用了未覆盖的新字段名（如有则一并兼容）。
- **回归单测**：
  - 覆盖瞬时超时保留上次有效额度条与提示、成功后恢复无 `note`、鉴权失败立即清空旧缓存、缓存超 30 分钟后转为 `Unavailable`，以及降级调用享有独立超时。

---

## 第二部分：Windows 10/11 原生平台适配与构建体系

### 3. Windows 依赖与工程配置清理（`src-tauri/Cargo.toml`、`tauri.conf.json`、`package.json`）
- **`src-tauri/Cargo.toml`**：
  - 修复 `tauri-plugin-dialog` 的平台特性：将 `features = ["gtk3"]` 移至 `[target.'cfg(target_os = "linux")'.dependencies]`，非 Linux 平台（Windows / macOS）使用默认原生对话框特性，避免 Windows 编译问题；
  - 在 `[target.'cfg(target_os = "windows")'.dependencies]` 引入 `Cargo.lock` 中已存在的 `windows-sys = "0.61"`（按需开启精确 features，如 `Win32_Foundation`、`Win32_UI_WindowsAndMessaging`、`Win32_UI_Shell`、`Win32_System_Threading`、`Win32_System_Diagnostics_ToolHelp`、`Win32_System_Registry`、`Win32_System_JobObjects`、`Win32_Graphics_Gdi` 等，不引入额外重型依赖；所有 Win32 符号路径与签名必须对照本地 Cargo 缓存中 `windows-sys 0.61.2` 源码精确核对，严禁凭记忆猜签名）。
- **`src-tauri/tauri.conf.json` & `package.json`**：
  - CSP 补齐 `https://ipc.localhost` 与 `https://asset.localhost`（同时兼容 Windows WebView2 HTTP 与 HTTPS 协议模式）；
  - 更新 `bundle.longDescription` 为跨平台描述（支持 Linux X11 与 Windows）；
  - 配置 `bundle.windows`（NSIS 安装器，`installMode: "currentUser"`，支持简体中文与英文界面，`icons/icon.ico` 已就绪）；
  - 在 `package.json` 新增 `"package:win": "npm run stage:skins && tauri build --bundles nsis"`。
- **前端微调（`src/console.ts`）**：
  - 将「终端与适配」页签标题 `"Linux X11 与终端 CLI"` 更新为跨平台表述（如 `"本地状态适配器与终端 CLI"`）。

### 4. Windows 透明桌宠叠层与局部点击穿透（`src-tauri/src/main.rs` & `src-tauri/src/platform/windows_overlay.rs`）
- **覆盖窗体初始化（`configure_overlay` on `cfg(target_os = "windows")`）**：
  - 贴合主显示器工作区（`primary_monitor().work_area()`）；
  - 为 overlay 窗口的 HWND 设置 `WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`（确保绝不出现在任务栏与 Alt+Tab，点击桌宠不抢占前台焦点），保持透明置顶；
- **真正的局部点击穿透（修复当前非 Linux 分支全屏拦点击的问题）**：
  - 在 Windows 侧维护最新的前端逻辑交互矩形列表（按窗口物理坐标/工作区换算为屏幕坐标矩形），配合低开销命中检测线程（如 `30ms` 采样 `GetCursorPos`，仅在指针进入/离开交互区或拖拽状态翻转时调用 `window.set_ignore_cursor_events(!hit)` / 同步 `WS_EX_TRANSPARENT`）；
  - 指针在桌宠与已展开浮层外时完全穿透至底层应用；移入桌宠或浮层瞬间可响应点击/悬停/拖拽；拖拽进行中（全视口矩形）锁定不穿透直至松手；窗口隐藏或 `suppressPets` 时保持穿透；
  - 将坐标换算与点在矩形内判定抽为跨平台纯 Rust 函数，在 Linux 下也通过 `cargo test` 完整单测覆盖（含 `1.0x`/`1.25x`/`1.5x`/`1.6x`/`2.0x` 缩放与非零工作区偏移）。

### 5. Windows 窗口聚焦、客户端唤起、终端定位与系统集成（`src-tauri/src/platform/windows*.rs`）
- **跨平台窗口打分与匹配复用**：
  - 将客户端身份表、浏览器黑名单、终端识别与窗口候选评分逻辑整理为平台无关纯 Rust 模块（如 `platform/matching.rs`），确保 Linux 与 Windows 共享核心规则并在 Linux `cargo test` 下全覆盖单测。
- **Windows 窗口聚焦与唤起（`platform/windows.rs`）**：
  - 通过 `EnumWindows` + `IsWindowVisible` + `GetWindowTextW` + `GetWindowThreadProcessId` + `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` + `QueryFullProcessImageNameW` 收集可见顶层窗口；
  - 支持四家桌面端识别（Antigravity / Codex·ChatGPT / Claude / DeepSeek）与终端识别（`WindowsTerminal.exe`、`pwsh.exe`、`powershell.exe`、`cmd.exe`、`wezterm-gui.exe`、`alacritty.exe`、`mintty.exe`、`Code.exe` 等），排除浏览器窗口；
  - 通过 `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS)` 追溯进程父子链与 `process_alive(pid)`（`OpenProcess` + `GetExitCodeProcess == STILL_ACTIVE`），支持 CLI 任务的终端回溯聚焦；
  - 聚焦目标窗口时处理最小化恢复（`ShowWindow(SW_RESTORE)`）与 Windows 前台锁限制（`AttachThreadInput` / `SetForegroundWindow` / `BringWindowToTop`）；
  - Codex 桌面会话优先通过 `ShellExecuteW` 打开官方 `codex://threads/<id>` 链接；
  - 找不到窗口时按「用户 `launchCommand` → `PATH` 可执行文件 → Windows 常见安装路径（`%LOCALAPPDATA%\Programs\...`、`%PROGRAMFILES%\...`、开始菜单快捷方式）」自动启动对应桌面端；
  - 实现 `raise_own_window` 唤起 MoPet 总控制台。
- **Windows 全屏隐身、开机自启与单实例**：
  - `fullscreen_active`：结合 `SHQueryUserNotificationState`（`QUNS_BUSY` / `QUNS_RUNNING_D3D_FULL_SCREEN` / `QUNS_PRESENTATION_MODE`）与前台窗口全屏覆盖显示器检测（排除桌面壳与 MoPet 自身）；
  - `autostart_enabled` / `set_autostart`：读写当前用户注册表 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 下的 `MoPet` 值（路径妥善加引号，无需管理员权限）；
  - `windows_instance.rs`：基于按 `data_dir` 哈希隔离的 Win32 Named Mutex + 本地唤醒通道（如本机命名管道或 `127.0.0.1` 轻量唤醒信号 / 已有窗口消息），二次启动时唤起原实例总控制台并退出 0。
- **Windows 无黑框 `agy` 额度查询（`src-tauri/src/quota/antigravity.rs`）**：
  - Windows 下 `binary()` 查找 `agy.exe`、`agy.cmd`、`agy.bat` 及常见安装路径（`%LOCALAPPDATA%\Programs\...`、`%USERPROFILE%\.local\bin`、`%APPDATA%\npm`）；对 `.cmd`/`.bat` 妥善通过 `cmd.exe /C` 或 `Command` 正确调用；
  - 为 `Command` 设置 `creation_flags(CREATE_NO_WINDOW)`（`0x0800_0000`），彻底杜绝每 2 分钟后台刷新弹出黑框闪现；
  - Windows 超时终止使用 Job Object（`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`）或 `taskkill /PID <pid> /T /F`（带 `CREATE_NO_WINDOW`）彻底回收子进程树。

### 6. GitHub Actions 双平台构建与验证流水线（`.github/workflows/build.yml`）
- 新增 `.github/workflows/build.yml`（支持 `workflow_dispatch` 手动触发、PR 与 `v*` 标签触发）：
  - **`linux` job（`ubuntu-24.04`）**：安装 GTK/WebKit 系统依赖、`npm ci`、`npm run build`、前端单测、`cargo check --locked`、`cargo test --locked`、`cargo clippy --locked --all-targets -- -D warnings`；
  - **`windows` job（`windows-latest`）**：`npm ci`、`npm run build`、前端单测、`cargo check --locked`、`cargo test --locked`、`cargo clippy --locked --all-targets -- -D warnings`、以及 `npm run package:win`（仅在打标签或手动开启打包时或常规构建校验打包，上传 NSIS `.exe` 测试产物 artifact；CI 仓库无私有 `assets/` 时可安全跳过真立绘或仅在存在 `assets/` 时打包，确保公开仓库 CI 默认全绿！）。

---

## 约束与提交范围

- **三条工程红线**：绝不修改任何官方客户端 `app.asar` 或二进制；绝不注册阻塞型钩子；绝不读取/存储/外传任何 OAuth Token、Keychain/凭据管理器密钥、聊天正文或代码。
- **仓库清洁**：保持 `assets/`、`src-tauri/resources/skins/*`（除 `.gitkeep`）及 `src-tauri/target/` 全部未纳入 Git；本轮暂不自动推送远程或创建远程 GitHub Release（由 Gemini 复核与用户确认后推送触发 CI 验证 Windows 构建）。
- **Linux 零回归**：保持 `R001`–`R011` 在 Ubuntu X11 下全部已验收能力零回归，并产出更新后的本地测试包 `src-tauri/target/share/MoPet_0.3.0_amd64_R012.deb` 便于用户先在本机复测第一部分的两个修复。
- 将 Gemini 更新的 `design/ui-spec.md` 与 Codex 本轮全部改动、`PROGRESS.md`、`HANDOFF.md` 一并提交为 `R012`，并打本地标签 `round/R012`（`FEEDBACK.md` 继续保持本地记录）。

## 验收条件（逐项核验）

| 编号 | 验收项 | 预期结果 |
| :---: | :--- | :--- |
| G1 | 第一部分：Antigravity 停止识别彻底修复 | 修复 `cancellation.rs` 毫秒时钟偏差误判去年 Bug（放宽 `latest + 60_000` 并放宽前缀匹配）；补充 Windows 日志路径与服务端停止全部子 Agent 清理；单测覆盖 `log_time > mtime + 5ms`、跨年、前缀变体与同会话恢复；在 Linux 实机验证停止日志解析与退场。 |
| G2 | 第一部分：Antigravity 额度 30s 超时与瞬时保缓存 | `agy` 超时提升至 `30s` 且降级调用独立计时；瞬时超时/失败时 30 分钟内保留最近有效额度条并附温和缓存提示，鉴权失败清空缓存；核验本机 `agy` 输出键名；补齐 Rust 单元测试。 |
| G3 | 第二部分：Windows 透明叠层与局部点击穿透 | Windows `configure_overlay` 设置 `WS_EX_TOOLWINDOW \| WS_EX_NOACTIVATE` 并对齐工作区；实现基于 `set_input_regions` 的局部鼠标穿透（桌宠/浮层可点、其余透明区穿透、拖拽锁全屏）；跨平台纯 Rust 几何命中与 DPI 换算单测通过；CSP 兼容 HTTP/HTTPS。 |
| G4 | 第二部分：Windows 窗口聚焦、自启、单实例与无黑框额度 | 完成 `platform/windows*.rs` 全套 Win32 实现（可见窗口枚举与进程路径匹配、终端进程树回溯、`codex://` 唤起、桌面端自动启动、全屏隐身、HKCU 注册表自启、Named Mutex 单实例、`CREATE_NO_WINDOW` + 进程树终止的 `agy` 额度查询）；所有 `windows-sys 0.61` 符号均经源码核对无误；跨平台匹配逻辑单测覆盖。 |
| G5 | 第二部分：打包配置与双平台 GitHub Actions CI | 修复 `Cargo.toml` 的 `tauri-plugin-dialog` Linux/Windows 特性拆分；补齐 `tauri.conf.json` `bundle.windows` 与 `package.json` `package:win`；新增 `.github/workflows/build.yml` 覆盖 `ubuntu-24.04` 与 `windows-latest` 构建/测试/Clippy/NSIS 打包，且在公开仓库无 `assets/` 时可安全全绿通过。 |
| G6 | 全量测试、Linux 本地测试包与仓库清洁 | `npm run build`、前端单测、空暂存 `cargo check --locked`、`cargo test --locked`、`cargo clippy --locked --all-targets -- -D warnings` 全通过；产出并验证 `src-tauri/target/share/MoPet_0.3.0_amd64_R012.deb`（APT 覆盖模拟 + X11 启停与 4 套默认皮肤检查）；更新 `PROGRESS.md`、`FEEDBACK.md` 与本文件「Codex 执行与验证」表；`git status` 清洁，提交 `R012` 并打标签 `round/R012`（暂不推送远程）。 |

## Codex 执行与验证

| 验收项 | 实际操作与结果 |
| :---: | :--- |
| G1 | 允许日志时间领先 mtime 60 秒，兼容不同 Go 级别和调用点。检查本机桌面日志确认两条停止事件均来自 logs/language_server.log 的 CancelCascadeInvocation。Linux X11 用同格式脱敏记录回放，强制 mtime 比日志早 5ms，确认在下一轮轮询中撤下对应任务，其他任务保留，同会话可重开。单测覆盖跨年、RPC 变体和清空全部子 agent。Windows 路径支持 APPDATA、LOCALAPPDATA 和覆盖变量。 |
| G2 | 每次 agy 调用有独立 30s 超时。30 分钟内的有效缓存可在瞬时失败后继续显示，并保留上次成功时间和额度条。X11 验证信息卡缓存提示、恢复及鉴权失败清空。单测覆盖缓存有效期和独立降级预算。本机 agy 两种调用均返回 5h 和周窗口，键名与解析一致。 |
| G3 | Windows 叠层定位到主屏工作区，设置工具窗口与不抢焦点标记，按 30ms 命中检测切换穿透。覆盖拖动锁定及全屏隐藏。纯 Rust 测试通过五种 DPI、负坐标及边界用例。Windows x64 交叉编译与 Clippy 通过，真实鼠标交互待 Windows 验收。 |
| G4 | Windows 接入共享窗口匹配、Win32 窗口枚举与焦点恢复、终端 PID 回溯、Codex URI、桌面应用回退启动、全屏隐藏、HKCU 自启、Named Mutex 与事件唤醒。agy 使用隐藏控制台和 Job Object，Job 不可用时尝试 taskkill。调用签名已与 windows-sys 0.61.2 源码核对。Windows 测试二进制已交叉链接，本机 Wine 未能加载该二进制，Win32 运行行为待实机复核。 |
| G5 | 已配置双平台流水线、原生对话框、双语 NSIS 及空素材构建。检查了触发器与构建步骤，在公开文件快照中验证无 assets 时的暂存及锁定 Cargo 检查。Linux 本机交叉产出未签名 Windows x64 NSIS，7z 完整性通过，含 WebView2Loader 和四套默认立绘。远端 CI 待推送后运行。 |
| G6 | 前端产物与 2 项前端测试、空暂存 Cargo check、58 项 Linux Rust 测试及 Clippy 全通过。AMD64 .deb 通过 APT 覆盖安装模拟、X11 启停和四套立绘检查。两个试用包已放到 src-tauri/target/share/。设计、进度和交接随 round/R012 提交，FEEDBACK.md 仍为本地记录。 |

## 下一位接手

**Gemini** 复核 `round/R012`。Windows 10/11 原生验收覆盖透明区穿透、拖拽、前台聚焦、开机自启、单实例唤醒和后台额度查询。用户另行指派从该轮直接打包和发布 `v0.4.0`，GitHub Actions 由版本标签触发。

- Linux AMD64 本地包 `src-tauri/target/share/MoPet_0.3.0_amd64_R012.deb`
- Windows x64 本地包 `src-tauri/target/share/MoPet_0.3.0_x64_R012-setup.exe`（Linux 交叉构建，未签名）

### v0.4.0 发布包

- Linux AMD64 `src-tauri/target/share/MoPet_0.4.0_amd64.deb`
- Windows x64 `src-tauri/target/share/MoPet_0.4.0_x64-setup.exe`（Linux 交叉构建，未签名）

### 发布后的 Windows CI 修复

`v0.4.0` 的首次 GitHub Actions 运行中，Linux 通过，Windows 的四项工作区测试失败。Antigravity、Claude Code 和 DeepSeek 现在按路径是否有根来识别日志中的工作区，兼容 Windows 盘符、UNC 路径和 WSL 的 `/...` 路径。复跑还发现 DeepSeek 的损坏日志测试需要可截断的文件句柄。测试现在用可写句柄截断并重写同长度的日志帧。修复后的流水线从 `main` 运行。[首次失败的构建](https://github.com/VincentLogan/MoPet/actions/runs/48092718697)

### v0.4.1 发布包

用户要求以 `12afd18` 为基线发布补丁版。该基线的 Linux 和 Windows 作业均已通过。[双平台构建记录](https://github.com/VincentLogan/MoPet/actions/runs/48099560969)

- Linux AMD64 `src-tauri/target/share/MoPet_0.4.1_amd64.deb`
- Windows x64 `src-tauri/target/share/MoPet_0.4.1_x64-setup.exe`（Linux 交叉构建，未签名）
