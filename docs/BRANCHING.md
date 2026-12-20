# Schim 分支管理规范

参考 [Zed](https://github.com/zed-industries/zed) 和 [winit](https://github.com/rust-windowing/winit)：**一条主干放全部代码，靠目录和 `cfg(target_os)` 隔离平台，按版本开发布分支**。不按操作系统开长期分支。

## 1. 分支一览

| 分支 | 用途 | 从哪切 | 合到哪 | 生命周期 |
| :--- | :--- | :--- | :--- | :--- |
| `main` | 唯一主干，所有平台的最新代码，必须随时可编译 | — | — | 长期，受保护 |
| `vX.Y.x` | 版本发布分支，例如 `v0.1.x`：预发布、正式版和补丁版都从这里出 | `main` | 不回合 | 长期，受保护 |
| `<类型>/<平台>/<主题>` | 日常开发 | `main` | `main` | 合并后删除 |

短期分支的格式：

- `<类型>`：`feat`、`fix`、`perf`、`refactor`、`docs`、`chore`
- `<平台>`：`mac`、`win`；跨平台的公共改动用 `common`
- `<主题>`：具体到一个需求，2～4 个单词，全小写，用 `-` 连接

示例：`feat/mac/menu-bar`、`fix/mac/ocr-main-thread-hang`、`perf/common/vello-scratch`。

命名注意：

- **全部小写**。macOS 文件系统默认不区分大小写，`feat/macOS` 和 `feat/macos` 在本地会冲突。
- **固定三段**。Git 不允许同时存在 `feat/mac` 和 `feat/mac/xxx`，所以不建两段的分支。

## 2. 日常开发

```bash
git switch main && git pull
git switch -c feat/mac/menu-bar
# ... 开发、提交 ...
git push -u origin feat/mac/menu-bar
gh pr create --base main
```

- 只能通过 PR 合入 `main`，用 **squash merge**：一个需求对应 `main` 上的一个提交，之后 cherry-pick 到版本分支也方便。
- 公共代码（`schim-core`、`schim-render`、`schim-gif`、`schim-app`、`schim-pal` 的 Trait / `platform.rs` / `paths.rs`）和平台代码可以在同一个 PR 里改。只有一条主干，就不需要在平台分支之间同步。
- 改了 `schim-pal` 的 Trait，所有平台都要跟着实现，至少补上 stub。
- 平台代码只放在平台目录（`crates/schim-pal/src/macos/*` 等）里，公共 crate 里尽量不写 `#[cfg(target_os)]`。

## 3. 发版

Schim 采用 Zed 的预发布（preview）加正式版（stable）两段式：

```
main ──●──●──●──●──●──●──●──►   版本号已经是 0.2.0
           │
           └─ v0.1.x ──●────●────●──►
                       │    │    │
                 v0.1.0-rc.1 │  v0.1.1      ← 补丁版
                          v0.1.0           ← 正式版
```

1. **切版本分支**：`main` 到了要发版的状态时，切出 `vX.Y.x`，然后把 `main` 的版本号升到下一个次版本（例如 `0.2.0`）。
2. **预发布**：在 `vX.Y.x` 上打 `vX.Y.Z-rc.N`（如 `v0.5.2-rc.1`）标签，CI 会把它发成 GitHub Pre-release 来测试。发现问题就修，再依次递增打 `-rc.2`、`-rc.3` 标签。
3. **正式发布**：预发布测试通过后，在**同一个提交**上打 `vX.Y.Z`。发出去的就是测过的那个提交。
4. 标签里的版本号必须和该分支上 `Cargo.toml` 的版本号一致（`-rc.N` 后缀不算），CI 会校验。

## 4. 修复

| 情况 | 做法 |
| :--- | :--- |
| `main` 上的问题 | `fix/<平台>/<主题>`，PR 到 `main` |
| 已发版本也有这个问题 | 先修进 `main`，再 `git cherry-pick -x <commit>` 到 `vX.Y.x`，改补丁版本号，打 `vX.Y.(Z+1)` |
| 只有旧版本有、`main` 已经不存在的问题 | 从 `vX.Y.x` 切 `fix/<平台>/<主题>`，直接 PR 到 `vX.Y.x` |

**先修主干，再回补版本分支**，这样修复不会只留在某个版本分支上，下个版本又出现。`-x` 会在提交信息里记下来源，方便核对哪些修复已经回补。

## 5. 平台

- **macOS**：当前唯一维护的平台。
- **Windows**：暂停维护，`main` 里已经没有 Windows 后端。最后的代码保留在 `feat/Windows` / `release/Windows`，冻结不动。恢复维护时，把 `crates/schim-pal/src/windows/` 从这两个分支取回 `main`，之后按 §2 正常开发，不再单独开 Windows 长期分支。
- **以后的目录拆分（可选）**：按 Zed（`gpui_macos`、`gpui_windows`、`gpui_platform`）和 winit（`winit-appkit`、`winit-win32`）的做法，把平台后端拆成独立 crate，用 `[target.'cfg(target_os = "macos")'.dependencies]` 引入。这样「谁能改哪个目录」可以用 CODEOWNERS 或 CI 路径检查来强制。

## 6. GitHub 设置清单

- [x] `main`：要求 PR、禁止 force push 和删除。
- [ ] `v*.x`：同样的保护。
- [x] CI（[`.github/workflows/ci.yml`](../.github/workflows/ci.yml)）：PR 和推送到 `main` / `v*.x` 时，跑 `fmt`（`cargo fmt --check`）、`clippy + test (macOS)` 与 `clippy + test (Windows x64)`（`clippy -D warnings` + 测试）。
- [ ] 把 `fmt` 和 `clippy + test (macOS)` 设为 `main` 的必需检查。

本地提交前可以先跑一遍：

```bash
cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```
- [ ] 仓库设置里打开「合并后自动删除分支」，合并方式只允许 squash。
