# 网络、翻译服务和窗口吸附

用户在设置中能看出哪一份配置正在生效，知道失败发生在哪一步，也可以安全地放弃修改。截图保留原有框选和像素导出流程。

![设置、翻译、截图和日志流程总览](services-and-capture.svg)

## 阶段与验收

| 阶段 | 操作与预期 | 验收方式 |
| --- | --- | --- |
| A 窗口吸附 | 移动到窗口上方显示范围，单击选取，拖拽自选，Esc 取消。可关闭自动检测 | 覆盖遮挡、跨屏、缩放、空白及无权限。记录相同构建模式下的捕获耗时，确认未增加轮询和像素拷贝 |
| B 诊断 | 开启调试，在日志页按请求编号定位。普通级别仅保留重要结果和故障 | 检查过滤、脱敏、导出和边界长度。搜索测试凭据应无结果 |
| C 网络 | 直连、系统、自定义都走同一请求入口。测试使用草稿，业务读保存值 | 本地 HTTP、代理、认证、TLS、HTTP 状态、取消与错误分类。对照更新、说明、安装包和组件路径 |
| D 翻译服务 | 新增、选厂商、查模型或输入、测试、保存、切换、删除。代理可继承也可覆盖 | 用固定响应和本地服务验证请求。用临时凭据验证增删改、迁移、重启、保存失败与隔离。禁用付费调用 |
| E 设置反馈 | 导航红点跨页保留，离开前可保存、撤销或取消。重复错误逐级增强 | 检查键盘、连按、降动效、焦点、并行草稿、双语、深浅主题和最小窗口 |
| F 集成 | 在同一分支做全量回归 | 格式、标准门禁、静态分析、测试、Release 构建、自检与双端 CI。区分真机、离屏、模拟数据和未覆盖情况 |

## A · 窗口吸附和手动框选

沿用默认启用。开启时在捕获线程枚举一次，首次显示即读取鼠标位置。位置以冻结画面为准，按当前屏幕裁剪，输出仍取原始像素。最小化、不可见、自身和系统明确禁止捕获的窗口不作为目标。遮挡部分不会凭空恢复。

```mermaid
flowchart TD
    A[截图权限通过] --> B{窗口吸附开启}
    B -->|开启| C[捕获线程枚举一次 按前后顺序裁至各屏]
    B -->|关闭| D[仅手动框选]
    C --> E{首次定位或鼠标移动}
    E -->|命中| F[高亮最上层候选]
    E -->|无候选或枚举失败| D
    F -->|单击| G[选择按下时的有效边界]
    F -->|回车| K{尚未编辑且仅一屏有候选}
    K -->|是| G
    K -->|否| L[保留当前窗口的编辑和快捷键处理]
    F -->|拖动| H[保留手动框选]
    D -->|拖动| H
    G --> I[沿用选区编辑 贴图 导出]
    H --> I
    F -->|Esc| J[退出]
    D -->|Esc| J
```

## B · 诊断与隐私

记录类别、关联编号、来源、路由、阶段、HTTP 状态和耗时。请求错误只保留枚举和数字。拒绝记录完整 URL、响应正文、认证信息、用户文本、图像和窗口标题。状态变化时记录，鼠标移动、绘制和轮询不逐次写入。

```mermaid
flowchart LR
    E[结构化事件] --> F{目标和级别允许}
    F -->|是| G[拦截私密字段]
    G --> H[正则兜底再限长]
    H --> I[内存日志]
    H --> J[轮转文件与控制台]
    I --> K[设置日志页和复制]
    F -->|否| L[丢弃]
```

## C · 全局网络与服务覆盖

只控制软件内请求。浏览器打开的反馈、手动下载页面由浏览器接管。跟随系统优先读取适用环境变量，随后查系统静态代理及例外，不求值 PAC 或自动发现。无静态路由时明确记录来源。自定义模式支持 HTTP、HTTPS、SOCKS5、SOCKS5H。系统代理设置不变。

```mermaid
flowchart TD
    Q[新请求] --> A{请求用途}
    A -->|更新 说明 安装包 组件| B[已保存的全局策略]
    A -->|翻译和模型| C[当前服务的已保存策略]
    A -->|主动测试或查询草稿| D[只读草稿快照]
    C --> U{服务地址为回环地址}
    D -->|翻译测试或查模型| U
    U -->|是 提示始终直连| F
    U -->|否 继承| B
    U -->|否 覆盖| E[选择策略]
    D -->|全局代理测试| E
    B --> E
    E -->|直连| F[清除子进程代理变量 显式禁用代理]
    E -->|跟随系统| G[环境变量 → 系统静态代理 → 无代理]
    E -->|自定义| H[验证地址 从安全存储读取凭据]
    G --> I{匹配绕过规则}
    H --> I
    I -->|是| F
    I -->|否| J[代理连接]
    F --> K[记录路由 耗时和状态]
    J --> K
    E -->|凭据或配置有误| P[未发出请求 记录失败阶段]
    K --> L{测试结果}
    L -->|草稿| M[在测试结果旁和底栏提示保存状态]
    M -->|仅在主动保存成功后| N1[后续请求采用新策略]
    L -->|业务| N[返回数据或分阶段错误]
```

- 选择跟随系统后点「测试连接」，结果旁和底栏同时区分草稿和已保存的设置。即使测试成功，当前生效方式和导航红点也保留到保存或撤销。
- 当兼容服务使用回环地址时，当前服务和地址说明应明确显示直连。配置的代理选择保留，换到远程地址时再适用。对照请求日志的 \`source=loopback\`。
- 验收时覆盖 680 × 480 和 820 × 584 窗口，切换简中、英文与深浅主题，并在截图页滚动至「自动吸附窗口」检查开关仍可点击。

## D · 翻译服务与凭据

保留系统离线翻译、Azure 和原有兼容端点，旧版单服务迁入列表。云端支持 DeepSeek、Kimi、OpenAI、Gemini、千问、智谱以及自定义 OpenAI 兼容服务。只列出服务返回的真实模型 ID，接口不可用时允许手填。相同厂商的不同配置也要隔离。修改端点时禁止把旧凭据发送给新主机。

```mermaid
sequenceDiagram
    actor U as 用户
    participant E as 设置草稿
    participant V as 系统凭据库
    participant F as 配置文件
    participant R as 运行时
    U->>E: 新建或编辑服务与代理
    opt 查询模型或测试
        E->>V: 仅取匹配当前身份的凭据
        E->>E: 按草稿选路 异步返回 过期结果丢弃
    end
    U->>E: 保存
    E->>V: 暂存新凭据
    alt 安全存储或配置写入失败
        E->>E: 保留原服务和未保存内容 明确报错
    else 成功
        E->>F: 原子保存非敏感字段和引用
        E->>R: 发布已保存策略及激活服务
        E->>V: 清理不再引用的凭据
    end
    U->>E: 切换或删除服务
    E->>E: 检查未保存内容和删除确认
    E->>F: 保存列表和当前选择
    E->>R: 刷新当前服务 隔离翻译缓存
```

## E · 未保存和重复提示

切换侧栏保留各页草稿，红点跟随草稿。关闭设置、切换服务等可能丢失内容的动作直接确认。连续同一操作、同一失败在短时间内升级，过滤长按和过快连点。4 秒内第二次轻微抖动，第三次居中，间隔小于 250 毫秒不计数。减少动态效果时直接切换静态状态。

```mermaid
stateDiagram-v2
    [*] --> 已保存
    [*] --> 读取受阻: 配置解析或凭据迁移失败
    读取受阻 --> 居中提示: 保留原文件并停止自动检查
    读取受阻 --> 已保存: 修复权限后重新加载
    已保存 --> 有草稿: 编辑并显示导航红点
    有草稿 --> 有草稿: 测试或切换侧栏
    有草稿 --> 确认: 请求关闭 切换服务 设置或托盘重新加载
    确认 --> 有草稿: 取消或保存失败
    确认 --> 已保存: 保存成功或撤销后继续原操作
    有草稿 --> 已保存: 保存成功或撤销
    有草稿 --> 底部提示: 普通失败
    底部提示 --> 轻微抖动: 第二次同一失败
    轻微抖动 --> 居中提示: 第三次同一失败
    居中提示 --> 有草稿: 关闭或按 Esc
    底部提示 --> 有草稿: 超时或动作改变
    轻微抖动 --> 有草稿: 超时或动作改变
```

## 现场问题 · 更新说明与请求限额

在「本次更新内容」重试或测试代理时，用户需要知道响应来自哪一层。保留现有重试、关闭和打开发布页操作。错误卡展示本地化原因、可用的 HTTP 状态和服务器明确提供的等待时间。限流时间按收到响应时估算，向上取整到分钟。仅解析需要的数字，消息、响应头和正文均不得写入诊断。兼容不提供这些数字的旧版 curl。

```mermaid
flowchart TD
    A[代理测试或更新请求] --> B{是否已启动}
    B -->|否| C[记录 not_started 和失败阶段]
    B -->|是| D{收到的响应}
    D -->|连接失败| M{首跳尚未连通且没有响应}
    M -->|是且未证实代理使用情况| N[按选路计划区分代理和目标]
    M -->|已知路径或重定向| O[按传输报告区分代理和目标]
    N --> E
    O --> E
    D -->|DNS TLS 超时| E[显示具体阶段]
    D -->|代理 407| F[检查代理认证]
    D -->|403| G{额度已耗尽或有重试指示}
    D -->|429| H[提示限流 有时间则显示等待分钟数]
    G -->|是| H
    G -->|否| I[权限或访问限制]
    D -->|200 但更新列表异常| J[本地化解析错误 丢弃服务端消息]
    D -->|正常| K[加载说明或返回测试结果]
    C --> L[更新说明保留重试入口]
    E --> L
    F --> L
    H --> L
    I --> L
    J --> L
```

验收用同一个 403 分别携带零额度、非零额度和缺失或非法数字，另测 407、429、过期重置时间和 HTTP 200 的异常对象。检查中英文深浅色最小窗口下重试按钮可见可点，诊断保留请求编号、阶段和数字。真实接口已限流时等到重置后复核，不连续重试。

另将环境代理指向拒绝连接的本地端口。跟随系统时应提示代理连接失败，直连和命中例外时仍能访问本地目标。首跳在建立连接前就失败时，[curl 的代理使用标记](https://curl.se/libcurl/c/CURLINFO_USED_PROXY.html) 为零不足以证明已直连。日志此时只标记选路计划，保留隧道、已连接和重定向后的实际结果。用固定的传输统计和双端子进程测试核对两种路径。

## 实现位置与边界

下表以项目根目录为基准，省略的模块路径相对同一 crate 的 `src/`。更改代理或激活服务只影响之后创建的请求。正在传输的请求沿用启动时的配置，编辑草稿会取消对应的旧测试。

| 操作 | 入口和状态 | 处理位置 |
| --- | --- | --- |
| 触发截屏 | `crates/schim-app/src/main.rs` 读取 `window_snap`，默认开启 | `capture_session/window_snap.rs` 裁剪和命中，`schim-pal/src/macos/{capture,window}.rs` 与 `windows/capture.rs` 提供窗口和鼠标位置 |
| 更新检查、说明与下载 | `crates/schim-app/src/updater.rs` 使用 `Update`、`Notes`、`Checksum`、`Package` | `crates/schim-pal/src/network.rs` 在每次请求开始时读取已保存的全局策略。平台的 `components.rs` 使用相同入口和 `Component` |
| 测试连接 | `crates/schim-app/src/settings_window/services.rs` 的草稿 | `network::test_connection` 向 `api.github.com` 发起 HEAD。只有自定义代理测试会清空自定义绕过列表 |
| 翻译与模型 | `crates/schim-app/src/translate.rs` 和 `translate/models.rs` | `network::ServiceRequest` 处理 `Translation`、`TranslationTest` 和 `Models`。离线引擎没有 HTTP 请求 |
| 保存和切换 | `crates/schim-app/src/config/services.rs` 的 `Changes` 和 `AppConfig` | `crates/schim-pal/src/credentials.rs` 管理系统凭据，`main.rs` 同步全局策略和激活的服务 |
| 未保存和重复操作 | `crates/schim-app/src/settings_window/feedback.rs` | `crates/schim-render/src/settings_view/{feedback,services}.rs` 渲染独占焦点的对话框、底栏和状态。限流提示见 `whats_new_view.rs` |
| 日志与导出 | `crates/schim-app/src/logging.rs` | `crates/schim-core/src/privacy.rs` 统一字段拦截、掩码和文本脱敏。日志页与复制使用同一份有界记录 |

### 截图行为

- `window_snap = true` 与旧的单击选窗兼容。首次显示可预选，键盘焦点在另一屏时，只有存在唯一预选且尚未编辑或拖动，回车才转给预选屏。移动、滚动和绘制都不再枚举窗口。
- 根据系统返回的前后顺序选取第一项。macOS 限定普通层级、可见、允许共享的窗口，排除自身和近乎全透明窗口。Windows 排除自身、桌面、隐藏、最小化、被 DWM 隐藏或标记显示保护的窗口，优先用 DWM 外框。
- 混合缩放按屏幕局部坐标换算，各屏裁剪，任一边不足 12 逻辑像素的候选不吸附。按下后两轴移动都小于 6 逻辑像素按单击处理，两轴都达到 6 时按拖拽处理，单轴过窄不误选整窗。未命中或枚举出错仍可手动框选。
- 屏幕录制权限、冻结图像和像素导出路径保持原有行为。不会恢复被遮挡的内容，不记录窗口标题。关闭吸附后不枚举候选窗口。

### 代理选择顺序

选路在 [route.rs](../../crates/schim-pal/src/network/route.rs)，传输在 [transfer.rs](../../crates/schim-pal/src/network/transfer.rs)。所有模式都以 `-q` 启动系统 curl，忽略用户 curlrc，清除子进程中大小写变体的 HTTP、HTTPS、ALL 和 NO 代理变量。跟随系统在清除之前从父进程读取并解析快照。

| 模式 | 选路和限制 |
| --- | --- |
| 直连 | 不查询系统静态代理，显式指定空代理并对所有主机禁用代理 |
| 跟随系统 | HTTPS 先查 `https_proxy`、`HTTPS_PROXY`，HTTP 只查 `http_proxy`，再查 `all_proxy`、`ALL_PROXY`。Windows 的变量名不区分大小写。无适用变量时读静态设置。`no_proxy` 优先于 `NO_PROXY`，选择系统静态代理时再合并系统例外 |
| macOS 静态设置 | 读取 `scutil --proxy`，查对应协议的服务器和端口，再查 SOCKS。HTTPS 目标可通过 HTTP CONNECT 隧道访问。支持简单主机名排除、IP、CIDR 和域名后缀等例外 |
| Windows 静态设置 | 读取当前用户 Internet Settings，解析 `ProxyEnable`、`ProxyServer` 和 `ProxyOverride`，支持按协议、SOCKS、通用代理及 `<local>`。不读取独立的 WinHTTP 服务代理 |
| 自定义 | HTTP、HTTPS、SOCKS5 和 SOCKS5H 由系统 curl 连接。代理认证随请求从系统凭据库读取，HTTPS 证书校验保持开启。域名或 IP 用逗号分隔 |
| 翻译 | 服务的 `proxy` 为空时继承全局，否则仅覆盖本服务。回环服务始终直连。切换到继承后不发送仍留在草稿里的专用代理密码 |

PAC 和自动发现不求值。只有自动配置而没有适用变量和静态地址时直连，读取到自动配置标记时记录 `auto_unsupported=true`。Linux 仅有环境变量路径。系统设置不变，浏览器和系统语言包下载由外部程序管理。Windows 手动发布页不属于应用内安装包下载。

### 翻译服务与模型来源

厂商索引由 [providers.rs](../../crates/schim-core/src/translation/providers.rs) 固定，原有 0、1、2 分别保留 Apple、Azure 和自定义兼容服务。兼容服务以 `POST /chat/completions` 发送文本，默认使用 Bearer 鉴权。厂商预设不强制 JSON 模式，自定义服务保留原来的 JSON 对象要求。查询返回的是可见模型 ID，用户需选用支持聊天的模型。空列表、未授权、格式异常或服务不支持时可以手填。

| 服务及接口资料 | 默认地址 | 模型发现 |
| --- | --- | --- |
| [DeepSeek](https://api-docs.deepseek.com/api/list-models/) | `https://api.deepseek.com` | `GET /models` |
| [Kimi / Moonshot](https://platform.kimi.ai/docs/api/list-models) | `https://api.moonshot.ai/v1` | `GET /models`，按账号所属区域调整端点 |
| [OpenAI 模型](https://platform.openai.com/docs/api-reference/models/list) 与 [聊天接口](https://platform.openai.com/docs/api-reference/chat/create) | `https://api.openai.com/v1` | `GET /models` |
| [Gemini 兼容接口](https://ai.google.dev/gemini-api/docs/openai) | `https://generativelanguage.googleapis.com/v1beta/openai` | `GET /models` |
| 千问 / 百炼的[服务地址](https://help.aliyun.com/zh/model-studio/base-url)与[模型列表](https://help.aliyun.com/zh/model-studio/list-models) | `https://dashscope.aliyuncs.com/compatible-mode/v1` | 可填业务空间地址。查询同主机 `/api/v1/models`，读取首批 20 个结果的 `output.models[].model`，其余可手填 |
| [智谱 GLM](https://docs.bigmodel.cn/cn/guide/develop/openai/introduction) | `https://open.bigmodel.cn/api/paas/v4` | 手动输入模型 ID |
| [Azure Translator](https://learn.microsoft.com/en-us/azure/ai-services/translator/text-translation/reference/v3/translate) | `https://api.cognitive.microsofttranslator.com/translate` | 订阅密钥和区域，无聊天模型选项 |
| 自定义兼容服务 | 手动输入带版本路径的 HTTPS 地址，回环可用 HTTP | `GET /models`，不支持时手填。本机免鉴权服务可留空 |

服务端返回的模型去重、排序，每页显示 6 项。兼容接口最多保留 1000 项。修改厂商、端点或密钥会丢弃之前的模型目录，防止不同账号或厂商串用。网络和模型测试均可在本机用固定响应验证，不需要真实厂商密钥。

### 配置和凭据迁移

- `service_config_version = 1`。`[network_proxy]` 是全局策略，`[translation]` 是当前服务，`[[translation_services]]` 保存其他服务。服务包含 `id`、`name`、`engine`、`model`、`url`、`region`、`target` 和可选的 `proxy`。草稿、红点和连续失败次数都不落盘。
- `credential_id` 是随机引用。macOS Keychain 和 Windows Credential Manager 中的条目与服务 ID、厂商及端点绑定，代理条目与代理地址绑定。显式换密先写新条目并读回验证，再原子更新配置，最后回收失效条目。清理失败单独提示。换地址时重新输入凭据。没有安全后端的目标平台拒绝保存凭据。
- 旧 `[translation]`、独立 `translation.toml`、旧系统凭据和受支持的 URL 认证字段在读取时迁移。显式全局配置优先。重复或不明确的认证字段、未知查询参数、无法读取的凭据等会阻止迁移。启动受阻时保留原文件，禁用自动检查，不允许覆盖原设置。检查文件和系统凭据权限后重新加载。不会自动清理用户已有的历史备份。
- 已保存的凭据不会回填到输入框。新输入按字符遮蔽，少于 9 个字符全部遮蔽，其余保留首尾各两个字符。认证、请求正文和 URL 使用 curl 的标准输入配置通道传递。翻译和模型请求不跟随重定向。对外部响应中的凭据回显进行过滤。

### 根据日志定位一次失败

先在「日志」将级别调为 Debug，重现一次，再按 `id` 串起 `network start`、`network connection` 和最终结果。默认级别下，测试和下载成功记录 Info，网络故障记录 Warn，配置读取受阻、落盘或回滚异常记录 Error。不要在日志中粘贴密钥、代理地址、截图内容或请求正文。

下面是本机代理返回 407 的脱敏记录，省略时间和模块前缀。代理已接通，隧道认证没有通过。切回直连不会解决代理账号本身的问题。

```text
[DBG] network connection (id=1, kind=ProxyTest, connected=true, tunnel=407, redirects=0, retries=Some(0))
[WARN] network failed (id=1, kind=ProxyTest, mode=System, source=env, used=proxy, bypass=false, stage=ProxyAuth, status=407, curl=Some(22), ms=49, host=api.github.com)
```

| 看到的值 | 下一步 |
| --- | --- |
| `not_started` | 请求未启动。先检查 `stage` 的配置、凭据权限、取消或进程启动结果 |
| `source=env` / `macos` / `windows` | 依次代表来自环境、macOS 静态快照、Windows 静态快照。来源不保证使用了代理，结合 `used` 和 `bypass` 判断 |
| `source=loopback` | 本机翻译端点绕过代理 |
| `used=direct` / `proxy` | curl 报告的实际路径。旧版或首跳未接通且路径无法确认时，`direct_plan` / `proxy_plan` 仅代表计划。若有跨主机重定向，`host` 和 `bypass` 描述起始请求，`used` 描述最终传输 |
| `Dns` / `ProxyDns`、`Connect` / `ProxyConnect` | 分清目标和代理，再检查各自的解析、端口或隧道 |
| `Tls` / `Timeout` | 分别检查证书、握手和网络响应时间。不可关闭证书校验 |
| `Http` / `RateLimit` / `ProxyAuth` | `curl 22` 只表示 HTTP 错误。看 `status`、`tunnel` 和 `stage`，限流时如有 `retry_in_s`，请等到建议时间再试 |
| `stage=parse` | HTTP 成功但返回的不是可用的发行列表。检查网络接管或服务状态，避免输出响应正文 |

[GitHub 的 REST API 限额说明](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api)解释了额度耗尽时可能返回的 403 和 429。Schim 只读取必要数字。根据 [curl 的 write-out 支持](https://curl.se/docs/manpage.html#-w)，7.84 起可读取限额数字，8.7 起可报告实际代理使用，8.9 起可报告重试次数。Windows 更新和下载保留最多两次传输重试，代理测试、模型查询和云翻译不自动重发。用户操作触发的重试有新请求编号。

### 复验入口

| 用例 | 命令或操作 |
| --- | --- |
| 路由、HTTP、TLS、凭据隔离与取消 | `cargo test --locked -p schim-pal network:: -- --test-threads=1`。本机监听器与系统 curl，静态代理使用合成快照，TLS 握手拒绝用例限 macOS |
| 迁移、服务、日志、提示与窗口 | `cargo test --locked -p schim-app` 和 `cargo test --locked -p schim-core`。多数凭据测试使用内存替身 |
| 原生凭据库 | 在允许使用系统凭据库的测试账号下设置 `SCHIM_TEST_NATIVE_VAULT=1`，执行 `cargo test --locked -p schim-pal -p schim-app temporary_native_vault -- --test-threads=1`。只使用随机测试条目，覆盖跨进程读取、换密、删除和本机查询 |
| 双语与深浅主题 | 设 `SCHIM_PREVIEW_DIR` 为已创建的本地目录，在有 GPU 的机器运行 `cargo test --locked -p schim-render -- service_dialog_blocks_background renders_loading_loaded_and_failed --test-threads=1`。默认只测布局与命中。产物来自应用渲染器，数据是测试样本 |
| 交互和性能 | 用受控重叠窗口验证首次预选、跨屏、单击、回车、拖动、Esc 和关闭开关。双屏分别检查物理像素。相同设备、分辨率、构建模式与采样点交替测试，冷启动与连续截图分开统计。休眠或无权限时须单列未测项 |

普通失败在第一次显示，第二次抖动 220 毫秒，最大偏移 4 逻辑像素，第三次 240 毫秒移至居中。间隔小于 250 毫秒不累计，超过 4 秒重新计数。减少动态效果时保留静态提示。Tab、Shift+Tab、方向键切换按钮，回车确认，Esc 取消。关闭或重载可同时保存两份草稿，切换服务只处理翻译页，其他页面的红点不受影响。
