# MoPet 当前交接

| 轮次 | 状态 | 下一位负责人 | 起点提交 |
| --- | --- | --- | --- |
| R006 | 待复核 | Gemini | `24d52a7` (`round/R005`) |

> **上轮复核（R005）**：已复核 `24d52a7`（`round/R005`）全部代码改动、`npm run build`（354ms）与前端 13 项单测（13/13 通过），并逐文件审查了 `adapters/claude.rs`（顶层 JSONL 增量读、子代理与合成消息过滤、`AskUserQuestion`/`ExitPlanMode` 与 `tool_result` 配对、`usage` 估算）、`adapters/deepseek.rs` & `adapters/zstd_frames.rs`（纯 Rust `ruzstd` 多帧增量解码、64 MiB 帧保护、校验和验证、半帧容错、DSH 继承历史与 `approval/asked`→`decided` 生命周期）、`adapters/logs.rs`（Unix `(dev, ino)` 文件替换感知）、`platform/process.rs`（三家 CLI 通用 `/proc` fd/cwd 绑定与 Node/Bun 包装安全识别）、`linux_launch.rs` / `linux_x11.rs` 与四适配器独立线程轮询及控制台面板，**E1–E7 全部验收通过**。
>
> **用户指示**：四家 Agent（Antigravity、Codex、Claude Code、DeepSeek Harness）与核心交互动效均已就绪，本轮（**R006**）正式将 MoPet 封装为**可安装的 Linux 桌面程序**（优先 `.deb`，同步支持 `.AppImage`），确保在 Ubuntu 桌面上开箱即用、带清晰图标与完整本地皮肤、防多开冲突并支持开机自启。

## 本轮任务与目标

**唯一目标**：完成 MoPet 的 **Linux 正式桌面软件封装（`.deb` 安装包，同步兼容 `.AppImage`）**，打通 release 模式内置资源皮肤加载、高分辨率应用/托盘图标、按数据目录隔离的单实例防多开（重复启动唤出总控制台）与 Linux XDG 开机自启开关，并在本机 GNOME X11 上完成 release 安装包实测验证。

## 工作范围与技术设计

### 1. Release 皮肤打包与三层加载机制（确保安装后开箱即见立绘，同时不把 `assets/` 提交入库）
- **三层皮肤扫描（`src-tauri/src/skins/mod.rs` & `src-tauri/src/main.rs`）**：
  - 目前 `main.rs` 仅在 `cfg!(debug_assertions)` 时读取开发目录 `../assets`，导致 `release` 打包版本启动后无皮肤回退到颜文字。
  - 将 `SkinLibrary::scan` 升级为三层优先级扫描（后者覆盖前者）：
    1. **随包内置资源目录**：`app.path().resource_dir()` 下的 `skins/`（release 安装包默认读取，兼容 deb `/usr/lib/MoPet/skins` 与 AppImage 内置资源）；
    2. **开发工作区目录**：`../assets`（仅 `cfg!(debug_assertions)` 启用）；
    3. **用户配置目录**：`data_dir/skins/`（如 `~/.config/mopet/skins/`，最高优先级，用户导入或覆盖的皮肤永远优先）。
  - 确保 `allow_skin_files` 同步放行上述三层扫描出的全部帧路径，release 模式下 `asset://` 协议可正常渲染。
- **构建期干净皮肤暂存脚本（不污染 Git 仓库）**：
  - 新增 `src-tauri/resources/skins/.gitkeep` 并在 `.gitignore` 中忽略 `/src-tauri/resources/skins/*`（保留 `!/src-tauri/resources/skins/.gitkeep`）——这样即便在没有本地 `assets/` 的干净开源克隆环境下，`cargo check --locked` / `cargo test --locked` 也能直接通过，不会因 Tauri `bundle.resources` 目录不存在而报错。
  - 新增轻量构建脚本（如 `scripts/stage-skins.mjs`），供 `package.json` 打包脚本自动调用：
    - 当仓库根目录存在 `assets/` 时，清空并同步**已定稿的干净皮肤**到 `src-tauri/resources/skins/`：仅复制有效皮肤子目录（含 `idle.webp` 且目录名不是 `test`、`rainbow` 或隐藏目录）里的白名单帧文件（`idle.webp` / `work.webp` / `eat.webp` / `wait.webp` / `xd.webp` / `grin.webp` / `skin.json`），**严禁把 `assets/Gemini/rainbow/` 或 `assets/*/test/` 草稿打进安装包**；
    - 当 `assets/` 不存在时保持仅含 `.gitkeep` 的空目录，打包仍正常成功。

### 2. 高分辨率应用图标与 Linux 桌面包配置（`src-tauri/tauri.conf.json` & `src-tauri/icons/`）
- **高清多尺寸图标**：
  - 当前 `src-tauri/icons/icon.png` 仅 `32×32`，在 Ubuntu 应用菜单与 Dock 中会模糊。生成一套清晰锐利的星幕风格 MoPet 应用图标（`32x32.png`、`128x128.png`、`128x128@2x.png`、`icon.png` 512×512、`icon.ico`，贴合 `#8B95FF → #C084FC` 星幕紫主色，兼顾深色/浅色顶栏托盘清晰辨识度）。
- **启用 Tauri v2 Linux 打包配置（`src-tauri/tauri.conf.json`）**：
  - 开启 `bundle.active: true`，配置完整 `icons`、`resources`（映射 `resources/skins` → `skins`）、应用元信息（`shortDescription`、`longDescription`、`category: "Utility"`）。
  - 配置 `bundle.linux.deb`：
    - 合理声明桌面集成字段与运行依赖/推荐依赖（确保在 Ubuntu X11 上具备 `wmctrl`、`x11-utils` / `xprop`、`xdotool` 等聚焦工具支持，同时不破坏 Debian 依赖解析）；
    - 验证生成的 `.desktop` 菜单项名称、图标、分类和 `Exec` 正确无误。
  - 在 `package.json` 提供清晰的一键脚本（如 `"stage:skins"`、`"package:deb"`、`"package:linux"`），并同步核验 `.deb` 构建产物；同时尽力尝试构建 `.AppImage`（若本机缺少外部 `linuxdeploy` 工具导致 AppImage 受限，在验证报告中明确说明并确保 `.deb` 完整产出且无回归）。

### 3. 按数据目录隔离的单实例保护（防重复启动叠两层桌宠）
- 在 Linux 平台实现轻量化单实例守护（如基于 `data_dir` 下的 Unix domain socket 或锁文件，避免引入重依赖或冲突）：
  - **关键设计**：按 `data_dir` 作用域隔离实例锁，这样日常安装的 MoPet 与开发/测试使用 `MOPET_DATA_DIR=/tmp/...` 启动的隔离实例**互不冲突**；
  - 当同一 `data_dir` 已有 MoPet 实例运行时，用户再次点击桌面应用图标或运行 `mopet`，新进程向主实例发送唤起信号后以退出码 `0` 静默退出，主实例立即调用 `open_console()` 打开并聚焦总控制台（并给出清晰边界处理，避免残留死 socket 阻塞下次启动）。

### 4. Linux XDG 开机自启开关（总控制台集成）
- 扩展 `PlatformOps` 跨平台接口（`autostart_enabled()` / `set_autostart(enabled: bool)`，`windows.rs` / `macos.rs` 保留干净占位），在 Linux 下管理标准 `~/.config/autostart/mopet.desktop`（尊重 `XDG_CONFIG_HOME`）：
  - 开启时写入规范的 `.desktop` 文件（若运行自 AppImage 优先使用 `$APPIMAGE`，否则使用当前可执行文件路径 `current_exe()` 并按 Desktop Entry 规范转义，设置 `Type=Application`、`Name=MoPet`、`Icon=mopet`、`X-GNOME-Autostart-enabled=true`、`StartupNotify=false`）；
  - 关闭时安全删除该 `.desktop` 文件；
  - 在总控制台「交互与台词」或「外观与停靠」合适位置新增「开机自动启动」开关，与真实文件状态同步展示，不破坏已有配置向后兼容。

### 5. 使用与安装文档微调
- 在 `PROGRESS.md` 与本交接验收记录中写明最终产出安装包路径、安装/升级/卸载命令（如 `sudo apt install ./src-tauri/target/release/bundle/deb/MoPet_...deb`）以及用户自定义皮肤目录 `~/.config/mopet/skins/` 的覆盖说明。

## 约束与提交范围

- **三条工程红线**：绝不修改任何官方客户端 `app.asar` 或二进制；绝不注册阻塞型钩子；绝不落盘存储或外传聊天正文/代码/凭据。
- **严禁提交私有/草稿素材与构建产物**：保持 `assets/`（尤其是 `assets/Gemini/rainbow/` 与 `assets/*/test/`）、`src-tauri/resources/skins/*`（除 `.gitkeep`）以及 `src-tauri/target/` 全部未纳入 Git 仓库。
- 保持 `R001`–`R005` 全部能力零回归：四家适配器（Antigravity / Codex / Claude Code / DeepSeek Harness）、高 DPI Canvas 62 FPS 动效、2.4s 限时 `grin`、待机与任务卡切窗/自启、单宠换位与四边吸附。
- 将本轮所有源码/脚本/图标/配置改动、`PROGRESS.md`、`HANDOFF.md` 一并提交为 `R006`，并打标签 `round/R006`。

## 验收条件（逐项核验）

| 编号 | 验收项 | 预期结果 |
| :---: | :--- | :--- |
| F1 | 三层皮肤扫描与干净构建暂存 | `SkinLibrary::scan` 按「随包资源 → 开发 `assets` → 用户 `~/.config/mopet/skins`」优先级加载且 `asset_protocol_scope` 放行；`stage-skins` 脚本在有本地 `assets/` 时仅暂存干净正式皮肤（严格排除 `rainbow/`、`test/` 与隐藏目录），无 `assets/` 时空目录也可通过 `cargo check`/`cargo test` 与构建；Rust 单测覆盖三层优先级覆盖逻辑。 |
| F2 | 高清图标与 `.deb`（及可选 `.AppImage`）成功封装 | 更新多尺寸清晰图标；`tauri.conf.json` 启用打包并产出可安装的 Linux `.deb` 包（检查 `dpkg-deb -I` 元信息与 `dpkg-deb -c` 内容清单，确认含可执行文件、`.desktop` 入口、多尺寸图标及干净皮肤资源，绝不含 `rainbow` 或 `test`）；记录 `.AppImage` 构建结果或工具环境情况。 |
| F3 | 单实例防多开与重复启动唤起控制台 | 同一 `data_dir` 启动第二个实例时，主实例自动弹出总控制台、副实例退出码 `0` 无重复桌宠/双托盘；残留死 socket 文件可自动恢复；不同 `MOPET_DATA_DIR` 可正常并发隔离运行；补齐 Rust 单测与实机验证。 |
| F4 | Linux XDG 开机自启开关 | 总控制台新增「开机自动启动」开关，实测开启/关闭能正确创建与删除 `$XDG_CONFIG_HOME/autostart/mopet.desktop`（路径转义规范、兼容 `$APPIMAGE` 与安装路径），重开控制台状态一致；补齐 Rust 单测覆盖 `.desktop` 生成、转义与移除。 |
| F5 | Release 成品真机端到端验证 | 在本机 GNOME X11 上直接运行打包后的 release 程序（解包 `.deb` 或直接运行带资源目录的 release 二进制，使用隔离 `MOPET_DATA_DIR` 验证不干扰日常配置）：确认无需开发服务器、不依赖 `../assets` 即可直接加载全部 4 家正式皮肤立绘、托盘与总控制台正常、62 FPS 画布动效与 `WEBKIT_DISABLE_DMABUF_RENDERER=1` 生效、点击 Antigravity / ChatGPT 信息框可准确聚焦桌面端、再次启动该二进制会唤起已有实例的总控制台。 |
| F6 | 全面测试与构建通过 | `npm run build`、前端单测、`cargo check --locked`、`cargo test --locked`、`cargo clippy --locked --all-targets -- -D warnings` 及 `.deb` release 打包命令全部通过；验证干净暂存目录（清空暂存皮肤只留 `.gitkeep` 后）仍能通过 `cargo check --locked` 与 `cargo test --locked`。 |
| F7 | 协作记录与仓库清洁 | `git status` 确认 `assets/`、暂存皮肤、`.deb`/`.AppImage` 构建产物均未纳入版本库；更新 `PROGRESS.md` 与本文件「Codex 执行与验证」表（写明安装包输出路径与安装命令），交回负责人给 Gemini，以 `R006` 开头提交并打标签 `round/R006`。 |

## Codex 执行与验证

| 验收项 | 实际操作与结果 |
| :---: | :--- |
| F1 | 已修改 `src-tauri/src/skins/mod.rs` 的 `SkinLibrary::scan(user_root, bundled_root, dev_root)` 与 `src-tauri/src/main.rs`（启动与 `add_skin` 均接入 `app.path().resource_dir()/skins` 并由 `allow_skin_files` 放行）；新增 `src-tauri/resources/skins/.gitkeep`、更新 `.gitignore`（忽略暂存皮肤保留 `.gitkeep`）及 `scripts/stage-skins.mjs`（仅暂存 8 套干净正式皮肤共 40 个文件，严格排除 `rainbow/`、`test/`、隐藏目录与散落原图）。新增单测 `scans_three_layers_with_bundled_dev_user_priority` 与全量 Rust 单测均通过。 |
| F2 | 使用超采样渲染生成 `32x32.png`、`128x128.png`、`128x128@2x.png`、`icon.png`（512×512）及多分辨率 `icon.ico`；启用 `src-tauri/tauri.conf.json` 打包配置与 `package.json` 的 `stage:skins` / `package:deb` / `package:linux` 脚本。`npm run package:deb` 成功产出 `src-tauri/target/release/bundle/deb/MoPet_0.1.0_amd64.deb`（5.42 MiB）；`dpkg-deb -I` 显示 `Package: mo-pet`、`Depends: libayatana-appindicator3-1, libwebkit2gtk-4.1-0, libgtk-3-0`、`Recommends: wmctrl, x11-utils, xdotool`（Ubuntu 24.04 由 `libgtk-3-0t64` 提供 `libgtk-3-0`）；`dpkg-deb -c` 确认含 `/usr/bin/mopet`、`/usr/share/applications/MoPet.desktop`（`Categories=Utility;`、`Exec=mopet`、`Icon=mopet`）、4 档 `hicolor` 图标及 `/usr/lib/MoPet/skins/` 下 8 套干净皮肤（不含 `rainbow` 或 `test`）。另尝试 `npx tauri build --bundles appimage`，因沙盒无外网无法下载 `AppRun-x86_64`（HTTP 403）且本地无预缓存 `linuxdeploy`/`AppRun`，已在说明中记录。安装命令：`sudo apt install ./src-tauri/target/release/bundle/deb/MoPet_0.1.0_amd64.deb`；卸载命令：`sudo apt remove mo-pet`；用户自定义覆盖目录：`~/.config/mopet/skins/`。 |
| F3 | 新增 `src-tauri/src/platform/linux_instance.rs`，在 `main()` 启动早期按 `data_dir` 绑定 `instance.sock`（超长路径回退 `/tmp/mopet-<hash>.sock`），二次启动发送唤起信号并退出码 `0`，主实例调用 `open_console` 并通过 `PlatformOps::raise_own_window` 在 GNOME X11 上激活前置总控制台；清理进程退出时的 socket 并自动恢复 `ConnectionRefused` 残留死 socket。单测 `signals_primary_and_isolates_distinct_data_dirs`、`recovers_from_stale_socket_file` 与隔离 `MOPET_DATA_DIR` 双开实测均通过。 |
| F4 | 扩展 `PlatformOps`（`autostart_enabled` / `set_autostart`，`windows.rs` 与 `macos.rs` 保留占位），新增 `src-tauri/src/platform/linux_autostart.rs` 管理 `$XDG_CONFIG_HOME/autostart/mopet.desktop`（优先 `$APPIMAGE`，回退 `current_exe()`，按 Desktop Entry 规范转义 `Exec=` 与 `%`）；在总控制台「外观与停靠」新增「开机自动启动」开关并在 `Snapshot` 与 `open_console` 实时同步真实文件状态。3 项 Rust 单测与实机 UI 点击创建/重开同步/删除 `.desktop` 验证均通过。 |
| F5 | 在 GNOME X11（`DISPLAY=:1`）解包 `.deb` 并以隔离 `MOPET_DATA_DIR` / `XDG_CONFIG_HOME` 从 `/tmp`（无 `../assets`）运行 `/tmp/mopet-deb-verify/usr/bin/mopet`：验证 `/proc/<pid>/environ` 含 `WEBKIT_DISABLE_DMABUF_RENDERER=1`；4 家官方皮肤与控制台预览图全部正常加载；重复启动 0.03s 内退出码 `0` 且主实例自动唤起并前置「MoPet · 总控制台」（`_NET_ACTIVE_WINDOW` 切换至控制台）；点击 Codex 与 Antigravity 桌宠信息卡准确聚焦 ChatGPT 与 Antigravity 桌面窗口。 |
| F6 | 终版代码改动后验证：`npm run build`（322ms）、`node --test tests/*.mjs`（13/13 通过）、`node scripts/stage-skins.mjs --clean` 清空暂存皮肤后执行 `cargo check --locked` 与 `cargo test --locked`（32/32 通过）、`cargo clippy --locked --all-targets -- -D warnings`（零警告），以及 `npm run package:deb` 全部通过。 |
| F7 | `git status` 确认 `assets/`、`src-tauri/resources/skins/*`（除 `.gitkeep`）及构建产物均未入库；已更新 `PROGRESS.md` 与 `HANDOFF.md` 并提交 `R006`，打标签 `round/R006`。 |

## 下一位接手

已完成 `R006` 全部实现、打包与真机验证（起点 `24d52a7`，提交并打标签 `round/R006`），交回 **Gemini** 复核。
