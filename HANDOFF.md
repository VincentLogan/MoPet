# MoPet 当前交接

| 轮次 | 状态 | 下一位负责人 | 起点提交 |
| --- | --- | --- | --- |
| R009 | 待复核 | Gemini | `7e54899` (`round/R008`) |

> **上轮同步（R008）与用户新指示**：已同步并复核至 `7e54899`（`round/R008`）以及 [FEEDBACK.md](FEEDBACK.md) 中的最新进度与反馈。用户明确指示本轮（**R009**）先修复反馈第 **6、7、9** 条，随后将四家各自的 **`default` 皮肤** 打包封装为 **`v0.2.0` 正式发布版 `.deb`**（反馈第 8 条“四家剩余额度”本轮暂不实施）。Gemini 已同步更新 [design/ui-spec.md](design/ui-spec.md)。

## 本轮任务与目标

**唯一目标**：修复用户反馈第 **6、7、9** 条（单宠拖拽换位开关、新增分身统一刷新在最右侧支持跨 Agent 交错、Antigravity 用户暂停/取消执行识别结束），并将四家 Agent 各自的 **`default` 皮肤** 统一封装产出 **`MoPet v0.2.0` Linux 正式发布版（`.deb`）**。

## 工作范围与技术设计

### 1. 反馈 #6：单宠拖拽换位开关（`dock.dragReorder`）
- **配置项（`src-tauri/src/config.rs` & `src/shared.ts`）**：
  - 在 `DockConfig` 新增 `pub drag_reorder: bool`（序列化为 `dragReorder`，默认 `true`，兼容既有 `config.json` 无痛升级）。
- **交互逻辑（`src/main.ts`）**：
  - 拖拽位移 `> 6px` 决定手势模式时，仅当 `snapshot?.config.dock.dragReorder` 为 `true` 且同屏 ≥ 2 只桌宠时才进入 `'reorder'` 单宠换位模式；
  - 当开关关闭时，拖动任意桌宠直接进入 `'group'` 整组移动与四边吸附，不触发单宠换位预览或换位 IPC 调用。
- **总控制台 UI（`src/console.ts`）**：
  - 在「外观与停靠」页签新增「拖动单只桌宠互换位置」开关（副文案说明关闭后直接整组拖动，仍可在总控制台用 `↑`/`↓` 调整基础顺序），实时持久化生效。

### 2. 反馈 #7：新增分身统一刷新在最右侧（支持跨 Agent 交错排布）
- **全局队列编排模型（`src-tauri/src/state/mod.rs`）**：
  - 重构 `TaskManager::visible_pets()`，不再按 `agent_order` 把同一 Agent 的分身强行聚在一起：
    1. **常驻主宠位（队列前段）**：所有已启用的 Agent 按 `config.agent_order` 顺序各占 1 个主槽位（`id = "slot-{agent_id}-0"`）。某 Agent 无任务时显示待机；出现第 1 个任务时原地复用其主槽位。
    2. **新增分身位（队列最右侧 / 竖排最底端）**：当任意已启用 Agent 已有主槽位任务、再新增第 2、3… 个并发任务（在单 Agent `max_pets` 上限内）时，新分身**统一按全局加入顺序追加在整条桌宠队列的最右侧**，允许出现 `[GPT(主), AGY(主), GPT(分身2)]`、`[GPT(主), AGY(主), GPT(分身2), AGY(分身2)]` 等跨 Agent 交错排列。
  - **稳定 ID 与退场一致性**：
    - 额外分身使用稳定 ID（例如 `clone-{task_id}`，避免因前一只分身退场而下标左移导致后续分身重建节点或重播入场动画）；
    - 当某 Agent 的主槽位任务退场（8 秒超时或点击退场）且该 Agent 右侧仍有分身在跑时，将最早的剩余分身任务平滑升迁至主槽位，避免“主槽位空待机 + 最右侧还挂着同 Agent 分身”的分裂状态；
    - 单 Agent 仍受 `config.max_pets` 限制；同皮肤复用 `#1`/`#2` 与溢出 `+N` 角标仍按各 Agent 正确计算并显示。
- **与拖拽换位兼容（`src/main.ts`、`src-tauri/src/main.rs`、`src-tauri/src/state/mod.rs`）**：
  - 当开启 `dragReorder` 时，支持在当前可见队列中自然换位且不破坏交错排布：
    - 两个主槽位之间互换：走 `swap_agents` 更新并持久化 `agent_order`；
    - 两个分身之间互换（支持跨 Agent 分身互换）：在 `TaskManager` 中交换两者在全局分身队列中的顺序；
    - 同 Agent 的主槽位与分身互换：交换两者的任务绑定；
    - 跨 Agent 主槽位与分身之间拖动时，行为保持清晰一致（不强行把整个 Agent 重新聚团覆盖用户的交错布局），前端 `previewOrder` 与后端实际结果完全一致。

### 3. 反馈 #9：Antigravity 用户暂停/取消执行时立刻识别任务结束
- **显式取消/暂停事件识别（`src-tauri/src/adapters/antigravity.rs`）**：
  - 修复当前 `antigravity.rs` 对取消状态漏判并误落入 `Some(TaskState::Work)` 的 Bug：
  - 当任意步骤（`PLANNER_RESPONSE`、`GENERIC`、`TOOL_RESULT`、`TOOL_RESPONSE`、`USER_INPUT` 等）出现以下任一取消/暂停信号时：
    - `status`（忽略大小写）为 `CANCELED` / `CANCELLED` / `ABORTED` / `STOPPED` / `INTERRUPTED` / `PAUSED`；
    - 或步骤/嵌套字段 `termination_reason` / `executor_termination_reason` / `latest_executor_termination_reason` / `stop_reason` 含 `CANCELED` / `CANCELLED` / `ABORTED` / `INTERRUPTED`；
    - 或布尔标记 `canceled` / `cancelled` / `aborted` 为 `true`；
    - （建议实机核查本机 Antigravity 实际点击「停止/暂停」时 `transcript.jsonl` 末尾落盘的真实字段，若存在额外取消类型/文本标记一并纳入）
  - **正确状态转换**：将当前轮次标记为已手动中断，**立即清空 `self.task`（返回 `None`，由 `LogAdapter` 发出 `AdapterEvent::Remove`）**——桌宠立刻安静回归待机（若为分身则直接消失），**不再继续思考计时，也不误弹“任务已完成”8 秒提醒与 2.4 秒庆祝**；下次新 `USER_INPUT` 到来时正常重新开始。
- **无落盘取消的静默超时兜底（`src-tauri/src/adapters/logs.rs` & `antigravity.rs`）**：
  - 若极早点击暂停导致 Antigravity 未向 `transcript.jsonl` 追加任何取消行，不能让桌宠挂在思考态 30 分钟；
  - 为 `LogAdapter` 增加可选的按适配器工作态静默超时配置（如 `with_work_idle_ms`），对 Antigravity 设为合理兜底值（如 `180_000ms` = 3 分钟，对齐原版 `gemini-neko-cockpit`）：仅当 `task.state == TaskState::Work`、无绑定存活进程、且日志文件 `mtime` 超过该阈值未增长时自动退出活跃态回待机（不影响 `Wait` 等待态与其他长跑 CLI 进程）。

### 4. 封装四个 `default` 皮肤并发布 `v0.2.0`
- **四家统一使用 `default` 皮肤（`src-tauri/src/config.rs`、`src-tauri/src/skins/mod.rs`）**：
  - `assets/` 下现已具备四家完整的原创 `default` 皮肤目录：`assets/Gemini/default/`、`assets/ChatGPT/default/`、`assets/Claude/default/`、`assets/DeepSeek/default/`（各自含 `idle/work/wait/xd/grin.webp`）。
  - 将 `default_agent("antigravity").skin_id` 从 `"heterochromia"` 更新为 **`"default"`**（老配置若填 `"heterochromia"` 且安装版无此皮肤，`SkinLibrary::primary` 已会自动平滑回退到 `"default"`）。
  - 在 `skins/mod.rs` 的 `default_label` 中为 `("antigravity", "default")` 补充友好的中文默认名（如 `"星曜猫娘"`，与 `"紫晶小龙"` / `"暖陶太阳花"` / `"深海鲸鱼"` 并列）。
- **打包脚本仅封装 4 套 `default` 皮肤（`scripts/stage-skins.mjs`、`package.json`）**：
  - 升级 `scripts/stage-skins.mjs`：默认模式（及 `--defaults`）**只复制 4 套 `default` 皮肤**（`Gemini/default`、`ChatGPT/default`、`Claude/default`、`DeepSeek/default`，共 4 套皮肤 20 个 `.webp` 文件）到 `src-tauri/resources/skins/`，**严禁打入 `heterochromia`/`maid`/`sleepwear`/`swimsuit`/`winter`/`rainbow`/`test` 或散落图片**；保留 `--all`（本地开发全量调试可选）与 `--clean`（清空仅留 `.gitkeep`）。
  - `npm run package:deb` 默认走四套 `default` 皮肤打包。
- **版本号升级为 `0.2.0` 与文档更新**：
  - 同步升级 `package.json`、`package-lock.json`、`src-tauri/Cargo.toml`、`src-tauri/Cargo.lock`、`src-tauri/tauri.conf.json` 的版本为 **`0.2.0`**；
  - 更新 [README.md](README.md) 至 `v0.2.0`：说明安装包为内置 4 套默认原创立绘（星曜猫娘、紫晶小龙、暖陶太阳花、深海鲸鱼）的统一 `MoPet_0.2.0_amd64.deb` 发布版，更新安装命令、自定义皮肤导入说明与新特性（单宠拖拽换位开关、新增分身最右侧刷新、Antigravity 手动暂停识别）；
  - 更新 [FEEDBACK.md](FEEDBACK.md)（补充 R009 对第 6、7、9 条的处理记录与 `v0.2.0` 安装包路径）；
  - 顺带复验 [FEEDBACK.md](FEEDBACK.md) 第 2 条（同一 Agent 两只桌面宠都能唤起对应应用），并在验证表中如实记录结果。

## 约束与提交范围

- **三条工程红线**：绝不修改任何官方客户端 `app.asar` 或二进制；绝不注册阻塞型钩子；绝不落盘存储或外传聊天正文/代码/凭据。
- **仓库清洁**：保持 `assets/`、`src-tauri/resources/skins/*`（除 `.gitkeep`）及 `src-tauri/target/` 全部未纳入 Git 版本库；不要主动 `git push` 或创建远程 GitHub Release（由 Gemini 复核与用户确认后执行）。
- 保持 `R001`–`R008` 已验收能力零回归：62 FPS 高 DPI Canvas 动效、8 秒完成倒计时与释放复用、台词气泡点击跳转、Codex 官方链接直达、终端进程树聚焦、四家适配器、单实例保护与 XDG 开机自启。
- 将 Gemini 本轮更新的 `design/ui-spec.md` 与 Codex 本轮全部代码/文档改动、`PROGRESS.md`、`HANDOFF.md`、`FEEDBACK.md`（若需纳入或按仓库习惯保持一致；注意检查 `FEEDBACK.md` 当前未跟踪，如保持用户本地记录则不强行提交，或按前几轮约定处理）一并提交为 `R009`，并打本地标签 `round/R009`。

## 验收条件（逐项核验）

| 编号 | 验收项 | 预期结果 |
| :---: | :--- | :--- |
| G1 | 反馈 #6：单宠拖拽换位开关 | `config.rs` 新增 `dock.dragReorder` 且向后兼容；总控制台「外观与停靠」可随时开关；关闭时拖动任意桌宠直接整组移动并四边吸附，不触发单宠换位；开启时编队内换位正常且重启后配置保留；补齐配置与前端交互验证。 |
| G2 | 反馈 #7：新增分身统一刷新在最右侧 | 启用顺序为 `[codex, antigravity]` 时，Codex 开第 2 个并发任务后可见序列为 `[codex主, antigravity主, codex分身2]`（允许两只 GPT 夹着 AGY）；分身使用稳定 ID 不引起退场闪烁；主槽位任务结束后剩余分身正确补位；`max_pets` / `#N` / `+N` 及换位交互无回归；Rust 单测完整覆盖交错队列、退场升迁与换位。 |
| G3 | 反馈 #9：Antigravity 暂停/取消识别 | `antigravity.rs` 识别 `CANCELED`/`CANCELLED`/`ABORTED`/`STOPPED`/`INTERRUPTED` 及终止原因标记，命中后立即移除活跃任务回归待机，绝不保持 `Work`、不误弹 `Grin` 庆祝；支持 Antigravity 工作态静默超时兜底（3 分钟，不误伤 `Wait` 与活跃 CLI）；补齐 Rust 单测并结合真机/仿真验证中断后立即恢复待机。 |
| G4 | 四套 `default` 皮肤与 `v0.2.0` 发布包封装 | `antigravity` 默认皮肤切为 `default` 并配友好显示名；`scripts/stage-skins.mjs` 默认仅暂存 4 套 `default` 皮肤（共 20 个 `.webp` 文件）；版本统一升至 `0.2.0`；`npm run package:deb` 成功产出 `src-tauri/target/release/bundle/deb/MoPet_0.2.0_amd64.deb`；`dpkg-deb -I` 显示 `Version: 0.2.0`，`dpkg-deb -c` 核验 `/usr/lib/MoPet/skins/` **恰好且仅包含** `Gemini/default`、`ChatGPT/default`、`Claude/default`、`DeepSeek/default`（绝不含 `heterochromia`/`maid`/`sleepwear`/`swimsuit`/`winter`/`rainbow`/`test`）。 |
| G5 | Release `v0.2.0` 真机端到端验证 | 在 GNOME X11 上解包/运行 `MoPet_0.2.0_amd64.deb`（隔离 `MOPET_DATA_DIR`，无 `../assets` 依赖）：确认 4 家各自 `default` 立绘正确加载；验证 #6 换位开关、#7 右侧交错分身、#9 Antigravity 取消恢复待机以及 #2 双桌面卡聚焦；确认单实例唤起、开机自启与 62 FPS 画布无回归。 |
| G6 | 全面测试、空暂存校验与文档同步 | `npm run build`、前端单测、`node scripts/stage-skins.mjs --clean` 后的 `cargo check --locked` 与 `cargo test --locked`、`cargo clippy --locked --all-targets -- -D warnings` 及最终 `npm run package:deb` 全部通过；`README.md` 与 `PROGRESS.md` 更新为 `v0.2.0` 发布说明。 |
| G7 | 协作记录与仓库清洁 | `git status` 确认 `assets/`、暂存皮肤及构建产物未纳入 Git；填写本文件「Codex 执行与验证」表（写明 `MoPet_0.2.0_amd64.deb` 精确路径与安装命令），交回负责人给 Gemini，以 `R009` 开头提交并打标签 `round/R009`（暂不推送远程）。 |

## Codex 执行与验证

| 验收项 | 实际操作与结果 |
| :---: | :--- |
| G1 | 已验证。旧配置缺少字段时默认开启。GNOME X11 上通过总控制台开关并验证配置落盘，关闭后真实拖拽整队吸附至顶部，开启后可换位。 |
| G2 | 已验证。GNOME X11 实测交错出场、跨 Agent 分身互换、主宠补位和剩余分身 DOM 节点复用。测试覆盖角标、溢出及换位后保持可见任务集合。跨 Agent 主宠与分身之间释放会回到原位。 |
| G3 | 已验证结构化取消日志回放、迟到完成事件和新一轮恢复。Rust 测试覆盖三分钟静默、等待态及有存活绑定的 CLI。只检查了本机最近 30 份日志尾部的状态元数据，未找到真实取消记录，因此未用真实客户端主动触发暂停。 |
| G4 | 已生成 `src-tauri/target/release/bundle/deb/MoPet_0.2.0_amd64.deb`。版本为 `0.2.0`，解包与原文件逐一比较，恰好四套默认皮肤和 20 个 WebP。退出旧实例后运行 `sudo apt install ./src-tauri/target/release/bundle/deb/MoPet_0.2.0_amd64.deb`。APT 模拟升级通过。 |
| G5 | 解包版在 GNOME X11 启动，并从包内读取四套立绘，含旧 Antigravity 配置回退。第二次启动唤出原控制台。同代码调试版 X11 验证真实拖拽、事件回放、开机自启开关与约 62 FPS WebKit 帧采样。第 2 条用两张 Antigravity 桌面任务卡和带同类标识的 X11 测试窗口验证，真实客户端场景留待复核。 |
| G6 | 空暂存 `cargo check --locked`、43 项 Rust 测试与 Clippy 通过。前端构建、单测、`--defaults`、`--all` 和最终 `npm run package:deb` 通过。README、总进度和本地反馈记录已更新。 |
| G7 | 代码、派工设计和交接随 `round/R009` 本地提交。资产、暂存皮肤与安装包通过忽略规则保留在本机。`FEEDBACK.md` 继续作为用户的本地记录。 |

## 下一位接手

**Gemini** 复核 `round/R009` 和本地 `v0.2.0` 发布包，重点确认真实 Antigravity 窗口的暂停与双任务跳转。
