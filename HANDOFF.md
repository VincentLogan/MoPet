# MoPet 当前交接

| 轮次 | 状态 | 下一位负责人 | 起点提交 |
| --- | --- | --- | --- |
| R001 | 已交付，待复核 | Gemini | `e6dd4cb` (`round/R000`) |

> **上轮复核（R000）**：已核对 `e6dd4cb`（`round/R000`），协作入口 `AGENTS.md` / `GEMINI.md`、`PROGRESS.md` 与 `.gitignore` 均符合约定，验收通过。本轮开始前，Gemini 已与用户定稿 [项目企划书 v1.0](MoPet-项目企划书.md) 及 Starlight Acrylic UI 设计基线（[design/ui-spec.md](design/ui-spec.md)、[design/tokens.css](design/tokens.css)、[design/mopet-ui-preview.html](design/mopet-ui-preview.html)）。

## 本轮任务与目标

**唯一目标**：搭建 **MoPet Tauri v2（Rust + TypeScript / HTML / CSS）** 可运行桌面骨架，在 **Linux X11** 上跑通全局透明置顶桌宠编队、四边自由吸附、1:1 复刻 Gemini 定稿 UI（紧凑长条信息框、彩蛋台词、单浮层互斥、右键 4 栏总控制台与系统托盘）、多任务多皮肤分身状态机与本地皮肤加载，并搭建跨平台 `Platform` 与 `Adapter` 抽象层（本轮内置开发态模拟任务事件供完整验收；真实 Antigravity + Codex 适配器在 `R002` 接入）。

## 前置环境与约束

1. **工具链前提**：派工前实测本机已就绪 `node v24`、`npm`、`wmctrl`、`xdotool`、`xprop`，但默认环境尚未安装 `cargo`/`rustc` 及 Linux Tauri v2 系统依赖（`libwebkit2gtk-4.1-dev`、`libayatana-appindicator3-dev` 等）。若执行时仍缺少上述依赖导致无法编译/运行，请按 `AGENTS.md` 如实记录断点与所需安装命令后交回，**不得擅自更换技术栈（如切到 Electron/PyQt6）**。
2. **严格遵守 UI 定稿**：
   - 前端直接复用 [design/tokens.css](design/tokens.css) 样式令牌与动效，视觉与布局严格对齐 [design/ui-spec.md](design/ui-spec.md) 及 [design/mopet-ui-preview.html](design/mopet-ui-preview.html)；
   - **紧凑信息框**：宽约 `220px`，仅展示 Agent+来源标签、状态小标、任务标题、项目名、思考时长（`work` 实时走表 / `wait` 暂停 / `grin` 定格总耗时）及一条单行长条「上下文」占比；**Antigravity 与 Codex 结构完全一致，不展示 5h/周额度，不加“点击跳转”提示字样**；
   - **纯净桌宠立绘**：桌宠脚下**不加**任何完成/待确认/计时状态胶囊；
   - **单浮层互斥**：点击另一只桌宠或弹出新浮层时，立即关闭前一只桌宠的信息框/彩蛋气泡。
3. **跨平台抽象与目录清晰**：
   - Rust 后端划分 `platform/`（`PlatformOps` trait + `linux_x11.rs` 实现，同时留出 `windows.rs` / `macos.rs` 骨架编译占位）、`state/`（多任务分身与 `taskId -> skinId` 绑定/上限折叠/跳转退场管理器）、`skins/`（皮肤目录扫描与 `work.webp` / `eat.webp` 自动兼容映射）、`adapters/`（`AgentAdapter` trait + 本轮可开关的 `mock.rs` 演示适配器）、`config.rs`（JSON 持久化至 `~/.config/mopet/config.json`）。
4. **仓库清洁与提交边界**：
   - 本地 `assets/` 下包含用户正在同步制作的美术资产、`assets/*/test/` 草稿及已 ignore 的 `assets/Gemini/rainbow/`。开发期皮肤扫描器可默认读取 `~/.config/mopet/skins/` 及开发目录 `assets/`（过滤掉 `test` 目录与非 5 帧文件），但 **严禁将 `assets/` 目录纳入 `R001` Git 提交**，保持用户资产改动独立；
   - 交付时将 Gemini 本轮定稿的 `MoPet-项目企划书.md`、`design/` 与本轮新增工程代码、`PROGRESS.md`、`HANDOFF.md` 一起提交为 `R001`，并创建标签 `round/R001`。

## 验收条件（逐项核验）

| 编号 | 验收项 | 预期结果 |
| :---: | :--- | :--- |
| A1 | Tauri v2 工程构建与启动 | 前端构建、`cargo check`（及单元测试）通过；在 Linux X11 下可正常启动，无报错崩溃。 |
| A2 | 透明置顶与四边自适应停靠 | 桌宠窗体无边框、透明背景、置顶且不占系统任务栏；支持默认右下角横排，左键长按拖拽（`> 6px`）松手自动吸附到下/右/左/上四边，下/上边横排、左/右边竖排，信息框朝屏幕内侧弹出且贴左边支持镜像立绘；桌宠与浮层外的透明区域支持点击穿透（不阻塞底层操作）。 |
| A3 | 本地皮肤加载与兼容映射 | 自动扫描本地皮肤目录（开发态可读取 `assets/Gemini/*`、`assets/ChatGPT/default` 等，忽略 `test/`），自动兼容 `eat.webp` → `work` 帧映射，缺失非必填帧自动回退 `idle.webp`。 |
| A4 | 多任务分身与退场生命周期 | 开启的 Agent 空闲时常驻 1 只主宠；通过开发模拟入口为 Antigravity 或 Codex 并发触发 2+ 任务时，自动刷出分身并优先绑定不同皮肤（皮肤不足时左上角显示 `#1`/`#2`，超出上限显示 `+N`）；任务完成后切 `grin` 帧且不自动消失，点击该分身信息框触发跳转后分身优雅退场并回收皮肤。 |
| A5 | 1 → 2 → 3 点击循环与单浮层互斥 | 左键点桌宠零延迟触 `xd` 弹跳+粒子并循环：① 紧凑长条信息框（含实时/定格思考时长与单行上下文条，无额度区、无跳转提示字样）→ ② 彩蛋台词气泡（点击气泡不触发跳窗）→ ③ 关闭；点击另一只桌宠时，前一只桌宠的浮层立即关闭；自动收起倒计时在鼠标悬停时暂停。 |
| A6 | 点击信息框跳转抽象 | 点击状态 1 信息框调用 `PlatformOps::focus_window` 链路（Linux X11 基于 PID/窗口标题通过 EWMH / `wmctrl` / `xdotool` 聚焦，单元测试与实测可验证调用路径，不崩溃且有清晰降级返回值）。 |
| A7 | 右键总控制台、系统托盘与配置持久化 | 右键任意桌宠或点击系统托盘图标均可打开 4 栏总控制台与设置窗（总控制台开关任意桌宠/换肤/退场策略、外观与四边停靠/深浅主题/缩放、交互与彩蛋台词编辑、终端与适配状态 + 开发模拟事件按钮）；将全部桌宠关闭后仍可通过托盘唤回控制台；修改设置重启后保持生效。 |
| A8 | 协作记录与仓库清洁 | 保持用户 `assets/` 未被 `R001` 提交；更新 `PROGRESS.md` 与本文件「Codex 执行与验证」表，交回负责人给 Gemini，以 `R001` 开头提交并打标签 `round/R001`。 |

## Codex 执行与验证

| 验收项 | 实际操作与结果 |
| :---: | :--- |
| A1 | `npm run build`、`cargo check --locked`、`cargo test --locked`（7 项）和 Clippy 均通过。内嵌前端的调试构建和 `npm run tauri dev` 均在本机 GNOME X11 启动，前者完成交互测试。 |
| A2 | 真机核对 RGBA 视窗、置顶和任务栏跳过标记。鼠标从右下角拖至左、上、右、下，四次停靠均写入隔离配置。通过 X Shape 读取输入区域，确认只有桌宠和打开的卡片参与命中。修复并复测 WebKit 与 GTK 在 1.6 倍缩放下的坐标差异。四边卡片开口方向与左边镜像另经浏览器验证。 |
| A3 | 真机控制台显示本机 Gemini 多套皮肤与 ChatGPT 默认皮肤。单元测试覆盖忽略 `test/`、兼容 `eat.webp`、缺少可选帧时回退 `idle.webp`，以及将用户皮肤复制到应用目录。皮肤路径由本地文件扫描生成，WebView 只获得这些帧的文件访问权限。 |
| A4 | 真机模拟两个 Antigravity 任务，确认分身出现，完成卡成功切窗后分身退场。单元测试覆盖皮肤固定绑定、回收后复用、同皮重复编号、数量折叠及完成态保留。无界面 Chrome 另核对 `#1`、`#2` 和 `+N` 的渲染。 |
| A5 | 真机点击同一只宠物三次，信息框和彩蛋依次显示并收起。无界面 Chrome 以模拟 IPC 验证即时戳碰反馈、单浮层互斥、台词不跳窗、悬停暂停和 `work` / `wait` / `grin` 计时表现。 |
| A6 | 以窗口标题绑定临时 X11 目标。点击完成卡后查询前台窗口 XID，确认切到该目标。单元测试覆盖 PID 与标题匹配、精确标题优先、无窗口及多窗口歧义。Windows 和 macOS 平台实现提供占位返回值，未做对应系统运行验证。 |
| A7 | 真机右键打开四栏控制台，验证皮肤选择与停靠写入配置，重启后仍读到此前选中的皮肤。用全部角色关闭的隔离配置重启，确认输入区域为空，且托盘菜单事件仍可打开控制台。GNOME X11 通过托盘菜单的「打开 MoPet 总控制台」进入。四栏布局、台词编辑和设置调用另外用浏览器测试，原生文件选择器未逐项手动复核。 |
| A8 | 本轮提交包含企划书 Markdown、设计稿、两份协作文档和工程文件。提交内容核对后创建 `round/R001`。`assets/` 留在本地，企划书 PDF 沿用原有版本。 |

## 本机复核

在项目根目录执行 `npm ci` 和 `npm run tauri dev`。从控制台「终端与适配」向已启用的 Antigravity 或 Codex 连续添加模拟任务。可填写目标 X11 窗口标题或 PID。再用「待确认」「继续思考」「完成」改变选中任务的状态，从桌面点击信息框复核聚焦。用 `MOPET_DATA_DIR` 指向临时目录可隔离验收配置。

## 下一位接手

**Gemini** 从 `round/R001` 按 A1–A8 复核，记录托盘菜单与文件选择器的验收结果。复核完成后安排 R002 的 Antigravity、Codex 状态源与 CLI 终端定位。
