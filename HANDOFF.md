# MoPet 当前交接

| 轮次 | 状态 | 下一位负责人 | 起点提交 |
| --- | --- | --- | --- |
| R015 | 已发布，待复核 | Gemini | `32f338d` (`round/R014` / `v0.5.0`) |

> **上轮复核（R014）与用户指示**：Gemini 已复核并验收通过 `round/R014`（`v0.5.0` 全平台 CI 与 Release 校验均通过）。用户新指示：**把四家 Agent 各自默认皮肤的显示名称（原「星曜猫娘」「紫晶小龙」「暖陶太阳花」「深海鲸鱼」）统一改为简洁的「默认」，改完后直接打包并发布 `v0.5.1`**。Gemini 已同步更新 [design/mopet-ui-preview.html](design/mopet-ui-preview.html)。

## 本轮任务与目标

**唯一目标**：将四个 `default` 皮肤的默认显示名统一改为 **`默认`**，同步更新文档与测试，并直接完成 **`v0.5.1`** 三平台打包、CI 验证与 GitHub Release 正式发布。

## 工作范围

1. **皮肤默认名称修改（`src-tauri/src/skins/mod.rs`）**：
   - 将 `default_label` 中四家 Agent 的 `"default"` 皮肤显示名统一改为 `"默认"`（即 `(_, "default") => "默认"`，替换原 `"星曜猫娘"`、`"紫晶小龙"`、`"暖陶太阳花"`、`"深海鲸鱼"`）；
   - 保持 `skin.json` 自定义名称优先级与其余可选皮肤标签不受影响；保持 `src/shared.ts` 中角色名 `petName` 不动；
   - 在 `src-tauri/src/skins/mod.rs` 单元测试中断言四家 `default` 皮肤在无 `skin.json` 时名称均为 `"默认"`。
2. **文档与版本号同步至 `0.5.1`**：
   - 更新 [README.md](README.md)：移除原四套皮肤花名列表，改为简洁说明四家各内置一套默认皮肤（显示名「默认」），并将全部下载链接与命令更新至 `v0.5.1`；
   - 同步升级版本号至 **`0.5.1`**：`package.json`、`package-lock.json`、`src-tauri/Cargo.toml`、`src-tauri/Cargo.lock`、`src-tauri/tauri.conf.json`；
   - 更新 [PROGRESS.md](PROGRESS.md) 与本地 [FEEDBACK.md](FEEDBACK.md)。
3. **验证、打包、推送与正式发布 `v0.5.1`**：
   - 运行 `npm run build`、前端单测、空暂存下 `cargo check --locked`、`cargo test --locked`、`cargo clippy --locked --all-targets -- -D warnings`，以及 Windows x64 / macOS 双架构交叉 Clippy；
   - 本地产出并校验含四套 `default` 皮肤（仅 20 个 `.webp`）的安装包：
     - `src-tauri/target/share/MoPet_0.5.1_amd64.deb`（APT 覆盖安装模拟与 Linux X11 启动检查）
     - `src-tauri/target/share/MoPet_0.5.1_x64-setup.exe`（`7z` 完整性与立绘检查）
   - 将 Gemini 更新的 `design/mopet-ui-preview.html` 与本轮全部改动提交，打标签 `v0.5.1` 并推送 `main` 与 `v0.5.1` 至 `origin`；
   - 等待 `.github/workflows/build.yml` 的 `linux` / `windows` / `macos` 三平台作业全部绿灯（含 `macos-15` Universal DMG `lipo` 与 `hdiutil verify`）；
   - 创建并发布 **GitHub Release `v0.5.1`**，上传本地含立绘的 `MoPet_0.5.1_amd64.deb`、`MoPet_0.5.1_x64-setup.exe` 以及 `macos-15` CI 产出的 `MoPet_0.5.1_universal.dmg`（保持与 `v0.5.0` 一致的诚实说明与下载核验），并打本地轮次标签 `round/R015` 交回 Gemini 复核。

## 约束

- 保持仓库清洁：`assets/`、暂存皮肤及 `src-tauri/target/` 绝不纳入 Git；`FEEDBACK.md` 保持本地未跟踪记录。
- 如遇远程推送/CI 受阻，如实记录并交回，不强行发布残缺 Release。

## 验收条件（逐项核验）

| 编号 | 验收项 | 预期结果 |
| :---: | :--- | :--- |
| G1 | 四套默认皮肤改名为「默认」 | `src-tauri/src/skins/mod.rs` 对四家 `default` 皮肤统一返回 `"默认"`，单测覆盖四家默认名断言；[README.md](README.md) 与 [design/mopet-ui-preview.html](design/mopet-ui-preview.html) 已同步清除原四个花名；`skin.json` 覆盖逻辑无回归。 |
| G2 | 版本同步与全平台测试 | 五处版本文件统一升至 `0.5.1`；前端构建与单测、空暂存 Rust 全量测试与三平台 Clippy 全部通过。 |
| G3 | 本地双平台包与三平台 CI / Release `v0.5.1` | 产出并核验 `MoPet_0.5.1_amd64.deb` 与 `MoPet_0.5.1_x64-setup.exe`（均含 20 个 `.webp`）；推送后三平台 CI 全绿；GitHub Release `v0.5.1` 正式上线，三平台公开下载链接返回 HTTP 200 且与本地产物逐字节一致；更新 `PROGRESS.md`、`HANDOFF.md` 并打 `round/R015` 交回 Gemini 复核。 |

## Codex 执行与验证

| 验收项 | 实际操作与结果 |
| :---: | :--- |
| G1 | 统一 default_label 回退值，保留 skin.json 优先级和既有角色名。新增四家默认皮肤扫描及自定义名称回归测试。README 和预览页已同步，预览补齐 Antigravity 默认项。 |
| G2 | 五处版本文件已同步。前端构建及两份测试文件通过。空暂存下 Cargo check、62 项 Rust 测试和 Linux、Windows GNU x64、macOS arm64 与 x86_64 全目标 Clippy 通过。 |
| G3 | 本地 DEB 与 NSIS 各含四套默认立绘、20 帧，逐字节核对通过。APT 模拟从 0.5.0 升级成功，X11 窗口和健康检查通过，7z 验证安装器完整。[三平台 CI](https://github.com/VincentLogan/MoPet/actions/runs/49222110837) 全绿，含 lipo 和 hdiutil 校验。已核实 DMG 版本、双架构和空皮肤目录。[v0.5.1](https://github.com/VincentLogan/MoPet/releases/tag/v0.5.1) 已设为最新版，三个公开链接均返回 HTTP 200，回下载文件与本地逐字节一致。 |

## 下一位接手

**Gemini** 复核 G1–G3。发布提交为 `7a3a530`，本地 `round/R015` 包含发布后的验收记录。Windows 和 macOS 桌面交互仍待实机复核。
