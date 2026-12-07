# MoPet

<img src="src-tauri/icons/128x128.png" width="96" height="96" alt="MoPet 图标">

MoPet 是一款 Linux 桌宠。它把 AI 编程助手的思考、待确认和任务完成状态显示在屏幕边缘。做自己的事时可以随时看一眼，要接手时可以从桌宠卡片切回对应的应用或终端。

- 支持 Antigravity 桌面端和 CLI、Codex 桌面端和 CLI、Claude Code、DeepSeek Harness。
- 支持屏幕四边停靠、拖拽换位、多会话分身、开机自启和自定义皮肤。
- 任务完成后提示显示 8 秒，随后收起并释放桌宠位置。点击正文也可立即收起，并尝试回到对应会话。

## 安装

当前安装包适用于 **Ubuntu 24.04 的 64 位 Intel / AMD 机器**，桌宠停靠和窗口跳转在 **X11** 会话下验证。用 `echo "$XDG_SESSION_TYPE"` 确认当前会话类型。Ubuntu 登录界面可从齿轮菜单选择「Ubuntu on Xorg」。

1. 下载内置八套立绘的 [MoPet v0.1.0 测试包](https://github.com/VincentLogan/MoPet/releases/download/v0.1.0/MoPet_0.1.0_amd64_with_skins.deb)。
2. 在下载目录打开终端，运行以下命令。

   ```bash
   sudo apt install ./MoPet_0.1.0_amd64_with_skins.deb
   ```

3. 从系统应用菜单打开 **MoPet**，也可以在终端运行 `mopet`。

覆盖同版本时，先从托盘菜单退出 MoPet，再运行 `sudo apt install --reinstall ./MoPet_0.1.0_amd64_with_skins.deb`。卸载可运行 `sudo apt remove mo-pet`。设置和自行导入的皮肤默认存放于 `~/.config/mopet/`。

[发布页](https://github.com/VincentLogan/MoPet/releases/tag/v0.1.0)也提供使用内置颜文字的轻量包 `MoPet_0.1.0_amd64.deb`。

## 开始使用

1. 右键桌宠，或从托盘菜单打开「总控制台」。默认开启 Antigravity 和 Codex，可按需开启 Claude Code 和 DeepSeek Harness。
2. 照常使用对应的编程助手。左键桌宠可以查看任务、切换台词或收起气泡。点击任务卡片或台词气泡正文，都可尝试定位对应会话。
3. 任务状态没有更新时，到「终端与适配」查看会话是否被识别。CLI 会话需要能读取本机的客户端日志，切窗还需要 MoPet 能定位该终端。

Codex 桌面会话会优先使用其官方链接打开具体对话。其他桌面客户端通过窗口定位返回应用。终端会话通过进程和窗口线索定位，遇到多个无法区分的窗口时会提示补充标题关键字。[Codex 官方命令说明](https://learn.chatgpt.com/docs/reference/commands)

测试包内置八套立绘，可在「总控制台」按角色切换。

- **Antigravity**：异瞳星语、星语女仆、星夜睡衣、星海泳装、冬日星语。
- **Codex**：紫晶小龙。
- **Claude Code**：暖陶太阳花。
- **DeepSeek Harness**：深海鲸鱼。

要换成自己的立绘，在对应角色下点「导入皮肤」，选择一个含 `idle.webp` 的目录。可再放入 `work.webp`（或 `eat.webp`）、`wait.webp`、`xd.webp` 和 `grin.webp`。缺少的状态帧会使用待机图。请使用你有权使用的素材。

MoPet 从本机日志读取任务状态。所支持的客户端由用户自行安装，MoPet 不需要单独登录，也不向外部服务器发送会话内容。

## 从源码运行

需要 Git、Node.js 22.12 或更新版本、Rust stable 和 [Tauri 的 Linux 系统依赖](https://v2.tauri.app/start/prerequisites/#linux)。在 Ubuntu 上还推荐安装 `wmctrl`、`x11-utils` 和 `xdotool`，供 X11 窗口定位使用。

```bash
git clone https://github.com/VincentLogan/MoPet.git
cd MoPet
npm ci
npm run tauri dev
```

运行 `npm run package:deb` 可以构建安装包，产物位于 `src-tauri/target/release/bundle/deb/`。本地美术目录 `assets/` 属于可选资源，源码在没有该目录时也能运行和打包。

## 致谢与许可

MoPet 的桌宠状态切换、摸头回弹和完成庆祝动效参考了 **Antigravity Observer（反重力观察窗）** 的 Gemini 猫娘桌宠。感谢作者 `yunjuanyunshu114-byte` 和项目贡献者。[Antigravity Observer](https://github.com/yunjuanyunshu114-byte/antigravity-observer)

MoPet 源码采用 [MIT 许可证](LICENSE)，上游版权及许可证见 [第三方声明](THIRD_PARTY_NOTICES.md)。测试包内置立绘随 MoPet 提供，供本次测试使用。自行导入的皮肤按各自来源的许可使用。
