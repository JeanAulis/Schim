# Schim 现状与功能保留清单

[返回蓝图](README.md)　·　[交互原型](index.html)　·　[验收矩阵](spec.md)　·　[操作图](flows.svg)

这份清单把“用户能做什么”与“实现在哪里”放在一起。文中列出现有能力和不可丢失的分支。[三种方案](README.md#同一组功能的三种组织方式)均适用。每项的视觉表达可以调整，行为变动必须另行确认。原型只演示选择、反馈与结果，完整兼容范围以本页为准。

## 查证方法

| 本地对象 | 核对内容 | 使用边界 |
| --- | --- | --- |
| 工作目录 `perf/common/capture-latency@3188b36`，含已有未提交工作 | 根目录规范、README、架构、现有配置与捕获、绘制、设置、贴图、录屏和在做的滚动截图。参考 `docs/PERFORMANCE_REVIEW.md` | 五类旧设置，偏 macOS。记录采集、内存和输出约束，不把分支早期结论外推到双端 |
| 本地 `origin/main@6e3a409` 及 `v1.0.0-alpha.4@bae0da1` | 双端完整功能、七类设置、网络和服务、更新状态、快捷键与焦点回归。两份 `crates/` 相同 | 下文行号以此为准。未询问远端是否已有更新。发布说明、示例版本号和 UI 状态不表示用户机器的安装状态 |
| 规范与设计档案 | `AGENTS.md`，`docs/ARCHITECTURE.md`，`docs/BRANCHING.md`，`docs/{MACOS,WINDOWS}_ROADMAP.md`，`docs/design/{README,pin-shortcuts,services-and-capture,capture-popovers}.md` | 路线图用于比较平台范围。已开放动作按源码、调用路径和现有验收档案交叉判断 |

为避免把其他版本的文件误链接到当前工作树，下表用简写。`app`、`core`、`render`、`pal` 分别指 `crates/schim-app/src/`、`crates/schim-core/src/`、`crates/schim-render/src/`、`crates/schim-pal/src/`。`设置视图` 指 `render/settings_view.rs`，`设置事件` 指 `app/settings_window.rs`。可直接只读复核，例如 `git show 6e3a409:crates/schim-render/src/toolbar.rs`。无需切换分支。

## 窗口及入口

| 入口或组件 | 保留的操作和状态 | 证据 |
| --- | --- | --- |
| 常驻菜单栏或托盘 | 左键可设为区域截图、快速 OCR、录屏、禁用或打开设置。右键含截图/贴图、显示指针、快速 OCR、录制或停止、解除全部穿透、关闭全部贴图、设置、重载配置、检查更新、退出。macOS 有录屏权限入口。独立翻译继续支持全局快捷键 | `core/settings.rs:43–63`，`pal/macos/tray.rs:254`、`pal/windows/tray.rs:117` |
| 系统交互 | 保留 macOS 权限检查、引导去系统设置与重新触发，Windows OCR 缺语言包的可恢复提示。保留文件/目录选择、系统显示文件、打开设置文件、备份、浏览器和更新确认等系统边界 | `pal/{macos,windows}` 的 `window`、`ocr`、`tray` 和平台对话框，`app/main.rs` |
| 设置窗 | 默认内容 820 × 584，最小 680 × 480。侧栏 180，行高 32，间隙 3，标题 60、底栏 46、重启提示 36。内容边距 22 × 16，组距 18，普通行 48、键位行 37，控件 26。保留分页、滚动、弹出选项、命中裁剪、提示、完成与关闭 | 设置视图 `28–89、320–423、872–1212`，设置事件 `1117–1154` |
| 截图会话 | 冻结、窗口预选或拖选、调框、放大镜/取色、工具及参数、文字输入、选词、识码、原地翻译、复制/保存/钉住、转长图或录屏 | `app/capture_session.rs`、`capture_session/window_snap.rs`，`render/{overlays,toolbar,tooltip}.rs` |
| 派生窗口 | 普通贴图、编辑态与穿透，长截图跟随预览和只读长图，倒计时与录制控制、完成条，独立的逐版更新说明 | `app/{pin_window,scroll_session,scroll_pin,countdown,recording_session,whats_new_window}.rs` |

### 七个配置归属与独立入口

快捷键 `主键 + 1…7` 依次选择下表前七项。主键在 macOS 上为 ⌘，在 Windows 上为 Ctrl。第八项是建议的导航捷径，仍归通用设置。保留原数字顺序、现有文件格式及读写范围。

| 序号与预览 | 当前内容和交互 | 兼容要求与证据 |
| --- | --- | --- |
| 1 [通用](index.html?p=general) | 跟随系统/简体中文/English，跟随外观/浅/深，菜单左键，GPU 偏好，macOS Dock 可见性，版本与反馈。打开、重载、备份配置，重置本页或全部，撤销。更新和可选组件同在通用 | 一般偏好即时保存。GPU 和 Dock 提示重启后生效。重置本页涵盖更新偏好。重载、关闭等先处理草稿。迁移受阻保护原配置。`core/settings.rs:18–41`，设置视图 `1289–2458`，`app/config.rs:152–267` |
| 2 [截图与标注](index.html?p=capture) | 截图延时 0/3/5/10 秒，8 种默认颜色，默认粗细 1.5/3/5/8。HEX、RGB、HSL、OKLCH。macOS Vision 精确/快速，Windows WinRT。滚动模式、速度、质量，导出与自动保存，吸附窗口和指针开关 | 现有吸附默认开、指针默认关。长截图隐藏指针。新布局将两个控件移到选区分组前部。设置视图 `2459–3081`，`core/settings.rs:102–285` |
| 3 [录屏与路径](index.html?p=video) | 录屏延时，MP4/GIF，分辨率原始/4K/1440p/1080p/720p，码率自动/高/中/低，H.264/HEVC，MP4 60/30/24 fps，GIF 10/15/20 fps，系统声、麦克风、结束复制文件。手动截图和录屏各自选择及打开目录 | 保留默认 1080p 与不放大约束。GIF 无声，MP4 音频偏好保留。手动截图目录不替代自动保存目录。设置视图 `3082–3389`，`core/recording.rs` |
| 4 [快捷键](index.html?p=keys) | 7 个全局动作、7 个截图后动作、3 个贴图动作、1 个取色动作。键盘录入、附加鼠标手势、移除、冲突、取消、恢复默认 | 不丢旧自定义绑定。触发、提示和正在打开的贴图同步。设置视图 `3390、4539`，`core/shortcut.rs:427–539、613–657、689–773` |
| 5 [翻译服务](index.html?p=services) | 配置一个或多个服务，区分编辑、当前启用、保存、测试、移除和清除凭据。服务商、目标语言、接口、模型/区域、代理随能力变化 | 编辑非当前项不擅自切换。列表与表单原为上下排列。`render/settings_view/services.rs:211–363、498 起`，`app/settings_window/services.rs` |
| 6 [网络代理](index.html?p=proxy) | 直连、系统、自定义，协议、主机、端口、可选认证、绕过列表，连接测试、保存和撤销 | 草稿独立。已保存全局方式供新请求使用，服务可覆盖。`core/network.rs`，与翻译共用上述两个 `services.rs` |
| 7 [日志](index.html?p=logs) | 最近记录、刷新、复制、打开日志/目录、用量、清理。级别 Off/Error/Warn/Info/Debug，文件开关，256/512/1024/2048 KB，保留 1/3/7/14/30 天 | 内存最多 120 条，每条最多 240 字节。文件轮转独立。清理前确认，脱敏保持。按请求编号筛选为提案。设置视图 `3462–3856`，`app/logging.rs:21–22`，`core/privacy.rs` |
| ↗ [软件更新](index.html?p=updates) | 手动、启动时、每天、每周。默认只看正式版，可选择预发布。当前版本、检查中、已最新、发现新版本、下载、校验、安装、失败，链接到发布页和独立说明 | 原来在通用。提案将同一内容单列并保留通用直达。禁止引入新的版本比较器或通道。设置视图 `1683 起`，`core/{lib,update}.rs`，`app/updater.rs:172–214、360` |

## 从触发到结果

### 触发、焦点与选择

- 应用启动、托盘、全局键和已有 `--capture`、`--settings` 入口仍有效。截图先倒计时后冻结，录屏先选区后倒计时。同一动作再次触发可取消倒计时，独立 OCR 和独立翻译立即启动。保留倒计时提前隐藏以及过迟取消策略。参见 `app/{main,countdown}.rs`。
- 冻结须保留被截应用的菜单、翻译气泡等可见像素。macOS 遮罩先以非 key 方式展示，接收暂存的早期输入，所有目标屏幕完成采集后才交接焦点。不允许新版控件抢前台或让已取消的旧会话夺回焦点。Windows 走本平台 GDI、DWM 窗口信息和 DPI 路径。参见 `docs/design/capture-popovers.md` 与 `pal/{macos,windows}/{capture,window}.rs`。
- [预选](index.html?p=editor&s=hover)按 Z 序取当前屏幕中符合条件的窗口，单击或 Enter 确认，拖动自由框选。保留小窗口排除、拖动阈值、关闭吸附、多屏负坐标与混合缩放。预选不等于确认。确定前 Shift 轮换格式，C 复制当前像素色值。确认后可移动、调整边界、撤销重做裁剪。右键返回选区，保留双击手势对前一次状态的恢复。参见 `app/capture_session/window_snap.rs` 与 `app/capture_session.rs:573–602、982–1011、1069–1164、1223–1290`。

### 标注、识别与交付

| 组件 | 现有能力及约束 | 原型入口 |
| --- | --- | --- |
| 编辑组 | 选择、矩形、椭圆、直线与曲线箭头、画笔、荧光笔、递增序号、马赛克、模糊、文字水印、文字。可重选、移动、变形、改色，支持删除及历史。水印预填、点击外部确认、再编辑，导出保留 | [箭头](index.html?p=editor) · [动作检索](index.html?d=B&p=editor&s=more) |
| 参数组 | 常态 6 色。马赛克、模糊切换为笔刷或矩形范围。支持的工具显示粗细减、数值、加，滚轮调整。保留每种工具的宽度、范围和历史。选择及矩形滤镜不显示无效宽度。工具提示显示实际绑定 | [滤镜](index.html?p=editor&s=filter) |
| 主工具栏 | 原有常规按钮 28、图标 18，小按钮 22、图标 14，色块宽 20，间隙 2、分组 9、内边距 6 × 5。常态上限按 11 个编辑入口 + 6 色 + 3 宽度项（含数值）+ 撤销/重做 + 7 项派生操作 + 4 项输出与退出计算，共 33 项 | [位置与尺寸](index.html?p=editor&measure=1) |
| 文本输入 | macOS 透明 NSTextView、Windows Unicode EDIT。保留中文标点、预编辑、候选、提交、取消、空文本与焦点。输入中不能触发底层 T、B 或截图结束 | [现有边界与验收](spec.md) |
| OCR | 在本机读取原始选区。绘制的马赛克、遮盖和水印不参与识别。完整非空结果自动复制，拖动选词松开再复制。快速 OCR 复制成功才自动退出，失败可重试。选区变化或取消后旧结果无效 | [选词](index.html?p=editor&s=ocr) · [失败](index.html?p=editor&s=retry) |
| 识码 | 原图本机识别二维码或条形码。结果可复制完整内容，绝不自动打开链接。Esc 收起并可重框 | [结果](index.html?p=editor&s=scan) |
| 翻译 | 独立框选或从工具栏进入。简中、英、日、韩、法。原文/译文、双语悬停、复制两类文本、失败重试、关闭。图片、贴图和保存使用当前可见图层。译文只在内存缓存 | [对照](index.html?p=editor&s=translate) · [超时](index.html?p=editor&s=timeout) |
| 输出组 | 钉住、OCR、识码、翻译、长截图、MP4、GIF，保存、另存为、复制并退出、取消。保留主键+C 图片复制别名、主键+Shift+S 另存为的自定义绑定优先级、主键+Z/Shift+Z、Backspace/Delete 与分层 Esc | [复制结果](index.html?p=editor&s=done) |

证据在 `render/toolbar.rs:20–92、155–229、242、337、637`，`core/{annotation,document,history}.rs`，`app/hover_tooltip.rs:10`，`app/capture_session.rs:1176–1290、1296–1439、1469–1601、1690–1830`，`app/ocr_job.rs:39–56`，`app/{barcode,translation_ui}.rs`，`pal/{macos,windows}/ime.rs`。Esc 优先处理最内层语言菜单、对照、识码或正在进行的输入，再退出相应模式、取消对象选择、回到选择工具，最后关闭。独立翻译和自定义“取消截图”仍遵循各自退出语义。

### 保存、贴图、长图和录制

| 路径 | 功能保留清单 | 源码定位 |
| --- | --- | --- |
| [导出](index.html?p=capture&s=jpeg) | PNG 或 JPEG。保留 60/75/85/90/95/100 的 JPEG 预设、默认 90、扩展名修正、另存为取消、写入失败。文件质量不影响复制图片的无损路径 | `core/settings.rs:273–454`，`render/export.rs` |
| [自动保存](index.html?p=capture&s=cleanup) | 独立开关、选择/打开目录，1/7/30 天或永久，自动或手动清理。保留手动保存、复制、钉住等原有触发条件和异步写入。清过期、清空、缩短期限分别展示范围、样例与不可逆后果。取消缩短要还原时长。不得误删手动保存和无关文件 | `core/auto_save.rs`、`app/auto_save.rs`，设置视图自动保存区 |
| [普通贴图](index.html?p=pin) | 多窗常驻，可移动。悬停出现编辑、OCR、穿透、复制、关闭。滚轮缩放 25%–400%，Option/Alt+滚轮调不透明度 15%–100%，S 切换阴影。P 在普通态和编辑态都可以穿透，文字输入时先处理输入。全局键或托盘解除穿透，不依赖穿透窗接收鼠标，也不清除编辑状态 | `app/pin_window.rs:247–258、447–501、518–612、761–856、952–970、1018–1054`，`render/overlays.rs:98–164` |
| [贴图再编辑](index.html?p=pin&s=narrow) | E、普通态空格或双击左键进入。复用同一文档，最小编辑宽 340。编辑工具栏上滚轮才改线宽，仍有 OCR、保存、复制、完成。复制不关闭，完成仅结束编辑，Esc 先离开当前子状态 | `render/toolbar.rs:65–70、216–230`，`app/pin_window.rs` |
| [滚动长截图](index.html?p=scroll&s=fast) | 自动/手动，低/标准/高间隔 220/140/80 ms。原始、均衡、紧凑线性比例 100/75/50%，拼接预算 128/96/64 MiB。保留 JPEG 实际质量计算及原始档高质量 4:4:4。显示缩略图、尺寸、过快、达到上限和中断。面板宽 224，高 312–440。钉住、保存、另存为、复制、取消各自独立，保存和另存为不改剪贴板，复制走 PNG | `core/settings.rs:132–272`，`app/scroll_session.rs:293–305、533–566`，`app/main.rs:141–207`，`render/overlays.rs:590 起` |
| [只读长图贴图](index.html?p=scroll&s=readonly) | 滚轮或 ± 缩放，0 恢复原始像素，拖动浏览，Shift 拖动窗口，右键或 Esc 关闭。视口按需取块，不转成普通可编辑大画布。关闭全部贴图涵盖长图和穿透窗 | `app/scroll_pin.rs:179–222、268–363`，`core/scroll_stitch.rs` |
| [录屏控制](index.html?p=record&s=gif) | 区域、格式、倒计时、开始、时长、暂停/继续、停止。MP4 控制 226 × 40，GIF 280 × 40，仅 GIF 暴露暂停。浮层不得进入录制。macOS 系统采集/编码与 Windows Media Foundation、WASAPI 的能力差异交给平台层 | `app/recording_session.rs:27–28、102–116、156–216`，`pal/macos/recorder.rs`，`pal/windows/recording*.rs` |
| [录屏完成](index.html?p=record&s=failed) | 原位置附近 340 × 40，已保存、文件已复制、保存成功但复制失败。可重新复制文件、打开、关闭。6 秒隐藏，悬停保持，移开后 3 秒。只发布最新录制且剪贴板未遭新内容覆盖的文件对象。文件写入失败不可宣称已保存 | `app/recording_session.rs:307、403–463`，`render/overlays.rs:440–457`，`app/main.rs` |

## 输入与服务细节

### 18 个可配置动作

下表是出厂键位，用户覆盖优先。`主` 在 macOS 用 Command，在 Windows 用 Ctrl。`辅` 分别用 Option 和 Alt。键帽使用系统惯例，不能把一端的符号直接复制到另一端。

| 作用域 | 出厂操作 | 不可破坏的分支 |
| --- | --- | --- |
| 全局 7 | 主+Shift+A 区域，主+Shift+O OCR，辅+Shift+T 翻译，主+Shift+R 录制/停止，辅+Shift+X 关闭全部贴图，主+Shift+U 解除全部穿透，辅+Shift+M 切换指针 | 组合键或 F1–F12。系统注册失败保留可用旧值。退出、重载与切换语言后菜单显示当前绑定 |
| 截图后 7 | Enter 复制并退出，主+S 保存，T 钉住，O OCR，L 长截图，B 快速画笔/选择，Esc 取消 | 仅确认后走本组。默认 Esc 分层退回，自定义取消可直接结束。保留单击中键及双击左/中/右的手势支持和修饰键 |
| 普通贴图 3 | X 或单击中键关闭，E 切换编辑，查看时双击左键进入编辑，P 切换穿透 | 按动作保留键盘和多个鼠标绑定。相同修饰键下中键单击与双击互斥。先解除冲突再录入，Esc 取消不吞旧值 |
| 取色 1 | 确认选区前 C 复制色值 | 不能抢走已确认选区后的按键，和图片复制主键+C 分开 |

[录入](index.html?p=keys&s=hold) → [冲突](index.html?p=keys&s=conflict) → [解除单击](index.html?p=keys&s=freed)。沿用系统双击间隔，区分按下、移动、释放、重复键与输入法。证据在 `core/{shortcut,gesture}.rs`、`app/{pin_window,capture_session,settings_window}.rs` 与 `docs/design/pin-shortcuts.md`。

### 九类服务、路由及凭据

| 服务类型 | 应显示的参数 | 约束 |
| --- | --- | --- |
| [Apple 离线](index.html?p=services&s=offline) | 语言与本机能力说明 | macOS 的默认本机选项。需相应 SDK 构建、macOS 26+ 和双方语言包。Windows 或条件欠缺时说明原因，不自动启用其他厂商 |
| [Azure Translator](index.html?p=services&s=edit) | 区域与订阅密钥 | 避免无效的“模型”和“获取模型” |
| [OpenAI 兼容](index.html?p=services&s=local) | 带版本路径的接口、模型、按需鉴权 | 远程 HTTPS。回环地址可用 HTTP，免鉴权时允许空密钥，并始终直连 |
| DeepSeek、Kimi / Moonshot、OpenAI、Gemini | 接口、密钥、模型目录或手填 ID | 保留可对话模型筛选、翻页和目录请求失败后的手动路径 |
| 千问、智谱 GLM | 千问保留业务空间地址和有限目录，智谱手填 ID | 千问目录取前 20 个，列表按原实现每页 6 个。原型用两条样例示意选取，不模拟供应商响应 |

- **生效与编辑**　当前项和编辑项分开。新建后保存并启用。编辑非当前项保存后不切换。删除前确认，删除当前云服务后返回本机选项，本机不可用时也不另选云端。云端收到从原图识别的文字，可能计费。测试只发送示例短句。
- **路由**　全局直连忽略系统与环境变量。跟随系统先看协议对应环境变量，再看静态系统代理及绕过规则，缺省直连。不执行 PAC 或自动发现。自定义 HTTP、HTTPS、SOCKS5 或 SOCKS5H，主机、1–65535 端口、账号密码、逗号分隔绕过地址。自定义连接测试访问 `api.github.com`，忽略自定义绕过表。服务可继承已保存的全局策略，也可独用三种模式之一，适用于本服务模型、测试和翻译。发布页、反馈等浏览器流量另计。
- **凭据**　沿用 macOS 钥匙串或 Windows 凭据管理器。配置内只有引用。相同身份留空沿用，更换端点重新输入。清除先确认，保存后才移除。旧 `translation.toml` 迁移失败保护原文件。保留配置路径、单实例及版本兼容策略。演示凭据框只读，不输入真实秘密。
- **草稿**　翻译与代理各自保留草稿，普通切页不弹窗。服务操作仅处理翻译草稿。本页重置只处理本页。关闭、退出、重启、安装、重载、全部重置及撤销重置按影响范围统一确认。保存、撤销、取消三种出口。双页保存先全部验证，再一次提交。校验失败定位页面并保留草稿，清理未完成不自动继续被拦截动作。默认聚焦保存，破坏性确认默认取消。
- **反馈**　测试结果绑定请求与输入版本，输入改变、取消、服务变更时作废。现有错误增强以相同动作和相同错误计，250 ms 内去重，4 秒内第二次轻微提示 220 ms，第三次居中提示 240 ms，减少动态效果时保留文字与操作。表单保持 Tab、Shift+Tab、主键+A、粘贴替换、主键+S 和 Esc。

证据在 `core/translation/providers.rs:25 起`、`core/{translation,network,privacy}.rs`、`app/settings_window/{services,feedback}.rs`、`render/settings_view/{services,feedback}.rs`。草稿影响范围看 `feedback.rs:21–37`，提交与恢复看 `326–395`。现有细节也见 `docs/design/services-and-capture.md`。

### 软件更新、组件与说明

- 保留正式版通道、显式预发布选择和当前版本比较。macOS 在允许安装的构建中区分发现、下载中可取消、完整性与签名检查、安装和重启。失败给出阶段、重试或发布页。Windows 当前 UI 仅手动，按实际 x64/arm64 选择安装包或便携包，核对同一发布的 `SHA256SUMS.txt` 与同名文件。清单缺失或校验不符即停。不能因存在底层更新代码就展示不可用的安装操作。
- [本次更新内容](index.html?p=notes)为独立原生窗口。现状 560 × 480，最小 440 × 340，标题 66、底栏 50、按钮 28。保留版本区间、逐版本地化说明、加载、空区间、一般错误、407 代理认证、429/服务端限流、重试、浏览器和关闭。没有明确的服务端等待时间时不显示倒数。
- 内置可选组件注册表当前为空。保留未来探测、确认、下载进度、取消、失败重试与重启入口的布局空间，无组件时不新增导航页。证据在 `core/components.rs:211–233`、`app/components.rs`，设置视图 `2103 起`。版本、下载和说明检查 `core/update.rs`、`app/{updater,whats_new_window}.rs`、`render/whats_new_view.rs:12–24`、`pal/{macos/updater,windows/update}.rs`。

## 明确属于提案的内容

设置内检索及匹配别名、独立更新视图、截图导出到手动目录的跨页链接、窄屏更多菜单、请求编号过滤、C 的静态样例和侧向录制条，以及 A/B/C 的尺寸与文案均待确认。它们不引入新的全局键、文件格式、采集模式、网络请求、用户数据模型或订阅服务。原型中的灯塔插图、示例服务与示例日志仅用于比较信息层级，不随产品分发。
