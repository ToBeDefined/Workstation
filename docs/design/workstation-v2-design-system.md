# Workstation 品牌标识、视觉体系与交互规范（v2 · Graphite & Ember）

> **版本与地位**：2026-12-30 第三轮从零设计，**现行唯一桌面视觉与交互规范**。已 1:1 落地到纯 Rust NSH 客户端 `apps/desktop`（包 `workstation-desktop`）。**主题色系统（Theme System v3+白肤）**：主行动色与门禁色严格解耦（默认「冰川青蓝」暗肤），并内置 **3 款白肤浅色皮肤 + 4 款暗肤深色皮肤共 7 套色板**，全部支持在原生客户端实时切换、跨重启记忆，原生 `Appearance::Light/Dark` 联动；HTML 设计稿与交互稿同步支持。
> **适用对象**：桌面客户端（NSH `.app` / 独立多窗口）、Tern 插件 UI 对齐参考、CLI/远程界面的视觉语言统一参考。

![品牌速览](./brand/brand-preview.png)

## 0. 交付物总览（先看这三个文件）

| 交付物 | 路径 | 说明 |
| --- | --- | --- |
| **高保真 UI 设计稿（HTML）** | [`workstation-v2-ui-design.html`](./workstation-v2-ui-design.html) | 单文件离线可打开（零 CDN / 零外部图片依赖）。包含 Logo 几何规范、色彩/字体/动效令牌、组件状态矩阵、7 张 1480×940 像素级界面设计稿（可单张切换或全部展开） |
| **可点击交互稿（HTML 原型）** | [`workstation-v2-interactive.html`](./workstation-v2-interactive.html) | 单文件离线可运行、状态机驱动的交互原型。支持一键自动演示完整闭环、门禁批准/拒绝/TOTP 提权、插话仲裁、跨 Harness 胶囊交接、真可输入终端、模拟目录池互斥争抢、可拖拽独立多窗口、实时状态机标注抽屉 |
| **品牌与规范文档（本篇）** | `workstation-v2-design-system.md` | 设计原理、精确令牌、状态机映射、交互规则、快捷键与动效参数 |
| **品牌矢量与位图母版** | `docs/design/brand/` | SVG 母版与 1024 渲染图；运行时图标在 `apps/desktop/assets/`（`AppIcon.icns`、`AppIcon.png`、`logo-mark*.svg`） |
| **设计稿 PNG 预览（7+3 张）** | `ui-previews-v2/*.png` | 7 张静态像素稿 + 3 张交互稿关键状态实拍，可在不打开 HTML 的情况下直接查看 |
| **原生 Rust 实现实拍（21 张）** | [`../screenshots/nsh/gallery.html`](../screenshots/nsh/gallery.html) | NSH 离屏 AppKit 宿主对真实 `workstation-server` 渲染的像素截图（默认「冰川青蓝」主题），用于验证「设计稿 = 实现」 |
| **原生七套主题实像素画廊** | [`../screenshots/nsh/themes/index.html`](../screenshots/nsh/themes/index.html) | 7 套主题在真实 NSH 客户端上的 12 张原图（含白肤原生浅色 Diff、浅色选择器弹窗、暗肤选择器、跨实例重启记忆验证、设置页） |
| **白肤设计稿 PNG 预览** | `./ui-previews-v2/01-light-porcelain.png`（白肤）、`./ui-previews-v2/theme-light-comparison.png`（白肤+浅色 Diff 原生拼图） | 快速直看白肤效果，不用先开 HTML |

---

## 1. 产品定位与设计理念

### 1.1 要解决的问题

本产品的核心目标是：**「发送一个任务，可以自我设计、自我分析进行最终实现，减少人工参与成本」**。用户的心智不是「打开 Diff 页 / MR 页 / 门禁页」，而是：

1. 我派出去的那个任务现在走到哪一步了？（方案设计 → 编码实现 → 独立验证 → 交付发布）
2. 它有没有卡住，要不要我拍板？（高风险门禁 Gate）
3. 它改得对不对，证据在哪？（代码 Diff、独立验收命令结果、iOS/Android 模拟器原始截图）
4. 换 harness 或换窗口继续看，现场会不会丢？（跨 Harness 上下文胶囊、常驻 `workstation-server`、多窗口共享同一 Store）

### 1.2 视觉主张：低刺激基底 + 严格语义色分工 + 可换主题主色

- **基底中性克制**：深色岩灰承载长时间代码与日志阅读（默认冰川青蓝主题为带一点冷青调的岩灰 `#10151C`；月白主题为纯中性灰 `#131416`），背景退后，不跟文字抢对比。
- **语义色分工严格，永不撞车**（v3 最重要的修正）：
  - **品牌主行动色（Accent，随主题变化）**：只负责「主行动按钮、激活子标签/节点、输入框聚焦与光标、当前选中态」。默认「冰川青蓝」使用亮冰川蓝 `#38BDF8` 配深海墨字 `#06202E`。
  - **琥珀金 `#F2B44A`（跨主题恒定）**：**专职门禁/人工裁决信号**！在 v2 中琥珀既是主按钮色又是门禁色（`#F2A33B` vs `#F2B44A` 肉眼看几乎一样），导致主按钮像警示灯；v3 让琥珀金彻底退出按钮，用户形成「看到琥珀 = 该我拍板」的条件反射。
  - **青玉绿**：只给独立验收通过、已完成、Pipeline 已完成节点。珊瑚红：只给失败、高危与拒绝/破坏性按钮。钢青：远程 WSS 辅助信息。
- **一条核心构图纪律——去盒化（De-boxing）**：页面头部与 Agent 正文回复直接落在画布上，只有可交互容器（Gate 卡、工具卡、结论条、插话 Dock、弹窗）抬升为面。
- **一个记忆点——四阶段自主闭环轨道（Pipeline Rail）**：`方案设计 → 编码实现 → 独立验证 → 交付发布` 横贯工作台头部，任务闭环卡在哪一环一眼可见。

## 2. 品牌标识：经纬织梭（Loom W）

### 2.1 比稿与取舍记录（为什么是这个造型）

第一轮出了 4 个方向并在 16–168px 多尺寸下渲染比稿：
- B「三经归一」：流线汇入箭头，实物渲染太像「登录 / Sign in 箭头」图标，淘汰。
- D「闭环穿梭」：圆环加斜杠，实物渲染太像「编辑 / 铅笔」图标，淘汰。
- C「锻砧切面」：琥珀金块负空间切 W，剪影偏购物篮/奖杯，淘汰。
- **A「经纬织梭 W」胜出**，并对 A 做三项精修：去掉悬浮碎钻（A2 中峰方孔像吊牌孔）、不做双折穿插（A3 穿插后像 N/V 断裂），最终采用 **A1 纯织带连续三折 + 左经线异色 + 中峰最高** 的纯净几何。

### 2.2 含义

- 整体字母 **W = Workstation**。
- 左侧第一折 **暖岩灰（Stone `#A99B85`）**：代表用户已有的多工程目录（`FutuClient1..N`）、多 Git 仓、多 Harness（omp / ACP）基础线程。
- 右侧连续三折 **琥珀金（Amber `#F2A33B`）**：代表 Super-agent 从目标出发，经设计、编码、验证、交付编织成的一条自主主线。
- **中峰最高**（128 参考网格中峰顶点 `y=34`，两翼端点 `y=42`，两谷 `y=90`）：像织机梭尖挑起纬线，也像向上的交付曲线。寓意「多线并发，收敛为一条上升交付」。

### 2.3 几何与留白参数

- 参考坐标系：`viewBox="0 0 128 128"`。
  - 左经线路径：`M26 42 L45 90`（`stroke-width="14"`，`stroke-linecap="round"`）。
  - 右纬线路径：`M45 90 L64 34 L83 90 L102 42`（`stroke-width="14"`，`stroke-linecap="round"`，`stroke-linejoin="round"`）。
  - **叠放顺序**：先画左经线，再画右纬线——右纬线起点 `(45,90)` 的圆头覆盖左经线终点圆帽，外轮廓无缝圆润，内部交界沿角平分线形成干净双色缝。
- **最小安全留白**：四周不小于 `1.5 × 笔画宽`（即 128 网格下 ≥ 21 单位，近似值可用标志宽度的 1/4）。
- **最小尺寸与笔画补偿**：
  - 界面内裸标志（透明底）：最小 16px；组件内常用 19–21px。
  - App 图标（带超椭圆底）：macOS Dock 最小 16px 使用**加粗笔画版**（笔画宽从 `14` 提升至 `15.5` 并略微放大图形占比，脚本内对 `≤32px` 额外乘 `1.24` 系数），保证小尺寸不发虚。

### 2.4 App 图标规范与生成方式

- **macOS HIG 比例**：1024×1024 画布中绘制 **824×824 居中圆角矩形**（四周各留 100px 边距，圆角半径 192），避免在 Dock 中比相邻图标显得过大。
- **底板**：暖墨岩对角线性渐变（左上 `#322C24` → 中 `#1E1A15` → 右下 `#13110E`）+ 中心半径 430 的暖琥珀径向光晕（alpha 0.20→0）+ 4.5px 内缘半裁高光（`#FFE2AE` alpha 0.14）+ 外部柔和落影。
- **标志**：实色描边（左 `#A99B85`，右 `#F2A33B`）+ 柔和浮起投影。
- **一键复现脚本**（无需第三方依赖，仅需 macOS 自带 `swift` 与 `iconutil`）：

```bash
swift apps/desktop/scripts/render-brand-icons.swift
# 输出到 apps/desktop/assets/：
#   AppIcon.icns（含 16,32,64,128,256,512,1024 全尺寸 PNG 档位）
#   AppIcon.png（1024×1024，运行时 Dock 图标）
#   AppIcon-512.png（512×512）
```

> 踩坑记录（给后续改图标的人）：CoreGraphics `drawLinearGradient` 必须传 `[.drawsBeforeStartLocation, .drawsAfterEndLocation]`，否则起止点垂直线外的对角三角区不填色而露出底色（看起来像角落黑三角）；不要在有阴影的 `clip` 上画渐变，直接实色 `strokePath` 最稳。

### 2.5 客户端图标接入位置（已全部生效）

1. **`.app` 包图标**：`apps/desktop/scripts/build-app.sh` 把 `AppIcon.icns` 与 `AppIcon.png` 拷入 `Contents/Resources/`，并在 `Info.plist` 写入 `CFBundleIconFile = AppIcon`（不设 `CFBundleIconName`，避免 macOS 去找不存在的 Asset Catalog）。每次打包后自动 `codesign --force --sign -` 重签并 `codesign --verify`。
2. **运行时 Dock / Cmd-Tab 图标**：`apps/desktop/src/main.rs` 的 `resolve_app_icon()` 按顺序查找 `WORKSTATION_APP_ICON` 环境变量 → `.app/Contents/Resources/AppIcon.png`（兼容裸二进制旁的 `../Resources`）→ 编译期 `CARGO_MANIFEST_DIR/assets/AppIcon.png`，传给 NSH `AppOptions.icon`。因此即使直接 `cargo run` 或覆盖 `.app` 后 LaunchServices 图标缓存未刷新，启动时 Dock 图标也立即正确显示。
3. **开发与离屏测试宿主**：`apps/desktop/nsh.json` 设置 `"icon": "assets/AppIcon.png"`，`nsh run` / `nsh test` 开发宿主同样显示新图标。

### 2.6 品牌资产文件清单

| 文件 | 用途 |
| --- | --- |
| `docs/design/brand/logo-mark.svg` | 裸标志（透明底，双色） |
| `docs/design/brand/logo-mark-on-tile.svg` | 带暖墨岩渐变底标志（文档/展示用） |
| `apps/desktop/assets/logo-mark-on-tile.svg` | **NSH 客户端专用实色底图标**（无 `<defs>` 渐变依赖，在 NSH `svg()` 中 100% 稳定） |
| `apps/desktop/assets/logo-mark.svg` | NSH 客户端专用裸标志 |
| `docs/design/brand/logo-mark-mono-light.svg` / `-dark.svg` | 单色浅字版 / 单色深字版（用于菜单栏模板图标、浅底单色印刷） |
| `docs/design/brand/logo-lockup.svg` | 横向组合标（图标 + Workstation + 副标语） |
| `docs/design/brand/app-icon.svg` | 1024 完整 App 图标矢量母版 |
| `docs/design/brand/brand-preview.png` | 品牌速览位图（本文与 README 引用） |

使用禁忌：不拉伸压扁；不改成蓝紫渐变；不加描边贴纸/强外发光；不拆分旋转单个笔画。

---

## 3. 主题色设计系统（Theme System v3 · 3 款白肤 + 4 款暗肤）

> 所有主题共享一条最高语义铁律：**「琥珀金 = 门禁待裁决」恒定不变**。变化的是品牌主行动色（Accent）与基底明暗冷暖。

### 3.1 七套色板总览

| 分组 | 预设 ID | 中文名 | 主色 / 主按钮文字色 | 画布底色 | 性格与定位 |
| --- | --- | --- | --- | --- | --- |
| ☀ 白肤 | `porcelain`（**白肤推荐**） | **瓷白冰川蓝** | 冰川蓝 `#1C74D4` / 纯白 `#FFFFFF` | 冷瓷白 `#F5F8FC` | 柔和冷白画布托纯白卡片，蓝按钮白字，白天办公与审阅最清爽 |
| ☀ 白肤 | `ivory` | **暖玉青碧** | 青碧 `#0E7C6B` / 纯白 `#FFFFFF` | 纸感暖白 `#F8F5EF` | 温润米纸白配翡翠青碧，像高级纸品手账，长时阅读不刺眼 |
| ☀ 白肤 | `frost` | **霜白曜石** | 炭黑 `#1D222B` / 纯白 `#FFFFFF` | 霜白 `#F7F8FA` | 黑白极简浅色版（与暗肤「曜石月白」互为镜像），炭黑按钮配白字 |
| 🌙 暗肤 | `glacier`（**全局默认**） | **冰川青蓝** | 冰川蓝 `#38BDF8` / 深海墨 `#06202E` | 冷岩青灰 `#10151C` | 默认暗肤：冰川蓝管主操作，琥珀金专职门禁拍板，零撞色 |
| 🌙 暗肤 | `monochrome` | **曜石月白** | 月白 `#F0F4FA` / 纯墨 `#111317` | 纯中性灰 `#131416` | 极简黑白灰暗肤：颜色只在语义状态出现 |
| 🌙 暗肤 | `copper` | **熔岩暖铜** | 赤铜橘 `#EE734A` / 暖墨 `#221007` | 暖炭 `#141312` | 暖色进阶：赤铜橘替代黄琥珀，不再与金黄门禁混淆 |
| 🌙 暗肤 | `violet` | **星云紫晶** | 薰衣草紫 `#9B8AFB` / 深紫 `#1A1238` | 紫岩灰 `#13131A` | 明亮通透的薰衣草紫，区别于旧版深靛蓝 |

![白肤与原生浅色 Diff 实像素对比](./ui-previews-v2/theme-light-comparison.png)

> 上图左 3 格是三款白肤的原生实像素会话界面，第 4 格是白肤「瓷白冰川蓝」下的**原生 `DiffView`**（通过 `set_color_scheme(Appearance::Light)` 呈现原生浅绿/浅红 Diff 行与浅色语法高亮）。全部 12 张单图见 [`../screenshots/nsh/themes/index.html`](../screenshots/nsh/themes/index.html)。暗肤 4 套拼图见 `./ui-previews-v2/theme-comparison.png`。HTML 白肤设计稿预览见 `./ui-previews-v2/01-light-porcelain.png`。

### 3.2 白肤设计要点（不是把黑底涂白，而是重建浅底层级）

1. **基底不刺眼、纯白卡片浮起**：画布用 `#F5F8FC` / `#F8F5EF` / `#F7F8FA`，纯白 `#FFFFFF` 卡片配柔和 `shadow_sm` 与浅灰蓝细描边抬升；浅色下 `hairline()` 自动用更高 alpha（0.85 vs 暗色 0.55）保证工具卡和分隔线清晰。分段控件与文件选中用 `seg_active`（浅蓝 `#DCEBFD` / 浅青 `#D3ECE6` / 浅灰 `#E3E7EE`），与各自文字色对比均 >5:1。
2. **三个主色字段角色互换（`accent` / `accent_soft` / `accent_ink`）**：
   - 暗肤主按钮是「亮底深字」：`accent` 亮（如 `#38BDF8`），`accent_ink` 深（`#06202E`）；暗底高亮文字用 `accent_soft`（`#6DD4FF`）。
   - 白肤主按钮是「深底白字」：`accent` 加深为饱和主色（`#1C74D4` / `#0E7C6B` / `#1D222B`），`accent_ink` 变为纯白 `#FFFFFF`；而 `accent_soft` 作为「主色文字」语义在白肤下变为**深主色文字**（如 `#125EC2`）。视图层只调 `accent()` / `accent_soft()` / `accent_ink()` 角色函数，无需为白肤写分支。
3. **门禁琥珀的浅底适配**：白肤 `warn` 加深为深金铜 `#9C5B00`（在画布和奶油门禁底上对比度均 >4.9:1），`gate_bg` 用温暖奶油色 `#FFF7E4` / `#FFF6DF`（暗肤仍为 `#211D14`），命令块文字通过 `code_fg()` 适配（暗肤浅米 `#EAE0CE`，白肤深墨 `#334155`）。
4. **Hover 雾面统一走 `hover_tint()`**：原先视图里散落的 `t::ac(0xFFFFFF).opacity(0.04)` 白色 hover 雾在白底上看不见，已统一替换为 `t::hover_tint(alpha)`（暗肤白色雾、白肤墨色雾），键帽底、次按钮 hover 同步适配。同时补齐了 `titlebar.rs` 的标题栏胶囊与 Omni 搜索框色板化（原先遗漏的深色硬编码已清除）。
5. **原生外观同步（`Appearance::Light`）**：`Palette` 新增 `is_light: bool`，`apply_active_theme()` 调用 `set_color_scheme(Appearance::Light)`（白肤）或 `Dark`（暗肤）。NSH 会将原生 `NSWindow.appearance` 切为 `NSAppearanceNameAqua`（左上角红绿灯按钮自动变为浅色外观），`DiffView`、Markdown、滚动条等原生组件按 `light` 令牌分支渲染。`main.rs` 启动时先 `init_from_storage()` 按已存主题设置初始 `AppOptions.appearance`，避免保存了白肤却首帧闪黑。

### 3.3 全量令牌对照（与 `apps/desktop/src/theme.rs` 一致）

**白肤 3 款（`is_light = true`）**：

| 令牌字段（Palette 字段） | Rust 函数 | 语义角色 | 瓷白冰川蓝 | 暖玉青碧 | 霜白曜石 |
| --- | --- | --- | --- | --- | --- |
| `bg` | `bg()` | 画布主底色 | `#F5F8FC` | `#F8F5EF` | `#F7F8FA` |
| `bg_side` | `bg_side()` | 侧栏 / 标题栏 | `#ECF1F8` | `#F0ECE4` | `#EFF1F5` |
| `card` | `card()` | 纯白/卡片抬升面 | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` |
| `well` | `well()` | 输入框/深井底 | `#F1F5FA` | `#F3EFE7` | `#F2F4F8` |
| `seg_active` | `seg_active()` | 分段选中 / 文件选中 | `#DCEBFD` | `#D3ECE6` | `#E3E7EE` |
| `sub_card` | `sub_card()` | 子卡 / 代码块底 | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` |
| `btn_sec` | `btn_sec()` | 次按钮底 | `#EAEFF7` | `#EFECE5` | `#ECF0F5` |
| `modal_bg` | `modal_bg()` | 弹窗 / Dock / Toast 面 | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` |
| `text` | `text()` | 主文字 | `#162235` | `#25211B` | `#14181F` |
| `text_sec` | `text_sec()` | 次级文字 | `#43536A` | `#564F44` | `#444D5C` |
| `text_muted` | `text_muted()` | 辅助文字 | `#5E6E85` | `#746A5C` | `#627080` |
| `accent` | `accent()` | **主行动按钮底色** | `#1C74D4` | `#0E7C6B` | `#1D222B` |
| `accent_hover` | `accent_hover()` | 主按钮悬停 | `#1663B8` | `#0B6657` | `#333B49` |
| `accent_soft` | `accent_soft()` | **主色文字（暗底浅字/白肤深字）** | `#125EC2` | `#0A6B5B` | `#1D222B` |
| `accent_ink` | `accent_ink()` | **主按钮文字色（暗底深字/白肤白字）** | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` |
| `driver` | `driver_color()` | 侧栏驱动标签 | `#8A5B12` | `#8C5A17` | `#6E5B3A` |
| `warn` | `warn()` | **门禁专属琥珀（白肤加深）** | `#9C5B00` | `#9C5B00` | `#9C5B00` |
| `ok / ok_soft` | `ok() / tone_color("ok")` | 独立验收（点/文字） | `#12805C` / `#0D6E4E` | `#127A56` / `#0C6947` | `#12805C` / `#0E704F` |
| `gate_bg` | `gate_card_bg()` | Gate 审批卡底色 | `#FFF7E4` | `#FFF6DF` | `#FFF7E4` |
| `code_fg` | `code_fg()` | 命令块等宽文字 | `#334155` | `#3E382E` | `#333E4D` |

**暗肤 4 款（`is_light = false`）**：

| 令牌字段（Palette 字段） | Rust 函数 | 语义角色 | 冰川青蓝 | 曜石月白 | 熔岩暖铜 | 星云紫晶 |
| --- | --- | --- | --- | --- | --- | --- |
| `bg` | `bg()` | 画布主底色 | `#10151C` | `#131416` | `#141312` | `#13131A` |
| `bg_side` | `bg_side()` | 侧栏 / 标题栏 | `#161D27` | `#191A1D` | `#1A1817` | `#191922` |
| `card` | `card()` | 纯白/卡片抬升面 | `#1C2530` | `#202125` | `#211E1C` | `#20202C` |
| `well` | `well()` | 输入框/深井底 | `#0B1017` | `#0D0E10` | `#0D0C0B` | `#0C0C12` |
| `seg_active` | `seg_active()` | 分段选中 / 文件选中 | `#17384E` | `#2C2F37` | `#352720` | `#2D2849` |
| `sub_card` | `sub_card()` | 子卡 / 代码块底 | `#17202B` | `#1A1B1F` | `#1B1917` | `#1B1B26` |
| `btn_sec` | `btn_sec()` | 次按钮底 | `#232F3D` | `#282A30` | `#2A2521` | `#262535` |
| `modal_bg` | `modal_bg()` | 弹窗 / Dock / Toast 面 | `#18212C` | `#1C1D22` | `#1E1B19` | `#1C1B28` |
| `text` | `text()` | 主文字 | `#EDF3FA` | `#F3F5F8` | `#F5F1EB` | `#F2F2FA` |
| `text_sec` | `text_sec()` | 次级文字 | `#B0BECD` | `#B7BBC4` | `#C0B8AE` | `#BDBDD4` |
| `text_muted` | `text_muted()` | 辅助文字 | `#8696A8` | `#8E939F` | `#968D81` | `#9292AE` |
| `accent` | `accent()` | **主行动按钮底色** | `#38BDF8` | `#F0F4FA` | `#EE734A` | `#9B8AFB` |
| `accent_hover` | `accent_hover()` | 主按钮悬停 | `#5CCBFC` | `#FFFFFF` | `#FB8660` | `#B0A2FF` |
| `accent_soft` | `accent_soft()` | **主色文字（暗底浅字/白肤深字）** | `#6DD4FF` | `#FFFFFF` | `#FFA07E` | `#C4B8FF` |
| `accent_ink` | `accent_ink()` | **主按钮文字色（暗底深字/白肤白字）** | `#06202E` | `#111317` | `#221007` | `#1A1238` |
| `driver` | `driver_color()` | 侧栏驱动标签 | `#D8B273` | `#B8C4D6` | `#D8B273` | `#9CC8F5` |
| `warn` | `warn()` | **门禁专属琥珀（白肤加深）** | `#F2B44A` | `#F2B44A` | `#F2B44A` | `#F2B44A` |
| `ok / ok_soft` | `ok() / tone_color("ok")` | 独立验收（点/文字） | `#34D399` / `#4FE0AB` | `#34D399` / `#4AD897` | `#3CC98A` / `#4AD897` | `#34D399` / `#4AD897` |
| `gate_bg` | `gate_card_bg()` | Gate 审批卡底色 | `#211D14` | `#211D14` | `#211D14` | `#211D14` |
| `code_fg` | `code_fg()` | 命令块等宽文字 | `#EAE0CE` | `#EAE0CE` | `#EAE0CE` | `#EAE0CE` |

### 3.4 WCAG 对比度与明暗亮度门禁（单元测试强制）

`theme.rs` 中两个色板单元测试（`cargo test` 自动执行）对全部 **7 套色板**做数学断言：

- `all_four_palettes_meet_wcag_contrast_and_zero_gate_color_collision`（遍历全部 7 套，名称保留兼容）：
  - 主按钮文字 `contrast(accent, accent_ink) ≥ 4.5`；
  - 主文字 `contrast(text, bg) ≥ 7.0`（AAA）；
  - 辅助文字 `contrast(text_muted, bg) ≥ 4.5`、主色文字 `contrast(accent_soft, bg) ≥ 4.5`、验收绿文字 `contrast(ok_soft, card) ≥ 4.5`；
  - **门禁琥珀对门禁底 `contrast(warn, gate_bg) ≥ 4.5`**、**命令文字对深井 `contrast(code_fg, well) ≥ 4.5`**、**危险文字对卡 `contrast(bad_soft, card) ≥ 4.5`**；
  - `accent != warn` 且 `accent != ok`，7 个 `id` 唯一，`theme_json()` 为合法 JSON，默认索引指向 `glacier`。
- `light_skins_have_bright_surfaces_and_dark_text_and_dark_skins_stay_dark`：断言 3 款白肤 `lum(bg) > 0.80`、`lum(card) > 0.92`、`lum(text) < 0.05`（白底深字），4 款暗肤 `lum(bg) < 0.03`、`lum(text) > 0.80`（深底浅字）。

### 3.5 原生客户端切换与持久化（7 款分组列表）

- **标题栏「●●● 主题」按钮**（`btn-theme-picker`）弹出 `modal-theme`（宽 780px）：列表按 **「白肤 · 浅色皮肤（3 款）」** 与 **「暗肤 · 深色皮肤（4 款）」** 分组展示（各带组标题），列表区固定高 590px 可平滑滚动；每张卡带原生绘制的**该主题配色迷你工作台缩略预览**（白肤卡显示浅色小窗，暗肤卡显示深色小窗）+ 色点 + Hex。弹窗顶部显示 `当前主题：xxx`，点击任意主题行立即应用并关窗。
- **设置页 → 外观主题与性能**：内嵌同样的分组列表（`close_on_select = false`），可连续点击多款白肤/暗肤实时对比而不关面板。
- **持久化与重挂载**：仍写入 `~/.workstation/desktop-theme`（值为上述任一 `id`），切换时 `theme_epoch` 驱动 `app_shell` 整树 key 重挂载 + `set_tokens` + `set_color_scheme` 同步生效；测试用 `WORKSTATION_THEME_FILE` 隔离路径。

### 3.6 HTML 设计稿与交互稿的 7 套主题支持

- **交互稿 `workstation-v2-interactive.html`**：顶部评审工具栏提供两组切换胶囊——白肤组 `白·瓷蓝` / `白·暖玉` / `白·霜黑`，暗肤组 `暗·青蓝` / `暗·月白` / `暗·暖铜` / `暗·紫晶`（外层工具栏保持恒定深色，只给内部应用容器 `#proto-app` 写 CSS 变量，避免外框变色；设置页内也有全名 7 按钮）。支持 URL 参数 `?theme=porcelain`、`?theme=ivory`、`?theme=frost` 等。交互稿内终端保留专业深色终端井与固定 ANSI 可读配色，保证任何皮肤下可读。
- **设计稿 `workstation-v2-ui-design.html`**：「2 · 主题色设计系统（3 款白肤 + 4 款暗肤）」章节展示白肤原则、原生白肤拼图、白肤 3 列卡片与暗肤 2 列卡片；下方 7 张大设计稿上方有 7 个主题切换按钮。URL 支持 `?theme=porcelain` 或 `?theme=porcelain#capture=1` 导出白肤像素图（导出 PNG 已存 `ui-previews-v2/01-light-porcelain.png`）。

## 4. 字体、间距、圆角与动效

### 4.1 字体排印

- 无衬线 UI 字体：`-apple-system, BlinkMacSystemFont, PingFang SC, sans-serif`（中文苹方，字重 400/500/600/700）。
- 等宽字体：`"SF Mono", Menlo, monospace`。**强制用于**：路径、SHA/指纹、分支名、费用/预算、轮次 `#2/4`、耗时/token 数、`⌘K` 等快捷键提示。这样数字列不会左右抖动，扫读对齐。
- 字号阶梯：

| 角色 | 字号 / 字重 / 行高 | 位置 |
| --- | --- | --- |
| 页面主标题 | `17px` / Bold(700) | `task_workspace` 任务标题（替代旧版 15px 标题） |
| 弹窗标题 | `16px` / Semibold(600) | `modal_header` |
| 卡片 / 区块标题 | `13.5px` / Semibold 或 Bold | Gate 标题（Bold 13.5）、侧栏「任务」13.5 |
| 正文 / Agent Markdown | `13px` / Regular，行高约 `20px`（1.55×） | 对话正文、插话气泡 |
| 子标签 / 侧栏任务名 | `12.5px` / Medium；侧栏任务名 `12.8px` | 下划线子标签、侧栏行标题 |
| 辅助说明 / 元信息 | `11–11.5px` / Regular 或 Medium | phase 行、快捷键、右侧状态说明 |
| 胶囊标签 | `10.5px` / Medium，`px(8) py(2)` 圆角全圆 | `status_pill_dynamic`（左侧带 5.5px 同色圆点）、`pill()` |

### 4.2 布局尺寸与圆角

- 窗口默认尺寸：`1480 × 940`；侧栏宽 `276px`（原 272px）；标题栏高 `46px`（与 `lib.rs` `TitleBarOptions.height` 一致）；底部状态栏高 `26px`。
- 主工作区水平边距统一 **`20px`**（旧版 14–16px 杂乱边距已统一）；子标签栏同样 `px(20)`。
- 圆角连续曲线 `BorderCurve::Continuous`：小按钮/输入框 `9px`，胶囊全圆，普通卡片 `10–12px`，Gate 卡 `12px`，插话 Dock / 弹窗 `14px`。
- 弹窗：窗口内覆盖层（`overlay` 66% 深墨黑底）+ `MotionPreset::ZoomIn` 弹入，ESC 逐层关闭，点击遮罩空白（原型中同样支持）可关闭非阻断弹窗。

### 4.3 动效规范（只给动作与状态变化做动画）

| 场景 | 参数 | 说明 |
| --- | --- | --- |
| 按钮/开关/子标签/输入框过渡 | `150–170ms`，`cubic-bezier(0.23, 1, 0.32, 1)` | `transition_all` / `transition_colors` |
| 按钮按下反馈 | `active scale(0.97)` + opacity 0.92 | 鼠标松开立即回弹，反馈干脆 |
| 输入框聚焦 | `160ms` 边色转 `accent()` + 2.5px 琥珀外环（22% alpha） | 键盘可达清晰焦点 |
| 键盘焦点环（非鼠标点击） | `.focus_visible` 2px 琥珀外环（70% alpha） | 仅键盘导航出现，鼠标点击不挂环 |
| Gate 审批卡推入 | `MotionPreset::FadeInDown` | 从上方淡入微降，提示「新裁决出现」 |
| 时间线新条目 | `MotionPreset::FadeInUp` | 新卡片淡入微升 |
| 弹窗出现 | `MotionPreset::ZoomIn`（0.9→1.0 + 淡入） | 聚焦当前任务上下文 |
| Toast 通知 | `SlideInUp` + 自动 3.8s 消失 | 右下浮层不挡插话框 |
| 流式输出指示点 / 运行中工具点 | `animate_pulse()`（呼吸） | 仅「正在产生内容」的点做呼吸，其它装饰一律静止 |

- **减少动态效果（Accessibility）**：系统开启 Reduce Motion 时 NSH 自动关闭非必要位移/缩放（CSS 原型也通过 `@media (prefers-reduced-motion: reduce)` 将所有动画时长归零，仅保留即时状态切换）。

---

## 5. 布局与组件规范

### 5.1 统一标题栏（`views/titlebar.rs`）

```
[侧栏开关] [图标] Workstation › 当前面包屑（任务标题或页面名）          (● 本地 UDS) [🔍 搜索或派发任务… ⌘K] [+ 新建任务(琥珀)]
```

- 左侧只保留：折叠按钮（`btn-toggle-sidebar`）、21px Logo 底图标、`Workstation` 文字、`›` 分隔、单行省略面包屑。删掉旧的 `· Super-agent` 后缀与标题栏重复状态胶囊。
- 右侧：
  - 连接胶囊（`badge-connection`）：健康绿点/远程钢青点/断连红点 + `本地 UDS` 或 `远程 WSS`，点击进入连接设置。
  - Omni 入口（`btn-omni`）：做成**搜索框外观的触发器**（深井底 `196px` 宽 + 放大镜 SVG + 占位文案「搜索或派发任务…」+ 右侧 `⌘K` kbd 键帽），比传统按钮更直观表达「搜索或命令输入」。
  - 全页唯一顶部主按钮 `+ 新建任务`（琥珀实心 + 暗字，`test_id="btn-new-task"`，侧栏不再重复放同名大按钮，侧栏右上只放 `⌘N` 键帽提示）。

### 5.2 任务侧栏（`views/task_nav.rs`）

- 顶部：`任务` + 中性计数胶囊 + 右侧 `⌘N` 键帽；下方 32px 高搜索框；下方**等宽通栏三段分段控件**（`全部` / `待审批` / `进行中`，各占 1/3，选中项暖褐底 `#2F2A22` + 浅金文字）。
- 门禁聚焦横幅（`btn-focus-gates`）：有未决门禁时出现，保留精确文案 `◆ N 个门禁待你裁决 · 一键聚焦` / 切换后 `◆ N 个门禁待你裁决 · 显示全部`（`Headless` 测试断言依赖该精确文本）。
- **任务卡片行**（去边框盒子感，选中态才显示 11% 琥珀底 + 琥珀细边）：
  - 左列 14px 状态指示列：`waiting_gate` 显示琥珀 `◆` 菱形；其它状态为 7.5px 圆点（运行/验收琥珀、完成青玉、失败珊瑚、其余灰）。小圆点不做循环闪烁，避免侧栏晃动。
  - 右主列三行：
    1. 标题（单行省略）+ 右侧**仅 `待审批` 显示琥珀胶囊**，其它状态显示相对时间（`刚刚` / `4 分钟前`），消除「圆点 + 胶囊 + phase 文案」三重重复状态；
    2. `phaseText`（或 objective 兜底）单行省略；
    3. 左侧等宽驱动标签（`#C9A56B` 暖麦色 `omp-rpc` / `ACP · Claude`）+ 右侧等宽 `#轮次/上限 · $费用`。

### 5.3 工作台头部与四阶段轨道（`views/task_workspace.rs`）

- 头部扁平无卡片框：
  - 第一行：17px Bold 标题 + 状态胶囊（带小圆点）+ 模式/Harness chip（`自主闭环 · omp-rpc`），右侧三个动作（`改动 Diff ↗`、`移动验证`、珊瑚淡底 `取消任务`）。
  - 第二行：等宽路径 + `尝试 a/b · $spent / $budget · 隔离 mode · 队列 n`。
  - 第三行（上方 1px hairline 分隔）：左侧 **Pipeline Rail**，右侧安静的 `跨 Harness` + `切回 omp` / `交给 ACP 续跑` 幽灵按钮。
- **Pipeline Rail 四阶段映射规则**（纯函数 `store_logic::mission_pipeline(status, hint)`，4 组单元测试覆盖）：

| 节点序号 | 标签 | 判定依据 |
| --- | --- | --- |
| 0 | `方案设计` | `phase_text` 或 gate 摘要含「设计/方案/规划/分析/拆解/plan/design」等提示 |
| 1 | `编码实现` | `running` 默认阶段；含「实现/编码/重构/自修复/implement」；`repairing` 也回到节点 1 `Active` |
| 2 | `独立验证` | `verifying`，或 hint 含「验证/测试/验收/verify/xcodebuild/gradlew/test -」；节点 0、1 显示 `Done` |
| 3 | `交付发布` | `waiting_gate` 且 hint 含「git push/推送/门禁/merge/交付/draft mr」时节点 3 为 `Blocked`（琥珀 `◆`） |

  - 终态：`done/succeeded/completed` → 4 节点全 `Done`（绿色 `✓` + 绿色连线）；`failed` → 目标节点 `Failed`（红色 `!`），之前 `Done`；`waiting_gate/paused/stagnated` → 目标节点 `Blocked`（琥珀 `◆`），之前 `Done`；`ready` → 节点 0 `Active`；`queued` → 全 `Pending`。
- **下划线子标签**（`sub_tabs_bar`）：去掉 5 个浮空药丸按钮，改为透明背景 + 激活项底部 2px 琥珀线 + 浅金文字，未激活为次级灰字。右侧只保留一行状态提示（有门禁时琥珀 `◆ N 个门禁待裁决 · 跨标签置顶`）。所有 `tab-session` 等 `test_id` 保持不变。

### 5.4 Gate 审批卡（跨标签置顶，`gate_card`）

- **跨标签置顶**：`gate_strip` 放在 `sub_tabs_bar` 与 `detail_router` 之间（不属于任何子标签内部），因此切到 Diff、移动验证、上下文或终端时审批卡始终在顶部可直接操作（E2E 场景 01 专门验证）。
- 视觉层级：暖 espresso 底 `#1F1B14` + 36% 琥珀边 + 圆角 12。
  1. 风险胶囊（high/critical 珊瑚 `高风险操作`，medium 琥珀）+ 13.5 Bold 问题标题；右上角等宽小字 `rev N · sha256:前12位`。
  2. `k::well()` 深井命令块：等宽 12px `#E8DCC6` 显示原始命令（如 `git push origin ...`），`select_text` 可复制。
  3. 按钮层级（对 `choices` 排序后把 `recommended` 提至首位）：
     - 含「拒 / deny / reject」→ `BtnKind::Danger`（低饱和珊瑚描边）。
     - 排序后第 0 个非拒绝项（推荐项）→ `BtnKind::Primary`（**唯一琥珀实心暗字按钮**）。
     - 其余次级许可项 → `BtnKind::Secondary`（暖灰次按钮，不再用竞争性的实心高亮按钮）。
  - 点击提交时防重放：`busy_gate` 锁定重复点击，RPC 携带 `gateId`、`choice`、`actionDigest`、`expectedRevision`；远程 WSS 模式触发 TOTP 提权流程。

### 5.5 会话时间线与插话 Dock

- 时间线无外层卡片框，直接铺在 `bg()` 当前画布底色上，自动跟随滚到底部（仅在切换任务或新条目数增加时平滑滚动 `scroll_to_end(true)`）。
- **用户气泡**：右对齐（最大宽 680px），12% 琥珀底 + 24% 琥珀边 + 圆角 14。
- **Agent 消息**：无框文档流——头部 19px Logo 底图标作为 Agent 头像 + `Agent` 浅金标签 + 右侧等宽时间戳；下方直接渲染 Markdown（表格/代码/列表由 `THEME_JSON` 提供暖色配色）。
- **流式气泡**：与 Agent 消息同一语言，头部为呼吸琥珀圆点 + 精确文本 `Agent 正在输出…`（`live_sync_test` 依赖该文案），`text_delta` 只追加到气泡不重拉时间线；持久化 `agent_message` 到达后清空气泡并合并刷新正式卡片。
- **工具折叠卡**：紧凑 10px 圆角子卡（`sub_card()`），单行头部含 `▸/▾`、状态点、等宽工具名、截断摘要与右侧小状态胶囊；失败边框转珊瑚 35% alpha，默认展开 `running || failed`；展开体为 `k::well()` 日志块。
- **验收/完成/错误/门禁结论条**：无厚色条边框，改为左侧 22px 圆形浅色图标徽章（`✓`/`✕`/`◆`/`!`）+ 6% 低透明语义底色 + 20% 同色细边，视觉更克制。
- **底部插话 Dock**：悬浮深卡（`#1C1B18`，圆角 14，`shadow_lg`），左侧 `自动 / 引导 / 打断` 分段控件 + `Turn 进行中`/`会话空闲` 状态文字，下方输入框（琥珀光标/焦点环）+ 琥珀 `发送指令` 按钮。

---

## 6. 交互流程与状态机设计

### 6.1 Super-agent 闭环状态机

```
                ┌────────────────────── 失败自修复（attempt < maxAttempts） ──────────────────────┐
                │                                                                                ▼
 [派发任务] → [方案设计] → [编码实现] → [独立验证 verifying] ──通过──→ [交付门禁 waiting_gate] ──批准──→ [交付执行/推送/MR] → [已交付 done]
                           ▲                                      │                                      │
                           └────────── 插话恢复新轮次 ── [已暂停 paused] ←────────── 拒绝门禁 ─────────┘
                                                            │                                      ▲
                                                            └──────── 门禁拒绝/超时无人工参与时不静默跳过 ──┘
```

- **减少人工参与成本的默认路径**：默认 `autonomy` + `A2` 档，能自动跑的（设计、编码、编译、独立验收、失败自修复、无头模拟器验证）全部自动跑完；只在**不可逆/外部可见动作**（如 `git push`、发布、付费高预算超支）处停下来等一次门禁批准。远程模式下高危门禁再叠加一次 TOTP 二次确认。
- 自修复循环有硬上限（`maxAttempts` 默认 4）：超过上限或语义停滞检测触发熔断，自动开 Gate 请求人工换方向，绝不无限烧钱。

### 6.2 门禁审批与远程 TOTP 提权交互

1. 用户在任意子标签看到置顶 Gate 卡，阅读风险等级、问题标题、命令原文与 `rev/digest`。
2. 点击推荐项 `批准一次`（或次级 `本任务内允许同类低风险操作`）：
   - **本地 UDS**：立即提交 `gate.resolve` → `busy_gate` 锁定按钮并显示 `正在提交裁决…` → 收到结果后 Gate 卡消失、时间线追加「门禁已裁决」结论条并自动滚到底、任务状态切回执行中、Toast `门禁已裁决，任务继续执行`。
   - **远程 WSS**：不直接放行，弹出 **TOTP 提权弹窗**（遮罩压暗背景）：
     - 显示 DPoP 设备指纹校验通过状态与当前 Scope（`operator`）；
     - 6 位数字输入框（自动过滤非数字字符，满 6 位自动提交，也支持 `⌘↵` 或按钮提交）；
     - 校验失败：弹窗触发 `Shake` 左右抖动动画 + 红字提示剩余次数（5 次上限）；连续 5 次失败冻结远程写权限并提示倒计时；
     - 校验通过：关闭弹窗并携带提权凭证重试 `gate.resolve`，Toast `TOTP 提权通过 · 门禁已裁决`。
3. 点击 `拒绝`：
   - 立即撤回未执行的高危动作（远端不发生任何写入），任务进入安全暂停态 `paused`（Pipeline 回到编码实现节点等待），时间线记录拒绝原因与操作引导。
   - 用户随后在底部插话栏输入新方向（如「不要推送，改为生成本地 patch」）按 `⌘↵` 发送，任务以新约束开启新一轮次。

### 6.3 插话（Steer）三种模式与 `⌘↵` 智能路由

- 三种模式语义：
  - `自动 auto`：当前 Turn 安全点消费队列指令（不粗暴打断正在执行的工具）。
  - `引导 steer`：注入引导约束，改变后续步骤方向。
  - `打断 interrupt`：打断当前执行转向用户新指令（在交互稿中对挂起门禁也会执行撤回）。
- 中文组字（IME）安全：组字期间 `Enter` 只确认候选词不发送；使用 `⌘↵` 显式提交杜绝误发半成品拼音。
- 全局 `mod+enter`（`When::Always`）优先级：`Omni 打开 → launch_omni` > `新建弹窗打开 → launch_from_composer` > `任务页且选中任务 → submit_steer`（纯函数在 `store_logic::resolve_mod_enter_action`，带单测；事件绑定在 `shell.rs` 的 `on_key_with`）。交互稿中还额外支持 TOTP 提权弹窗与 Draft MR 弹窗打开时 `⌘↵` 提交对应表单。

### 6.4 跨 Harness 上下文胶囊交接流程

1. 入口：`计划与上下文` → `跨 Harness 胶囊` 子页（首次进入自动触发一次预览，也可手动点 `预览胶囊`）。入口右侧常驻快速按钮 `切回 omp` / `交给 ACP 续跑`。
2. 选择目标 Harness（`omp-rpc` / `ACP · Claude` / `ACP · Codex`）→ 点 `预览胶囊` 调用 `context.preview`：展示估算 tokens（如 `估算 1,842 tokens`）与胶囊正文。
3. 胶囊内容四要素：① 目标契约与受保护验收命令；② 已证实/已证伪假设账本与关键决策；③ 工作区 Diff 变更摘要与未提交文件；④ 最近独立验收证据与自修复记录。
4. 点 `执行交接` → 调用 `thread.switchDriver` → 服务端在目标 Harness 开启/恢复线程并注入胶囊 → 界面立即更新时间线系统节点（`Harness 已切换：omp-rpc → ACP · ...`）、头部模式 chip、侧栏驱动标签，后续流式输出与新工具卡来自新 Harness。

### 6.5 移动端一体化验证交互

1. 任务头部点 `移动验证`（或子标签「移动端验证」内点运行）→ 切到验证页并启动无头流水线。
2. 运行步骤条逐条点亮：`租用空闲模拟器（不弹 Simulator.app）` → `编译 .app/.apk` → `安装并启动` → `语义点击目标控件` → `断言文本/金额并截图落盘`。
3. 左栏列出独立验收命令与历次移动验证运行（iOS / Android 分开记录状态与耗时）；右栏展示步骤状态与所选运行的截图预览，点截图弹出高清原图放大窗（ESC 关闭）。
4. 设备互斥规则：只租未启动空闲设备；检测到用户正在前台使用的模拟器绝不抢占或关闭。验证失败证据（日志 + 截图）自动回投 Agent 触发自修复。

### 6.6 多仓目录池（FutuClient1..N）与 Worktree 并存交互

- 新建任务 `工作区隔离` 提供三档：`原地 in-place` / `Worktree`（单 Git 仓推荐）/ `并行目录池 directory-pool`（多仓脚本工程推荐，如 `/Users/tbd/Git` 下的 `FutuClient1..N`）。
- 选择 `并行目录池` 时，表单内联提示「Server 自动租用空闲槽位；全部占满进入『排队等锁』，绝不写入同一目录」。
- 侧栏任务状态支持 `queued_lease`（`排队等锁`）专属文案；「资源与设备」页展示每个槽位的租约持有者、TTL 倒计时、`flock` 排他锁状态与冲突拦截日志。交互稿中提供 **「模拟并发争抢互斥测试」** 按钮：两个并发任务争抢 `FutuClient2`，任务 A 获锁、任务 B 被 `EWOULDBLOCK` 拦截（卡片红闪提示）并自动改派到空闲的 `FutuClient3`（绿框确认）。

### 6.7 独立多窗口与跨客户端同步

- 入口：侧栏底部 `独立窗口 Diff / 终端`、任务头部 `改动 Diff ↗`、Diff 工具栏 `独立窗口 ↗`。
- 桌面端通过 NSH 声明式 `app_window()` 弹出真正的 AppKit 独立原生窗口（不是网页假弹窗），与主窗口共享同一个 `Store` Signal；子窗口关闭回调同步 `diff_window_open` / `term_window_open` 标志。
- 后端常驻 `workstation-server`：关闭主窗口不影响任务推进。客户端已接入 `bridge.subscribe` + `live.subscribe` 实时推送，CLI/Tern/另一 App 窗口改动任务时本窗口 **~408ms** 内自动刷新（3s 无脏标志兜底轮询仅作订阅不可用时的保底）。

---

## 7. 全局快捷键与可访问性

| 快捷键 | 功能 | 行为细节 |
| --- | --- | --- |
| `⌘K` | Omni 快速派发 | 开关式切换；打开时关闭新建弹窗；输入框自动聚焦 |
| `⌘N` | 新建任务弹窗 | 打开时关闭 Omni；聚焦 Goal 输入框 |
| `⌘B` | 折叠/展开侧栏 | 带 `FadeInLeft` 入场动效；折叠后标题栏面包屑保留上下文 |
| `⌘↵` | 智能主提交 | Omni > 新建弹窗 >（TOTP/弹窗）> 当前任务插话 |
| `Esc` | 逐层关闭浮层 | 依次关闭：Omni → 新建弹窗 → TOTP 提权 → Draft MR → 截图放大；交互稿中随后关闭标注抽屉 |
| `1–5`（交互稿非输入态） | 切任务子标签 | 依次对应会话、Diff、移动验证、上下文、终端 |

可访问性底线：正文对比度 ≥ 4.5:1（七套色板均经单测保证 `text_muted` 对 `bg` ≥ 4.5:1）；所有按钮 `.focus_visible` 键盘焦点环；输入框 `.focus` 主色外环；图标按钮保留独立 `text()` 节点使 `app.press("text:...")` 与屏幕阅读器都能准确定位；尊重系统减少动态效果设置。

---

## 8. 交互稿使用指南与自检命令

### 8.1 给评审人（你）的 5 分钟体验路径

直接用浏览器（Chrome / Safari）双击打开：

```
docs/design/workstation-v2-interactive.html
```

1. **最省事**：点顶部琥珀色按钮 **「▶ 一键演示自主闭环」**。它会自动新建一个演示任务并自动完成「方案设计 → 流式输出 → 编码 → 第 1 轮验证失败 → 第 2 轮自修复 → 独立验收通过 → 推送门禁 → 模拟批准后推送与 Draft MR 交付」，右侧自动展开 **交互标注 / 状态机抽屉** 实时高亮当前状态节点，无需任何手动点击即可看完闭环。
2. **手动深度试**：
   - 切到默认任务 `发布 v2.4 支付网关分支`：点 `代码改动 Diff` 标签，观察 **Gate 审批卡仍然钉在顶部**；试 `Split / Unified` 切换与文件切换。
   - 点右上角 **「本地 UDS」**（连接胶囊可点击！）切到 **「远程 WSS」**，回来点 `批准一次` → 弹出 **TOTP 提权弹窗** → 先输 `000000` 看抖动报错，再点左下 `填入演示口令 482910` 看提权放行。
   - 点 `拒绝`（在另一个任务上，或重跑后）：观察任务变 `已暂停`；在底部输入「不要推送，改为生成本地 patch」按 `⌘↵` 恢复并完成本地补丁交付。
   - 打开 `计划与上下文 → 跨 Harness 胶囊`：点 `ACP · Codex` → `预览胶囊` → `执行交接`，观察驱动标签变为 `ACP · Codex` 且时间线出现交接记录。
   - 点底部 `资源与设备` → 点右上角 **「⚡ 模拟并发争抢互斥测试」**：观察 `FutuClient2` 被两个任务争抢时的红闪拦截与 `FutuClient3` 自动改派。
   - 打开 `内嵌终端`：输入 `help`、`git status`、`./verify.sh` 回车；或点底部 `独立窗口 Diff / 终端` 打开**可拖拽、可缩放、共享同一状态**的浮动子窗口（鼠标按住标题栏拖动）。
   - 键盘：`⌘K`、`⌘N`、`⌘B`、`⌘↵`、`Esc`、`1–5`、`?`（开关交互标注抽屉）全部真实响应。

### 8.2 设计稿浏览方式

打开 `docs/design/workstation-v2-ui-design.html`：
- 顶部导航跳到「4 · 高保真界面设计稿」，通过粘性标签栏逐张查看 7 张设计稿，或点「全部展开」连续滚动。
- URL 参数支持：
  - `workstation-v2-ui-design.html#screen=3` 直接打开第 3 张；
  - `workstation-v2-ui-design.html#capture=3` **纯净像素导出模式**（隐藏页面导航与说明，只留 1480×940 界面帧并紧贴左上角），供脚本重产 PNG。

### 8.3 自动化自检与重产截图命令（AI 已自行跑通）

**交互稿零依赖浏览器自测**（运行内嵌的 10 组交互断言，共 40 条：含七套主题 CSS 变量实时切换与白肤底色验证，以及第 10 组动态 DAG 工作流在线添加、追加不重跑旧节点、循环依赖拒绝且原图不变、remove bypass 自动接线、选择性重跑目标节点；另含键盘快捷键、跨标签 Gate、TOTP 正误分支、自修复、插话恢复、胶囊交接、终端、目录池互斥）：

```bash
CHROME="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
"$CHROME" --headless --disable-gpu --virtual-time-budget=20000 --dump-dom \
  "file://$(pwd)/docs/design/workstation-v2-interactive.html?selftest=1" 2>/dev/null \
  | grep -o 'SELFTEST_PASS[^<]*'
# 实测输出：SELFTEST_PASS — 全部 10 组交互流程断言通过（共 40 条断言）
```

交互稿支持的 URL 参数（便于直达特定场景审查）：
- `?state=diff` / `?state=mobile` / `?state=capsule` / `?state=dag`（动态 DAG 工作流在线编排页，推荐搭配 `&still=1`）/ `?state=pool` / `?state=omni` / `?state=drawer`：打开即处于对应状态。
- `?theme=porcelain` / `?theme=ivory` / `?theme=frost`（白肤）或 `?theme=glacier` / `?theme=monochrome` / `?theme=copper` / `?theme=violet`（暗肤）：以指定主题色打开交互稿。
- `?auto=1`：打开即自动运行一键闭环演示（可配 `&speed=0.5` 调整速度）。
- `?still=1`：关闭背景环境流式动画，便于确定性截图。

**重产设计稿 7 张 1480×940 PNG**：

```bash
CHROME="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
URL="file://$(pwd)/docs/design/workstation-v2-ui-design.html"
names=(01-task-gate-pipeline.png 02-diff-pinned-gate.png 03-mobile-verify-evidence.png \
       04-context-capsule-handoff.png 05-directory-pool-mutex.png 06-omni-launcher.png 07-remote-totp-stepup.png)
for i in $(seq 1 7); do
  "$CHROME" --headless --disable-gpu --hide-scrollbars --virtual-time-budget=1500 \
    --window-size=1480,940 --screenshot="docs/design/ui-previews-v2/${names[$((i-1))]}" "$URL#capture=$i"
done
```

**原生 Rust 客户端验证**：

```bash
cargo test --manifest-path apps/desktop/Cargo.toml -- --test-threads=1   # 28 项全部通过（20 单测 + 8 集成，含动态 DAG 纯函数与全链路 Headless 测试）
bash apps/desktop/scripts/verify-e2e.sh /tmp/workstation-gallery                 # 11 个平台测试场景全过，21 张主截图 + themes/ 下 12 张主题截图
bash scripts/verify.sh                                                  # 全仓库全离线回归（含 .icns 打包、签名、自测）
```

---

## 9. 与历史设计稿的关系

早期 TS/Tern 流程稿与 MyGo 时代界面稿已从工作树清理（保留于 Git 提交历史）。当前视觉实现请以本篇、`workstation-v2-ui-design.html`、`workstation-v2-interactive.html` 及 `docs/screenshots/nsh/` 原生实拍为准；工程侧设计令牌与控件库约束规范见 [`../standards/03-ui-design-system-and-component-kit.md`](../standards/03-ui-design-system-and-component-kit.md)。
