# Schim 分支管理规范

参考 [Zed](https://github.com/zed-industries/zed) 和 [winit](https://github.com/rust-windowing/winit)：**一条主干放全部代码，靠目录和 `cfg(target_os)` 隔离平台，按版本切维护分支**。macOS 与 Windows 在同一个 `main` 上共同维护，不按操作系统开长期分支。

## 1. 分支一览

| 分支 | 用途 | 从哪切 | 合到哪 | 生命周期 |
| :--- | :--- | :--- | :--- | :--- |
| `main` | 唯一主干，macOS + Windows 的最新代码，必须随时可编译 | — | — | 长期，受保护 |
| `vX.Y.x` | 版本**维护分支**，例如 `v0.1.x` / `v1.0.x`：预发布、正式版和补丁版都从这里出 | `main` | 不回合（修复从 `main` cherry-pick） | 长期，受保护 |
| `<类型>/<平台>/<主题>` | 日常开发 | `main`（旧版本修复从 `vX.Y.x` 切） | `main` 或对应 `vX.Y.x` | 合并后删除 |

短期分支的格式（由 PR 门禁 `scripts/check-standards.sh` 校验）：

- `<类型>`：`feat`、`fix`、`perf`、`refactor`、`docs`、`chore`
- `<平台>`：`mac`、`win`；跨平台公共改动用 `common`
- `<主题>`：2～4 个全小写单词，用 `-` 连接；完整正则为
  `^(feat|fix|perf|refactor|docs|chore)/(mac|win|common)/[a-z0-9]+(?:-[a-z0-9]+){1,3}$`
- 版本维护分支名为 `^v[0-9]+\.[0-9]+\.x$`

示例：`feat/mac/menu-bar`、`fix/win/ocr-main-thread-hang`、`feat/common/vello-scratch`、`chore/common/release-standards`、`v1.0.x`。

命名注意：

- **全部小写**。macOS 文件系统默认不区分大小写，`feat/macOS` 和 `feat/macos` 在本地会冲突。
- **固定三段**。Git 不允许同时存在 `feat/mac` 和 `feat/mac/xxx`，所以不建两段的分支。
- **不插入 shell/空格/换行**。门禁从 `GITHUB_HEAD_REF` 做纯文本匹配，不执行任何分支名内容。

## 2. 日常开发

```bash
git switch main && git pull
git switch -c feat/common/proxy-policy
# ... 开发、提交 ...
git push -u origin feat/common/proxy-policy
gh pr create --base main
```

- 只能通过 PR 合入 `main`，用 **squash merge**：一个需求对应 `main` 上的一个提交，之后 cherry-pick 到版本维护分支也方便。
- 公共代码（`schim-core`、`schim-render`、`schim-gif`、`schim-app`、`schim-pal` 的 Trait / `platform.rs` / `paths.rs`）和平台代码可以在同一个 PR 里改。macOS 与 Windows 双端共用同一个 `main`，公共核心功能必须保持双端齐平。
- 改了 `schim-pal` 的 Trait，macOS 与 Windows 两边都要跟着实现；`stubs.rs` 只用于其他尚未实现的平台。
- 平台代码只放在平台目录（`crates/schim-pal/src/macos/*`、`crates/schim-pal/src/windows/*`）里；`schim-app` 只通过 `schim_pal::platform` 与 `schim_pal::paths` 调用系统能力，禁止直接引用 `schim_pal::macos` / `schim_pal::windows`。
- 常规 PR CI 覆盖：`fmt`、`clippy + test (macOS)`、`clippy + test (Windows x64)`，以及只读的 `standards` 静态门禁（分支名、平台隔离、生产代码硬编码中文、双语 Release Notes 与发版 workflow 契约）。

## 3. 发版

Schim 采用预发布（pre-release）加正式版（stable）两段式；预发布与正式发布严格遵守以下规则。

### 3.1 版本号与 `Cargo.lock` 同步

**每次预发布、正式或补丁发布前，必须先在对应版本维护分支提交同步 `[workspace.package].version` 与 `Cargo.lock`**，并通过 `fmt` + macOS + Windows x64 双端 CI 验收后，才允许打 tag。

- tag 必须是 `v` + `cargo metadata --no-deps --format-version 1` 中 `schim-app.version` 的**完整 SemVer**，严格相等：
  - `workspace.package.version = "1.0.0-alpha.1"` → tag `v1.0.0-alpha.1`
  - `workspace.package.version = "1.0.0"` → tag `v1.0.0`
- 预发布转正式必须**另提交**：移除预发布后缀并同步 `Cargo.toml` / `Cargo.lock`，重新跑 `fmt` + macOS + Windows x64 双端 CI 验收，再在新提交上打正式 tag。**严禁在同一个提交上先后打预发布 tag 和正式 tag**。
- 补丁发布同样先提交递增补丁版本号并同步 `Cargo.lock`，双端 CI 验收后再打 `vX.Y.(Z+1)`。

### 3.2 预发布白名单与稳定版规则

Release 流水线只接受以下两种完整 SemVer tag：

- **稳定版**：`^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$`
- **预发布版**：`^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)-(dev|nightly|canary|alpha|beta|rc|preview)(\.[0-9A-Za-z-]+)*$`

预发布标记白名单固定为七类：`dev`、`nightly`、`canary`、`alpha`、`beta`、`rc`、`preview`。预发布 tag 在 GitHub Release 上发布为预发布（`--prerelease`），并在更新通道中与稳定版隔离；稳定版不带 `--prerelease`。**不接受任意 `+build` 或其他自造后缀作为发布 tag**；带白名单标记的预发布版本也不能被当作稳定版推送。客户端更新器按 SemVer 比较并保持预发布渠道隔离。

### 3.3 发布流程

```
main ──●──●──●──●──●──●──►   版本号在独立提交中同步
           │
           └─ v1.0.x ──●────●────●──►
                       │    │    │
             v1.0.0-alpha.1 │  v1.0.1     ← 补丁版（先提交版本号 + Cargo.lock）
                       v1.0.0              ← 正式版（另提交去后缀复验）
```

1. **切维护分支**：`main` 到达可发版状态时切出 `vX.Y.x`，`main` 可继续把版本号升到下一个次版本。
2. **同步版本提交**：在 `vX.Y.x` 上提交同步 `[workspace.package].version` 与 `Cargo.lock`，双端 CI 通过；每次预发布、正式或补丁发布前都必须重复这一步。
3. **预发布**：在版本提交上打完整 SemVer 预发布 tag（例如 `v1.0.0-alpha.1`），Release 流水线校验 tag 与 `cargo metadata` 的 `schim-app.version` 完全一致后产出预发布 Release；发现问题另提交修复并递增预发布序号/版本号。
4. **正式发布**：预发布验证通过后，另提交移除预发布后缀并同步 `Cargo.toml` / `Cargo.lock`，重新通过双端 CI 验收后在**新的提交**上打 `vX.Y.Z`，不把预发布 tag 的同一提交改打正式 tag。
5. **发布说明与产物**：每个发布版本必须提供 `docs/releases/v<VERSION>.md` 双语发布说明（独占行 `## 中文` / `## English`，正文完整且不含 `chore: bump` 杂讯）。Release 流水线产出：
   - macOS universal DMG（`Schim-<VERSION>-macos-universal.dmg`）
   - Windows x64 / arm64 安装包 `Schim-<VERSION>-windows-<x64|arm64>-setup.exe` 与便携版 `.zip`
   - 统一 `SHA256SUMS.txt`
   Release `publish` 步骤会先运行 `bash scripts/check-standards.sh --notes-only`，再使用 `--notes-file "docs/releases/$GITHUB_REF_NAME.md"` 发布说明（不使用 `--generate-notes`），并保留 `--verify-tag` 与预发布判断逻辑。

> **Windows 无签名阶段**：当前 Windows 构建未做代码签名，Release 上仍提供 `-setup.exe` / `.zip` 与统一 `SHA256SUMS.txt`。Windows 不启用应用内自动覆盖更新，用户需手动下载对应架构安装包或便携版，并用 PowerShell `Get-FileHash -Algorithm SHA256 -LiteralPath <文件>` 对照同版本 `SHA256SUMS.txt` 校验；哈希不符或缺少清单时请勿运行。代码签名后的应用内自动升级列为未来规划。

## 4. 修复

| 情况 | 做法 |
| :--- | :--- |
| `main` 上的问题 | `fix/<平台>/<主题>`，PR 到 `main` |
| 已发版本也有这个问题 | 先修进 `main`，再 `git cherry-pick -x <commit>` 到 `vX.Y.x`，提交同步补丁版本号与 `Cargo.lock`，双端 CI 验收后打 `vX.Y.(Z+1)` |
| 只有旧版本有、`main` 已经不存在的问题 | 从 `vX.Y.x` 切 `fix/<平台>/<主题>`，直接 PR 到 `vX.Y.x` |

**先修主干，再回补维护分支**，这样修复不会只留在某个版本分支上，下个版本又出现。`-x` 会在提交信息里记下来源，方便核对哪些修复已经回补。

## 5. 平台

- **macOS 与 Windows（双 Tier 1）**：都在同一个 `main` 上维护。
  - **macOS**：`ScreenCaptureKit` 截屏/录屏、`Vision` OCR、`VideoToolbox` 硬编、AppKit 界面，以及位于 `crates/schim-pal/src/macos/Translation.swift` + `translation.rs` 的 Translation 框架 Swift 桥接（弱链接 `Translation` framework 与 `/usr/lib/swift` rpath）。macOS 打包最低版本为 15（`LSMinimumSystemVersion` 与 `MACOSX_DEPLOYMENT_TARGET=15.0`）。系统离线翻译需要 macOS 26+ SDK / 系统与已下载语言包，或切换 Azure / OpenAI 云端。
  - **Windows**：GDI 截屏、WinRT OCR、Media Foundation 录制、WASAPI 音频与 Win32 剪贴板/热键/托盘/窗口集成；产出 x64 与 arm64 的 `-setup.exe` / `.zip`。当前无签名阶段固定走手动下载与校验指引；签名后的应用内自动升级仍在未来规划中，尚未完成 Windows 真机实测。
- **Linux（远期规划）**：保持 `schim-pal` Trait 隔离预留，后续按 Wayland/X11 + `XDG Desktop Portal` + `PipeWire` + 按需 OCR 插件接入；`stubs.rs` 仅用于这类尚未实现的平台，不用于 macOS/Windows。
- **以后的目录拆分（可选）**：按 Zed（`gpui_macos`、`gpui_windows`、`gpui_platform`）和 winit（`winit-appkit`、`winit-win32`）的做法，把平台后端拆成独立 crate，用 `[target.'cfg(target_os = "macos")'.dependencies]` / `[target.'cfg(target_os = "windows")'.dependencies]` 引入。这样「谁能改哪个目录」可以用 CODEOWNERS 或 CI 路径检查来强制。

## 6. 自动化门禁与 GitHub 设置清单

仓库内的只读门禁脚本为 `scripts/check-standards.sh`（调用纯 Python 标准库 `scripts/check_standards.py`），在 CI 的 `standards` job 与本机均可运行：

```bash
bash scripts/check-standards.sh
# release publish 步骤只校验发布说明：
bash scripts/check-standards.sh --notes-only
```

门禁检查：PR 分支名（仅 `pull_request` 事件读取 `GITHUB_HEAD_REF`）、`schim-app` 平台隔离（禁止 `.swift/.m/.mm` 与直连 `schim_pal::macos/windows`、外部脚本/FFI/`libc`/`std::os`/`winit::platform` 新增调用；存量调用按精确文件 + 精确模式 + 精确次数上限白名单）、`crates/*/src/**/*.rs` 生产代码非 `i18n` 硬编码中文（忽略注释与测试，只放行白名单精确字面量），以及双语 Release Notes 与 `release.yml` publish 契约。失败会输出 `file:line` 并非零退出。

**分支保护与仓库权限不在这套规范/脚本的修改范围内**：本仓库不自动修改分支保护规则、CODEOWNERS 权限或仓库访问权限，相关设置由仓库管理员在 GitHub 设置中人工维护。

- [x] `main`：要求 PR、禁止 force push 和删除。
- [ ] `v*.x`：维护分支保护（由仓库管理员人工配置）。
- [x] CI（[`.github/workflows/ci.yml`](../.github/workflows/ci.yml)）：PR 和推送到 `main` / `v*.x` 时，跑 `fmt`（`cargo fmt --all --check`）、`clippy + test (macOS)`、`clippy + test (Windows x64)`，以及 `standards`（单元测试 `python3 -B -m unittest discover -s scripts/tests -v` + `bash scripts/check-standards.sh`）。
- [ ] 把 `fmt`、`clippy + test (macOS)`、`clippy + test (Windows x64)` 与 `standards` 设为 `main` 的必需检查。
- [ ] 仓库设置里打开「合并后自动删除分支」，合并方式只允许 squash。

本地提交前可以先跑一遍：

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
bash scripts/check-standards.sh
```

Linux 平台适配属于远期规划，当前不在 macOS/Windows 双端 CI 中编译。
