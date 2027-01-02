# Workstation 架构与工程约束规范（总纲）

> **地位**：本目录（`docs/standards/`）是 **Workstation** 仓库最高优先级的工程与架构约束规范。当 [`docs/architecture/`](../architecture/layered-architecture-and-data-flow-design.md) 或 [`docs/design/`](../design/workstation-v2-design-system.md) 中的历史设计记录、阶段性总结与本规范存在冲突时，一律以本规范及自动化守卫 [`scripts/architecture_guard.py`](../../scripts/architecture_guard.py) 为准。

---

## 1. 适用范围与规范措辞

### 1.1 适用范围

本规范约束仓库内全部生产代码、设计令牌、契约文件与扩展模块：

- **`native/`**：Rust 后端工作区（9 个 crate：领域、协议、应用、基础设施、服务端/CLI/桥接及 4 个纯工具 crate）。
- **`apps/desktop/`**：纯 Rust NSH 原生 macOS 桌面客户端工作区（`workstation-desktop-core`、`workstation-ui-kit`、`workstation-desktop`）。
- **`design-system/`**：跨端设计令牌唯一事实源（`tokens.json`）及无 Node.js 生成器（`sync_tokens.py`）。
- **`clients/tern-plugin/`**：Tern Luau 薄客户端及其令牌消费产物 `tokens.css`。

### 1.2 规范措辞与执行口径

- **必须（MUST）**：强制要求。新建代码与重构代码必须无条件遵守；违反即阻塞合入。
- **严禁（MUST NOT）**：绝对禁止。任何例外必须通过 RFC 修订本规范后方可放行。
- **应当（SHOULD）**：强烈推荐。确有充分工程理由偏离时，必须在 PR 描述或代码评审记录中说明原因与回退计划。

### 1.3 存量与增量区分原则

为确保规范既严格可执行又与当前 CI 状态保持一致，本规范采用双轨制：

1. **增量零容忍**：所有**新建文件、新建接口、新建特性模块、新建 UI 视图/控件**必须立即 100% 符合本规范所有 `必须` / `严禁` 条款。
2. **存量棘轮（Ratchet）收敛**：对于已登记在 [`scripts/architecture-guard-baseline.json`](../../scripts/architecture-guard-baseline.json) 或历史巨石清单中的存量技术债，采取**只减不增**原则，通过渐进式拆分逐步清零（见 [04 · 存量巨石拆分路线与新功能准入清单](./04-refactoring-and-extension-playbooks.md)）。

---

## 2. 五大架构核心铁律（`ARCH-01` ~ `ARCH-05`）

| 编号 | 铁律名称 | 核心约束 | 验证机制 |
| --- | --- | --- | --- |
| **`ARCH-01`** | **编译期单向依赖（Strict Acyclic Crate Graph）** | 分层边界**必须**通过 Cargo Workspace Crate 依赖图物理隔离。上层适配器依赖下层抽象；**严禁**反向依赖，**严禁**在 Port 实现中通过 `Weak<AppState>` 等指针回调上层巨石状态。 | `Guard 1`（`cargo tree` 全量依赖策略） |
| **`ARCH-02`** | **纯内核与副作用隔离（Pure Core, Imperative Shell）** | `workstation-domain`、`workstation-protocol`、`workstation-desktop-core`、`workstation-ui-kit` 及独立纯工具 crate **必须**保持确定性与零副作用：**严禁**文件/网络 IO，**严禁**隐式读取 `std::env` 或 `SystemTime::now()`，**严禁**耦合异步运行时 `tokio`。 | `Guard 2`（纯源码禁用 Token 扫描） |
| **`ARCH-03`** | **强类型边界契约（Typed Contracts Everywhere）** | 跨进程（RPC / Bridge / JSON Schema）与跨层（Application ↔ Infrastructure Port）**必须**使用强类型 Rust `struct` / `enum`。**严禁**新增以裸 `serde_json::Value` 透传业务载荷的接口，**严禁**使用字符串前缀拼接或解析错误码。 | `workstation-protocol` + Schema diff + Code Review |
| **`ARCH-04`** | **表现层、控件库与业务逻辑彻底解耦（UI Re-design Readiness）** | 视觉令牌归 `design-system`，通用布局与交互控件归 `workstation-ui-kit`，无状态领域卡片归纯 Props 组件（Domain Widgets），业务视图只绑定只读 `ViewModel` 并派发强类型 `Intent`。未来推翻重设计 UI 视觉或重组工作台布局时，**不得**修改 `workstation-desktop-core` 状态机与 RPC 通信层。 | `Guard 3` + `Guard 5` + Code Review |
| **`ARCH-05`** | **开放封闭扩展（Plugin / Feature Slice Extensibility）** | 新增业务功能**必须**通过垂直特性切片（Desktop Feature Slice）或后端注册表扩展点（Agent Driver / Workflow Node Handler / Code Host Provider）接入；**严禁**继续向全局上帝对象（如 `StoreInfra`）或千行巨石文件堆砌条件分支。 | Code Review + `BUDGET-*` 行数硬预算 |

---

## 3. 全局代码体量与复杂度硬预算（`BUDGET-01` ~ `BUDGET-04`）

| 编号 | 度量维度 | 强制阈值 | 说明与拆分要求 |
| --- | --- | --- | --- |
| **`BUDGET-01`** | 生产 `.rs` 源文件行数 | **必须 `<= 500` 行**（推荐 150–350 行） | 不计入 `#[cfg(test)]` 单元测试模块（`tests.rs` 与 `tests/` 目录豁免）。当前由 `Guard 4`（`FILE_BUDGET_MAX_LINES = 500`）对 `src/` 下全部非测试生产文件强制拦截。 |
| **`BUDGET-02`** | 存量超标巨石文件（`> 800` 行） | **只减不增** | 针对存量历史大文件（如 `gitops.rs`、`drivers.rs`、`app_runtime.rs`、`task_workspace.rs`、`modals.rs`、`diff_panel.rs`、`settings.rs`、`rpc.rs`），任何触碰该文件的需求开发**必须**将新逻辑写入独立子模块或目标层，保证原文件净行数持平或下降。 |
| **`BUDGET-03`** | 服务端 RPC 路由分支行数 | **必须 `<= 18` 非空行** | `workstation-server/src/server/*` 内 `match method { ... }` 的每个分支**必须**仅做 Scope 鉴权、DTO 反序列化与委托调用。当前由 `Guard 4`（`RPC_ARM_MAX_LINES = 18`）强制拦截。 |
| **`BUDGET-04`** | 函数与 UI 组件粒度 | 业务函数 **应当 `<= 80` 行**；UI 渲染函数 **必须 `<= 120` 行** | 超过上限的渲染函数**必须**拆分为具名子组件或下沉至 `workstation-ui-kit` / Domain Widgets。 |

---

## 4. 自动化架构守卫与棘轮治理（`GOV-01` ~ `GOV-03`）

### 4.1 自动化守卫映射表

本地执行 `bash scripts/architecture-guard.sh`（已接入 `.githooks/pre-commit`、`make preflight`、`scripts/verify.sh` 与 CI）按以下六道防线强制执行：

| 防线 | 执行入口 | 强制保障内容 |
| --- | --- | --- |
| **`Guard 1`** | `scripts/architecture_guard.py --guard 1` | 全部 12 个 workspace crate 的 `Cargo.toml` 直接依赖与 `cargo tree --offline --locked` 传递依赖白黑名单校验（包含 `std-only`、零 `tokio`/`rusqlite`/`nsh-*`/`quickjs` 等约束）。 |
| **`Guard 2`** | `scripts/architecture_guard.py --guard 2` | 纯核心、协议、独立工具 crate 与 `workstation-ui-kit` 的源码级禁用 Token 扫描（`std::fs`、`std::env`、`SystemTime::now`、`rusqlite`、`tokio::`、`Store`、`rpc::` 等）。 |
| **`Guard 3`** | `scripts/architecture_guard.py --guard 3` | 桌面端表现层纯度与非 Studio 视图 Signal 写入棘轮；强制检查 `workflow_studio/` 与 `studio_modals.rs` 零 `.set(`/`.update(`，所有视图禁用裸 `nsh_base::input`、禁用无 `.accessibility_label(...)` 的纯符号按钮、禁用直接改业务 Signal。 |
| **`Guard 4`** | `scripts/architecture_guard.py --guard 4` | 服务端 RPC arm `<= 18` 行薄路由、非 `server/` 目录 `append_event()` 棘轮、零硬编码 `"task_done"` 字面量、`workstation_infrastructure` 仅限入口文件接线、`DomainError` 优先 downcast、`RpcError::internal` 默认 `retryable = false`、Desktop Studio Reducer 接线校验、`BUDGET-01` 生产 `.rs` 文件非测试行数 `<= 500` 行硬预算。 |
| **`Guard 5`** | `design-system/sync_tokens.py --check` + `unittest` | 校验 `design-system/tokens.json` 与生成产物（`tokens/generated.rs`、`clients/tern-plugin/tokens.css`）严格同步无漂移，并运行令牌生成单元测试。 |
| **`Guard 6`** | `scripts/architecture-guard.sh` 内置 + `check-version-parity.py` | 校验 3 份 `rust-toolchain.toml` 工具链固定一致（`channel`、`profile = "minimal"`、`["rustfmt", "clippy"]`）、全部 crate MSRV `rust-version` 统一且发布清单版本一致。 |
| **桌面纯度附加守卫** | `scripts/desktop-purity-check.sh` | 校验 `apps/desktop` 依赖树与源码零 `WebView` / `web_view(` / `nsh-js` / `quickjs`。 |

### 4.2 治理规则

- **`GOV-01`（棘轮基线单向收紧）**：[`scripts/architecture-guard-baseline.json`](../../scripts/architecture-guard-baseline.json) 仅记录历史存量技术债上限（`guard3_view_signal_mutations`、`guard4_oversized_rpc_arms` 和 `guard4_non_server_append_event` 均已清零）。**严禁**上调已有数值或新增豁免条目；每当重构使实际数量下降时，**必须**在同一提交中同步下调基线值或移除已清零键名以锁定收益。
- **`GOV-02`（新增 Crate 强制注册）**：在 `native/` 或 `apps/desktop/` 新增任何 workspace crate 时，**必须**在同一提交中：① 在 [`scripts/architecture_guard.py`](../../scripts/architecture_guard.py) 的 `CRATE_DEPENDENCY_POLICIES` 中注册依赖策略；② 若为纯核心/工具/UI 库 crate，在 `check_guard2_pure_sources` 注册源码禁用规则；③ 统一继承或对齐工作区 `rust-version`（MSRV）。
- **`GOV-03`（严禁绕过与弱化门禁）**：**严禁**使用 `--no-verify` 跳过 `.githooks/pre-commit`，**严禁**以 `#[allow(...)]` 压制真实 Clippy 缺陷，**严禁**通过放宽 `architecture_guard.py`、`verify.sh` 或 CI 阈值来掩盖架构退化。

---

## 5. 分册规范导航

| 分册 | 规则前缀 | 核心主题 |
| --- | --- | --- |
| [01 · 服务端分层架构、持久化与协议契约规范](./01-backend-and-protocol-constraints.md) | `SRV-*`、`PROTO-*` | 后端 9 个 Crate 职责与禁用矩阵、严禁反向 Port 回指、单一持久化与 Outbox 事务、三大插件化扩展点、DTO/Schema/错误码/安全红线 |
| [02 · 桌面客户端 MVI 状态机与垂直特性切片规范](./02-desktop-mvi-and-feature-slices.md) | `DSK-*` | 桌面端纯度边界、单向 MVI 闭环、垂直 Feature Slice 与会话隔离、线程与防乱序纪律、Workbench 注册表 |
| [03 · UI 设计系统、四层控件库与视图解耦规范](./03-ui-design-system-and-component-kit.md) | `TOK-*`、`UI-*` | UI 最小改动重设计隔离原理、L0–L3 四层设计系统、三层语义 Tokens、控件库标准清单、业务视图禁令与 UI Gallery 工作流 |
| [04 · 存量巨石拆分路线与新功能准入清单](./04-refactoring-and-extension-playbooks.md) | `SOP` / `Checklist` | 四阶段绞杀者拆分路线、Top 巨石文件落点表、三大标准开发 Playbook、提交与 Code Review 强制准入清单 |

---

## 6. 关联文档

- 仓库贡献者与 Coding Agent 入口：[`AGENTS.md`](../../AGENTS.md)
- 本地开发与离线验证指南：[`docs/guides/development.md`](../guides/development.md)
- 历史分层演进与设计背景：[`layered-architecture-and-data-flow-design.md`](../architecture/layered-architecture-and-data-flow-design.md)
