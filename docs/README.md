# Workstation 文档总览

本目录集中维护 **Workstation**（纯 Rust `workstation-server` 后端 + 纯 Rust NSH 原生桌面客户端）的权威架构约束规范、使用与开发指南、现行核心子系统实现文档、视觉设计交付及真实运行时验证截图。

---

## 1. `standards/` — 最高优先级架构与工程约束规范

所有新功能开发、存量重构、模块拆分与 UI 控件/视图调整**必须**以此目录为准（当其他参考文档与本目录冲突时，以本目录及 `scripts/architecture_guard.py` 为准）：

- [架构与工程约束规范（总纲）](./standards/README.md) — `ARCH-01`~`ARCH-05`、`BUDGET-01`~`BUDGET-04` 与 `GOV-01`~`GOV-03` 棘轮治理
- [01 · 服务端分层架构、持久化与协议契约规范](./standards/01-backend-and-protocol-constraints.md)
- [02 · 桌面客户端 MVI 状态机与垂直特性切片规范](./standards/02-desktop-mvi-and-feature-slices.md)
- [03 · UI 设计系统、四层控件库与视图解耦规范](./standards/03-ui-design-system-and-component-kit.md)
- [04 · 存量巨石拆分路线与新功能准入清单](./standards/04-refactoring-and-extension-playbooks.md)

## 2. `guides/` — 使用与开发构建指南

- [使用指南](./guides/user-guide.md) — 核心特性、本机安装运行、CLI 命令、动态工作流 DAG、Workflow Studio 与移动验证
- [开发与构建指南](./guides/development.md) — 环境依赖、目录结构、构建与离线自验、品牌命名约定

## 3. `architecture/` — 现行核心子系统实现参考

记录当前纯 Rust 后端与 NSH 原生桌面客户端 8 个核心子系统的实现细节与设计依据：

- [NSH 桌面工作台客户端实现文档](./architecture/nsh-desktop-client-implementation.md) — 纯 Rust NSH 客户端架构、线程纪律、能力声明与实像素自验记录
- [分层架构与数据交互设计](./architecture/layered-architecture-and-data-flow-design.md) — 2026-12-31 分层改造设计背景与 Phase 0–3 核销记录
- [线协议、订阅游标与 RPC 契约](./architecture/protocol-and-rpc-contract.md) — UDS NDJSON / WSS 帧格式、错误结构与游标订阅契约
- [Rust Super-agent 自主闭环设计](./architecture/superagent-loop-in-rust.md) — Supervisor 状态机、独立验收、防篡改与自修复机制
- [工作流编排工坊与动态工作流设计](./architecture/workflow-orchestration-studio-design.md) — Workflow Studio 领域模型、模板版本、草稿与画布设计
- [移动端一体化验证流水线与声明式 DAG 工作流](./architecture/mobile-and-workflow-pipeline.md) — iOS / Android 无头模拟器构建、断言与截图闭环
- [数据模型、SQLite 存储与防巨型表设计](./architecture/data-model-and-storage-bloat-guard.md) — SQLite PRAGMA、复合/部分索引、游标分页与自动清理
- [远程安全模型与本机 macOS 安装运行手册](./architecture/remote-security-and-macos-setup.md) — Fail-closed 传输、DPoP、TOTP 提权与 launchd 部署

## 4. `design/` — 品牌标识、v2 视觉体系与离线交互原型

- [设计交付索引](./design/README.md) — 离线 HTML 设计稿、可点击交互原型、品牌矢量资产与 PNG 预览
- [品牌标识、视觉体系与交互规范（v2）](./design/workstation-v2-design-system.md) — 经纬织梭 W 品牌规范、7 套主题色系统与组件视觉说明

## 5. `screenshots/` — 真实运行时像素截图与验证证据

- [NSH 原生桌面实拍画廊（37 张主图）](./screenshots/nsh/gallery.html) — 离屏 AppKit 宿主对真实 `workstation-server` 渲染截取
- [NSH 主题色皮肤画廊（3 白肤 + 4 暗肤，12 张）](./screenshots/nsh/themes/index.html) — 明暗切换、浅色 Diff 与持久化实拍
- [`screenshots/mobile-live/`](./screenshots/mobile-live/) — 本机真实 iOS / Android 无头模拟器验证截图与 JSON 原始结果
