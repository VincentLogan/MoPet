# MoPet 总进度

## 当前已实现功能

- Tauri v2 Linux X11 桌宠。透明置顶、输入区穿透、四边吸附、单宠换位。跨 Agent 顺序持久化，并与控制台同步。
- 本地三层皮肤扫描（随包内置资源 → 开发期 `../assets` → 用户配置目录 `~/.config/mopet/skins/`，后者覆盖前者）、导入及预解码。高 DPI 画布绘制待机、思考、待确认和摸头动效。主宠原地切帧，信息卡和彩蛋气泡保留首开预热。在静止或隐藏时暂停立绘刷新。
- Antigravity、Codex、Claude Code 和 DeepSeek Harness 的本地只读日志适配，包含 Antigravity CLI（`agy`）和 Codex 终端会话。显示顶层会话的思考、待确认、完成、计时和可用的上下文占比。DeepSeek Harness 支持明文 JSONL 和拼接的校验 Zstd 帧。分身可独立换位，已关闭的完成任务在同一轮内保持退场。
- 完成时庆祝 2.4 秒，随后恢复待机立绘。未读任务保留完成卡片、定格耗时和绿光晕。通过完成卡成功切窗 3 秒后收起仍在显示的提醒并让分身退场，原有浮层停留设置照常生效。
- Linux X11 的待机卡和任务卡可聚焦桌面客户端。无窗口时按配置命令或系统入口启动。Antigravity、Codex、Claude Code 和 DeepSeek Harness 的 CLI 任务按日志文件或工作区绑定进程，再定位终端与 tmux / kitty 窗格。控制台实时显示四家适配状态、活跃会话数和回环 HTTP 地址，支持本地上报、移除和模拟任务。Claude 和 DeepSeek 桌宠可按需开启。
- Linux 正式桌面 `.deb` 安装包（含从 `assets/icon/5.png` 生成的多尺寸图标、`.desktop` 应用菜单入口及 8 套随包内置正式皮肤）、按 `data_dir` 隔离的单实例防多开（重复启动唤起并前置总控制台）与「外观与停靠」XDG 开机自启开关（`$XDG_CONFIG_HOME/autostart/mopet.desktop`）。

## 最近一轮更新

**R006 · Linux 桌面软件封装 · 2026-12-07**

- 新增三层皮肤扫描（`resource_dir()/skins` → 开发 `../assets` → `data_dir/skins/`）与 `scripts/stage-skins.mjs` 构建暂存脚本（仅打包已定稿白名单帧，排除 `rainbow/`、`test/` 与隐藏目录）；更新多尺寸星幕风格图标并配置 `tauri.conf.json` 与 `package.json` 打包脚本，产出 `src-tauri/target/release/bundle/deb/MoPet_0.1.0_amd64.deb`（5.42 MiB）。
- 新增按 `data_dir` 隔离的 Unix domain socket 单实例守护（自动恢复残留死 socket、重复启动唤出并前置总控制台）与 Linux XDG 开机自启开关（兼容 `$APPIMAGE` 与 Desktop Entry `Exec=` 转义）。
- 安装与升级：`sudo apt install ./src-tauri/target/release/bundle/deb/MoPet_0.1.0_amd64.deb`；卸载：`sudo apt remove mo-pet`；用户自定义皮肤覆盖目录：`~/.config/mopet/skins/<agent>/<skin_id>/`。
- 前端构建（322ms）、前端 13 项单测、`cargo check --locked`（含空暂存目录校验）、`cargo test --locked`（32/32 通过）、`cargo clippy --locked --all-targets -- -D warnings` 及 GNOME X11 release 解包端到端验证通过。起点为 `24d52a7`（`round/R005`），交付标记为 `round/R006`。[逐项复核记录](HANDOFF.md#codex-执行与验证)
