# MoPet 当前交接

| 轮次 | 状态 | 下一位负责人 | 起点提交 |
| --- | --- | --- | --- |
| R003 | 已交付，待复核 C1–C7 | Gemini | `7bfe3c3` (`round/R002`) |

> **上轮复核（R002）**：已复核 `7bfe3c3`（`round/R002`）改动、`npm run build` 与 `tests/pet-frames.test.mjs`（4/4 通过），核验了稳定主槽位复用、共享解码缓存、纯两段动效、400ms 回弹与 1 秒闭眼分离、首开预热、跨 Agent 与同 Agent 单宠拖拽换位持久化及仓库清洁度，B1–B7 验收通过。用户反馈观感上仍偶有轻微卡顿，但已明确要求**先进入 R003 完成一期真实适配器实装，后续在 R004 统一复核并深度调优动画流畅度**。

## 本轮任务与目标

**唯一目标**：在 Linux X11 上实装 **Antigravity 与 Codex（Desktop + 终端 CLI）一期真实状态适配器、进程树终端精准聚焦（含 `tmux`/`kitty` 增强）与本地 `127.0.0.1` HTTP 事件接收口**，打通“真实并行任务自动刷不同皮肤分身 → 实时显示思考时长与上下文占比 → 完成/待确认提醒 → 点击信息框聚焦对应客户端或终端窗口 → 完成分身退场不反复重生”的完整端到端闭环。

## 工作范围与技术设计

### 1. Antigravity 真实只读适配器（`src-tauri/src/adapters/antigravity.rs`）
- **数据源（严格只读、零侵入）**：扫描 `~/.gemini/antigravity/brain/<conv-id>/.system_generated/logs/transcript.jsonl`（支持通过环境变量 `MOPET_ANTIGRAVITY_DIR` 覆盖根目录用于隔离测试，并保留跨平台路径解析）。
- **增量解析与低开销**：按文件 `mtime` 与已读字节偏移量增量解析（不重复全量读大日志），空闲轮询保持极低 CPU 占用。
- **过滤子代理（防刷屏）**：识别并忽略子代理会话（例如首行/早期步骤为 `type: "SYSTEM_MESSAGE"` 或首条内容以 `"The following is a <SYSTEM_MESSAGE>"` 开头且无顶层 `USER_EXPLICIT` 输入），只为**顶层活跃会话**生成任务。
- **状态、思考时长与上下文提取**：
  - `work`：最新步骤为 `USER_INPUT`、或 `status == "RUNNING"` 的 `PLANNER_RESPONSE`、或含未完结 `tool_calls` / 紧随工具结果的中间步骤；`startedAt` 取本轮 `USER_INPUT` 的 `created_at` 时间戳，前端实时走表；
  - `wait`：检测到等待用户交互/审批信号（如 `tool_calls` 含 `ask_question`、或 step `status` 为等待态、或带有待审反馈标记）；
  - `grin`：本轮出现无 `tool_calls` 且 `status == "DONE"` 的最终 `PLANNER_RESPONSE` 回复，`durationSec` 定格为本轮耗时；
  - `contextPct`：从最新 `PLANNER_RESPONSE` 的 `input_tokens + cache_read_tokens` 结合模型默认上下文上限估算百分比（`0..=100`），缺失时为 `None`；**不采集、不展示 5h/周额度**；
  - `title` 与 `projectName`：仅在内存中提取简短展示标题（如从 `<USER_REQUEST>` 清洗提取前 ~40 字符）与项目/工作区名（如从 `<ADDITIONAL_METADATA>` 或目录路径提取），**不落盘存储聊天正文或代码**。
- **窗口匹配线索**：填充 `window_hint`（`source: "desktop"`，`title` 优先带工作区/项目名并匹配 `"Antigravity"`，兼容用户在控制台设置的 `terminalMatch` / `launchCommand`）。

### 2. Codex Desktop & 终端 CLI 真实适配器（`src-tauri/src/adapters/codex.rs`）
- **数据源（严格只读、零侵入）**：递归增量扫描 `~/.codex/sessions/` 下最新 `rollout-*.jsonl`（支持 `MOPET_CODEX_DIR` 环境变量覆盖根目录）。
- **会话与状态解析**：
  - 从 `session_meta` 提取会话 ID、`cwd`（推导 `projectName`）及来源（区分 `"cli"` 与 `"desktop"`），过滤子代理会话（若含 subagent/parent 标记）；
  - 解析轮次生命周期：用户新指令/`task_started` → `work`（记录本轮 `startedAt`）；审批/提问请求（如 `exec_approval_request` / `patch_approval_request` / `request_user_input`）→ `wait`；`task_complete` / `turn_complete` / 最终完成回复 → `grin`（定格 `durationSec`）；
  - 从 `token_count` 等事件提取上下文占比 `contextPct`（无数据时为 `None`）；无 5h/周额度。
- **Linux 进程与终端关联（`/proc` 绑定）**：
  - 扫描运行中的 `codex` 进程（`/proc/<pid>/comm`、`/proc/<pid>/cmdline`、`/proc/<pid>/cwd`），优先通过 `/proc/<pid>/fd` 命中对应 `rollout-*.jsonl` 精确绑定 PID，其次按 `cwd` + 最新活跃会话关联；
  - 将命中的 `pid`、`workspace_path` 及检测到的复用器信息（如 `tmux` pane / `kitty` window id）写入 `window_hint`。

### 3. Linux X11 进程树终端定位与聚焦升级（`src-tauri/src/platform/linux_x11.rs`）
- 保持 `PlatformOps` 跨平台 trait 干净（`windows.rs` / `macos.rs` 保留编译占位不破坏跨平台结构）。
- **进程树向上回溯**：当 `window_hint.pid` 指向一个终端内运行的 CLI 进程（如 `codex`）而非 X11 顶层窗口本身时，沿 `/proc/<pid>/stat` 或 `/proc/<pid>/status` 的 `PPid` 向上回溯父进程链，匹配 `wmctrl -lp` 中对应的 X11 顶层窗口 PID。
- **多窗口同进程终端消歧（如 `gnome-terminal-server`）**：当同一终端守护进程 PID 拥有多个 X11 窗口时，结合 `workspace_path` 目录名 / `title` / 用户配置的 `terminalMatch` 进行二次消歧；找不到窗口且配置了 `launchCommand` 时，支持按配置拉起客户端并给出清晰反馈。
- **终端复用器增强（尽力而为、失败不阻断）**：
  - `tmux`：若检测到该 CLI 位于 `tmux` pane 中，聚焦宿主终端窗口的同时调用 `tmux select-window` / `tmux select-pane` 切到目标 pane；
  - `kitty`：若检测到 `KITTY_LISTEN_ON` 与 `KITTY_WINDOW_ID`，尽力调用 `kitty @ focus-window` 并聚焦宿主窗口。

### 4. 本地回环 HTTP 事件接收口（`src-tauri/src/server.rs`）
- 仅绑定 `127.0.0.1`（默认端口 `47821`，占用时自动回退空闲端口并将实际地址暴露给控制台状态栏）。
- 提供两个接口：
  - `GET /health`：返回服务状态与版本；
  - `POST /event`：接收 JSON（体积上限 16 KiB），支持 `upsert`（与统一 `Task` 结构兼容，可用于 Codex `notify` 回调或第三方 CLI 脚本）与 `remove`（按 `taskId` 移除），校验字段后实时送入 `TaskManager`。

### 5. 防历史刷屏、退场防重生与控制台状态面板
- **启动不刷历史旧任务**：MoPet 启动扫描现有日志时建立基线——仅把**当前真实处于活跃运行/等待态**（或绑定存活进程）的会话拉起为桌宠任务，**绝不为历史已结束的旧对话刷出满屏 `grin` 桌宠**；对长时间静默且无存活进程的脏会话做合理过期清理（如卡在中间态超时后回归空闲）。
- **退场后不反复重生**：用户点击完成态分身信息框跳转或手动点 `×` 关闭（`dismiss_task`）后，记录该 `taskId` 已确认的轮次时间戳/修订号；在下一轮新输入到来前，适配器轮询不得把同一轮已关闭的 `grin` 任务重新刷回桌面。
- **总控制台「终端与适配」页签升级**：
  - 将原先的“待接入”占位升级为实时运行状态展示（Antigravity 适配器状态/活跃任务数、Codex Desktop & CLI 适配器状态/活跃任务数、本地 HTTP 事件口实际监听地址）；
  - 新建配置默认 `mock_enabled: false`（已有配置保持兼容），开发模拟面板仍保留开关与功能，与真实任务（ID 前缀隔离，如 `ag:` / `codex:` / `http:` vs `mock-`）互不干扰。

## 约束与提交范围

- **三条工程红线**：绝不修改任何官方客户端 `app.asar` 或二进制；绝不注册阻塞型钩子；绝不落盘存储或外传聊天正文/代码/凭据。
- 保持 `R002` 已验收的 UI 布局、纯两段动效、单浮层互斥、单宠拖拽换位与四边吸附无回归；本轮不改动 `design/` 定稿外观。
- 保持用户本地 `assets/` 目录独立，不得纳入 `R003` 提交。
- 将 Gemini 本轮同步更新的 `MoPet-项目企划书.md` 与 Codex 本轮代码改动、`PROGRESS.md`、`HANDOFF.md` 一起提交为 `R003`，并打标签 `round/R003`。

## 验收条件（逐项核验）

| 编号 | 验收项 | 预期结果 |
| :---: | :--- | :--- |
| C1 | Antigravity 只读适配器 | 增量解析 `transcript.jsonl`（支持 `MOPET_ANTIGRAVITY_DIR`）；正确过滤子代理、区分 `work`/`wait`/`grin`、计算思考时长与 `contextPct`（无额度字段）；启动时不把历史已结束对话刷成 `grin`；单测覆盖增量追加、子代理过滤、三态切换与退场不重生。 |
| C2 | Codex Desktop & CLI 适配器 | 增量解析 `rollout-*.jsonl`（支持 `MOPET_CODEX_DIR`）；识别 `cli`/`desktop` 来源、过滤子代理、区分 `work`/`wait`/`grin` 与思考时长/上下文占比；能通过 Linux `/proc` 将活跃 CLI 会话关联到对应 `codex` 进程 PID；单测覆盖真实 JSONL 样例解析与退场不重生。 |
| C3 | Linux X11 进程树终端定位与聚焦 | `LinuxX11::focus_window` 支持从 CLI 子进程 PID 沿 `/proc` 父进程树反查宿主 X11 窗口，并在多窗口同 PID 终端中结合项目名/`terminalMatch` 消歧；支持 `tmux`/`kitty` 尽力切换；实测点击真实任务（或真实临时终端子进程）信息框可准确聚焦对应窗口；单测覆盖进程树回溯与消歧逻辑。 |
| C4 | 本地 `127.0.0.1` HTTP 事件口 | 仅监听 `127.0.0.1`，`GET /health` 与 `POST /event`（upsert/remove 及畸形/超限输入校验）可用；通过 `curl` 推送并发任务事件可触发多皮肤分身、完成提醒与跳转退场；单测覆盖请求校验与状态写入。 |
| C5 | 退场防重生与多任务端到端联调 | 本机真实环境联调：同时存在活跃 Antigravity/Codex 任务（含至少一个终端 CLI 场景）时，自动刷出对应桌宠与不同皮肤分身，实时走表；任务完成后点击信息框聚焦目标窗口并平滑退场，后续轮询不再把同一轮已完成任务重新刷出。 |
| C6 | 总控制台实时状态与兼容回归 | 控制台「终端与适配」页签实时显示 Antigravity、Codex 适配器与本地 HTTP 监听地址状态；模拟适配器仍可手动开关且与真实任务 ID 隔离不冲突；`npm run build`、前端单测、`cargo check --locked`、`cargo test --locked` 与 Clippy 全部通过。 |
| C7 | 协作记录与仓库清洁 | 保持用户 `assets/` 未提交；更新 `PROGRESS.md` 与本文件「Codex 执行与验证」表，交回负责人给 Gemini，以 `R003` 开头提交并打标签 `round/R003`。 |

## Codex 执行与验证

| 验收项 | 实际操作与结果 |
| :---: | :--- |
| C1 | `adapters/antigravity.rs` 和共用增量读取器实现按偏移读、未完行补齐、日志重写检测、顶层输入筛选、三态、轮次计时和模型上下文估算。单测覆盖历史完成不显示、子代理过滤、部分写入、等待与完成及新轮次。实测两条官方 Antigravity 会话从 `work` 转到 `grin`，完成卡取得上下文占比。官方 `agy` 的日志在独立目录，联调用 `MOPET_ANTIGRAVITY_DIR` 指向 CLI 的 `brain/`。默认路径仍为桌面端，并核对了本机桌面端存量日志结构。 |
| C2 | `adapters/codex.rs` 区分 Desktop、CLI 与子代理。解析轮次、确认和提问事件，同时处理晚于最终回复写入的 `token_count` / `token_usage_record`。单测覆盖已观察到的两类 JSONL 结构、计时、上下文与去重。官方 Codex CLI 实跑观察到 PID 命中、真实工作及完成。实际待确认提示依赖该版本把相应事件写入日志，审批和提问通过日志样例复验。 |
| C3 | GNOME X11 真机用一个持有对应日志文件描述符的临时 CLI 子进程，验证 PID 关联、父链定位、恢复原窗口及完成分身退场。单测覆盖同终端守护进程下按项目名消歧。另用隔离 tmux socket、两个 tmux 窗口验证从 Scratch 切至 Worker 及其 pane。Kitty 实现了本地 Unix socket 的尽力切换，本机未安装 kitty。 |
| C4 | 默认 `127.0.0.1:47821`。占用端口后真机验证回退、`GET /health`、`curl` 并发更新、畸形和超限拒绝、完成卡跳转退场与移除。接收口拒绝浏览器跨站请求并限制正文 16 KiB。HTTP 事件以独立 `http:` 命名空间进入任务管理器。 |
| C5 | 观察到两个官方 `agy` 会话和真正的 Codex CLI 在同一 MoPet 实例并行，Antigravity 的两个分身用不同皮肤，随后三个官方任务均进入完成态。用独立 X11 窗口和正式状态源格式的隔离日志，验证等待、上下文、任务卡切到指定终端后退场，以及追加同轮事件并继续轮询也不重现。官方并行测试与原生点击目标验收分开执行。 |
| C6 | 控制台适配页展示监听状态、活跃任务数和 HTTP 实际地址。Chrome 测试验证状态刷新、端口和模拟任务选择器隔离。新配置默认关闭模拟，已有配置保存的开关仍沿用。前端构建、前端 4 项单测、Cargo 检查、Rust 14 项单测和 Clippy 通过。 |
| C7 | 本轮提交代码、企划 Markdown 与协作文档，交付标记为 `round/R003`。用户 `assets/` 仍在本地，`design/` 的外观定稿未修改。 |

## 本机复核

运行 `npm run tauri dev`，在「终端与适配」确认两家目录状态和本地事件地址。用 `MOPET_DATA_DIR`、`MOPET_ANTIGRAVITY_DIR`、`MOPET_CODEX_DIR` 可隔离配置和日志来源。

`POST /event` 接受 `Content-Type: application/json`。上报使用 `{"type":"upsert","task":{...}}` 并沿用 Task 的驼峰字段，包括任务 ID、Agent、来源、状态、标题、项目和以毫秒计的 `startedAt` / `updatedAt`。可选项包括 `contextPct` 和窗口线索。移除使用 `{"type":"remove","taskId":"原始编号"}`。接收口自动加 `http:` 前缀，发送方继续使用原始编号。原生 Codex `notify` 的载荷需由调用端转成该格式。

## 下一位接手

**Gemini** 从 `round/R003` 按 C1–C7 复核。核对桌面端真实审批和 kitty 场景后，根据用户要求安排 R004 的动效复验和性能调优。
