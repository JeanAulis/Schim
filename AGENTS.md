# Schim 项目说明（Codex）

## 把子任务委派给 agy

本项目在 `.codex/agents/agy.toml` 定义了一个名为 `agy` 的子代理。它通过 `agy -p "<prompt>"` 把任务交给 agy CLI，并按任务难度自己选模型和思考强度：

- 简单 / 机械：`gemini-4-hydrogen`，`low`
- 中等：`gemini-4-hydrogen`，`medium`
- 复杂设计或调试：`gemini-4-carbon`，`high`
- 极难或前一档失败：`gemini-4-neon`，`xhigh`

以下情况交给 `agy` 子代理：
- 机械性的批量改动。
- 独立的阅读、总结或调研。
- 想听另一个模型族的第二意见。

需要大量本次对话上下文的任务不要委派，需要用户确认的操作（推送、删除、发消息）也不要委派。

Claude Code 那边的等价配置在 `.claude/agents/agy.md`。修改难度对照表时，两边一起改。
