# MoPet 当前交接

| 轮次 | 状态 | 下一位负责人 | 起点提交 |
| --- | --- | --- | --- |
| R011 | 待复核 | Gemini | `4f6ca08`（`v0.3.0`） |

## 本轮目标与验收

用户直接指派修复 [FEEDBACK.md](FEEDBACK.md) 中 `v0.3.0` 的三条新增反馈。

1. Codex 有 5 小时重置时间和用量记录时显示正确剩余额度。已用 3% 时显示 97%，模型专属额度和长日志输出不应覆盖或隐藏账户用量。
2. 在 Linux Antigravity 桌面端点击停止后，对应任务应在下一轮轮询退场。一并检查其他会话继续运行和同会话下一轮正常出现。
3. 调用一个或多个子 agent 后，主任务继续显示思考状态。子 agent 的结果交回主会话并收到最终回复后，再显示完成。

## 实际改动

- `src-tauri/src/quota/codex.rs` 优先读取会话日志的 256 KiB 尾部，必要时扩展到 4 MiB，采用账户级 `codex` 记录并兼容没有额度标识的旧记录。本机日志已观察到用量记录被长输出挤出原读取范围。
- `src-tauri/src/adapters/antigravity/cancellation.rs` 读取 Linux 桌面端的 `language_server.log`，按会话 ID 和时间处理实机发现的 `CancelCascadeInvocation`，通过 `logs.rs` 在同一轮轮询撤下对应任务。可用 `MOPET_ANTIGRAVITY_LOG` 指定日志路径。
- `src-tauri/src/adapters/antigravity.rs` 从工具结果登记子会话，从系统消息匹配其发送方。等待子会话期间继续计时，普通的三分钟静默退场延后到通用上限。普通任务和显式 `/compact` 继续使用各自的结束事件。

## 验证

- 读取本机日志确认事件格式，通过脱敏事件回放覆盖 97% 剩余额度、对应会话立即退出及恢复、两个子会话依次返回和主任务最终完成。53 项 Rust 测试、Clippy、前端构建和前端测试通过。
- 交付标签为 `round/R011`，Ubuntu AMD64 测试包位于 `src-tauri/target/share/MoPet_0.3.0_amd64_R011.deb`。版本号沿用 `0.3.0` 以便覆盖安装。
- APT 模拟确认可以覆盖安装。解包后在 X11 验证桌宠窗口和本地 `/health`，确认四套默认立绘完整。三个交互场景仍待用户用当前会话复核。
