# `docs/design/` — 品牌标识、v2 视觉设计稿与离线交互原型索引

> **现行版本**：**「经纬织梭 Loom W」品牌 + 「墨岩与琥珀 Graphite & Ember」视觉体系（3 白肤 + 4 暗肤）**，已落地到纯 Rust NSH 桌面客户端 `apps/desktop`。
>
> **工程侧强制约束**：跨端设计令牌与四层控件库重构规范见 [`../standards/03-ui-design-system-and-component-kit.md`](../standards/03-ui-design-system-and-component-kit.md)；令牌唯一事实源位于 [`../../design-system/tokens.json`](../../design-system/tokens.json)。

## 现行设计交付（双击本地打开，纯离线零 CDN）

全部四份 v2 HTML 原型复用本地离线无障碍辅助文件 `assets/prototype-a11y.css` 与 `assets/prototype-a11y.js`（零外部网络请求）：

| 交付物 | 入口 | 包含内容 |
| --- | --- | --- |
| **高保真 UI 设计稿（HTML）** | [`workstation-v2-ui-design.html`](./workstation-v2-ui-design.html) | Logo 几何规范与留白、色彩/字体/圆角/动效令牌、按钮/状态/输入/Gate/轨道组件状态矩阵、7 张 1480×940 界面设计稿（支持单张切换、全部展开与主题预览） |
| **可点击交互稿（HTML 原型）** | [`workstation-v2-interactive.html`](./workstation-v2-interactive.html) | 状态机驱动原型：自动演示闭环、门禁裁决、远程 TOTP 提权、插话仲裁、跨 Harness 胶囊预览与交接、移动验证步骤与截图放大、可输入终端、目录池互斥与多窗口演示 |
| **设计规范与交互规格文档** | [`workstation-v2-design-system.md`](./workstation-v2-design-system.md) | 品牌比稿取舍与几何参数、图标生成脚本用法、完整色板令牌对照、Pipeline 四阶段状态映射、核心交互流程与无障碍规范 |
| **工作流编排工坊设计与交互稿（HTML）** | [`workflow-studio-design.html`](./workflow-studio-design.html) | 模板/版本/草稿持久化 + 三栏可视化编排画布交互原型（支持 `?selftest=1` 自检） |
| **分层架构与数据交互设计稿（HTML）** | [`layered-architecture-data-flow.html`](./layered-architecture-data-flow.html) | 交互式四层与 Cargo Crate 浏览器、MVI 单向数据流、在途保存竞态对比器、`merge3` 三方合并演示（支持 `?selftest=1`、`?theme=porcelain`、`?only=<sectionId>`） |

> 主题色支持 **3 款白肤 + 4 款暗肤共 7 套**：可通过交互稿顶部胶囊或 `?theme=porcelain` / `ivory` / `frost`（白肤）、`glacier` / `monochrome` / `copper` / `violet`（暗肤）参数直达。

### 图片、品牌与验证资产

- **品牌资产**：[`./brand/`](./brand/)（`brand-preview.png`、`logo-mark.svg`、`logo-mark-on-tile.svg`、`logo-mark-mono-light.svg` / `-dark.svg`、`logo-lockup.svg`、`app-icon.svg`）
- **设计稿与交互稿 PNG 预览**：[`./ui-previews-v2/`](./ui-previews-v2/)（7 张静态像素稿 + 3 张交互状态预览 + 暗/浅主题对比拼图）
- **原生 Rust 客户端真实像素截图（37 张主图 + 12 张主题图）**：
  - [`../screenshots/nsh/gallery.html`](../screenshots/nsh/gallery.html)（主画廊）
  - [`../screenshots/nsh/themes/index.html`](../screenshots/nsh/themes/index.html)（3 款白肤 + 4 款暗肤）
- **真机移动验证截图证据**：[`../screenshots/mobile-live/`](../screenshots/mobile-live/)（真实 iOS / Android 模拟器验证截图与 JSON 结果）
- **运行时图标（打进 `.app` 的资源）**：位于 [`../../apps/desktop/assets/`](../../apps/desktop/assets/)（`AppIcon.icns`、`AppIcon.png`、`AppIcon-512.png`、NSH 专用实色 SVG）。重生成命令：`swift apps/desktop/scripts/render-brand-icons.swift`。

### HTML 内的 `<script>` 说明

上述 v2 HTML 原型内联了浏览器交互脚本，并共用 `docs/design/assets/prototype-a11y.css` 与 `docs/design/assets/prototype-a11y.js` 提供离线键盘导航、焦点环与对话框焦点管理。它们仅用于本地文档展示与原型交互演示，不编译、不打包进 `.app`，与纯 Rust 产品运行时完全无关。
