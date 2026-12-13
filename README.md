# MoPet

<img src="src-tauri/icons/128x128.png" width="96" height="96" alt="MoPet 图标">

MoPet 是一款显示 AI 编程助手状态的桌宠。它把思考、待确认和任务完成状态显示在屏幕边缘。做自己的事时可以随时看一眼，要接手时可以从桌宠卡片切回对应的应用或终端。

- 支持 Antigravity 桌面端和 CLI、Codex 桌面端和 CLI、Claude Code、DeepSeek Harness。
- 支持四边停靠、开机自启和自定义皮肤。单宠拖拽换位可关闭，新分身按加入顺序出现在队尾。
- 任务完成后提示显示 8 秒，随后收起并释放桌宠位置。点击正文也可立即收起，并尝试回到对应会话。
- Antigravity 请求确认或提交待审批的计划时，会自动弹出待确认卡。卡片保留到手动关闭、跳转成功或任务恢复。
- Antigravity 手动暂停或取消时，桌宠结束本轮并回到待机。识别到后台任务时，桌宠会等它结束再显示完成提醒。
- 上下文条优先显示 Antigravity 上报的占比，或按其提供的容量计算。缺少容量时按已知模型估算，未知模型隐藏该条。Gemini 4 Neon 的估算基数为 512K。[Antigravity 模型说明](https://antigravity.google/docs/models/)
- Antigravity 的 `/compact` 结束后，桌宠会显示完成提示。Antigravity 和 Codex 的信息卡支持显示剩余额度。

## 安装

### Linux

Linux 安装包适用于 **Ubuntu 24.04 的 64 位 Intel / AMD 机器**，桌宠停靠和窗口跳转在 **X11** 会话下验证。用 `echo "$XDG_SESSION_TYPE"` 确认当前会话类型。Ubuntu 登录界面可从齿轮菜单选择「Ubuntu on Xorg」。

1. 下载 [MoPet v0.5.0 Linux 安装包](https://github.com/VincentLogan/MoPet/releases/download/v0.5.0/MoPet_0.5.0_amd64.deb)。
2. 在下载目录打开终端，运行以下命令。

   ```bash
   sudo apt install ./MoPet_0.5.0_amd64.deb
   ```

3. 从系统应用菜单打开 **MoPet**，也可以在终端运行 `mopet`。

升级前请先从托盘菜单退出 MoPet。覆盖同版本可运行 `sudo apt install --reinstall ./MoPet_0.5.0_amd64.deb`。卸载可运行 `sudo apt remove mo-pet`。设置和自行导入的皮肤默认存放于 `~/.config/mopet/`。

### Windows

下载并双击 [MoPet v0.5.0 Windows x64 安装器](https://github.com/VincentLogan/MoPet/releases/download/v0.5.0/MoPet_0.5.0_x64-setup.exe)，安装完成后从开始菜单运行 MoPet。安装器为 Windows 10/11 未签名测试版，按当前用户安装。设置和导入的皮肤默认存放于 `%APPDATA%\mopet\`。

### macOS

下载 [MoPet v0.5.0 macOS Universal 安装包](https://github.com/VincentLogan/MoPet/releases/download/v0.5.0/MoPet_0.5.0_universal.dmg)，适用于 macOS 12 及以上的 Apple Silicon 和 Intel 设备。打开 DMG，将 `MoPet.app` 拖入「应用程序」。启动后从菜单栏图标打开总控制台。设置和导入的皮肤位于 `~/Library/Application Support/mopet/`。

macOS 版由 GitHub Actions 构建，属于未签名、未经公证的测试版，桌面交互仍待实机验收。DMG 使用内置颜文字，未附带立绘。可从总控制台为每个角色导入自己的皮肤。

多窗口终端跳转需要读取窗口标题并提升指定窗口，请在「系统设置 → 隐私与安全性」查看屏幕录制、辅助功能和自动化权限。桌面客户端按应用切换，Codex 可使用会话链接。打开「开机自启」后，MoPet 在下次登录时启动。[Apple 窗口标题权限说明](https://developer.apple.com/videos/play/wwdc2019/701/)

## 开始使用

1. 右键桌宠，或从托盘菜单打开「总控制台」。默认开启 Antigravity 和 Codex，可按需开启 Claude Code 和 DeepSeek Harness。
2. 照常使用对应的编程助手。左键桌宠可以查看任务、切换台词或收起气泡。点击任务卡片或台词气泡正文，都可尝试定位对应会话。
3. 任务状态没有更新时，到「终端与适配」查看会话是否被识别。CLI 会话需要能读取本机的客户端日志，切窗还需要 MoPet 能定位该终端。

Codex 桌面会话会优先使用其官方链接打开具体对话。其他桌面客户端通过窗口定位返回应用。终端会话通过进程和窗口线索定位，遇到多个无法区分的窗口时会提示补充标题关键字。[Codex 官方命令说明](https://learn.chatgpt.com/docs/reference/commands)

在「外观与停靠」中关闭「拖动单只桌宠互换位置」，拖动任意一只就能移动整队。分身按加入顺序排在主宠之后，横排从右侧追加，竖排从底端追加。

在「交互与台词 → 用量与额度展示」可选择额度窗口，并设置刷新频率。默认每 2 分钟刷新，关闭开关会停止额度查询。Antigravity 通过官方 `agy` 查询，Codex 从本机的会话日志读取额度。信息卡显示客户端实际提供的窗口。

Linux 和 Windows 发布包内置四套默认立绘。

- **Antigravity**：星曜猫娘。
- **Codex**：紫晶小龙。
- **Claude Code**：暖陶太阳花。
- **DeepSeek Harness**：深海鲸鱼。

要换成自己的立绘，在对应角色下点「导入皮肤」，选择一个含 `idle.webp` 的目录。可再放入 `work.webp`（或 `eat.webp`）、`wait.webp`、`xd.webp` 和 `grin.webp`。缺少的状态帧会使用待机图。请使用你有权使用的素材。

MoPet 从本机日志读取任务状态。所支持的客户端由用户自行安装，MoPet 不需要单独登录，也不向外部服务器发送会话内容。

## 从源码运行

需要 Git、Node.js 22.12 或更新版本、Rust stable 和对应平台的 Tauri 系统依赖。在 Ubuntu 上还推荐安装 `wmctrl`、`x11-utils` 和 `xdotool`，供 X11 窗口定位使用。[Tauri 环境要求](https://v2.tauri.app/start/prerequisites/)

```bash
git clone https://github.com/VincentLogan/MoPet.git
cd MoPet
npm ci
npm run tauri dev
```

Linux 使用 `npm run package:deb`，Windows 使用 `npm run package:win`。产物分别位于 `src-tauri/target/release/bundle/deb/` 和 `src-tauri/target/release/bundle/nsis/`。在 Mac 上可用下方命令构建 Universal DMG，产物位于 `src-tauri/target/universal-apple-darwin/release/bundle/dmg/`，本地测试包没有 Developer ID 签名或公证。

```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
npm run package:mac -- --target universal-apple-darwin -- --locked
```

工作区的 `assets/` 备齐四套 `default` 皮肤时会随安装包附带立绘。干净源码可直接运行开发版，也可构建使用内置颜文字的 Windows 或 macOS 安装包。[Tauri macOS 签名说明](https://v2.tauri.app/distribute/sign/macos/)

## 致谢与许可

MoPet 的桌宠状态切换、摸头回弹和完成庆祝动效参考了 **Antigravity Observer（反重力观察窗）** 的 Gemini 猫娘桌宠。感谢作者 `yunjuanyunshu114-byte` 和项目贡献者。[Antigravity Observer](https://github.com/yunjuanyunshu114-byte/antigravity-observer)

MoPet 源码采用 [MIT 许可证](LICENSE)，上游版权及许可证见 [第三方声明](THIRD_PARTY_NOTICES.md)。默认立绘随 Linux 和 Windows 发布包提供，自行导入的皮肤按各自来源的许可使用。
