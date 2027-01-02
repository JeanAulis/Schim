# 从参考产品到 Schim 的设计判断

[返回蓝图](README.md) · [打开原型](index.html)

查阅时间为 2026-12-29。以下依据官方产品说明、设计团队文章、平台指南和可访问性资料。观察限资料展示的机制，没有对竞品做可用性实测，也没有借用竞品图片、图标、文案或代码。原型里的海岸插画是专为对照画面制作的矢量样例。

## 信息架构与导航

| 来源和可复核的行为 | 转成 Schim 的设计 | 约束与检验 |
| --- | --- | --- |
| Apple [System Settings on your Mac](https://support.apple.com/guide/imac/system-settings-apda966cb8af/2025/mac/26)、[查找设置](https://support.apple.com/guide/mac-help/mchl8d10839d/mac) 与 [返回先前的设置](https://support.apple.com/guide/mac-help/go-back-to-system-settings-mchldfdf4f86/mac)。左栏维持位置感，用熟悉的词搜具体选项，向前或向后回到看过的地方 | A 在文字侧栏中固定高频组。搜“滚动”“长图”“scroll”都指向同一组。服务页进入日志后可回到草稿。更新从通用和单独入口都可达 | 七个既有页面不需要多层历史和系统规模的分类树。搜索只索引静态双语标签、别名与动作。切页不改草稿。最小窗仍看得出源码中的七个快捷键归属 |
| Microsoft [NavigationView](https://learn.microsoft.com/en-us/windows/apps/design/controls/navigationview) 说明顶栏、侧栏及随可用宽度切换的布局，底部可放次要目的地 | C 将对象和当前编辑项分开，最小宽度优先保留可编辑表单，辅助预览按需展开。A 将维护入口放到后组，保留标签 | 不将 WinUI 控件引入渲染栈，也不直接套用该控件的默认断点。使用 Schim 的 680 × 480 和 820 × 584 试排，混合 DPI 下屏幕坐标独立换算 |
| Raycast [Action Panel](https://manual.raycast.com/action-panel) 将动作约束到当前对象，首项和回车对应，右边展示键名，可搜索、进子菜单和就地录快捷键 | B 的命令检索只列当前可用动作。截图返回“复制并退出”，贴图返回“复制图片”或“完成编辑”。录键时停用搜索，Esc 只退出当前层 | 不借用 Raycast 的全局唤起键或排序算法。绑定随用户修改。要验证已有自定义键、文字输入法和双击识别，不能让隐藏菜单夺走第一次 Enter |

## 视觉层级与密度

| 来源和可复核的行为 | 转成 Schim 的设计 | 约束与检验 |
| --- | --- | --- |
| Linear 设计团队的 [How we redesigned the Linear UI](https://linear.app/now/how-we-redesigned-the-linear-ui) 和 [UI refresh](https://linear.app/changelog/2026-03-12-ui-refresh) 用不同页面和状态一起试排，统一标题、侧栏和工具区的基线，弱化导航、强化内容 | A 的图标、分组名、页标题、行标题与值列按固定基线排列。B 的日志用等宽时间与阶段列。深色层级用实色明度差。整套方案对比保持同一任务和输入 | 浅灰不能承担唯一信息。正文与次要文字都测对比。禁用、活跃、草稿、警告依靠图形与文字区分，避免每一行一个彩色徽标 |
| [VS Code Settings editor](https://code.visualstudio.com/docs/configure/settings) 按文本过滤，`@modified` 帮助找到改过的选项，设置附近提供恢复操作。[Keyboard Shortcuts editor](https://code.visualstudio.com/docs/configure/keybindings) 能按动作或键查找，并列出同键绑定 | B 可从字段、键名找到对应项。把已占用动作和作用域写在录键行旁。A 将恢复范围写清。测试“单击中键关闭”和“双击中键编辑”冲突 | “已改成非默认值”与“草稿未保存”不同。只给未提交的服务或代理草稿显示导航红点。保留既有冲突判断，禁用静默抢占。无需工作区级设置或规则编辑器 |

## 浮层、反馈与目标尺寸

| 来源和可复核的行为 | 转成 Schim 的设计 | 约束与检验 |
| --- | --- | --- |
| Apple [Toolbars](https://developer.apple.com/design/human-interface-guidelines/toolbars) 建议按功能分组，识别拥挤时的优先级。Microsoft [Command bar](https://learn.microsoft.com/en-us/windows/apps/design/controls/command-bar) 区分常用和次要命令，溢出后展示标签 | A 先分开绘制、属性、历史、后续操作与输出，宽度不足先移组。B 用带文字菜单暴露低频工具。C 分开竖向绘制和横向提交 | Schim 是自绘浮栏，需要自行计算尺寸和命中，不能假设系统自动溢出。贴图 340 宽、选区贴边和双屏负坐标都要测。优先保证取消、复制、完成 |
| CleanShot X [All Features](https://cleanshot.com/features) 的 Quick Access Overlay 可就近复制、保存、标注并调整出现位置与关闭时机。Floating Screenshots 可改变透明度、浮在其他窗口上方并穿透。[Screenshots](https://cleanshot.com/screenshots) 展示了选区、标注与长截图的连续性 | 保留截图一次复制后退出的最短路径。贴图操作只在需要时露出。录屏完成条区分保存、复制成功和复制失败。长图保留缩略图与明确的“只读”提示 | 不引入历史库、上传、常驻缩略图或第二编辑器。穿透前必须看得见恢复快捷键。多图时只操作目标窗口。不要因为换皮延长控制条常驻时间 |
| W3C [文字对比](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html)、[非文字对比](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html)、[指针目标](https://www.w3.org/WAI/WCAG22/Understanding/target-size-minimum.html)、[焦点遮挡](https://www.w3.org/WAI/WCAG22/Understanding/focus-not-obscured-minimum.html) | 借用可检查的底线。普通正文 4.5∶1，关键状态图形 3∶1，独立小目标至少留出 24 × 24 的操作空间，常用工具优先 28–32，焦点行滚入底栏上方 | WCAG 的单位和适用场景是 Web。这里将阈值用作桌面评审参考，逻辑尺寸仍须原生实测。浏览器控件语义不会自动转移给 vello，需要独立验证 VoiceOver、Narrator、键盘与系统对比度设置 |

## 如何判断这次取舍

用相同样例和初始状态对比，不依据截图风格给虚构分数。每一方向都完成下列任务。轮换展示顺序，记录首次成功、误点、菜单展开数、键盘中断和回到上次位置的难度。鼠标与键盘两组分开记录。

| 任务 | 先验证的假设 | 推翻该假设的信号 |
| --- | --- | --- |
| 关吸附、保留显示指针、改为 3 秒延时 | A 第一屏足够，低频用户容易找 | 仍需要滚过导出、先进入录屏或混淆两个倒计时 |
| 标注 → 小贴图 → 重进编辑 → 复制图片 | A 最容易预期接下来的窗口状态 | 用户把勾号当复制，或找不到退出编辑的按钮 |
| 找双击中键冲突，解除旧手势并回到原行 | B 的检索能减少定位时间 | 用户记不住名称，输入抢焦点，第一次单击误保存 |
| 编辑服务但不启用，测自定义代理，找出真实路由 | C 最适合解释对象和生效范围 | 窄屏隐藏的样例包含关键事实，或用户以为测试成功已切换 |
| GIF 暂停、MP4 停止、Windows 检查更新 | 三套设计都应遵守同一能力边界 | 任一方案出现 MP4 暂停、GIF 有声、Windows 应用内安装、误称已复制即淘汰该状态 |
