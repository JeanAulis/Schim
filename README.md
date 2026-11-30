# Schim

超轻量、纯血 Rust + 原生 GPU 驱动的跨平台截图、无损贴图二次编辑、离线 OCR 与硬件加速录屏工具（当前 **macOS 端核心能力已完整就绪**，Windows 与 Linux 保留干净平台抽象层接口待后续接入）。

## 核心特性

- **瞬时截图与窗口自动吸附**：基于 macOS `ScreenCaptureKit` 截屏 + `CGWindowListCopyWindowInfo` Z-Order 窗口识别，搭配全局单例 `wgpu`（Metal）+ `vello` 实现低延迟无感冻结。
- **非破坏性矢量二次编辑**：支持矩形、椭圆、直/曲线箭头、平滑画笔、半透明荧光笔、递增序号球、GPU WGSL 局部马赛克与 Kawase 高斯模糊、以及原生透明 `NSTextView` 挂载的 CJK 中文输入法文本标注；全部图元支持重选、拖拽移动、拉控制柄变形、改色、删除及无限撤销/重做。
- **无损贴图（Pin）与贴图原地二次编辑**：
  - 贴图与截屏共享统一内存文档 `SchimDocument`，滚轮缩放时所有历史文字与矢量图形均保持绝对矢量锐利。
  - 浏览静置态自动触发 `QOI + LZ4` 无损原图压缩节省约 70% 内存；按 `E` / `Space` / 双击 `< 2ms` 解压原地重入二次编辑，历史标注依然可拖动修改。
  - 支持 `Alt/Option + 滚轮` 调节透明度、`P` 鼠标点击穿透（菜单栏一键解锁）、`S` 切换窗口阴影。
- **零体积离线 OCR 与“贴图实况选词”**：调用 macOS 原生 `Vision.framework`，支持一键静默提取复制与仿 Live Text 悬浮划词框选局部复制。
- **零 FFmpeg 捆绑硬件录屏 & GIF**：通过 `ScreenCaptureKit` (`SCRecordingOutput` / `VideoToolbox` H.264) 硬件编码 MP4（含系统内录声音）以及流式 `schim-gif` 调色板量化 GIF 导出，悬浮控制条自带 `NSWindowSharingType::None` 录屏隐身。
- **极致轻量**：Thin-LTO Release 单二进制产物 **约 7 MB**，无 WebView 进程。

## 构建与运行

```sh
# 1. 运行全量工作区测试（含 Metal GPU 离屏合成与 Vision OCR 实机测试）
cargo test --workspace

# 2. 构建 Release 二进制
cargo build --release

# 3. 运行非交互式全链路自检（GPU + 显示器 + 窗口树 + 贴图再编辑 + Vision OCR + GIF）
./target/release/schim-app --self-test

# 4. 启动菜单栏常驻守护进程（或加 --capture 立即开始截屏）
./target/release/schim-app
```

> **macOS 权限提示**：首次实际截屏或录屏时，请在「系统设置 -> 隐私与安全性 -> 屏幕录制」中勾选终端或 `schim-app`。

## 快捷键速查表（macOS）

| 场景 | 快捷键 / 操作 | 功能说明 |
| :--- | :--- | :--- |
| **全局** | `⌘ + Shift + A` | 启动区域截图 / 窗口自动吸附 |
| **全局** | `⌘ + Shift + O` | 快速选区 OCR 识字并自动复制 |
| **全局** | `⌘ + Shift + R` | 选区录屏 / 再次按下停止并保存 |
| **取色器** | `C` / `Shift` | 复制当前像素色值 / 循环切换 `HEX · RGB · HSL · OKLCH` |
| **截屏编辑** | `Enter` / `⌘ + C` / 双击选区 | 1:1 Retina 高清合成复制到剪贴板 |
| **截屏编辑** | `⌘ + S` | 保存高清 PNG 至 `~/Pictures/Schim/` |
| **截屏编辑** | `T` / `O` | 一键生成无损贴图 / 开启实时实况选词 |
| **贴图浏览** | 滚轮 / `Alt + 滚轮` | 矢量无损缩放 / 调节贴图透明度 |
| **贴图浏览** | `E` / `Space` / 双击 | 原地进入**贴图二次编辑**模式 |
| **贴图浏览** | `O` / `P` / `S` | 贴图识字选词 / 鼠标穿透 / 切换阴影 |
| **编辑通用** | `⌘ + Z` / `⌘ + Shift + Z` / `Backspace` | 撤销 / 重做 / 删除选中标注 |
