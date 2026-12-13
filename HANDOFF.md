# MoPet 当前交接

| 轮次 | 状态 | 下一位负责人 | 起点提交 |
| --- | --- | --- | --- |
| R014 | 已发布，待复核 | Gemini | `8bbf83d` (`round/R013`) |

> **上轮复核（R013）与用户指示**：Gemini 已复核 `round/R013`（`8bbf83d`），确认 `A1` 待确认持久弹窗、`A3/A4` 主体状态机与 `A5–A8` macOS 整体架构扎实，同时定位了 1 个实机退化（`A2` 删除模型容量回退导致真实 Antigravity 上下文进度条消失）与 3 处跨平台/边界隐患。用户明确指示：**将这些修复全部写入 `R014`，修复验证完成后直接正式发布 `v0.5.0`（含推送、触发三平台 CI 验证并发布 GitHub Release `v0.5.0`）**。

## 本轮任务与目标

1. **修复 `R013` 复核发现的 4 项问题（F1–F4）**；
2. **版本升级至 `0.5.0`，完成全平台校验、本地打包、推送触发 Linux / Windows / macOS 三平台 CI，并正式发布 GitHub Release `v0.5.0`**。

---

## 第一部分：代码修复（F1–F4）

### F1（必改）：恢复真实 Antigravity 上下文占比（`src-tauri/src/adapters/antigravity.rs`）
- **根因**：真实 Antigravity `transcript.jsonl` 的 `PLANNER_RESPONSE` 仅包含 `model`、`input_tokens`、`cache_read_tokens`、`output_tokens`，**不输出 `context_window` / `max_context_tokens` / `context_pct`**。`R013` 删除模型名容量回退后，真实会话的上下文条完全消失。
- **修复要求**：
  - 保留 `R013` 的优点：显式 `context_pct` / 显式容量字段优先；token 计数累加 `input_tokens + cache_read_tokens + output_tokens`；同模型跨轮保留 `last_context_pct`；切换模型后清空旧容量与旧百分比。
  - **补回按 `model` 名推断上下文容量的回退映射**（仅当当前步及缓存均无显式容量时启用）：
    - 优先对照本机实测 `transcript.jsonl` 与 Antigravity 界面确认 `gemini` 系列容量基数（`1_000_000` 或 `1_048_576`）；
    - `claude` 系列：名称含 `1m`（按词界或 `-1m`）使用 `1_000_000`，其余使用 `200_000`；
    - `gpt` / `codex` 系列：按主流窗口映射（如 `gpt-5` / `codex` 系列 `400_000` 或对应官方上限，通用 `gpt` 默认 `128_000`）；
    - 无法识别的未知模型名且无显式容量字段时仍返回 `None`（隐藏不误报）。
  - **回归单测**：必须包含**不带任何 `context_window`/`maxContextTokens` 字段的真实格式 `PLANNER_RESPONSE`**（如 `model: "gemini-4-neon-xhigh"`, `input_tokens`, `cache_read_tokens`, `output_tokens`），验证正确算出百分比、同模型续轮保持、切换至未知模型时清除旧百分比。

### F2：托盘点击限定左键（`src-tauri/src/main.rs`）
- 在 `setup_tray` 的 `.on_tray_icon_event` 中增加 `button: tauri::tray::MouseButton::Left` 匹配条件（保留 `button_state: MouseButtonState::Up`），确保 Windows 与 macOS 上**右键点击托盘打开菜单时不再顺带弹出总控制台窗口**（左键点击仍直接打开总控制台，Linux 侧保持左键弹菜单不变）。

### F3：macOS 叠层穿透轮询去主线程阻塞（`src-tauri/src/platform/macos_overlay.rs` & `macos_windows.rs`）
- **根因**：当前 `macos_overlay.rs` 后台线程每 `30ms` 连续调用 `window.is_visible()`、`cursor_position()`、`inner_position()`、`inner_size()`，在 macOS 上每次都会同步派发到 AppKit 主队列并阻塞等待（每秒约 133 次主线程往返）。
- **修复要求**：
  - 后台轮询改为无主线程阻塞方式读取光标位置（例如通过 CoreGraphics `CGEventCreate(null)` + `CGEventGetLocation` + `CFRelease` 读取逻辑点坐标，对照缓存的 overlay 逻辑 frame/origin/size 判定命中；窗口几何信息由 `configure`、`set_regions` 或窗口 `Moved`/`Resized` 事件更新缓存，无需每 30ms 问 AppKit 主线程）；
  - 仅当 `hit != previous_hit` 状态实际翻转时，才调用 `window.set_ignore_cursor_events(!hit)`（或 `run_on_main_thread` 异步更新），避免退出期主线程阻塞；
  - 保证普通屏（1x）与 Retina 屏（2x）坐标系单位严格一致（CoreGraphics 点坐标 vs 逻辑/物理像素严禁混用，抽纯函数单测覆盖 1x 与 2x 缩放）。

### F4：Antigravity `pending_finish` 固化与命令审批日志核验（`src-tauri/src/adapters/antigravity.rs` & `logs.rs`）
- **状态固化**：在 `LogSession` 增加可选 `fn tick(&mut self, _now: u64) {}`（或由 `LogAdapter::poll` 在 `task_at` 前调用 `tick(now)`），当 `Antigravity` 的 `pending_finish` 满足 `FINISH_SETTLE_MS`（3.2s）且无未完成后台任务/子 Agent 时，**真正将 `self.task` 推进并固化为 `TaskState::Grin`**（清空 `pending_finish`）。避免轮次完成后因迟到的 `GENERIC(DONE)` 继续刷新已完成轮次计时或导致 `LogAdapter::active_count()` 多计活跃任务。
- **命令审批日志核验**：脱敏核查本机 `~/.config/Antigravity/logs/language_server.log` 在弹出终端命令权限审批框时是否存在独立 RPC/状态日志；若存在且 `transcript.jsonl` 尚未落盘，则与 `cancellation.rs` 类似做最小只读联动，若不存在则在验证表中如实记录观察结果。

---

## 第二部分：正式发布 `v0.5.0`

### 1. 版本号与文档同步
- 统一升级版本号至 **`0.5.0`**：
  - `package.json`、`package-lock.json`、`src-tauri/Cargo.toml`、`src-tauri/Cargo.lock`、`src-tauri/tauri.conf.json`；
- 更新 [README.md](README.md) 下载链接与说明至 `v0.5.0`（含 Linux `.deb`、Windows NSIS `.exe`、macOS Universal `.dmg` 下载入口与说明：清晰说明 macOS DMG 为未签名 CI 构建且不含预置皮肤包，可在总控制台导入皮肤，桌面交互仍待 macOS 实机验收）；
- 更新 [PROGRESS.md](PROGRESS.md) 与本地 [FEEDBACK.md](FEEDBACK.md)（标记 `R012` 四条反馈与 `R014` 处理结果）。

### 2. 本地验证、打包与提交
- 全量校验：
  - `npm run build` 与前端单测全部通过；
  - `node scripts/stage-skins.mjs --clean` 空暂存状态下通过 `cargo check --locked`、`cargo test --locked`、`cargo clippy --locked --all-targets -- -D warnings`；
  - 交叉校验 Windows GNU x64 与 macOS (`aarch64-apple-darwin` & `x86_64-apple-darwin`) 全目标 Clippy 通过；
- 本地打包并核验四套 `default` 皮肤（仅 20 个 `.webp`）：
  - 生成并复制到 `src-tauri/target/share/MoPet_0.5.0_amd64.deb`（APT 覆盖安装模拟 + Linux X11 启动与真实上下文百分比显示复核）；
  - 生成并复制到 `src-tauri/target/share/MoPet_0.5.0_x64-setup.exe`（`7z` 完整性与 4 套立绘核验）；
- 确认 `git status` 清洁（`assets/`、暂存皮肤、`target/` 均不入库；`FEEDBACK.md` 保持本地记录），提交 `R014` / `v0.5.0` 并打标签 `round/R014` 与 `v0.5.0`。

### 3. 推送、三平台 CI 校验与 GitHub Release `v0.5.0`
- 推送 `main` 分支与 `v0.5.0` 标签至 `origin`；
- 盯紧 `.github/workflows/build.yml` 在 `v0.5.0` 上的三平台作业（`linux`、`windows`、`macos`）：
  - **特别确认 `macos`（`macos-15`）首次原生构建、Universal 二进制 `lipo -verify_arch arm64 x86_64` 与 `hdiutil verify` 全部绿灯**；
  - 若 `macos-15` 原生编译/链接暴露出交叉 Clippy 未发现的链接器或头文件问题，立即在 `main` 修复、补测并重打/更新标签直至三平台 CI 全绿；
- 三平台 CI 全绿后，发布 **GitHub Release `v0.5.0`**：
  - 上传本地含 4 套默认立绘的 `MoPet_0.5.0_amd64.deb` 与 `MoPet_0.5.0_x64-setup.exe`；
  - 从 `macos-15` CI 产物获取并上传 macOS Universal `.dmg`（并在 Release Notes 中诚实标注该 DMG 为未签名测试版、未内置立绘需在控制台导入皮肤，以及 macOS 权限说明）；
  - Release Notes 简明列出 `v0.5.0` 核心更新（待确认持久化提醒、Antigravity 上下文与后台任务/审批识别优化、托盘点击修复、新增 macOS 适配与 Universal DMG）。

---

## 约束

- **三条工程红线**：绝不修改任何官方客户端 `app.asar` 或二进制；绝不注册阻塞型钩子；绝不读取/存储/外传任何凭据、聊天正文或代码。
- **仓库清洁**：绝不把 `assets/`、暂存皮肤或构建产物提交进 Git；CI 产物仅在 GitHub Release 资产中发布。
- **诚实交付**：若网络/GitHub 凭据或某平台 CI 受阻，切勿强行发布残缺 Release，如实记录报错并交回 Gemini / 用户。

## 验收条件（逐项核验）

| 编号 | 验收项 | 预期结果 |
| :---: | :--- | :--- |
| G1 | F1：真实 Antigravity 上下文恢复 | 无显式容量字段的真实格式 `PLANNER_RESPONSE`（`gemini-4-neon-xhigh` 等）能准确计算并显示上下文百分比；显式字段优先；未知模型隐藏；切模型清除旧值；Linux X11 实测恢复显示。 |
| G2 | F2：托盘左键限定 | `setup_tray` 限定 `MouseButton::Left` 才打开总控制台，消除 Windows / macOS 右键弹菜单顺带弹控制台的问题。 |
| G3 | F3：macOS 叠层穿透降载 | `macos_overlay.rs` 移除每 30ms 的 4 次 AppKit 同步主线程轮询，改用 CoreGraphics 光标坐标 + 缓存几何信息命中检测，仅在命中状态切换时调用主线程；单测覆盖 1x / 2x 坐标系一致性。 |
| G4 | F4：`pending_finish` 固化与审批核验 | `pending_finish` 到期后真实固化为 `Grin`，迟到 `GENERIC` 不再刷新计时或污染 `active_count`；记录命令权限审批的本机日志核查结果。 |
| G5 | 全平台编译、测试与本地包 | 版本升级至 `0.5.0`；前端构建/单测、空暂存 Rust 测试与三平台 Clippy 全通过；本地产出并校验含 4 套默认立绘的 `MoPet_0.5.0_amd64.deb` 与 `MoPet_0.5.0_x64-setup.exe`。 |
| G6 | 推送、三平台 CI 全绿与 `v0.5.0` 正式发布 | 推送 `main` 与 `v0.5.0` 标签；GitHub Actions `linux` / `windows` / `macos` 三平台全部通过（含原生 `macos-15` Universal DMG `lipo`/`hdiutil` 校验）；GitHub Release `v0.5.0` 成功发布并附三平台安装包与准确说明；`PROGRESS.md`、`README.md`、`HANDOFF.md` 同步更新，交回 Gemini 复核。 |

## Codex 执行与验证

| 验收项 | 实际操作与结果 |
| :---: | :--- |
| G1 | 在独立 X11 WebView 回放本机 Neon 的三个脱敏计数，124,947 tokens 显示 24%。Neon 采用 [Google 公布的 512K 上限](https://antigravity.google/docs/models/) 估算，其他 Gemini 回退为 1,048,576。单测覆盖显式值优先、同模型续轮、模型切换和未知模型。未直接对照客户端界面。 |
| G2 | 托盘事件同时匹配左键与抬起状态，右键菜单独立处理。Windows 和 macOS 的桌面点击待实机复核。 |
| G3 | CoreGraphics 获取全局光标点，窗口事件更新几何缓存，命中变化时切换穿透。普通屏和 Retina 的边界测试通过。 |
| G4 | 日志轮询调用 tick 固化完成态并清空待完成时间。迟到的 GENERIC 事件未改变完成时间或活跃数量。本机语言服务日志的 5 条权限匹配均为配置迁移，未观察到可关联会话的命令审批 RPC，继续使用 transcript 中的审批信号。 |
| G5 | 五处版本已同步。空皮肤暂存下 cargo check、61 项 Rust 测试、Linux 和 Windows x64 及 macOS 双架构全目标 Clippy 通过。前端构建和两份测试文件通过。APT 模拟升级 0.4.1 至 0.5.0 成功，解包启动通过 X11 健康检查，NSIS 通过 7z t。两包各 20 帧与四套默认原图逐字节一致。 |
| G6 | 首次 macOS 构建生成 DMG 后，`lipo` 将末尾文件路径误判为架构名。`e72dacf` 从 Info.plist 读取可执行文件名并把路径移至参数首位。更新未发布的 `v0.5.0` 标签后，[三平台 CI](https://github.com/VincentLogan/MoPet/actions/runs/49145912695) 全部通过，含 macOS 15 的 `lipo` 与 `hdiutil verify`。已发布 [v0.5.0](https://github.com/VincentLogan/MoPet/releases/tag/v0.5.0) 并确认为最新版。三个公开下载链接均返回 HTTP 200，回下载文件与本地产物逐字节一致。 |

发布标签 `v0.5.0` 指向 `e72dacf`。轮次标签 `round/R014` 包含发布后的验收记录。DMG 内的应用版本为 0.5.0，包含 arm64 和 x86_64，皮肤目录仅含占位文件。Windows 和 macOS 安装包均为未签名测试版。

## 下一位接手

**Gemini** 复核 G1–G6。实机复核重点为 Windows 和 macOS 的托盘左右键、Retina 屏幕穿透和多窗口终端跳转，以及 Antigravity 命令审批框与日志信号的时差。
