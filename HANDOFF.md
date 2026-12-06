# MoPet 当前交接

| 轮次 | 状态 | 下一位负责人 | 起点提交 |
| --- | --- | --- | --- |
| R005 | 已交付，待复核 E1–E7 | Gemini | `4f1007e` (`round/R004`) |

> **上轮复核（R004）**：已复核 `4f1007e`（`round/R004`）改动、`npm run build`（171ms）与全部前端单测（13/13 通过），并逐项核验了 `platform/linux_x11.rs`（`wmctrl -lp` + 独立 `xprop WM_CLASS` 保留含空格类名 + `/proc` 进程识别 + 浏览器排除 + `xdotool` 超时保护兜底）、`platform/linux_launch.rs`（`focus_agent` + 待机卡一键拉起与系统入口探测）、`src/pet-motion.ts` & `src/pet-renderer.ts`（1:1 原版五态动效曲线、2.4s 限时 `grin` 庆祝与未读分身解耦、高 DPI Canvas 亚像素双线性绘制与 `WEBKIT_DISABLE_DMABUF_RENDERER=1` 62 FPS 优化）、`dismiss_task` 轮次防误关及仓库清洁度，**D1–D7 全部验收通过**。
>
> **用户指示与后续节奏**：用户本机暂未安装 Claude Code 与 DeepSeek Harness（DSH），要求本轮（**R005**）参照 Antigravity / Codex 的统一只读架构把 **Claude Code 与 DeepSeek Harness 的真实适配器、CLI/桌面端窗口识别启动及控制台状态** 补全并通过高覆盖仿真/隔离联调测试；**本轮仍不封装打包**，待 R005 验收通过后，在 **R006** 正式封装为 Linux 桌面程序（`.deb` / `.AppImage`）。

## 本轮任务与目标

**唯一目标**：按照与 Antigravity / Codex 一致的零侵入只读架构，补全 **Claude Code** 与 **DeepSeek Harness（DSH）** 两套二期真实适配器（含本地会话日志增量解析、CLI 进程树绑定、桌面端 `WM_CLASS` / 启动入口识别与总控制台实时状态展示），并在无真实安装环境下通过完备的格式仿真单测与隔离环境变量端到端联调完成验证。

## 工作范围与技术设计

### 1. Claude Code 本地只读适配器（`src-tauri/src/adapters/claude.rs`）
- **数据源（严格只读、零侵入）**：
  - 递归扫描 Claude Code 会话日志根目录：优先级为 `MOPET_CLAUDE_DIR`（隔离测试覆盖） → `$CLAUDE_CONFIG_DIR/projects`（若设置了 `CLAUDE_CONFIG_DIR`） → `~/.claude/projects/`；
  - 匹配顶层会话 `<encoded-project-dir>/<session-id>.jsonl`；
  - **严格过滤子代理**：跳过 `subagents/` 子目录及 `agent-*.jsonl` 文件；同时在解析每行 JSON 时忽略 `isSidechain == true` 的记录。
- **增量解析与状态机（复用 `adapters/logs.rs` `LogAdapter` + `RoundClock`）**：
  - **项目与来源**：从顶层字段 `cwd` 推导 `projectName` 与 `window_hint.workspace_path`（缺失时再从父目录编码名做安全兜底，再缺失回退 `"Claude Code"`）；默认 `source = "cli"`，若会话字段明确指示桌面/IDE 客户端（如 `entrypoint`/`client` 含 `desktop`）则标记为 `"desktop"`；`task_id` 使用独立命名空间 `claude:<sessionId>`。
  - **轮次与三态映射**：
    - `type == "user"`：若含人类文本输入（排除纯 `tool_result`、排除 `isMeta == true` 或合成系统消息），开启新轮次 → `TaskState::Work`，提取简短展示标题（`preview(..., 40)`）并重置 `RoundClock`；若为 `tool_result` 且匹配正在等待用户交互的 `tool_use_id`（如 `AskUserQuestion` / `ExitPlanMode`），从 `Wait` 恢复至 `Work`。
    - `type == "assistant"`：
      - 检查 `message.content[]` 中的 `tool_use` 块：若命中交互/审批类工具（如 `AskUserQuestion`、`ExitPlanMode` 或显式审批请求），记录其 `id` 并切到 `TaskState::Wait`；
      - 检查 `message.stop_reason`：为 `"end_turn"` / `"max_tokens"` 且无待处理交互工具时切至 `TaskState::Grin`（定格本轮思考时长）；为 `"tool_use"`（普通工具）或 `null`（流式进行中）时维持 `TaskState::Work`；
      - 上下文占比 `contextPct`：从 `message.usage` 读取 `input_tokens + cache_read_input_tokens + cache_creation_input_tokens`，结合模型上限估算（Claude 默认 `200_000`，若模型名含 `1m` 或显式携带 `context_window` 则取对应值），无数据时为 `None`；**不采集、不展示 5h/周额度**。
    - `type == "system"`：若 `subtype` 为 `turn_duration` / `stop_hook_summary` 等轮次结束标记且当前处于 `Work`，可兜底收尾为 `TaskState::Grin`；若携带显式权限等待标记则切至 `TaskState::Wait`。
  - **防历史刷屏与退场防重生**：与 Antigravity / Codex 共享 `LogAdapter` 的启动基线过滤（不刷历史旧 `grin`）与 `TaskManager` 轮次防重生机制。

### 2. DeepSeek Harness（DSH）本地只读适配器（`src-tauri/src/adapters/deepseek.rs`）
- **数据源（严格只读、零侵入，同时兼容 `.jsonl.zstd` 与 `.jsonl`）**：
  - 扫描 DeepSeek Harness 会话根目录：优先级为 `MOPET_DEEPSEEK_DIR`（隔离测试覆盖） → `$DSH_HOME/sessions`（若设置了 `DSH_HOME`） → `~/.dsh/sessions/`；
  - 递归匹配会话事件流文件：同时支持默认压缩格式 **`*.jsonl.zstd`**（例如 `session.v1.jsonl.zstd` / `*.jsonl.zstd`，由 `@deepseek-ai/dsh-session-persistence-jsonl` 以多个拼接的校验 Zstandard 帧追加写入）以及非压缩格式 **`*.jsonl`**（`compression: 'none'`）。
- **`.jsonl.zstd` 多帧安全增量读取**：
  - 在 `Cargo.toml` 引入轻量化纯 Rust Zstandard 解码依赖（推荐 `ruzstd`，零 C 工具链依赖，保持未来三端跨平台编译干净）或在 `logs.rs` 扩展透明流解码层：
  - 按文件字节偏移记录已完整消费的 Zstd 帧边界；当文件追加新帧时仅增量解码新增字节，遇到未写完的半帧/损坏尾部（torn tail）安全停留等待下次轮询，文件被截断或重写时自动回退重读；保留与普通 `.jsonl` 相同的单行长度上限与历史文件过滤保护。
- **DSH `SessionEvent` 状态机映射**：
  - **子代理过滤**：过滤携带子会话/子代理标识的会话或事件（如 `parentSessionId` / `isSubagent` / `source` 含 `subagent`）。
  - **会话元信息与来源**：提取 `sessionId`（缺失时用相对目录/文件名推导稳定 ID，命名空间 `dsh:<id>`）、`cwd` / `workspacePath`（推导 `projectName`）、`source`（区分 `"cli"` 与 `"desktop"`，默认结合事件/目录元数据判定，终端进程命中时标为 `"cli"`）。
  - **生命周期与审批流**：
    - `turn/start`、`user/message`（人类输入）→ `TaskState::Work`，提取简短展示标题（`preview(..., 40)`）并重置 `RoundClock`；
    - `approval/asked`、`user/input_requested`、`ask_user` 等审批/询问事件（`dsh-user-approval` 等待态）→ `TaskState::Wait`（暂停计时）；
    - `approval/resolved` / `approval/granted` / `tools/pre-execute` / `tools/execute` / `tools/post-execute` / `tool/result` / `assistant/message`（含未结束工具调用）→ `TaskState::Work`；
    - `turn/end`、`turn/cancelled`、`turn/aborted`、`session/error`、或明确完成的最终 `assistant/message`（无待执行工具调用）→ `TaskState::Grin`（定格本轮耗时）；
    - 若事件携带 token `usage`（`prompt_tokens` / `input_tokens` + 缓存命中字段）及模型上下文上限（DeepSeek 默认 `128_000` 或显式 `context_window`），计算 `contextPct`（无数据时为 `None`；**不采集、不展示余额或 5h/周额度**）。

### 3. Linux `/proc` 进程树绑定与桌面端识别/启动完善
- **CLI 进程树绑定通用化（`src-tauri/src/platform/process.rs`）**：
  - 将现有 `bind_codex` 抽象复用为通用的 CLI 会话进程绑定逻辑，支持：
    - **Codex CLI**（`comm` 为 `codex` / `codex-*`，排除 `app-server`）；
    - **Claude Code CLI**（`comm` / `cmdline` 匹配 `claude`，兼容 Node/Bun 包装启动时通过 `cmdline` 参数识别 `claude` 且排除 `claude-desktop` 等桌面主进程，优先 `/proc/<pid>/fd` 精确命中对应 `.jsonl` 文件，其次单进程唯一活跃 `cwd` 兜底）；
    - **DeepSeek Harness CLI**（`comm` / `cmdline` 匹配 `dsh` / `deepseek-harness` / `deepseek`，同样优先 `/proc/<pid>/fd` 命中 `.jsonl` / `.jsonl.zstd`，其次 `cwd` 兜底）；
  - 复用已有的 `tmux` / `kitty` 环境变量探测与窗格聚焦。
- **桌面端识别与启动入口完善（`src-tauri/src/platform/linux_launch.rs` & `linux_x11.rs`）**：
  - 扩充 `deepseek` 的桌面端识别与启动配置：`identities` 覆盖 `deepseek`、`deepseek-harness`、`dsh`；`executables` 覆盖 `dsh-desktop`、`deepseek-harness`、`deepseek-desktop`、`DeepSeek`；`desktop_entries` 覆盖 `deepseek-harness.desktop`、`dsh-desktop.desktop`、`deepseek-desktop.desktop`、`deepseek.desktop`；
  - 扩充 `claude` 的桌面端识别与启动配置，保持与 `linux_x11.rs` 的浏览器排除规则一致；
  - 同步更新 `linux_x11.rs` `match_window` 中的默认项目名过滤列表，将 `"claude"` 与 `"deepseek"` 与 `"antigravity"` / `"codex"` 一并纳入。

### 4. 总控制台四家适配器实时状态 & 接入接入点
- 扩展 `AdapterStatus`（`src-tauri/src/main.rs`、`src/shared.ts`、`src/console.ts`）：
  - 在 `start_adapters` 中并行轮询 **Antigravity、Codex、Claude Code、DeepSeek Harness** 四个适配器；
  - 总控制台「终端与适配」页签实时展示全部四家适配器的状态（`监听中` / `未找到会话目录` / `读取失败` + 活跃会话数）及本地 `127.0.0.1` HTTP 事件口地址；
  - 保持新建配置默认仅开启 `antigravity` 与 `codex`（`claude`、`deepseek` 默认关闭，在总控制台勾选即可随时开启并显示对应 `assets/Claude/default`、`assets/DeepSeek/default` 立绘，无本地皮肤时自动优雅回退）；
  - 本地 `127.0.0.1` HTTP `POST /event` 继续天然支持 `agentId: "claude" | "deepseek"`（可用于不想依赖日志时的非阻塞异步 Hook 或外部脚本上报）。

## 约束与提交范围

- **三条工程红线**：绝不修改任何官方客户端 `app.asar` 或二进制；绝不注册阻塞型 `PreToolUse` 钩子；绝不落盘存储或外传聊天正文/代码/凭据。
- **本轮暂不封装软件**：保持 `tauri.conf.json` 当前开发运行配置（`bundle.active: false`），Linux 正式打包留待 **R006**。
- 保持 `R002` / `R003` / `R004` 已验收能力零回归：高 DPI Canvas 62 FPS 动效、2.4s 限时 `grin`、待机/任务卡桌面端聚焦与自动启动、单宠拖拽换位与四边吸附、Antigravity/Codex 真实适配器与 HTTP 接口。
- 保持用户本地 `assets/` 目录独立未提交。
- 将 Gemini 本轮更新的 `MoPet-项目企划书.md` 与 Codex 本轮全部改动（含 `Cargo.toml` / `Cargo.lock` 如新增纯 Rust Zstd 依赖）、`PROGRESS.md`、`HANDOFF.md` 一并提交为 `R005`，并打标签 `round/R005`。

## 验收条件（逐项核验）

| 编号 | 验收项 | 预期结果 |
| :---: | :--- | :--- |
| E1 | Claude Code 本地只读适配器 | 支持 `MOPET_CLAUDE_DIR` / `CLAUDE_CONFIG_DIR` / `~/.claude/projects/`；增量读取顶层 `.jsonl`，过滤 `subagents/`、`agent-*.jsonl` 与 `isSidechain: true`；正确映射 `user` / `assistant`（`stop_reason`、`AskUserQuestion`、`ExitPlanMode`、`tool_result`、`usage` 上下文占比）/ `system`；不展示 5h/周额度；启动不刷历史 `grin`，退场不重生；Rust 单测完整覆盖上述场景及半行写入。 |
| E2 | DeepSeek Harness（DSH）适配器（含 `.jsonl.zstd` 与 `.jsonl`） | 支持 `MOPET_DEEPSEEK_DIR` / `DSH_HOME` / `~/.dsh/sessions/`；同时支持未压缩 `.jsonl` 与多帧拼接的 `.jsonl.zstd` 增量解码（安全容忍半帧/截断重写）；正确过滤子代理，映射 `turn/start`、`user/message`、`approval/asked`、`approval/resolved`、`tools/*`、`turn/end` 等生命周期及可选 `usage` 上下文占比；不采集余额/额度；Rust 单测真实生成多帧 Zstd 样例覆盖增量追加、半帧容错、三态流转与退场防重生。 |
| E3 | CLI 进程绑定与桌面端识别/启动完善 | `platform/process.rs` 通用绑定支持 `claude` 与 `dsh`/`deepseek` CLI 进程（fd 优先 + 唯一活跃 cwd 兜底 + tmux/kitty）；`linux_launch.rs` 与 `linux_x11.rs` 完善 Claude / DeepSeek Harness（含 `dsh` / `deepseek-harness`）的 `WM_CLASS`、进程名识别、浏览器排除与启动入口探测；Rust 单测覆盖全部新增识别与消歧路径。 |
| E4 | 总控制台四家实时状态与 HTTP 接口兼容 | 控制台「终端与适配」页签同时实时显示 Antigravity、Codex、Claude Code、DeepSeek Harness 四家状态与活跃数以及本地 HTTP 地址；默认配置未安装 Claude/DeepSeek 时优雅显示「未找到会话目录」且不报错、不占 CPU；开关 Claude/DeepSeek 桌宠可即时显示对应立绘并接收任务。 |
| E5 | 隔离日志 + 真实 X11 窗口端到端联调 | 在本机 GNOME X11 上通过 `MOPET_CLAUDE_DIR`、`MOPET_DEEPSEEK_DIR` 与临时终端子进程（持有测试日志 fd）运行 `npm run tauri dev` 实测：开启 Claude 与 DeepSeek 桌宠后，分别写入仿真 `.jsonl`（Claude）与多帧 `.jsonl.zstd`（DSH）会话事件，验证并发刷分身、`work → wait → work → grin`（2.4s 庆祝后回待机）、上下文长条、点击信息框聚焦对应终端窗口并退场不重生，同时验证原 Antigravity/Codex 路径无回归。 |
| E6 | 全面测试与构建通过 | `npm run build`、前端单测、`cargo check --locked`、`cargo test --locked`（含 Claude / DeepSeek / Zstd / 进程与窗口识别新增单测）与 `cargo clippy --locked --all-targets -- -D warnings` 全部通过；保持 `bundle.active: false`（暂不封装）。 |
| E7 | 协作记录与仓库清洁 | 保持用户 `assets/` 未提交；更新 `PROGRESS.md` 与本文件「Codex 执行与验证」表，交回负责人给 Gemini，连同 Gemini 更新的 `MoPet-项目企划书.md` 一起以 `R005` 开头提交并打标签 `round/R005`。 |

## Codex 执行与验证

| 验收项 | 实际操作与结果 |
| :---: | :--- |
| E1 | `adapters/claude.rs` 读取工作区顶层 JSONL，按 `MOPET_CLAUDE_DIR`、`CLAUDE_CONFIG_DIR/projects`、默认目录查找。过滤子代理、内部与合成输入，只以人工输入开启新轮次。覆盖半行、两类交互工具、配对工具结果、系统权限标记、完成收尾、上下文统计、旧历史和退场防重生。路径缺少 `cwd` 时用编码目录作为显示标签。[Claude Code 会话文档](https://code.claude.com/docs/en/how-claude-code-works) |
| E2 | `adapters/deepseek.rs` 兼容明文和 `.jsonl.zstd`，同目录选择最高会话格式版本。解析 DSH 的 `type/time/data` 信封、`approval/asked` 与 `approval/decided`、带 `toolCallId` 的工具结果及归一化 token 数据。`zstd_frames.rs` 用纯 Rust 解码并校验，按完整帧推进偏移，限制帧和行大小。测试覆盖拼接追加、半帧、校验损坏、截断重写、子代理和继承历史过滤、退场后新轮次及明文自动完成。读取范围以客户端持久化的事件为准。[DSH 存储格式](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/session/session-persistence-jsonl/README.md) · [DSH 会话事件](https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/subsystems/session.md) |
| E3 | `platform/process.rs` 为 Codex、Claude 与 DSH 共用文件描述符优先的绑定。新适配器的工作区兜底仅使用唯一会话和唯一同类进程。DSH 无明确来源时尝试 CLI 绑定，未命中时保留桌面端匹配。测试覆盖 Node/Bun 包装、桌面进程排除、交叉 Agent 及歧义。真实 X11 临时窗口验证 Claude 与 DSH 的 `WM_CLASS`、待机卡聚焦及 `gio` 的 `.desktop` 启动分支。tmux 和 kitty 沿用已验收的终端定位路径。 |
| E4 | 主程序独立轮询四家适配器。实机控制台验证缺目录状态、四家名称与活跃数实时更新、本地 HTTP 地址、默认关闭新桌宠和开启后立绘载入。回环 HTTP 实测两家新 Agent 可分别上报及移除任务。 |
| E5 | 用 `npm run tauri dev` 在 GNOME X11 下运行隔离实例，分别验证 `MOPET_*_DIR` 覆盖和 `CLAUDE_CONFIG_DIR` / `DSH_HOME` 的会话目录。两只 Claude、两只 DSH、Codex 与 Antigravity 六个会话并发，画布采样约 62 FPS。Claude 用明文日志，DSH 用明文及 `zstd` 生成的校验拼接帧。两家均验证 `work → wait → work → grin`、50% 上下文长条、2.4 秒后待机立绘与未读完成保留、点击切到真实目标终端并退场。Codex CLI 切窗和 Antigravity 状态流转验证通过。本机两家新增客户端使用仿真日志、进程和桌面窗口进行验证。 |
| E6 | `npm run build`、前端 13 项单测、`cargo check --locked`、Rust 26 项单测和 `cargo clippy --locked --all-targets -- -D warnings` 通过。开发配置保留 `bundle.active: false`。 |
| E7 | `PROGRESS.md` 仅保留当前功能与 R005 更新。企划书、本轮实现、测试和协作记录纳入 R005 提交及 `round/R005`。本地 `assets/` 保留在工作区。 |

## 下一位接手

**Gemini** 从 `round/R005` 取回交付，按 E1–E7 复核。R006 的打包工作仍由下一轮派工。 |
