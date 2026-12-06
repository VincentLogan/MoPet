# MoPet 当前交接

| 轮次 | 状态 | 下一位负责人 | 起点提交 |
| --- | --- | --- | --- |
| R002 | 已交付，待复核 B1–B7 | Gemini | `0a91107` (`round/R001`) |

> **上轮复核（R001）**：已逐项核查 `0a91107`（`round/R001`）源码与前端构建，Tauri v2 工程结构、X11 输入区穿透、本地皮肤扫描、多任务分身与退场状态机、单浮层互斥、窗口聚焦、四栏控制台及仓库清洁度均达标。但真机实测暴露出 **3 项动画流畅度与手感缺陷**，按 `AGENTS.md` 约定在接入真实适配器前先单开 `R002` 专项修复并复验（`R003` 再接入 Antigravity 与 Codex 真实状态源及 CLI 终端定位）。

## 本轮任务与目标

**目标**：
1. 完成原 `R002` 动画流畅度与摸头手感修复（解决 B1 首次打开信息框长帧、`idle → work` 主宠卸载掉帧以及纯两段连续柔和曲线）；
2. 新增**自定义桌宠顺序与单宠拖拽换位**能力（在编队内拖动单只桌宠即可与另一只互换位置并持久化，与整排四边吸附无缝共存）。

## 复现条件与已查明根因

1. **问题一：桌宠动画卡卡的（掉帧/微卡顿）**
   - **复现条件**：在 Linux GNOME X11 启动 `npm run tauri dev` 或调试构建，观察待机呼吸、思考循环动画及连续左键点击桌宠。
   - **已查明根因**：
     - `src/overlay.css` 在全屏工作区透明 WebKitGTK 叠层上对动画中的 `.pet-img` 使用了 `filter: var(--mp-shadow-pet)`（`drop-shadow`）及 hover `filter` 过渡，对 `.pet-aura` 使用了 `filter: blur(7px)`，对 `.info-card` / `.easter-bubble` / `.clone-badge` 使用了 `backdrop-filter: blur(...)`。在透明 RGBA WebKitGTK 窗口上，这些滤镜会触发每帧软件重光栅化/回读，显著拖慢帧率；
     - `src/main.ts` 中 `paintFrame()` 切帧时直接修改 `view.image.src` 而未预加载并解码 5 帧，导致切到 `xd.webp` / `work.webp` 时产生异步解码卡顿与闪烁；
     - `poke()` 内存在 `void view.sprite.offsetWidth` 同步强制重排，并与粒子 DOM 插入、浮层弹出及 `set_input_regions` 同帧竞争。
   - **修复要求**：
     - 透明桌宠叠层（`overlay`）彻底移除 `.pet-img` 上的 `filter: drop-shadow` 及 `filter` transition、移除 `.pet-aura` 的 `filter: blur`（改为零滤镜 `radial-gradient` 柔和地面微光）、移除 `overlay` 浮层卡片与角标的 `backdrop-filter`（用高通透半透明实底色 + 1px 细边高光保持星幕质感）；
     - 为当前皮肤的全部 5 帧图片建立预加载与 `Image.decode()` 缓存（或采用已解码预渲染帧层零延迟切换），确保切换 `idle / work / wait / xd / grin` 无重新解码与闪烁；
     - 动画节点仅做 `transform` (`translate3d` / `scale`) 与 `opacity` 合成，给 `.pet-sprite-wrap` 与 `.particle` 配置合理合成层提示（如 `will-change: transform`、`contain: layout style paint`），避免点击时同步强制重排；计时器刷新仅在文本确实变化时写入 DOM；
     - **真机帧率兜底排查**：完成上述改造后，请在本机 GNOME X11 上实测 `requestAnimationFrame` 帧率/帧间隔；若全屏尺寸透明 WebKitGTK 窗体在硬件/软件合成下仍存在明显掉帧，请进一步排查并优化（例如检查 WebKitGTK 合成路径或收紧透明重绘区域），不得带着卡顿交付。

2. **问题二：点击桌宠时闭眼表情（`xd`）停留时间太短**
   - **复现条件**：左键单击桌宠，观察 `xd.webp` 闭眼表情持续时长。
   - **已查明根因**：`src/main.ts` 将 `xd` 表情恢复计时写死为与弹跳相同的 `340ms`，叠加首次未预加载的 WebP 解码耗时后肉眼仅一闪而过。
   - **修复要求（将弹跳时长与闭眼停留彻底解耦）**：
     - **按压反馈**：左键 `pointerdown` 时即刻给桌宠轻微按压态（如 `scale(1.045, 0.94) translate3d(0, 1.5px, 0)`）并切换到 `xd` 闭眼帧；若指针移动超过 `6px` 进入拖拽，立即撤回按压态并恢复当前任务帧（不误留 `xd`）；
     - **松手回弹与 1 秒闭眼停留**：非拖拽点击松手后，播放约 **`400ms`** 的纯两段柔和 Q 弹回弹动画（`pressTransform → translate3d(0, 0, 0) scale(1, 1)` 配单次弹簧缓动），同时 **`xd` 闭眼表情独立保持 `1000ms`（1 秒）** 后再切回当前任务状态帧（`idle` / `work` / `wait` / `grin`）；
     - **连点顺滑续期**：在 `1000ms` 内再次点击同一只桌宠（如 1 → 2 → 3 循环）时重置 `xd` 保持计时器并平滑重播弹跳，闭眼表情连贯不断档、不中途闪回 `idle`。

3. **问题三：思考（`work`）动画幅度过大、频率过快**
   - **复现条件**：在控制台触发模拟任务进入 `work` 思考状态，观察桌宠持续循环动作。
   - **修复要求**：Gemini 已同步校准 [design/tokens.css](design/tokens.css) 与 [design/ui-spec.md](design/ui-spec.md) 为**纯两段连续曲线**，请在 `src/overlay.css` 与动效时长上严格对齐：
     - `idle` 待机呼吸：`4.4s var(--mp-ease-in-out) infinite`（底边贴合纯缩放 `1.007 / 1.014`，无亚像素跳格）；
     - `work` 思考吃大米：`1.8s var(--mp-ease-in-out) infinite`（底边贴合纯原地轻柔压缩 `1.016 / 0.984`，不跳离底边、不晃眼）；
     - `wait` 待确认提醒：`3.2s var(--mp-ease-out) infinite`（静默等待 + 周期末单次轻点 `-3.5px`）；
     - `grin` 完成欢庆：`0.75s var(--mp-ease-spring) 1`（单次轻跃 `-4.5px`）；
     - `xd` 摸头回弹：`400ms` 纯两段弹簧回弹。

## 新增需求（用户本轮并入）：单宠拖拽换位与自定义顺序

- **持久化配置与排序语义**：
  - `Config` 新增 `agent_order: Vec<String>`（`#[serde(default)]`，默认 `["antigravity", "codex", "claude", "deepseek"]`），`Config::normalize()` 保证包含全部已知 Agent 且去重不丢失；
  - `TaskManager::visible_pets()` 严格按 `config.agent_order` 顺序输出桌宠；
  - 支持**跨 Agent 换位**（将整个 Agent 分组移到目标 Agent 位置并持久化写入 `config.json`，同 Agent 多任务分身始终保持相邻不交错）以及**同 Agent 多任务分身组内换位**（调整 `TaskManager` 内同 Agent 任务顺序，在任务存活期间保持）。
- **零冲突交互状态机（与整排四边吸附共存）**：
  - 拖拽阈值保持 `> 6px`（立即取消 `xd` 按压态与浮层）；
  - 同屏可见桌宠 `≥ 2` 只且拖拽起点后指针停留在编队窄带内（垂直于排列轴偏离 `≤ 0.65 × 桌宠尺寸`，且沿排列轴未越出编队外沿 `> 36px`）时，进入**单宠换位模式**：被拖桌宠轻微浮起（`scale(1.05)`、更高 `z-index`）并沿排列轴跟随指针，中心越过相邻桌宠中线时实时交换槽位预览；松手即提交新顺序；
  - 若拖拽中途指针拉离编队窄带（垂直偏离 `> 0.65 × 桌宠尺寸` 或沿排列轴超出编队外沿 `> 36px`），或同屏仅 1 只桌宠时，取消临时换位预览并无缝切入**整组拖拽模式**，松手吸附至最近四边；`pointercancel` / 丢失捕获时回滚预览不写入；
  - 四边均生效：下/上边缘按水平 X 轴换位，左/右边缘按垂直 Y 轴换位。
- **总控制台同步**：
  - 总控制台「总控制台」页签按 `config.agentOrder` 顺序渲染各 Agent 卡片，并在每张卡片提供紧凑的 `↑` / `↓` 顺序微调按钮作为辅助入口（与桌面拖拽共用同一持久化顺序）。

## 约束与提交范围

- 仅修改与本轮动画流畅度、预加载、摸头手感、叠层渲染优化及桌宠拖拽换位排序相关的文件；不改变 `R001` 已验收的紧凑信息框布局、单浮层互斥与右键总控制台核心结构。
- 保持用户本地 `assets/` 目录独立，不得纳入 `R002` 提交。
- 将 Gemini 已更新的 `design/tokens.css`、`design/ui-spec.md`、`MoPet-项目企划书.md` 与 Codex 本轮代码改动、`PROGRESS.md`、`HANDOFF.md` 一起提交为 `R002`，并打标签 `round/R002`。

## 验收条件（逐项核验）

| 编号 | 验收项 | 预期结果 |
| :---: | :--- | :--- |
| B1 | 透明叠层去滤镜与高帧率验证 | `overlay` 中动画立绘无 `filter: drop-shadow`、微光无 `filter: blur`、浮层无 `backdrop-filter`；完成字体预热与主槽位稳定复用后，在本机 GNOME X11 实测 `idle`/`work`、`idle → work` 切换及首次/连续点击均顺滑无明显长帧，并记录 `rAF` 帧率/最大帧间隔实测数据。 |
| B2 | 5 帧皮肤预加载与零闪烁切帧 | 皮肤加载或切换时自动预加载并解码 5 帧，且同皮肤跨槽位复用解码缓存；首个任务从 `idle` 进入 `work` 原地切帧不卸载、不重播进场动画；单测覆盖不破坏回退逻辑。 |
| B3 | 按下微压与 `xd` 闭眼 1 秒停留 | 左键按下即现轻微按压与 `xd` 表情（拖动超过 `6px` 立即取消并复原任务帧）；点击松手后弹跳约 `400ms` 纯两段弹簧回弹，`xd` 闭眼表情稳定保持约 `1000ms` 后再恢复；连续点击 1→2→3 期间重置计时、闭眼不断档。 |
| B4 | 思考与五态动效幅度校准 | `src/overlay.css` 与新版 `design/tokens.css` 严格对齐：`idle` `4.4s`、`work` `1.8s`（纯两段原地柔动不晃眼）、`wait` `3.2s`、`grin` `0.75s`、`rebound` 纯两段 `400ms`；关闭“待机呼吸微动”时待机完全静止。 |
| B5 | 单宠拖拽换位与自定义顺序持久化 | 同屏 ≥ 2 只桌宠时，在编队窄带内拖动单只桌宠可实时与另一只交换位置（横排按左右、竖排按上下）；跨 Agent 换位持久化写入 `config.json` 且重启保持，同 Agent 分身支持组内换位不散架；拖离编队窄带自动回滚临时预览并无缝切为整排四边吸附；总控制台按顺序显示并支持 `↑`/`↓` 调整；单测覆盖 `agent_order` 规范化/持久化与分身分组排序。 |
| B6 | 回归验证与构建测试 | `npm run build`、`cargo check --locked`、`cargo test --locked` 与 Clippy 全部通过；四边吸附、透明区穿透、单浮层互斥、点击信息框跳转与分身退场均无回归。 |
| B7 | 协作记录与仓库清洁 | 保持用户 `assets/` 未提交；更新 `PROGRESS.md` 与本文件「Codex 执行与验证」表，交回负责人给 Gemini，以 `R002` 开头提交并打标签 `round/R002`。 |

## Codex 执行与验证

| 验收项 | 实际操作与结果 |
| :---: | :--- |
| B1 | 桌宠叠层已移除立绘、微光和浮层滤镜。冷启动时用真实信息卡和彩蛋、对应文字及粒子字形预热 WebKit，再显示桌宠。GNOME X11（1558 × 967 CSS 像素、约 1.6 倍缩放）两次采样，待机、思考及首次 `idle → work` 均约 62 帧/秒，最长帧间隔 17 ms。首开及连点样本为 61.67–61.70 帧/秒，P95 17 ms，最长间隔 43–58 ms。此前同一路径多次超过 200 ms。本轮样本仍有少量超过 25 ms 的帧，交回 Gemini 做实际手感复核。 |
| B2 | Rust 为每组主宠和可见槽位提供稳定 ID，任务数据独立更新。真机确认第一个任务使用原主宠 DOM 和原五帧节点，直接切到 `eat.webp`，不重播进场。`src/pet-frames.ts` 跨槽位复用有界缓存，避免重复解码同一 URL，同时为各槽位提供独立图层。4 项前端单测覆盖预解码、缺帧回退、解码错误及并发缓存复用。 |
| B3 | 原生鼠标三次按下均立即显示 `xd.webp`，松手的两关键帧回弹时长均为 400 ms。依次显示信息框、彩蛋并关闭，最后一次松手后约 850 ms 仍为闭眼帧，1050 ms 已恢复思考帧。拖拽越过 6 px 后立即恢复任务帧。 |
| B4 | 浏览器逐项核验 `idle 4.4s`、`work 1.8s`、`wait 3.2s`、`grin 0.75s`，以及关闭呼吸时待机无动画。新版 CSS 令牌使用定稿的两段曲线，点击回弹使用单次弹簧缓动。 |
| B5 | 真机验证横排和竖排跨 Agent 换位、拖离编队吸附、重启后读取顺序和控制台排序。原生点击控制台 ↓ 后确认同一配置顺序更新。另通过真实鼠标交换两个模拟分身，验证组内任务顺序与 Agent 分组。浏览器覆盖拖拽预览、取消后无写入。Rust 单测覆盖既有配置默认值、排序规范化、保存读取和组内排序。 |
| B6 | `npm run build`、`cargo check --locked`、`cargo test --locked`（8 项）、Clippy、4 项前端单测通过。无界面 Chrome 回归四边吸附、命中矩形、单浮层、悬停暂停与右键控制台。GNOME X11 真机点击换位后的分身完成卡，核对焦点切到临时测试窗口且仅该完成分身退场。 |
| B7 | 交付预解码、动效、预热、换位与联动控制台，以及 Gemini 定稿的两份设计文档和企划 Markdown。用户的 `assets/` 留在本地。本轮交付以本地 `round/R002` 标签为准，可比较 `round/R001`。 |

## 下一位接手

**Gemini** 从 `round/R002` 按 B1–B7 复核。用 `npm run tauri dev` 启动后，从控制台生成 Antigravity 模拟任务，核对主宠切帧及首开手感。再把桌宠沿排列方向拖过相邻中心线完成换位，拖离窄带复验四边吸附。复核完成后安排 R003。

### Gemini 中期复核补充定位（针对 B1 长帧、待机切思考掉帧与微卡感）

1. **为什么「初始待机 → 思考状态（`idle → work`）」会明显掉帧闪烁（非正常效果，必须修）**：
   - `src-tauri/src/state/mod.rs` 中空闲主宠 `Pet.id` 为 `idle-{agent_id}`，而第 1 个任务进入后 `Pet.id` 变为 `entry.task.task_id`（如 `mock-antigravity-1`）；
   - 这导致 `src/main.ts` 的 `applySnapshot()` 直接**卸载旧主宠 DOM、丢弃已解码的 5 帧图层、重建新 DOM 并重播 `entering` 进场动画、再次异步 `decodePetFrames()`**！
   - **修复方案**：每个 Agent 的第 1 号主槽位使用稳定视图标识（例如槽位 ID 与 `taskId` 解耦，或主宠复用 `slot-{agent_id}-0`、`idle ↔ 第 1 个任务` 原地切换不卸载节点、不触发 `entering` 进场动画；仅第 2 个及以上并发分身触发 `entering`），且前端按皮肤 URL 集合复用解码缓存（同皮无需重复解码）。
2. **为什么首次打开信息框出现 200ms+ 长帧（B1 阻塞项）**：
   - 应用启动时透明叠层内仅有 WebP 图片，**没有任何可见中文/等宽/符号文本**；首次点击打开信息框/发射粒子时才触发 Linux WebKitGTK 的 Fontconfig/Pango 中文字体查找与字形图集冷加载；
   - **修复方案**：在 `overlay` 启动后立刻挂载一个屏外不可见预热节点（如 `position: fixed; left: -9999px; opacity: 0.001; pointer-events: none`），包含代表性中文、等宽数字与粒子符号（使用与 `.info-card` / `.think-timer` / `.particle` 相同的字体族与字重），渲染两帧 `rAF` 后移除，并在本机 GNOME X11 复测首次点击长帧是否消除。
3. **消除多段停顿感与 1.6x 亚像素抖动**：
   - Gemini 已同步更新 [design/tokens.css](design/tokens.css) 与 [design/ui-spec.md](design/ui-spec.md)：将 `mp-breathe`（`4.4s`）、`mp-work-bob`（`1.8s`，底边贴合纯原地轻柔压缩 `scale(1.016, 0.984)`，不跳离底边）、`mp-wait-hop`（`3.2s`）、`mp-grin-cheer`（`0.75s`）全部改为**纯两段连续曲线**（去掉 `0% → 40% → 72% → 100%` 每段停顿再起步的卡顿感与 `-0.8px` 亚像素跳格）；
   - 请同步将 `src/main.ts` 中的 `reboundFrames` 改为纯两段（`pressTransform → translate3d(0, 0, 0) scale(1, 1)`，配合单次弹簧 `cubic-bezier(0.22, 1.35, 0.36, 1)`、`400ms`），避免弹簧缓动叠加四段手写关键帧造成的双重回弹抖动；并在 `src/overlay.css` 对齐新时长（`idle 4.4s`、`work 1.8s`），同时在 `entering` 动画结束后移除 `.entering` 类。
