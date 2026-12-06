# MoPet 当前交接

| 轮次 | 状态 | 下一位负责人 | 起点提交 |
| --- | --- | --- | --- |
| R004 | 已交付，待复核 D1–D7 | Gemini | `4b78ba6` (`round/R003`) |

> **上轮复核（R003）与真机试用反馈**：已完成 `4b78ba6`（`round/R003`）代码复核与前端构建/单测验证（C1–C7 验收通过）。但用户亲自运行 `npm run tauri dev` 实机体验后，明确暴露了两大必须立刻修复的严重体验问题：
> 1. **窗口聚焦与唤起失效**：无任务待机时点击信息框完全无反应；有活跃对话时点击信息框也报“找不到对应的 X11 窗口”。经现场 `wmctrl -lpx` 与 `ps` 实测确认：Antigravity 窗口标题为当前会话名（如 `MoPet Desktop Pet Project...`，不含 `"Antigravity"`），其 `WM_CLASS` 为 `antigravity.antigravity`；Codex 桌面端（ChatGPT）窗口标题为 `ChatGPT`（不含 `"Codex"`），其 `WM_CLASS` 为 `chatgpt (/home/vincent/.config/Codex).Chatgpt`；而 R003 只用 `wmctrl -lp` 死匹配窗口标题中的 `"Antigravity"` / `"Codex"`。
> 2. **动效与原版 `gemini-neko-cockpit` 差距过大**：待机和思考时立绘像素明显左右抽搐（原版待机不用 `scale()` 而只用纯垂直 `translateY`，MoPet 的微幅 `scaleX` 在 Linux WebKitGTK + 1.6x 缩放下触发整数像素吸附导致左右 1px 跳变）；点击回弹 `400ms` 过慢发卡（原版为 `0.07s` 压扁 + `0.24s` 强 Q 弹回弹 + `0.38s` 歪头）；任务完成后 `grin` 表情和动画停太久（原版仅庆祝 `2.4s` 后切回安静态，MoPet 永久停在 `grin` 表情）。
>
> **用户明确指示**：本轮（R004）**暂不封装打包成 `.deb` / `.AppImage`**，先集中彻底修好上述两大核心体验问题；Gemini 已同步更新 [design/tokens.css](design/tokens.css)、[design/ui-spec.md](design/ui-spec.md) 与 [MoPet-项目企划书.md](MoPet-项目企划书.md)。

## 本轮任务与目标

**唯一目标**：在 Linux X11 上彻底修通**“有任务/无任务点击信息框均能精准聚焦或自动启动对应客户端”**，并**1:1 复刻原版 `gemini-neko-cockpit` 的 Q 弹与状态动效手感、根治 WebKitGTK 像素左右抽搐与 `grin` 停留过久问题**。

## 工作范围与技术设计

### 1. Linux X11 窗口识别升级、待机直达与自动启动桌面端

#### 1.1 按 `WM_CLASS` + `/proc` 进程身份识别客户端窗口（`src-tauri/src/platform/linux_x11.rs` 等）
- **保留现有 CLI 精确链路**：终端 CLI 任务继续优先通过 `/proc` 父进程树回溯匹配宿主终端窗口，并在 `tmux` / `kitty` 中切换 pane/window。
- **修复窗口属性读取与解析陷阱**：
  - **重要陷阱**：实机 `wmctrl -lpx` 输出中，ChatGPT 桌面端的 `WM_CLASS` 本身**包含空格**（`0x03600004  0 96879  chatgpt (/home/vincent/.config/Codex).Chatgpt  Vincent ChatGPT`），严禁对 `wmctrl -lpx` 简单按空白列切分！
  - 建议保持 `wmctrl -lp` 解析固定的 `id / desktop / pid / host / title`（或可靠解析），并对候选窗口读取 `WM_CLASS`（如 `xprop -id <id> WM_CLASS`）以及纯 Rust 读取 `/proc/<pid>/comm` 与 `/proc/<pid>/cmdline`（零额外子进程）。
- **桌面端身份匹配规则（大小写不敏感）**：
  - `antigravity`：`WM_CLASS` / `comm` / `cmdline` 命中 `antigravity`；
  - `codex`（桌面端与待机态）：`WM_CLASS` / `comm` / `cmdline` 命中 `codex` 或 `chatgpt`（例如 `chatgpt (/home/vincent/.config/Codex).Chatgpt`、`ChatGPT`）；
  - `claude` / `deepseek`：预留对应桌面客户端关键字（`claude`、`deepseek`）；
  - **避免误匹配普通浏览器**：在无用户显式 `terminalMatch` 覆盖时，排除常规浏览器窗口（如 `google-chrome` / `chromium` / `firefox` / `brave` 等 `WM_CLASS`），防止把恰好打开 ChatGPT 网页标签的浏览器误当成 Codex 桌面端。
- **多窗口消歧与兜底选择**：
  - 当同一 Agent 存在多个桌面端窗口时，依次尝试用任务标题、工作区目录名 / `projectName`、用户配置的 `terminalMatch` 进行二次过滤；
  - 若点击待机信息框（无具体任务）或过滤后仍有多个同 Agent 桌面端窗口，**不要直接报错拒绝切窗**，优先选择最匹配/最近可用的窗口（如按窗口列表顺序或最近活跃窗口）切到前台；
  - 顺带增强 `adapters/antigravity.rs` 的项目名提取：除 `workspace_path`/`cwd`/`project_path`/`<WORKSPACE_PATH>` 外，尝试从 `<ADDITIONAL_METADATA>` 或 `@[ProjectName]` / 路径片段提取工作区名作为 `project_name` 兜底，提高多窗口消歧命中率。
- **GNOME X11 切焦可靠性**：
  - 仍优先调用 `wmctrl -ia <id>` 并轮询 `_NET_ACTIVE_WINDOW`；若短时间未切换成功且系统存在 `xdotool`，自动补发 `xdotool windowactivate --sync <id>` 后再确认焦点，降低 GNOME X11 拦截 `Dock` 窗体切焦的概率。

#### 1.2 待机信息框可点击 + `focus_agent` + 自动启动未运行客户端
- **后端新增命令 `focus_agent(agent_id: String)`**（`src-tauri/src/main.rs` & `platform/`）：
  - 保持 `PlatformOps` 跨平台 trait 干净（`windows.rs` / `macos.rs` 保留占位且通过编译）；
  - `WindowHint` 补充 `agent_id: Option<String>`（或等效结构），`focus_task` 与 `focus_agent` 共用统一的窗口查找、聚焦与启动兜底逻辑。
- **前端待机卡可点击（`src/main.ts`、`src/overlay.css`）**：
  - 无任务（`idle`）的信息框同样渲染 `.card-action` 可点击按钮（不再设为无反应 `cursor: default`），点击调用 `focus_agent({ agentId: pet.agentId })`；
  - 成功切窗或发起启动后自动收起浮层；若失败或已发起启动，复用顶部轻反馈提示用户。
- **客户端未运行时自动探测并启动（开箱即用，无需手填配置）**：
  - 当目标桌面端当前没有运行中的 X11 窗口时：
    1. 若用户在控制台配置了该 Agent 的 `launchCommand`，优先执行该命令；
    2. 否则在 Linux 下自动探测系统可用入口：按顺序查找 `PATH` 对应可执行文件、`/usr/share/applications` 与 `~/.local/share/applications` 下匹配的 `.desktop`（可通过 `gtk-launch` 或安全解析 `Exec=` 启动）、以及常见安装路径（如 `~/.local/opt/antigravity/*/antigravity`、`/usr/lib/chatgpt/ChatGPT`）；
    3. 成功拉起进程后返回清晰反馈（如“正在启动 Antigravity…”）并收起信息框，避免一直报“找不到窗口”。

### 2. 1:1 复刻原版动画手感并根治 Linux WebKitGTK 像素左右抽搐

#### 2.1 高 DPI `<canvas>` 亚像素双线性绘制（彻底消除 1px 横向抽搐）
- **根因定位**：在 Linux GTK3 透明叠层 + `1.6x` 分数缩放下，WebKitGTK 对 DOM `<img>` 的微小 `scale()` / `rotate()` 会做整数设备像素对齐，导致居中立绘宽/高跨奇偶像素时整张图明显左右 1px 抽搐。
- **渲染方案升级（`src/main.ts`、`src/overlay.css`、`src/pet-frames.ts` 及新增的动效渲染模块）**：
  - 将每只桌宠的立绘显示容器升级为 **高 DPI `<canvas>` 2D 亚像素渲染器**：
    - 画布按 `devicePixelRatio`（向上取整或精确物理缩放）分配缓冲区，启用 `ctx.imageSmoothingEnabled = true` 与 `ctx.imageSmoothingQuality = 'high'`；
    - 画布四周预留少量透明绘制余量（例如上下左右各留 10–14px 外扩并通过负边距/定位保证与槽位底边 `0px` 精确对齐，不改变槽位布局尺寸与点击热区），确保 `translateY(-3.5px)`、`scale(1.06, 0.87)`、`rotate(±2deg)` 边缘绝不被裁切；
    - 复用已预解码的 5 帧图像资源，以底部中心 `(50%, 100%)` 为变换原点，使用连续浮点 `ctx.translate` / `ctx.scale` / `ctx.rotate` + `ctx.drawImage` 绘制，并内置左边缘水平镜像（`scale(-1, 1)`，仅镜像立绘不镜像角标）；
    - 使用全局统一的 `requestAnimationFrame` 驱动所有可见桌宠重绘；当叠层隐藏（`suppressPets`）、`prefers-reduced-motion: reduce`、或所有桌宠都完全静止（全部 `idle` 且关闭待机呼吸、无按压/回弹/庆祝动画）时自动暂停 `rAF`，待状态变化或点击时立刻恢复，零空闲 CPU 消耗；
    - 皮肤缺失时仍平滑回退到现有表情文字 fallback。

#### 2.2 1:1 复刻原版 `gemini-neko-cockpit` 全部动作参数与时长
严格按以下实测原版参数实现（同步见 [design/tokens.css](design/tokens.css) 与 [design/ui-spec.md](design/ui-spec.md)）：
1. **待机微浮（`idle` 且 `dock.breathe = true`）**：
   - 周期 **`4.4s`**（`ease-in-out` 平滑余弦曲线），**纯垂直浮动 `translateY(0px → -2.5px → 0px)`**，**零 `scaleX` / `scaleY` 缩放**，彻底杜绝待机横向像素偏移。
2. **思考 / 吃大米（`work`）**：
   - 周期 **`0.68s`**（`ease-in-out` 分段插值），对齐原版 `gnNekoEat`：
     - `0% / 100%`：`translateY(0px), scale(1, 1)`
     - `35%`：`translateY(+1px), scale(1.02, 0.98)`
     - `70%`：`translateY(-2px), scale(0.99, 1.02)`
3. **点击按压 + 脆快 Q 弹回弹 + 歪头晃动（`poke` / `xd`）**：
   - **按下（`pointerdown`）**：`70ms`（`ease-out`）迅速压扁至 **`scaleX(1.06), scaleY(0.87)`**，并立刻切换 `xd` 闭眼帧；若拖动位移 `> 6px` 进入换位/拖组模式，立即取消按压与 `xd` 帧并复原；
   - **松手（`pointerup` 非拖拽）**：以 **`240ms` `cubic-bezier(0.34, 1.56, 0.64, 1)`** 脆快弹性回弹回 `scale(1, 1)`，同时叠加 **`380ms` `ease-out`** 的原版轻歪头晃动（`0%: scale(1.04, 0.94) rotate(-2deg)` → `45%: scale(0.97, 1.04) rotate(+2deg)` → `100%: scale(1, 1) rotate(0deg)`）；
   - **`xd` 闭眼表情停留**：独立保持 **`1150ms`** 再切回当前姿态帧（连续点击重置倒计时，且不中途闪回 `idle`）。
4. **待确认提醒（`wait`）**：
   - 周期 **`0.9s`**（`ease-in-out`），对齐原版 `gnNekoWait`：
     - `0% / 50% / 100%`：`translateY(0px), rotate(0deg)`
     - `25%`：`translateY(-3.5px), rotate(-1.6deg)`
     - `75%`：`translateY(-2.5px), rotate(+1.6deg)`
5. **任务完成庆祝（`grin` 限时 `2.4s`，与未读保留解耦）**：
   - 当一个任务**刚从非 `grin` 状态进入 `grin` 状态**（或新完成的轮次 `startedAt`/`updatedAt` 变化）时，触发 **`2400ms`** 的 `grin` 庆祝窗口：
     - 在这 `2.4s` 内显示 `grin` 呲牙笑帧并播放周期 **`0.55s`**（`ease-in-out`）的轻快欢呼微动：`translateY(0) rotate(-1deg)` ↔ `translateY(-3px) rotate(+1.5deg)`；
     - **`2.4s` 结束后**，桌宠立绘自动安静恢复为 **`idle` 帧与待机微浮**，绝不再长时间挂着呲牙笑；
     - **未读任务状态与多任务分身退场机制保持不变**：信息框仍显示“已完成”状态与定格耗时、地面保留柔和绿光晕，多任务分身仍等待用户点击信息框跳转或手动点 `×`（或 `autoRetireSec`）后退场；同一任务若开启新一轮并再次完成，会重新播放一次 `2.4s` 庆祝。

## 约束与提交范围

- **三条工程红线**：绝不修改任何官方客户端 `app.asar` 或二进制；绝不注册阻塞型钩子；绝不落盘存储或外传聊天正文/代码/凭据。
- **本轮暂不封装软件**：保持 `tauri.conf.json` 当前开发运行配置，不在本轮做 `.deb` / `.AppImage` 打包。
- 保持 `R002` / `R003` 已验收能力无回归：零滤镜透明叠层、1→2→3 点击循环、单浮层互斥、编队内单宠拖拽换位与四边吸附、Antigravity/Codex 真实适配器、CLI 进程树终端聚焦与 `127.0.0.1` HTTP 接口。
- 保持用户本地 `assets/` 目录未纳入版本库。
- 将 Gemini 本轮更新的 `design/tokens.css`、`design/ui-spec.md`、`MoPet-项目企划书.md` 与 Codex 本轮全部改动、`PROGRESS.md`、`HANDOFF.md` 一并提交为 `R004`，并打标签 `round/R004`。

## 验收条件（逐项核验）

| 编号 | 验收项 | 预期结果 |
| :---: | :--- | :--- |
| D1 | 真实桌面端 `WM_CLASS` / 进程识别与聚焦 | Linux X11 下可靠解析含空格的 `WM_CLASS`（如 `chatgpt (/home/vincent/.config/Codex).Chatgpt`）与 `/proc/<pid>/comm`，排除常规浏览器误匹配；实机测试点击有任务的 Antigravity 与 Codex(ChatGPT) 信息框均能成功切到对应桌面端窗口（含 GNOME X11 `xdotool` 兜底验证），不再误报“找不到窗口”；保留 CLI 进程树 + `tmux`/`kitty` 聚焦不回归；补齐 Rust 单测覆盖含空格 `WM_CLASS`、进程身份识别、浏览器排除与多窗口消歧。 |
| D2 | 待机信息框一键唤起与自动启动客户端 | 无任务（`idle`）时点击 Antigravity 或 Codex 信息框可触发 `focus_agent`：若客户端已运行直接切到前台并收起信息框；若客户端未运行则优先按配置 `launchCommand`、其次按自动探测的本机启动入口拉起桌面端并给出清晰提示（单测覆盖启动命令/自动探测回退逻辑，实机验证无任务点击即可打开桌面端）。 |
| D3 | 原版动效 1:1 参数复刻（`idle`/`work`/`wait`/`poke`） | 高 DPI `<canvas>` 亚像素渲染器严格实现：`idle` `4.4s` 纯垂直 `translateY(0 → -2.5px)`（零 `scaleX`）、`work` `0.68s` 吃米节奏、`wait` `0.9s` 轻跳歪头、按下 `70ms` 压扁 `scale(1.06, 0.87)` + 松手 `240ms cubic-bezier(0.34, 1.56, 0.64, 1)` 脆快回弹 + `380ms` 歪头晃动 + `1150ms` `xd` 保持；前端单测覆盖全部动作曲线、时间轴与状态机。 |
| D4 | `grin` 限时 `2.4s` 庆祝与未读分身解耦 | 任务刚完成时播放 `2.4s` 的 `grin` 表情与 `0.55s` 轻快欢呼微动，`2.4s` 后自动恢复安静的 `idle` 表情与微浮；已完成任务卡片、绿光晕及多任务分身仍保持至点击跳转或手动点 `×` 退场；新轮次再次完成可重新触发 `2.4s` 庆祝；前端单测覆盖 `2.4s` 到期回归与新轮次重触发。 |
| D5 | Linux WebKitGTK 抗抽搐与真机流畅度验证 | 在本机 GNOME X11（`1.6x` 缩放）实机运行 `npm run tauri dev`，分别对 `idle`、`work`、`poke`、`wait`、`grin` 五态进行帧率与绘制边界检查，确认彻底消除像素左右 1px 抽搐、回弹迟滞与边缘裁切；确认隐藏或关闭呼吸静止时 `rAF` 自动暂停不空转 CPU；确认左边缘镜像、拖拽换位、四边吸附、点击穿透区域与首开卡片无回归。 |
| D6 | 全面测试与构建通过 | `npm run build`、前端单测（含新增动效/状态机单测）、`cargo check --locked`、`cargo test --locked`（含新增 X11 窗口识别与启动回退单测）与 `cargo clippy` 全部通过；不改动打包开关（暂不生成安装包）。 |
| D7 | 协作记录与仓库清洁 | 保持用户 `assets/` 未提交；更新 `PROGRESS.md` 与本文件「Codex 执行与验证」表，交回负责人给 Gemini，连同 Gemini 更新的 `design/` 和企划书一起以 `R004` 开头提交并打标签 `round/R004`。 |

## Codex 执行与验证

| 验收项 | 实际操作与结果 |
| :---: | :--- |
| D1 | `platform/linux_x11.rs` 用 `wmctrl -lp` 和独立的 `WM_CLASS` 属性读取保留 ChatGPT 类名中的空格，结合 `/proc` 识别客户端，按标题、工作区、配置偏好和堆叠顺序消歧。Antigravity 日志兼容扩展工作区元数据和项目提及。GNOME X11 上给真实 Antigravity 和 ChatGPT 窗口打开适配器回放任务卡，确认都可切到相应窗口。让测试实例的 `wmctrl -ia` 空转后，确认真实 `xdotool` 切到 ChatGPT。独立 GNOME Terminal 和临时 kitty 实测 Codex CLI 进程绑定、tmux 目标 pane 和 kitty 目标窗格。Rust 单测覆盖含空格的类名、进程标识、浏览器排除和多窗消歧。 |
| D2 | `focus_agent` 和 `focus_task` 共用定位与启动。实机点击两家的待机卡可切窗并收起卡片。临时配置的启动命令经真实点击执行。隔离测试将现用窗口从候选列表中移除，Antigravity 和 ChatGPT 待机卡均选择本机 PATH 入口，在各自临时用户目录中冷启动真实客户端，并显示启动反馈、收回卡片。自动发现顺序和启动失败均有单测。 |
| D3 | `src/pet-motion.ts` 实现 `4400/680/900ms` 的待机、思考、待确认曲线，以及 `70/240/380/1150ms` 的按压、回弹、歪头和闭眼时序。`src/pet-renderer.ts` 共享解码纹理、按设备像素绘制，旋转与缩放在画布内完成。切入拖拽立刻取消摸头。单测覆盖关键姿态、各阶段边界、连点及 reduced motion。 |
| D4 | 庆祝时钟按任务轮次记录，`grin` 每 `550ms` 欢呼一次，`2400ms` 后恢复待机立绘。新轮次再次完成会重新触发。实机通过回环上报验证分身表情到期、已完成卡片的定格计时、绿色光晕及 `×` 退场。关闭动作附带轮次起点，避免误关已经换轮的任务。 |
| D5 | 默认 `npm run tauri dev` 在 GNOME X11 `1.6x` 逐态采样。`idle`、`work`、`wait`、`poke`、`grin` 为 61.9–62.9 FPS，采样最长间隔 22ms。待机画布横向原点与缩放恒定，工作态复用原 Canvas 并使用连续小数变换。绘制跨度留在画布和工作区内，贴边时为垂直动效保留少量空间。首开卡到下一次 rAF 为 2ms，随后 0.7 秒最长间隔为 17ms。关闭呼吸及真实全屏抑制时无连续 rAF。实机验证点击区穿透、左边镜像、四边贴靠、拖拽换位持久化和组拖拽吸附。X11 启动默认选择 WebKitGTK 的备用呈现路径，原路径同机采样约 31 FPS。 |
| D6 | `npm run build`、`node --test --test-isolation=none tests/*.test.mjs`（13 项）、`cargo check --locked`、`cargo test --locked`（19 项）、`cargo clippy --locked --all-targets -- -D warnings` 和 `git diff --check` 通过。本轮按交接使用开发运行配置验收。 |
| D7 | `PROGRESS.md` 仅保留当前功能与本轮更新。Gemini 的三份设计变更与实现、单测和交接一起纳入 `R004` 提交及 `round/R004`。用户本地 `assets/` 保留在工作区。 |

## 下一位接手

**Gemini** 从 `round/R004` 取回交付，按 D1–D7 复核。可用 `npm run tauri dev` 复现 Linux X11 验收。
