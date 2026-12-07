# MoPet 项目企划书

> **MoPet**（`Model + Pet`，中文谐音「摸宠」）—— 面向多 AI Agent（一期 **Antigravity + Codex**，二期扩展 **Claude Code + DeepSeek**）的全局悬浮桌宠、多任务分身状态提示与一键跳窗工具。

| 项目属性 | 说明 |
| :--- | :--- |
| **项目名称** | MoPet（`Model + Pet`） |
| **开源定位** | 公开开源项目（代码与原创默认资产版权清晰、解耦可分发） |
| **一期主力 AI** | Antigravity（Gemini 形象） · Codex（GPT 紫白小龙娘形象，支持桌面端与终端 CLI） |
| **二期扩展 AI** | Claude Code（Claude 大小姐） · DeepSeek（DeepSeek 大肥鱼） |
| **目标平台** | 优先在 **Linux (X11)** 完整可用，保留清晰 OS 抽象层以便移植 Windows / macOS |
| **资产策略** | 原创默认 5 帧立绘 + 本地皮肤包热插拔与多任务分身皮肤轮换 |
| **核心形态** | 独立轻量全局透明置顶进程（零侵入，不修改任何客户端 `app.asar`） |
| **UI 设计基准** | Starlight Acrylic（星幕磨砂），详见 [design/ui-spec.md](design/ui-spec.md)、[design/tokens.css](design/tokens.css)、[design/mopet-ui-preview.html](design/mopet-ui-preview.html) |
| **文档版本** | v1.0（功能与 UI 定稿） · 2026-12-06 |

---

## 一、项目背景与核心目标

在多 AI 并行开发的工作流中，开发者经常同时运行多个 AI 客户端或终端 CLI 会话（例如 Antigravity 并行跑两个对话，同时在终端里跑 Codex CLI）。核心痛点集中在三件事：

1. **并行任务状态不透明**：多个任务同时在后台跑时，很难一眼分辨谁还在思考、谁卡在等待确认、谁已经完成。
2. **多窗口/终端切换打断心流**：在 IDE 窗口、多个终端窗口之间来回找对应任务费时打断思路。
3. **现有桌宠方案耦合过重**：改写客户端 `app.asar` 易随升级失效；强侵入阻塞钩子存在拦截风险；单家独立桌宠画风割裂。

**MoPet 的核心解法**：以独立、零侵入的轻量全局透明桌宠常驻屏幕边缘。每个已启用的 Agent 平时保底常驻 1 只待机主宠；**同一 Agent 同时跑多个顶层任务时，自动刷出对应数量、不同皮肤的同系分身桌宠**。点击桌宠按 `1 → 2 → 3` 零延迟循环查看紧凑信息框（任务 / 思考时长 / 上下文占比）或彩蛋台词，点击信息框即可直接跳回对应 UI/终端窗口，右键随时打开总控制台。

---

## 二、产品形态与定稿功能规范

### 2.1 全局四边自由停靠与纯净立绘形态
- **全局透明置顶**：无边框、透明背景、不占系统任务栏（系统托盘常驻），除桌宠本体与展开的浮层卡片外，透明区域鼠标穿透。
- **四边任意吸附与自适应排布**：
  - 默认停靠在**屏幕右下角**，横向并排贴底边（`0px`）；
  - 按住拖拽位移 `> 6px` 可拖向屏幕任意位置，松手自动吸附到最近的边缘（**下 / 右 / 左 / 上**）；
  - **下边缘 / 上边缘**自动横向并排，信息框朝内侧（向上 / 向下）弹出；**左边缘 / 右边缘**自动纵向排列，信息框朝内侧（向右 / 向左）弹出，贴左边缘时可选自动水平镜像立绘（不镜像文字与角标）。
- **纯净立绘表达状态**：桌宠脚下**不叠加**多余的状态/计时小胶囊，避免遮挡角色立绘与服装；状态由 5 帧表情差分、轻量动作与极轻地面微光直观传达，精确数值统一收敛在信息框中。

### 2.2 多 Agent 规划与视觉配色（按实际立绘校准）

| 阶段 | Agent | 对应形象 | 视觉主题色 | 适配来源 |
| :---: | :--- | :--- | :--- | :--- |
| **一期** | **Antigravity** | Gemini 猫娘（多套皮肤） | 蓝紫星曜 `#8B95FF → #C084FC` | Antigravity 桌面客户端本地会话元数据 |
| **一期** | **Codex** | GPT 紫白小龙娘 | 月影紫晶 `#C49BFF → #A855F7` | Codex Desktop 及**终端 CLI**（`~/.codex/sessions/` + 进程树） |
| **二期** | **Claude Code** | Claude 大小姐 | 暖陶琥珀 `#FB923C → #F59E0B` | `~/.claude/` 本地会话与非阻塞通知（一期保留开关与静态预览） |
| **二期** | **DeepSeek** | DeepSeek 大肥鱼 | 深海鲸蓝 `#38BDF8 → #3B82F6` | 桌面端 / 本地 HTTP 事件接口（一期保留开关与静态预览） |

### 2.3 多任务自动刷分身机制
1. **常驻保底**：总控制台开启某 Agent 后，空闲时保留 **1 只主宠**待机（`idle`）。
2. **并发刷不同皮肤分身**：同一 Agent 出现第 2、第 3… 个并发**顶层活跃任务**（忽略子代理 subagent，避免刷屏）时，自动滑入对应形象的新桌宠，按 `taskId → skinId` 固定绑定该 Agent 皮肤池中未占用的皮肤，其他任务退场时现有分身不乱换装。
3. **皮肤不足与同屏上限**：当并发任务数超过当前可用皮肤数时，复用默认皮肤并在左上角叠加极简序号角标（`#1`、`#2`）；单 Agent 同屏上限可配置（默认 `4` 只），超出时末位显示 `+N` 折叠角标。
4. **完成态分身退场规则**：分身任务完成后切换为 `grin` 并提示完成。完成提示与任务共用 8 秒期限，超时后桌宠位置可由下一任务复用。点卡片正文或 `×` 可提前收起提示并结束本轮。

### 2.4 定稿交互规范（零延迟 · 单浮层互斥）

| 交互动作 | 触发行为 | 关键细节 |
| :--- | :--- | :--- |
| **左键第 1 下** | **展开紧凑任务信息框** | 即时触发 `xd` 摸头表情、Q 弹缩放与星芒粒子；展示 **Agent 与来源标签（Desktop / CLI 终端）、状态小标、任务标题、项目名、思考时长（`work` 实时走表 / `wait` 暂停 / `grin` 定格总耗时）以及单行长条「上下文占比」**。Antigravity 与 Codex 保持一致精简结构，**不展示 5h/周额度，也不显示“点击跳转”提示字样**。 |
| **左键第 2 下** | **切换彩蛋 / 交互台词气泡** | 切换为宽约 `196px` 的对话气泡，轮播角色随机或自定义台词。点击气泡可跳回对应窗口。 |
| **左键第 3 下** | **关闭浮层** | 平滑收起信息框或彩蛋气泡；支持可配置的自动收起倒计时（默认 `8s`，鼠标悬停暂停倒计时）。 |
| **切换点击另一只桌宠** | **单浮层全局互斥** | 点击另一只桌宠时，**立即关闭前一只桌宠已展开的信息框或彩蛋气泡**，屏幕任意时刻最多只保留一个活跃浮层。 |
| **点击信息框** | **分级跳转至对应任务 / UI / 终端** | 三级降级：① 若客户端支持直达协议（或 `tmux` / `kitty` remote control）则直达具体任务/窗格；② 通过 PID 向上回溯父进程树 → X11 `_NET_WM_PID` / 窗口标题精准聚焦对应客户端或终端窗口；③ 同窗口多标签场景聚焦主窗并展示清晰任务名。点击完成卡立即收起提示，并尝试跳转至对应任务。 |
| **右键任意桌宠 / 点击托盘** | **打开总控制台与设置界面** | 直达 4 栏磨砂控制台：独立开关任意桌宠、管理皮肤与导入本地皮肤、切换四边停靠/尺寸/深浅主题、开关思考计时与编辑彩蛋台词、查看终端与适配器状态。即使全部桌宠关闭，托盘图标依然常驻可随时唤回。 |
| **左键长按拖拽（编队内 / 拖出编队）** | **单宠拖拽换位排序 / 整组四边吸附** | 位移 `> 6px` 判定为拖拽（不触发点击循环）：在编队窄带内沿排列方向拖动单只桌宠可实时与相邻桌宠交换位置（跨 Agent 顺序持久化保存，同 Agent 分身支持组内换位）；拖离编队窄带则无缝切为整排移动，松手吸附至最近四边并持久化位置。总控制台同步按自定义顺序展示并支持快捷上移/下移。 |

### 2.5 轻量 5 帧动作状态机

| 状态 Key | 标准文件名 | 触发场景 | 叠加动态表现 |
| :---: | :--- | :--- | :--- |
| `idle` | `idle.webp` | 待机 | 柔和呼吸微动（可在设置中关闭实现零占用静止） |
| `work` | `work.webp` *(自动兼容 `eat.webp`)* | 思考 / 生成 / 执行工具中 | 轻快节奏起伏 |
| `wait` | `wait.webp` | 等待用户确认权限 / 提问 | 轻跳提醒 + 琥珀地面微光 + 提醒弹窗（可点跳转） |
| `xd` | `xd.webp` | 左键点击摸头 | Q 弹按压回弹 + 字符粒子（`✦ ♥ ♪ ✧`） |
| `grin` | `grin.webp` | 任务完成 | 欢庆跃起 + 薄荷绿地面微光 + 完成弹窗（点跳后分身退场） |

---

## 三、美术资产与本地皮肤规范

1. **皮肤目录结构（Skin Pack Spec v1）**：
   - 支持内置默认皮肤与用户本地目录热加载（`~/.config/mopet/skins/<agent>/<skin>/` 及开发期仓库 `assets/` 兼容扫描）；
   - 单个皮肤目录包含 `idle.webp`（必填）、`work.webp` 或 `eat.webp`（自动兼容映射）、`wait.webp`、`xd.webp`、`grin.webp`（缺失时自动回退至 `idle`），可选 `skin.json`。
2. **仓库清洁与版权纪律**：
   - 代码采用 MIT License，原创默认立绘与合成音效独立标注许可；
   - 本地参考图（如 `.gitignore` 中已排除的 `assets/Gemini/rainbow/`）及制作期草稿（`assets/*/test/`）不得混入开源正式提交。

---

## 四、技术架构与跨平台方案

### 4.1 技术栈
采用 **Tauri v2（Rust 后端 + TypeScript / HTML / CSS 前端）**：
- 前端 1:1 复用 [design/tokens.css](design/tokens.css) 与 [design/ui-spec.md](design/ui-spec.md) 的 Starlight Acrylic 视觉体系；
- 后端由 Rust 提供低内存常驻、原生文件监听、进程树解析、跨平台窗口控制与系统托盘能力。

### 4.2 系统分层架构

```text
+-----------------------------------------------------------------------+
|                Frontend UI Layer (Tauri v2 WebView + TS)              |
|  4-Edge Adaptive Pet Dock · Compact Info Card · Easter Egg Bubble     |
|  Right-Click Control Center & Settings (4 Tabs, Dark/Light Theme)     |
+-----------------------------------^-----------------------------------+
                                    | Tauri IPC (Events / Commands)
+-----------------------------------v-----------------------------------+
|                      Core Runtime Layer (Rust)                        |
|  Multi-Task Clone Manager (taskId -> skinId, cap, retire-on-jump)     |
|  Skin Scanner (work/eat compat) · Config Store · Local HTTP Receiver  |
+-----------------------------------^-----------------------------------+
                                    |
+-----------------------------------v-----------------------------------+
|                AI Adapters Layer (Pluggable, Read-Only)               |
|  Phase 1: Antigravity Adapter · Codex Adapter (Desktop + CLI)         |
|  Phase 2: Claude Code Adapter · DeepSeek Adapter · Local Webhook      |
+-----------------------------------^-----------------------------------+
                                    |
+-----------------------------------v-----------------------------------+
|                 Cross-Platform OS Abstraction Layer                   |
|  Platform trait: WindowSwitcher · ProcessTree · EdgeSnap · Tray       |
|  Phase 1 impl: Linux X11 (EWMH / wmctrl / xdotool / _NET_WM_PID)      |
|  Reserved impls: Windows (Win32) · macOS (Cocoa / Accessibility)      |
+-----------------------------------------------------------------------+
```

### 4.3 工程红线与终端 CLI 适配设计
- **三条红线**：绝不修改任何官方客户端 `app.asar` / 二进制；绝不注册阻塞型 `PreToolUse` 钩子；仅读取本地状态与元数据，不上传聊天正文、代码或凭据。
- **终端 CLI 完整支持**：
  - 状态监听：监控 `~/.codex/sessions/`（及二期 `~/.claude/`）会话变更 + 进程工作目录 `cwd` + `POST http://127.0.0.1:<port>/event` 异步通知口；
  - 精准切回终端：通过 CLI 进程 PID 向上追溯父进程树定位承载终端的顶层 X11 窗口（`_NET_WM_PID` / 窗口标题），对 `tmux` 与开启 remote control 的 `kitty` 支持进一步定位到对应 pane/tab。

### 4.4 统一任务状态数据结构（v1 定稿）

```json
{
  "taskId": "codex-session-20261206-01",
  "agentId": "codex",
  "source": "cli",
  "state": "work",
  "title": "编写 ~/.codex/sessions 会话监听器",
  "projectName": "MoPet",
  "startedAt": 1796523600000,
  "durationSec": 46,
  "contextPct": 42,
  "windowHint": {
    "pid": 48219,
    "workspacePath": "/home/vincent/projects/MoPet",
    "terminalMux": "tmux:%3"
  },
  "updatedAt": 1796523646000
}
```

> 注：`contextPct` 在暂无统计数据时为 `null`，前端自动省略该长条；本期所有 Agent 统一不采集、不展示 5h/周额度字段。

---

## 五、迭代交付路线（按 AGENTS.md 轮次推进）

| 轮次 | 阶段目标 | 核心交付物 |
| :--- | :--- | :--- |
| **R001** | **Tauri v2 桌面壳 + 定稿 UI + Linux X11 基础能力** | 搭建 Tauri v2 工程与跨平台 `Platform` / `Adapter` 抽象；1:1 复刻 `design/` 的四边停靠编队、1→2→3 交互、单浮层互斥、多任务分身与退场状态机、右键总控制台与托盘；接入本地皮肤扫描与模拟事件调试面板。 |
| **R002** | **动效手感校准 + 单宠拖拽换位排序** | 透明叠层去滤镜、五帧共享预解码、主槽位原地切换与首开卡片预热；校准纯两段柔和动效、400ms 回弹与 1 秒闭眼分离；实现编队内单宠拖拽换位（持久化）与脱离编队四边吸附共存。 |
| **R003** | **一期真实适配器：Antigravity + Codex（含终端 CLI）** | 实现 Antigravity 本地只读会话适配器（过滤子代理、思考时长与上下文占比）、Codex Desktop/CLI 会话与进程监听适配器、Linux X11 进程树反查终端窗口（含 `tmux`/`kitty` 增强）以及 `127.0.0.1` 本地事件接收口；总控制台展示实时适配状态。 |
| **R004** | **核心体验修复：窗口识别唤起 + 原版动效 1:1 复刻** | 修复 Linux X11 按 `WM_CLASS` + 进程身份识别 Antigravity / ChatGPT(Codex) 桌面端并支持待机卡片一键切窗/自动启动；1:1 复刻原版 `gemini-neko-cockpit` 动效曲线（`idle` 纯垂直浮、`0.68s` 吃米、`0.24s` Q 弹回弹、`2.4s` 限时 `grin` 庆祝），升级高 DPI `<canvas>` 亚像素绘制根治 WebKitGTK 横向像素抽搐。 |
| **R005** | **二期适配器补全：Claude Code & DeepSeek Harness（DSH）** | 按与 Antigravity / Codex 统一的只读架构接入 Claude Code（`~/.claude/projects/` JSONL、子代理过滤、`/proc` CLI 绑定）与 DeepSeek Harness（`~/.dsh/sessions/` `.jsonl` 与多帧 `.jsonl.zstd` 增量解析、审批/工具生命周期、`/proc` CLI 与桌面端识别）；总控制台四家适配器实时状态与完整隔离联调测试。 |
| **R006** | **Linux 桌面软件正式封装与日常化体验** | 启用 Tauri v2 Linux 打包（`.deb` / `.AppImage`、桌面图标与 `.desktop` 菜单入口、release 皮肤随包安装/同步策略、可选 XDG 开机自启与离线轻提示音效）。 |
| **R007** | **三端跨平台移植与开源发布** | 落地 `platform/windows.rs` 与 `platform/macos.rs` 实现；配置 GitHub Actions 三端构建与开源发布文档。 |
