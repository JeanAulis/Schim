# Schim 分支管理规范

> 状态：草案（2026-12-01）。§6 的「待定事项」确定后再执行 §7 的迁移。

## 1. 分支一览

| 分支 | 从哪切 | 合到哪 | 生命周期 | 保护 |
| :--- | :--- | :--- | :--- | :--- |
| `main` | — | — | 长期 | 只能 PR 合入，禁止 force push / 删除 |
| `dev/<平台>` | `main` | `release/<平台>` | 长期 | 只能 PR 合入，禁止 force push / 删除 |
| `release/<平台>` | `dev/<平台>` | `main` | 长期 | 只能 PR 合入，禁止 force push / 删除 |
| `feat/<平台>/<主题>` | `dev/<平台>` | `dev/<平台>` | 合并后删除 | — |
| `fix/<平台>/<主题>` | 见 §4.3 | 见 §4.3 | 合并后删除 | — |

`<平台>` 取值：`mac`、`win`，跨平台公共改动用 `common`。

示例：`dev/mac`、`release/mac`、`feat/mac/menu-bar`、`feat/common/ocr-cache`、`fix/mac/hotkey-conflict`。

可选的短期前缀 `perf/`、`refactor/`、`docs/`、`chore/`，格式和规则与 `feat/` 相同。

## 2. 命名规则

- **全小写，单词用 `-` 连接**。macOS 默认文件系统不区分大小写，`feat/macOS` 和 `feat/macos` 在本地会冲突。
- **主题具体到一个需求，2～4 个单词**。写 `feat/mac/menu-bar-shortcuts`，不写 `feat/mac/improvements`，也不写一整句话。
- **固定三段：`类型/平台/主题`**。Git 不允许同时存在 `feat/mac` 和 `feat/mac/xxx`（`refs/heads/feat/mac` 已经是文件，就不能再当目录用），所以平台集成线叫 `dev/mac`，不叫 `feat/mac`。
- 不建 `feat/<平台>` 这种两段分支，也不在功能分支下再嵌套。

## 3. 平台隔离：什么算「污染」

代码层面已经按目录隔离（见 [ARCHITECTURE.md §7.1](ARCHITECTURE.md)）：

| 范围 | 路径 | 谁能改 |
| :--- | :--- | :--- |
| 平台专属 | `crates/schim-pal/src/macos/*`、`scripts/package-macos.sh`、macOS 打包资源 | 仅 `mac` 线 |
| 平台专属 | `crates/schim-pal/src/windows/*`、Windows 打包资源 | 仅 `win` 线 |
| 公共 | `schim-core`、`schim-render`、`schim-gif`、`schim-app`、`schim-pal` 的 Trait / `platform.rs` / `paths.rs` | 任一平台线，但要同步（§4.2） |

**规则：平台线不改、也不删其他平台的目录。** 只要守住这一条，`#[cfg(target_os)]` 会保证别的平台的代码不参与编译，各平台分支都能安全合入 `main`。如果像现在 `feat/macOS` 那样删掉 Windows 后端，它就再也不能整体合入 `main`（会把 `main` 上的 Windows 代码一起删掉），只能逐个 cherry-pick。

## 4. 日常流程

### 4.1 平台功能

```bash
git switch dev/mac && git pull
git switch -c feat/mac/menu-bar
# ... 开发、提交 ...
git push -u origin feat/mac/menu-bar
gh pr create --base dev/mac
```

PR 合入 `dev/mac` 时用 **squash merge**，一个需求对应 `dev/mac` 上的一个提交，后面 cherry-pick 也方便。

### 4.2 公共改动

二选一：

1. **单独做（推荐）**：从 `main` 切 `feat/common/<主题>`，PR 到 `main`，再把 `main` 合回各个 `dev/<平台>`（`git merge main`）。
2. **跟着平台功能一起做**：公共部分**单独成一个提交**，不和平台文件混在一起，提交信息带上 crate scope，例如 `feat(core): ...`。合入 `dev/mac` 后，用 `git cherry-pick -x <commit>` 搬到其他 `dev/<平台>`。`-x` 会在提交信息里记下来源，方便以后查同步情况。

公共 Trait（`schim-pal` 接口）变更时，所有平台都要实现，至少补上 stub，不能只改一个平台就合入。

### 4.3 修复

| 问题在哪 | 从哪切 | PR 到 | 之后 |
| :--- | :--- | :--- | :--- |
| 开发中，还没进预发布 | `dev/<平台>` | `dev/<平台>` | — |
| 预发布阶段（RC 测出来的） | `release/<平台>` | `release/<平台>` | `release/<平台>` 合回 `dev/<平台>` |
| 已发版（线上问题） | 对应版本标签，例如 `mac-v0.3.0` | `release/<平台>` | 打补丁版本标签，再走 §5 合入 `main` 并合回 `dev/<平台>` |

分支名都用 `fix/<平台>/<主题>`。公共代码里的 bug 用 `fix/common/<主题>`，修完按 §4.2 同步到所有受影响的平台。

## 5. 发版流程

`release/<平台>` 就是预发布分支：

```
feat/mac/*  ──squash──►  dev/mac  ──PR──►  release/mac  ──PR (merge commit)──►  main
                                              │
                                              ├─ mac-v0.3.0-rc.1  → GitHub Pre-release
                                              ├─ （只收修复）
                                              └─ mac-v0.3.0       → GitHub Release
```

1. **冻结**：`dev/mac` 功能够了，PR 到 `release/mac`。之后 `release/mac` 只收修复，新功能继续进 `dev/mac`。
2. **预发布**：在 `release/mac` 上把 `Cargo.toml` 的版本改成目标版本，打 `mac-v0.3.0-rc.1` 标签，CI 产出 Pre-release 安装包用来测试。有问题就修，再打 `rc.2`。
3. **正式发布**：RC 验证通过后，在**同一个提交**上打 `mac-v0.3.0`。发出去的就是测过的那个提交。
4. **合入 main**：`release/mac` PR 到 `main`，必须用 **merge commit**，不要 squash 或 rebase。squash 会切断祖先关系，下次合并要重新解决同样的冲突，标签提交也不在 `main` 的历史里。
5. **回流**：把 `main` 合回 `dev/mac`，确保 RC 阶段的修复不会丢。

## 6. 待定事项

### 6.1 `main` 要不要放所有平台？

| | 方案 A：`main` 放全部平台（推荐） | 方案 B：`main` 只放公共基线 |
| :--- | :--- | :--- |
| `main` 里有什么 | 公共代码 + 各平台已发布的实现 | 只有公共 crate 和 stub |
| 发版从哪来 | `release/<平台>` 打标签，然后合入 `main` | 只在 `release/<平台>` 上打标签，不回 `main` |
| 公共改动怎么同步 | 进 `main` 后合回各 `dev/<平台>` | 只能靠 cherry-pick |
| 前提 | 平台线**不删**其他平台的目录（§3） | 无 |
| 风险 | 各平台共用 `Cargo.toml` 版本号 | 平台线之间越分越远，cherry-pick 越来越多 |

推荐方案 A。Rust 的 `cfg(target_os)` 已经在编译期把平台隔离开了，「混在一起」只是仓库里同时有这些目录，不会互相影响构建。真正造成污染的是「一个平台线删改另一个平台的代码」，这一点由 §3 的规则来管。

选方案 A 需要先处理一件事：`feat/macOS` 上的 `26883a6`（移除 Windows 支持）。两种做法：

- **保留 Windows 代码**：在 `dev/mac` 上 revert 这个提交。Windows 代码在 macOS 上本来就不编译，以后恢复 Windows 维护时直接接着用。
- **正式放弃 Windows**：让这个删除随 `release/mac` 一起进 `main`，`dev/win` / `release/win` 归档冻结。

### 6.2 版本号

所有平台共用 workspace 的 `Cargo.toml` 版本号。建议用**一条版本号序列**：某个平台这次不发版，就跳过这个号，不要各平台各自维护版本号（否则合入 `main` 时 `Cargo.toml` 每次都冲突）。标签带平台前缀（`mac-v0.3.0`、`win-v0.3.0`），用来区分发的是哪个平台。

## 7. 迁移清单（确定后执行）

| 现在 | 改成 | 说明 |
| :--- | :--- | :--- |
| `feat/macOS` | `dev/mac` | 平台集成线 |
| `release/macOS` | `release/mac` | |
| `origin/feat/Windows` | `dev/win` | 不维护期间冻结 |
| `release/Windows` | `release/win` | 冻结 |
| `feat/brand-icon-i18n` | `feat/common/brand-icon-i18n` | 还有 6 个提交没合 |
| `feat/toolbar-icons`、`perf/gpu-memory`、`codex/macos-icons` | 删除 | 已全部合入 `main` |

其他要跟着改的：

- `.github/workflows/release.yml`：触发条件从 `v*` 改成 `mac-v*`；`-rc.N` 标签发成 Pre-release（`gh release create --prerelease`）。
- 新增 PR 检查 workflow（`cargo test` + `cargo clippy`，跑在 `macos-15` 上），作为 `main` / `release/*` / `dev/*` 的必需检查。现在只有发版 workflow，分支保护里的「必须通过检查」还没有东西可以选。
- GitHub 分支保护：`main`、`release/*`、`dev/*` 要求 PR、要求检查通过、禁止 force push 和删除；`main` 额外要求至少 1 个 approve（一个人维护的话可以允许管理员绕过）。
- 仓库设置里打开「合并后自动删除分支」。
- 更新 README / README.en / MACOS_ROADMAP 里的分支表。
