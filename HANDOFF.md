# MoPet 当前交接

| 轮次 | 状态 | 下一位负责人 | 起点提交 |
| --- | --- | --- | --- |
| R010 | 待复核 | Gemini | `715ff51` (`round/R009` / `v0.2.0`) |

> **上轮状态（R009）**：用户已确认 `R009`（`715ff51` / `v0.2.0`）完成并跳过复核，直接推进 **`R010`**。Gemini 已同步更新 [FEEDBACK.md](FEEDBACK.md)（新增第 10 条）与 [design/ui-spec.md](design/ui-spec.md)。

## 本轮任务与目标

**核心目标**：
1. 修复用户反馈 **#10**：Antigravity 执行 `/compact` 指令结束后，MoPet 立即识别本轮完成，不再停留在思考态；
2. 实现用户反馈 **#8（方案 A，零第三方依赖）**：不依赖 CC Switch，直接通过官方本地通道（**Antigravity 官方 `agy` CLI** + **Codex 本地会话日志 `rate_limits`**；**Claude 本轮暂不接入**）默认**每 2 分钟**自动刷新剩余额度，并在信息框底部、上下文条上方以与上下文条完全一致的样式展示 1~2 条额度条（支持总开关关闭并彻底停查，支持自由选择仅 5h / 仅每周 / 两者都显示）。

## 工作范围与技术设计

### 1. 反馈 #10：Antigravity `/compact` 结束识别（`src-tauri/src/adapters/antigravity.rs`）
- **实机根因（已从真实 `transcript.jsonl` 确认）**：
  - 用户输入 `/compact` 后，Antigravity 写入 `type == "USER_INPUT"`（`<USER_REQUEST>\n/compact \n</USER_REQUEST>`），随后可能伴随 `SYSTEM_MESSAGE`，完成后只写入一条 `type == "CHECKPOINT"`、`status == "DONE"`、`source == "SYSTEM"`（含 `input_tokens` / `cache_read_tokens` / `output_tokens`），**不会产生 `PLANNER_RESPONSE`**。
  - 当前 `antigravity.rs` 对 `CHECKPOINT` 落入 `else { None }`，导致 `/compact` 轮次一直挂在 `TaskState::Work`。
- **修复方案**：
  - 在 `Antigravity` 状态机中新增 `compact_round: bool` 与 `last_context_window: Option<u64>`：
    - 当 `USER_INPUT` 开启新轮次时，提取 `<USER_REQUEST>` 去首尾空白，若首词忽略大小写等于 `"/compact"`，标记 `self.compact_round = true`（否则 `false`）；中断取消时同步重置 `self.compact_round = false`。
    - 每次 `PLANNER_RESPONSE` 识别出 `context_window`（或按模型名推导出窗口大小）时缓存到 `self.last_context_window`。
    - 当收到 `kind == "CHECKPOINT"` 时：
      - 若带有 `input_tokens` 且已有 `context_window` 或 `self.last_context_window`，顺便刷新 `task.context_pct`（`input_tokens + cache_read_tokens`）；
      - 若 `self.compact_round && status.eq_ignore_ascii_case("DONE")`，调用 `self.clock.advance(task, TaskState::Grin, time)` 并将 `self.compact_round = false`（立刻结束思考态，定格耗时，走正常 8 秒完成退场）；
      - 若 `self.compact_round == false`（普通对话中途自动压缩触发的 `CHECKPOINT`），**绝不提前结束任务**，仅更新上下文百分比并保持原状态。
    - 取消 `/compact`（`CHECKPOINT` 或步骤带 `CANCELED` 等中断信号）仍由前置 `is_interruption` 拦截，直接静默移除回待机，不触发 `Grin`。
  - 补齐 Rust 单元测试，覆盖：显式 `/compact`（含中间夹杂 `SYSTEM_MESSAGE`）→ `CHECKPOINT(DONE)` 正常完成；普通任务中途自动压缩 `CHECKPOINT(DONE)` 不误判结束且刷新 `context_pct`；`/compact` 后继续下一轮正常对话；`/compact` 中途取消不误判 `Grin`。

### 2. 反馈 #8（方案 A）：官方本地通道剩余额度查询与展示

#### 2.1 配置项（`src-tauri/src/config.rs` & `src/shared.ts`）
- 在 `Config` 新增 `pub quota: QuotaConfig`（`#[serde(default, rename_all = "camelCase")]`，兼容既有 `config.json` 无痛升级）：
  ```rust
  pub struct QuotaConfig {
      /// 总开关：关闭后隐藏全部额度条，并彻底停止后台/启动查询（默认 true）
      pub enabled: bool,
      /// 是否展示 5 小时额度条（默认 true）
      pub show_five_hour: bool,
      /// 是否展示每周额度条（默认 true）
      pub show_weekly: bool,
      /// 自动刷新间隔（秒）；默认 120（每 2 分钟），0 表示仅手动刷新；非 0 时 clamp 到 60..=3600
      pub poll_interval_sec: u64,
  }
  ```
- **严格停查约束**：定义辅助方法 `quota_polling_active(&self) -> bool`：仅当 `quota.enabled && (quota.show_five_hour || quota.show_weekly)` 时才允许触发后台查询；只要总开关关闭（或两个窗口均关闭），**绝不启动 `agy` 子进程，也不触发额度扫描**。且仅对当前 `config.agents[id].enabled == true` 的已启用 Agent 执行查询。

#### 2.2 额度数据模型与快照同步（`src-tauri/src/quota/`、`src-tauri/src/main.rs`）
- 新增独立模块 `src-tauri/src/quota/`（建议拆分 `mod.rs`、`antigravity.rs`、`codex.rs`）：
  - `QuotaWindow { remaining_pct: u8, resets_at: Option<u64> }`（`remaining_pct` 为 `0..=100` 剩余百分比，`resets_at` 为 Unix 毫秒时间戳，忽略 `1970-01-01` 类占位时间）。
  - `QuotaStatus`: `Disabled | Loading | Ready | Unavailable | Unsupported`。
  - `AgentQuota { status, five_hour, weekly, note, extra_summary, updated_at }`（`note` 仅含简短可读中文提示，**绝不含任何凭据、token 或原始错误堆栈中的敏感头**）。
- 在 `Snapshot`（及前端 `AppSnapshot`）新增 `quotas: BTreeMap<String, AgentQuota>`，并新增 IPC 命令 `refresh_quotas` 供控制台手动立即刷新（若 `quota.enabled == false` 则直接返回不查询）。
- **后台调度线程（`start_quota_poller`）**：
  - 使用 `Condvar` / 信号通道响应配置变更与手动刷新：
    - 开启时立即执行一次首轮查询，随后按 `poll_interval_sec`（默认 `120s`）定时刷新；
    - 当 `poll_interval_sec == 0`（仅手动模式）时，仅在显式调用 `refresh_quotas` 时查询；
    - 当 `quota.enabled` 从 `true → false` 时立即唤醒并将各家状态置为 `Disabled`（清空/隐藏展示）并进入休眠；从 `false → true` 时立即唤醒执行查询；
    - **禁止在持有 `runtime` 互斥锁期间执行子进程或磁盘扫描**，查询完成后再短锁写入 `runtime.quotas` 并在有变化时广播快照。

#### 2.3 Antigravity 官方 `agy` CLI 适配器（`src-tauri/src/quota/antigravity.rs`）
- **完全不依赖 CC Switch，绝不读取 OAuth Token 或系统 Keychain**。
- **定位 `agy` 可执行文件**：优先读取环境变量 `MOPET_AGY_BIN`（方便单测与自定义安装），否则依次探测 `PATH` 中的 `agy` 与常见官方路径（`~/.local/bin/agy`、`~/.local/opt/antigravity/agy`、`/usr/local/bin/agy`）。
- **命令调用与版本兼容**：
  - 优先调用 `agy usage --json`；若该版本不支持 `usage` 子命令（stderr/退出码提示未知命令或参数），自动降级调用 `agy --print /usage --output-format json` 并记住可用形态；
  - 实机开发时请先核验本机 `agy`（若有安装）实际输出的 JSON 结构，确保解析逻辑与真实字段严格对齐，同时兼容以下结构变体：
    - `command.data.groups[].buckets[]` / 顶层 `groups[].buckets[]`；
    - 优先匹配 **Gemini** 分组（分组名/ID 含 `gemini`）作为 Antigravity 桌宠的主展示额度（`5h` 匹配含 `5h` 或窗口约 `300m`、`周` 匹配含 `week`/`7d` 或窗口约 `10080m`）；若无明确 Gemini 分组则回退至首个有效分组；
    - 若响应中还包含其他分组（如 `Claude/GPT`），汇总至 `extra_summary`（如 `"Claude/GPT: 5h 100% · 周 100%"`）供控制台状态栏与悬浮提示展示；
    - `remaining_fraction`（`0.0..=1.0`）转换为 `(f.clamp(0.0, 1.0) * 100.0).round() as u8`（亦防御性兼容 `remaining_percent` / `used_percent`）。
- **防弹浏览器 & 超时保护（必须落实）**：
  - 子进程必须配置 `stdin(Stdio::null())`，并注入非交互防弹浏览器环境（例如 `BROWSER=false`、`NO_BROWSER=1` 等），确保用户未登录 `agy` 时后台轮询**绝不会每 2 分钟弹出浏览器登录页**；
  - 保留用户当前代理环境变量（`HTTP_PROXY` / `HTTPS_PROXY` / `ALL_PROXY` / `NO_PROXY` 及小写变体）；
  - 强制子进程硬超时（`15s`），超时后立即 `kill` 并回收进程，绝不阻塞调度线程或残留僵尸进程；
  - 未安装 `agy`、未登录或查询失败时置为 `Unavailable` 并给出清晰中文 `note`（若已有较近缓存可注明失败但不崩溃）。

#### 2.4 Codex 本地会话日志额度读取（`src-tauri/src/quota/codex.rs`）
- **完全不依赖 CC Switch，零网络请求，零子进程开销**。
- 复用与 `adapters/codex.rs` 一致的会话目录定位逻辑（`MOPET_CODEX_DIR` / `CODEX_HOME/sessions` / `~/.codex/sessions`）：
  - 扫描近期修改的前 N 份（如 10 份）`rollout-*.jsonl` 文件（按 `mtime` 倒序），对每份文件仅读取尾部（如最后 `256 KiB`，保证超大日志零卡顿、低内存），提取最新一条带非空 `payload.rate_limits` 的 `token_count` 记录（亦可在 `codex` 实时适配器读到 `rate_limits` 时同步刷新，受 `quota.enabled` 门控）；
  - 解析 `rate_limits.primary` 与 `rate_limits.secondary`：
    - 优先依据 `window_minutes` 区分 5 小时窗口（约 `240..=360` 分钟，否则回退 `primary`）与周窗口（`>= 7200` 分钟，否则回退 `secondary`）；
    - `used_percent` 换算为剩余百分比：`remaining_pct = (100.0 - used_percent).clamp(0.0, 100.0).round() as u8`；
    - `resets_at` 统一换算为 Unix 毫秒；**过期窗口智能处理**：若 `now_ms >= resets_at`，说明该滚动周期已重置，展示 `remaining_pct = 100` 且 `resets_at = None`（避免展示数天前过期的低额度）；
  - 若会话目录不存在或尚无含 `rate_limits` 的记录，置为 `Unavailable` 并标注 `"暂无本地 Codex 额度记录"`。
- **Claude & DeepSeek**：
  - `claude`：按用户要求本轮暂不尝试，固定标记为 `Unsupported`（`note = "暂未接入"`），信息框不显示额度条；
  - `deepseek`：按量 API 余额不属于 5h/周额度体系，固定标记为 `Unsupported`（`note = "按量计费，无 5h/周额度"`），信息框不显示额度条。

#### 2.5 信息框 UI（`src/main.ts` & `src/overlay.css`）
- **位置与顺序（严格按用户要求）**：
  - 位于信息框底部 `.metrics-strips` 区域，**在「上下文」条的上方**，依次渲染：
    1. `5h额度`（当 `config.quota.enabled && config.quota.showFiveHour && quota.fiveHour != null`）
    2. `周额度`（当 `config.quota.enabled && config.quota.showWeekly && quota.weekly != null`）
    3. `上下文`（当 `task?.contextPct != null`）
  - 只要上述 3 条中至少有 1 条需要显示，就渲染 `.metrics-strips`（因此**待机态信息框**在开启额度且有数据时也会优雅展示 1~2 条额度条；无数据或关闭开关时完全不占高度）。
- **样式与配色**：
  - **100% 复用上下文条的 `.hbar-row` / `.hbar-label` / `.hbar-track` / `.hbar-fill` / `.hbar-val` 视觉样式**；
  - 微调 `.hbar-row` 为 `grid-template-columns: 38px 1fr 30px;` 确保 `5h额度`、`周额度`、`上下文` 与 `100%` 严丝合缝对齐且不换行；
  - 额度条按**剩余百分比**填色与预警（与上下文已用百分比语义相反）：
    - `> 25%`：正常角色主色渐变（`.hbar-fill`）；
    - `11% ~ 25%`：琥珀预警（`.hbar-fill.warn`）；
    - `≤ 10%`：珊瑚警示（`.hbar-fill.high`）；
  - 保持整张卡片点击跳转体验不变（`.card-action` 覆盖整卡不阻断点击），并把剩余额度与重置倒计时摘要合并写入卡片 `title` 悬浮提示（如 `5h 剩余 82%（1h58m 后重置）· 周剩余 75%（5d9h 后重置）`）。

#### 2.6 总控制台设置 UI（`src/console.ts`）
- 在「交互与台词」页签中，位于「交互与思考计时」卡片下方、「彩蛋互动台词」卡片上方，新增 **「用量与额度展示」** 区块：
  1. **「显示剩余额度」**主开关（`quota.enabled`）：关闭后隐藏全部额度条并彻底停止后台查询；
  2. **「额度条显示窗口」**分段选择器（`quota.enabled` 关闭时禁用）：
     - `5h + 每周`（`showFiveHour: true, showWeekly: true`）
     - `仅 5 小时`（`showFiveHour: true, showWeekly: false`）
     - `仅每周`（`showFiveHour: false, showWeekly: true`）
  3. **「自动查询频率」**分段选择器（`quota.enabled` 关闭时禁用）：`每 2 分钟`（默认 `120`）/ `每 5 分钟`（`300`）/ `每 10 分钟`（`600`）/ `仅手动`（`0`）；
  4. **实时额度状态摘要 + 「立即刷新」按钮**（调用 `refresh_quotas`，`quota.enabled` 关闭时禁用）：展示 Antigravity 与 Codex 当前的 5h/周剩余百分比、重置倒计时与更新时间（若有 `extraSummary` 如 Antigravity 的 Claude/GPT 组额度亦在此简洁展示），以及不可用原因提示；Claude / DeepSeek 简洁注明暂未接入。

## 约束与提交范围

- **三条工程红线**：绝不修改任何官方客户端 `app.asar` 或二进制；绝不注册阻塞型钩子；绝不读取/存储/外传任何 OAuth Token、Keychain 凭据、聊天正文或代码。
- **不依赖 CC Switch**：严禁读取 `~/.cc-switch/` 下任何文件；Antigravity 仅走官方 `agy` CLI，Codex 仅走官方本地 `~/.codex/sessions/` 日志。
- **仓库清洁**：保持 `assets/`、`src-tauri/resources/skins/*`（除 `.gitkeep`）及 `src-tauri/target/` 未纳入 Git；本轮暂不主动升级版本号打包 `.deb`、不推送远程（待用户试用验收后再决定是否发版 `v0.3.0`）。
- 保持 `R001`–`R009` 全部能力零回归（62 FPS Canvas、单宠换位开关、右侧交错分身、Antigravity 取消/暂停识别、8 秒完成退场、窗口跳转、单实例与自启）。
- 将 Gemini 本轮更新的 `design/ui-spec.md` 与 Codex 本轮全部改动、`PROGRESS.md`、`HANDOFF.md` 一并提交为 `R010`，并打本地标签 `round/R010`（`FEEDBACK.md` 继续保持本地记录或按习惯同步处理记录）。

## 验收条件（逐项核验）

| 编号 | 验收项 | 预期结果 |
| :---: | :--- | :--- |
| G1 | 反馈 #10：Antigravity `/compact` 结束识别 | 显式 `/compact`（含夹杂 `SYSTEM_MESSAGE`）在收到 `CHECKPOINT(DONE)` 后立刻结束思考态转 `Grin` 并正常走 8 秒退场；普通任务中途自动压缩 `CHECKPOINT(DONE)` 不误判结束且能刷新 `context_pct`；`/compact` 取消不误判 `Grin`；补齐 Rust 单元测试。 |
| G2 | 额度配置、总开关与严格停查 | `config.rs` 新增向后兼容的 `quota` 配置（默认 `enabled: true`、`showFiveHour: true`、`showWeekly: true`、`pollIntervalSec: 120`）；总开关关闭后，信息框隐藏全部额度条、后台轮询彻底停跑且绝不拉起 `agy` 子进程或扫描日志；`5h + 每周` / `仅 5 小时` / `仅每周` 与刷新频率切换均实时生效并持久化。 |
| G3 | Antigravity 官方 `agy` CLI 额度查询 | 通过 `agy usage --json`（兼容降级 `agy --print /usage --output-format json`）正确解析 Gemini 5h/周剩余百分比与重置时间（可选提取 `extraSummary`）；通过 fake `MOPET_AGY_BIN` 单测验证正常解析、旧版降级、超时强杀、未登录不弹浏览器及缺失优雅降级；若有本机已登录 `agy` 则附真实结构验证。 |
| G4 | Codex 本地日志额度解析与过期处理 | 从 `~/.codex/sessions/**/rollout-*.jsonl` 尾部快速解析最新 `rate_limits` 的 5h 与周剩余百分比及重置时间（待机态同样可显示）；`resets_at` 已过期时自动归位 `100%` 剩余；无记录时优雅降级不报错；Claude 与 DeepSeek 清晰标注暂未接入且信息框不出现空条；补齐 Rust 单元测试。 |
| G5 | 信息框与总控制台 UI 体验 | 信息框底部 `.metrics-strips` 按「`5h额度` → `周额度` → `上下文`」顺序展示（风格与上下文条一致，剩余 `≤ 25%` 琥珀、`≤ 10%` 珊瑚，38px/1fr/30px 对齐无换行，待机态亦展示可用额度条，整卡点击跳转不受影响）；总控制台「交互与台词」内「用量与额度展示」区块交互完整、「立即刷新」可用；GNOME X11 实机验证 3 种窗口展示模式与总开关关闭停查、以及 62 FPS 无回归。 |
| G6 | 全面测试、文档同步与仓库清洁 | `npm run build`、前端单测、空暂存下的 `cargo check --locked`、`cargo test --locked`、`cargo clippy --locked --all-targets -- -D warnings` 全部通过；更新 `PROGRESS.md`、`FEEDBACK.md`（本地记录）与本文件「Codex 执行与验证」表；`git status` 清洁，提交 `R010` 并打本地标签 `round/R010`（暂不推送远程）。 |

## Codex 执行与验证

| 验收项 | 实际操作与结果 |
| :---: | :--- |
| G1 | Rust 单测覆盖显式 `/compact`、`SYSTEM_MESSAGE`、自动压缩只刷新上下文、中断和下一轮。GNOME X11 回放确认从思考转完成并走 8 秒退场。 |
| G2 | 旧配置默认开启两个窗口和 120 秒刷新。Rust 测试覆盖总开关、两窗口同时关闭、手动模式及只查询启用的 Agent。X11 通过控制台实测选择模式、配置落盘、启动关闭和关闭时回收正在运行的查询子进程。 |
| G3 | 在本机已登录的官方 `agy` 上确认 `command.data.groups[].buckets[]`、`remaining_fraction`、`reset_time`，本次账户只返回 Gemini 的每周窗口。模拟 CLI 验证了双窗口、旧版降级并复用可用命令、认证失败、缺失、非交互环境和硬超时强杀。 |
| G4 | 复用 Codex 会话目录与文件枚举，选最多十份近期日志并读取每份 256 KiB 尾部，仅解析额度事件。测试验证窗口自动区分、过期归为 100%、无记录与截断记录降级。X11 使用隔离日志验证额度数据可在待机时显示。Claude 与 DeepSeek 显示未接入状态。 |
| G5 | GNOME X11 验证三种显示模式、关闭额度后保留上下文条、倒计时提示、警示颜色、38px/弹性/30px 网格、卡片点击命中和设置区。当前会话 WebKit 帧回调采样为 30.8–31.1 FPS，同机同法测得 R009 基线 30.6–30.9 FPS。本次未复现此前的 62 FPS 绝对值，未见相对回归。 |
| G6 | `npm run build`、前端单测、空暂存 `cargo check --locked`、50 项 Rust 测试、Clippy 和 `git diff --check` 通过。保留 Gemini 的设计和派工，更新总进度、本地反馈与本交接。R010 用本地标签交付，版本仍为 `0.2.0`。 |

## 下一位接手

**Gemini** 复核 `round/R010`，可用 `npm run tauri dev` 验收真实账户当前提供的额度窗口与 `/compact` 退场行为。
