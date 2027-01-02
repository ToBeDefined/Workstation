# Workstation 开发与构建指南

本文档面向本地开发者和贡献者，介绍环境依赖、目录结构、构建与离线自验细节、命名约定以及仓库内非 Rust 文件的用途。Git 钩子、Clippy 规则与 CI 对齐要求另见根目录 [`AGENTS.md`](../../AGENTS.md)。

## 环境依赖

- **macOS**（桌面 App 基于 AppKit / CoreText 原生渲染，CI 运行于 `macos-latest`）。
- **Rust toolchain**：固定稳定版 **`1.99.1`**（`cargo`、`rustc`、`rustfmt`、`clippy`）。仓库根目录与两个 Rust workspace 均通过 `rust-toolchain.toml`（`rust-toolchain.toml`、`native/rust-toolchain.toml`、`apps/desktop/rust-toolchain.toml`）锁定 `channel = "1.99.1"`、`profile = "minimal"` 与 `components = ["rustfmt", "clippy"]`，并在 `native/Cargo.toml`（全部 8 个子 crate 通过 `rust-version.workspace = true` 继承）与 `apps/desktop` 的 3 个 manifest 中统一声明 `rust-version = "1.99.1"`（满足 NSH `0.11.1` 的 `1.97` 最低版本要求）。如需手动升级工具链：同步修改上述 3 个 `rust-toolchain.toml` 中的 `channel`（若需提升 MSRV，同步更新 `native/Cargo.toml` 与 `apps/desktop` 3 个 `Cargo.toml` 中的 `rust-version`），随后运行 `bash scripts/architecture-guard.sh`、`make preflight` 与 `make lint` 确认格式与 `-D warnings` Clippy 全部通过后再提交。
- **`python3`**：用于 Schema JSON 校验与 Luau 测试包装器。**生产构建与测试均不需要 Node.js / npm**。
- **可选工具**：
  - `shellcheck`：`make lint` 与 pre-commit 钩子在检测到时会自动执行 Shell 静态检查。
  - Tern 二进制（默认 `/Applications/Tern.app/Contents/MacOS/tern` 或 PATH 中的 `tern`）：Tern Luau 插件测试使用。
  - `luau-lsp`：可选 Lua 类型检查，放入 `.workstation-local/tools/luau-lsp/luau-lsp` 或 PATH。
  - NSH CLI `0.11.1`：仅离屏像素 E2E 测试需要，用 `bash apps/desktop/scripts/setup-nsh-cli.sh` 安装到隔离的 `.workstation-local/tools/` 目录，不覆盖全局 `nsh`。

## 目录结构

```text
native/                  Rust workspace（Clean 分层 + 进程内安全内核）
  crates/workstation-domain/          纯领域模型、工作流规约与 MVI Reducer（零 IO / 零 SQLite / 零 NSH）
  crates/workstation-protocol/        RPC 契约 DTO、JSON Schema 与错误类型
  crates/workstation-application/     应用服务接口与 Port（仓储/驱动/时钟/ID 生成抽象）
  crates/workstation-infrastructure/  SQLite 持久化、git worktree/目录池与外部 Port 实现
  crates/workstation-server/          常驻 Server、Supervisor 闭环、DAG 引擎、移动流水线、omp RPC v2 / ACP v1 驱动、远程安全，以及 CLI `workstation` 与原生桥 `workstation-stdio-bridge`
  crates/cmd-guard/                   package `workstation-cmd-guard`：Shell 命令风险静态分析内核
  crates/tree-hash/                   package `workstation-tree-hash`：Git tree OID 计算（与 git write-tree 对齐）
  crates/log-digest/                  package `workstation-log-digest`：流式大日志根因签名与上下文压缩
apps/desktop/            NSH 纯 Rust 原生桌面 App（package `workstation-desktop`，NSH 0.11.1，零 WebView / 零 QuickJS）
  crates/workstation-desktop-core/  桌面纯 MVI Reducer / 状态映射核心（无 UI 框架依赖）
  crates/workstation-ui-kit/        跨主题纯 NSH 控件库（设计令牌、原语、复合控件，零业务与 IO 依赖）
  scripts/               build-app.sh（打包 dist/desktop/Workstation.app）、verify-e2e.sh（离屏像素 E2E）、demo_fixture.py（演示/测试数据）
design-system/           跨端设计令牌唯一事实源（tokens.json）与无 Node.js 生成器（sync_tokens.py）
clients/tern-plugin/     Tern Luau 薄插件（经原生 workstation-stdio-bridge 连 workstation-server，保留原生 UI 与窗口联动）
contracts/               workstation-server schema 导出的 JSON Schema 契约（workstation-server-schemas.json）
scripts/verify.sh        全离线一键自验（不碰屏幕、不调付费模型、不改用户配置）
scripts/run-demo.sh      一键启动带丰富演示任务的隔离 Server + NSH Workstation.app（--stop 清理）
scripts/verify-live-mobile.sh 真机无头移动流水线验证（真实编译 iOS .app 与 Android APK 并在无窗口设备跑点击断言截图）
scripts/install-local.sh 用户手动安装脚本（装 release 二进制、.app、launchd 常驻、Tern 配置）
.githooks/pre-commit     版本化 Git pre-commit 钩子（仅检查暂存区的 Rust/Shell/Python 变更）
AGENTS.md                贡献者与 Coding Agent 本地校验、钩子及 CI 对齐指南
docs/standards/          权威架构与工程约束规范（分层边界、MVI 切片、四层 UI 控件库与准入清单）
docs/                    全部设计与实施文档
```

## 架构与代码约束规范

所有新功能开发、存量模块拆分与 UI 控件/视图调整**必须**遵循 [`docs/standards/README.md`](../standards/README.md) 及其四份分册规范：

- [01 · 服务端分层架构、持久化与协议契约规范](../standards/01-backend-and-protocol-constraints.md)
- [02 · 桌面客户端 MVI 状态机与垂直特性切片规范](../standards/02-desktop-mvi-and-feature-slices.md)
- [03 · UI 设计系统、四层控件库与视图解耦规范](../standards/03-ui-design-system-and-component-kit.md)
- [04 · 存量巨石拆分路线与新功能准入清单](../standards/04-refactoring-and-extension-playbooks.md)

## 构建、打包与静态检查

```bash
# 安装版本化 Git pre-commit 钩子（配置 core.hooksPath=.githooks）
make install-hooks

# Debug 构建：workstation-server 包全部二进制 + 桌面 App workspace
make build

# 打包并签名 dist/desktop/Workstation.app（release 构建）
make app

# 格式化、格式检查与 Clippy（-D warnings）/ Shell / Python 语法检查
make fmt
make fmt-check
make lint
```

## 离线自验与测试

```bash
# 构建 + 架构守护 + workspace 测试 + Tern 插件 smoke
make test

# 完整离线自验（默认校验契约 schema 无漂移，不改写仓库文件）
make verify

# 无头 CI 对齐（跳过 Tern 验证）/ 本地无 Tern 时跳过 Stage 8
bash scripts/verify.sh --ci
bash scripts/verify.sh --skip-tern

# 有意变更 RPC schema 后刷新契约文件
make update-schemas
```

`scripts/verify.sh` 共 8 个阶段，通过时最后一行输出 `ALL_OFFLINE_VERIFICATION_PASSED`：

1. **架构与分层守护**：Cargo 依赖树纯度、UI-kit 纯度、设计 token 同步、View/Signal 边界与薄 RPC 层检查。
2. **格式与 Clippy**：`native/` 与 `apps/desktop/` 的 `rustfmt --check` 和 Clippy（`-D warnings`）。
3. **服务端构建**：构建 `workstation-server`、`workstation` 与 `workstation-stdio-bridge`。
4. **服务端测试**：`native` workspace 单元测试与集成测试（真实 SQLite WAL、git worktree、omp RPC v2 / ACP stdio、动态 DAG CAS/幂等、`SIGKILL` 崩溃恢复等）。
5. **桌面纯度门禁与测试**：确认依赖树零 `quickjs`/`nsh-js`、源码零 `web_view(` 调用；运行 `workstation-desktop-core` 与桌面测试（Headless UI、实时推送、真 PTY、UDS 断线重连、TLS WSS+DPoP+TOTP）。
6. **App 打包自检**：构建 `Workstation.app`，执行 `codesign --verify`、检查不链接 `WebKit`/`JavaScriptCore`，并运行 `.app` 二进制 `--self-test`。
7. **CLI 与契约**：通过 UDS 做 `workstation` CLI 冒烟测试，并校验 `contracts/workstation-server-schemas.json` 无漂移（`--update-schemas` 时写出更新）。
8. **Tern 插件**：Luau 插件单元测试与 `smoke`（有 `luau-lsp` 时执行 `typecheck`）；`--ci` 或 `--skip-tern` 时跳过本阶段。

离屏像素 E2E（独立于 `verify.sh`）：

```bash
bash apps/desktop/scripts/setup-nsh-cli.sh   # 首次准备隔离的 NSH 0.11.1 CLI
bash apps/desktop/scripts/verify-e2e.sh /tmp/workstation-nsh-gallery
```

该测试在真实 AppKit 离屏宿主上运行 11 个平台测试场景（`App.test.tsx`、主 E2E、主题预设与动态工作流 DAG），产出主像素截图与主题截图。

与 `.github/workflows/ci.yml` 一一对应的本地 CI 命令见 [`AGENTS.md`](../../AGENTS.md)。

## 品牌与标识命名约定

- **命名规则**：所有产品标识统一使用完整词 **`workstation` / `Workstation` / `WORKSTATION`**，不使用 `wb` 或 `ws` 品牌缩写。
  - App：`Workstation.app`；Cargo package 统一 `workstation-*`（桌面 App `workstation-desktop`，桌面核心库 `workstation-desktop-core`）。
  - CLI 与可执行文件：`workstation` / `workstation-server` / `workstation-stdio-bridge`（安装于 `~/.workstation/bin/`）。
  - RPC 方法前缀 `workstation.*`；URL scheme `workstation://`；Bundle ID `dev.workstation.superagent`；launchd Label `dev.workstation.server`。
  - 数据目录 `~/.workstation`（socket `workstation.sock`、默认数据库 `workstation-server.db`）；环境变量前缀 `WORKSTATION_*`（如 `WORKSTATION_CORE_SOCKET`、`WORKSTATION_HOME`）。
  - 引擎标识 `rust-workstation-server`；启动哨兵 `WORKSTATION_SERVER_READY`；token 前缀 `workstation_`。
  - Tern 插件 id `workstation`、自定义 agent id `workstation-omp`、Lua host op 前缀 `workstation.*`；契约 schema 文件 `contracts/workstation-server-schemas.json`。
- **保留不动的非品牌名称**：标准 WebSocket 协议 URL `ws://` / `wss://`、WebSocket 票据字段 `ws_ticket*`、npm 历史依赖名 `ws` / `@types/ws`、代码内既有的非品牌局部变量（如 `ws_url`），以及 gitignored 工具缓存目录 `.workstation-local/`。
- **旧安装自动迁移**：运行 `bash scripts/install-local.sh` 会注销并备份旧 launchd `dev.workbench.server`、将 `~/.workbench` 数据无覆盖合并迁入 `~/.workstation`、清理旧 `wb*` / `ws*` 旧二进制与陈旧 socket、迁移 Tern `plugin-data/workbench` 与 `wb-omp` / `ws-omp` agent 引用到 `workstation-omp`、unlink 旧插件 `workbench` 并 link 新插件 `workstation`、清理旧 `~/Applications/Workbench.app` 并安装 `Workstation.app`。

## 关于产品语言与仓库内少量 JS / TSX 文件

- **产品代码语言**：后端 `native/` 与桌面 App `apps/desktop` 均为 **100% Rust**；`clients/tern-plugin` 是 Tern 插件沙箱要求的 Luau 薄客户端。仓库内没有 Go 产品代码，也没有 Web 前端。
- **少量 `.test.tsx` 是什么？** 共 5 个测试驱动脚本：`apps/desktop/App.test.tsx` 以及 `apps/desktop/e2e/` 下的 `workstation_e2e.test.tsx`、`theme_presets.test.tsx`、`workflow_dynamic_e2e.test.tsx`、`workflow_studio_e2e.test.tsx`。它们是 NSH 官方测试器（`nsh test --target macos --headless`）的测试驱动脚本（只声明模拟点击/输入/截图步骤），只被测试 CLI 读取，**不会打进 `.app`，也不会在产品进程运行**；产品二进制零 JavaScript 引擎。
- **仓库里的少量 `.js` / `.mjs`？** 全部只剩两类非产品资产，已在 `.gitattributes` 标记 `linguist-vendored`：
  1. `evals/`：Super-agent 评测基准数据集中故意带 bug 的 JS 被测小工程（`src/index.js`）与评测判分脚本（`hidden-checks/*.mjs`），属于测试语料（详见 [`evals/README.md`](../../evals/README.md)），不编译也不进入运行时。
  2. `docs/design/assets/prototype-a11y.js`（及 `docs/design/*.html` 本地离线交互设计原型内联脚本，详见 [`docs/design/README.md`](../design/README.md)），仅用于浏览器离线打开设计稿查看，不参与任何产品编译与运行。
