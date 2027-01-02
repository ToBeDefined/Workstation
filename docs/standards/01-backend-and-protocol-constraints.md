# 01 · 服务端分层架构、持久化与协议契约规范

> 所属总纲：[Workstation 架构与工程约束规范（总纲）](./README.md) · 适用范围：`native/crates/*` 与 `contracts/`

---

## 1. 服务端分层拓扑与 Crate 职责边界（`SRV-01`）

`native/` 工作区严格遵循 Clean / Hexagonal 分层，**必须**保持单向无环依赖：

```mermaid
flowchart TD
    SRV["workstation-server (RPC / CLI / Daemon / Bridge)"]
    APP["workstation-application (UseCases / Policies / Ports)"]
    DOM["workstation-domain (Entities / Reducers / Specs / DomainError)"]
    INFRA["workstation-infrastructure (SQLite Repos / UoW / Git / Mobile Adapters)"]
    PROTO["workstation-protocol (Wire DTOs / Schemas / EventEnvelope)"]
    GIT["workstation-git-cmd (std-only Hardened Git Builder)"]
    GUARD["workstation-cmd-guard (Shell Risk Analyzer)"]
    HASH["workstation-tree-hash (Git Tree OID)"]
    LOG["workstation-log-digest (Streaming Log Fingerprinting)"]

    SRV --> APP
    SRV --> PROTO
    SRV --> INFRA
    SRV --> DOM
    INFRA --> APP
    INFRA --> DOM
    INFRA --> PROTO
    INFRA --> GIT
    INFRA --> HASH
    APP --> DOM
    APP --> PROTO
    APP --> GUARD
    PROTO --> DOM
    HASH --> GIT
    SRV -.-> LOG
```

> 说明：`workstation-server` 仅在组装入口（`db.rs`、`store/mod.rs`、`app_runtime/mod.rs`）允许接线 `workstation-infrastructure` 具体适配器；`server/`、`supervisor/`、`workflow.rs` 等业务/传输模块**严禁**直接引用 `workstation_infrastructure` 或 `rusqlite`。

### 1.1 全部 9 个后端 Crate 强制边界矩阵

下表与 [`scripts/architecture_guard.py`](../../scripts/architecture_guard.py) 的 `CRATE_DEPENDENCY_POLICIES` 及 `check_guard2_pure_sources` 严格对齐：

| Crate | 核心职责 | 允许依赖 | 严禁依赖与源码禁用 Token |
| --- | --- | --- | --- |
| **`workstation-domain`** | 纯领域聚合、工作流 DAG 规约、校验/Diff/合并纯函数、状态机与 `DomainError` | `std`、`serde`、`serde_json`（辅助）、`schemars` | 禁 `rusqlite`、`reqwest`、`hyper`、`tokio*`、`nsh-*`、`std::process::Command`、`std::fs`、`std::env`、`SystemTime::now` |
| **`workstation-protocol`** | 跨端强类型 RPC DTO、事件信封 `EventEnvelope`、`TaskDonePayload`、`WireErrorPayload`、`JsonSchema` 导出 | `workstation-domain`、`serde`、`serde_json`、`schemars` | 禁 `rusqlite`、`reqwest`、`hyper`、`tokio*`、`nsh-*`、`std::process::Command`、`std::fs`、`std::env`、`SystemTime::now` |
| **`workstation-application`** | 用例服务（`*AppService`）、纯安全/驱动/策略规则、仓储与外部能力 Port trait（`UnitOfWork`、`*Repository`、`*Port`） | `workstation-domain`、`workstation-protocol`、`workstation-cmd-guard`、`serde` 等纯库 | 禁 `rusqlite`、`reqwest`、`hyper`、`tokio*`、`nsh-*`、`std::fs`、`std::env`、`SystemTime::now` |
| **`workstation-infrastructure`** | SQLite 持久化仓储、`SqliteUnitOfWork`、事务 Outbox、移动设备/构建适配器、系统时钟、本地 Git/目录池适配器 | `workstation-domain`、`workstation-application`、`workstation-protocol`、`rusqlite`、`tokio`、独立纯工具 crate | 禁 `workstation-server`、`nsh-*` |
| **`workstation-server`** | 常驻守护进程、UDS/WSS 传输、鉴权、薄 RPC 路由、Supervisor 运行时、CLI `workstation`、原生桥 `workstation-stdio-bridge` | 上述核心 crate + `tokio` | 禁 `rusqlite`（直接依赖或源码引用）、`Db::run`、任何 `workstation-desktop*` / `workstation-ui-kit` / `nsh-*` / `quickjs` |
| **`workstation-git-cmd`** | 加固的仓库作用域 Git 子进程命令构造器（`HardenedGitCommand`） | **仅 `std`（零外部依赖）** | 禁任何直接或传递依赖、禁 `serde`/`tokio`/`reqwest`/`rusqlite` 及所有 `workstation-*` crate |
| **`workstation-cmd-guard`** | Shell 命令 AST 静态风险分析器 | `tree-sitter`、`tree-sitter-bash` 等纯解析库 | 禁 `tokio*`、`nsh-*`、`rusqlite`、`reqwest`、`std::process::Command`、任何其他 `workstation-*` crate |
| **`workstation-log-digest`** | 流式大日志根因指纹与上下文压缩（纯逻辑置于 `patterns.rs` / `accumulator.rs`，文件 IO 隔离在 `io.rs`） | `memchr`、`aho-corasick` 等纯库 | 禁 `tokio*`、`nsh-*`、`rusqlite`、`reqwest`、`std::process::Command`、纯模块禁 `std::fs::File`、禁其他 `workstation-*` crate |
| **`workstation-tree-hash`** | 与 `git write-tree` 对齐的 Git tree OID 计算 | `workstation-git-cmd`、`ignore`、`sha1` 等 | 禁 `tokio*`、`nsh-*`、`rusqlite`、`reqwest`、`GitCommandProfile::commit`/`push`、禁上层业务 crate |

---

## 2. 严禁“反向 Port 回指”铁律（`SRV-02`）

**必须**严格区分真正的依赖倒置与过渡期空壳包装：

### 合规标准范式（参考 `InstanceGraphAppService` / `TemplateAppService`）

Application Service 仅依赖细粒度的 Repository Port / `UnitOfWork` 与 `Clock`，由 `workstation-infrastructure` 提供真实实现，`workstation-server` 仅负责启动时组装注入：

```rust
// workstation-application：只依赖抽象 Port（无 tokio / rusqlite / AppState）
pub struct FeatureAppService<U: UnitOfWork> {
    uow: U,
    clock: Arc<dyn Clock>,
}

// workstation-infrastructure：实现真实 SQLite + Outbox 适配器
// workstation-server/src/app_runtime/mod.rs：仅装配依赖，不写业务逻辑
let feature = FeatureAppService::new(
    SqliteUnitOfWork::new(store.db.clone(), broadcaster),
    Arc::new(SystemClock),
);
```

### 严禁新增的反模式

**严禁**在 `workstation-server`（例如 `app_runtime/mod.rs`）中继续新增持有 `Weak<AppState>` 并反向回调 `workstation_server::store::Store` 或 `state.*` 内部实现的 `Server*Port`：

```rust
// 严禁新增：看似走 Port，实则反向耦合回上层巨石 AppState
struct ServerNewFeaturePort {
    state: Weak<AppState>,
}
impl NewFeaturePort for ServerNewFeaturePort {
    fn do_work(&self) -> BoxFuture<'_, Value> { // 同时违反 ARCH-03（裸 Value）
        // upgrade Weak<AppState> -> 调回 workstation_server 内部实现
    }
}
```

GitOps 和 Mobile 适配器通过构造参数接收所需依赖。工作流、任务审批和系统操作通过 `RequestPorts` 在请求期间借用服务端句柄。后者仍依赖服务端实现，**必须**继续按 [04 · 存量巨石拆分路线](./04-refactoring-and-extension-playbooks.md) 将持久化职责迁入 `workstation-infrastructure`，将编排迁入 `workstation-application`。**严禁**向过渡适配层继续堆叠新方法。

`SqliteRepositories` 在基础设施层装配仓储和图事务管理器。服务端复用此集合中的模板仓储和 `SqliteUnitOfWork`。任务更新通过 `TaskPatch` 进入仓储，状态变更必须显式传入 `TaskStatus`。可清空字段的 `None` 表示保持原值，`Some(None)` 表示清空。

---

## 3. 单一持久化事实源与事务 Outbox 规范（`SRV-03`）

1. **单一 SQLite 写入归属**：所有新增数据库表、DDL 迁移、索引、SQL 查询及仓储实现**必须**写入 `workstation-infrastructure`。**严禁**在 `workstation-server/src/store/` 新增表结构或复杂查询；**严禁**在 `workstation-infrastructure` 以外的任何 crate 中引入 `rusqlite` 或直接调用 `Db::run`。
2. **原子 Outbox 事件提交**：任何变更持久状态且需对外广播的用例，**必须**在同一 `SqliteUnitOfWork` 事务中通过 `workstation_infrastructure::outbox::emit_event_tx`（或 `emit_event_tx_with_clock`）落盘事件，并在事务成功提交后由 `UnitOfWork` 统一调用 `EventBroadcaster` 广播。
3. **清零散装 `append_event`**：业务层与编排层**严禁**新增对 `Store::append_event(...)` 的直接调用；`Guard 4` 基线已清零。单个独立事件与批量事件共用事务写入路径。与状态变更相关的事件仍须在状态变更所在的事务内提交。
4. **强类型事件载荷**：`"task_done"` 事件**必须**统一使用 `Store::append_task_done(TaskDonePayload)`（或对应的 Outbox 强类型事件构造方法）；`Guard 4` 强制拦截 `server/`、`workflow.rs`、`supervisor/`、`store/` 中的硬编码 `"task_done"` 字面量。

---

## 4. 三大后端高扩展插件化边界（`SRV-04` ~ `SRV-06`）

为支撑未来 Agent 运行时、工作流节点与代码托管平台持续扩张，新能力**必须**按以下三个开放封闭扩展点设计：

### `SRV-04` · Agent Driver 插件接口

- OMP RPC、ACP stdio 以及未来新增的本地/云端 Agent 驱动，**必须**实现统一的驱动抽象并通过 `DriverRegistry` 按 `driver_kind` 注册与查找。
- 驱动可执行文件白名单校验、敏感路径拒绝与环境变量清洗，**必须**收口在 `workstation_application::driver_policy`。
- `supervisor/` 主状态机**严禁**耦合特定驱动的私有 JSON-RPC 帧格式或 CLI 参数拼装；驱动适配层负责将其私有流事件翻译为统一的领域事件。

### `SRV-05` · Workflow Node Handler 扩展接口

- 工作流节点类型（当前 `agent`、`command`、`mobile`、`gate` 以及未来可能新增的 `mcp_tool`、`http_hook`、`sub_workflow`、`code_review` 等）**必须**拆分为两部分：
  1. **Domain 层**：纯静态节点校验器与影响分析逻辑（无 IO）。
  2. **Application / Infrastructure 层**：按节点类型注册的节点执行器（Node Executor）。
- 新增节点类型**不得**侵入 DAG 拓扑调度器主循环（`workflow/scheduler.rs`）中不断增长的 `match kind` 大分支；调度器仅依赖统一的执行契约、超时取消与结果归并协议。

### `SRV-06` · 本地 Git 引擎与远端代码托管平台解耦

- **本地 Git 加固红线**：所有本地 Git 子进程调用**必须**通过 `workstation-git-cmd`（`HardenedGitCommand` + `GitCommandProfile`）构建，并收敛于基础设施适配器；**严禁**在业务代码中裸写 `Command::new("git")`。写操作（`commit` / `push`）默认禁用 Git hooks 与自定义 SSH 命令，仅在显式受控本地信任开关开启时放行。
- **远端代码托管抽象**：远端托管能力（当前 GitLab MR，未来 GitHub PR、Gitea 等）**必须**通过平台无关的 `CodeHostPort` trait 与标准化 DTO 隔离；**严禁**将某一托管商的专有概念或字段硬编码进核心 `Task` 聚合根或通用工作流调度逻辑。

---

## 5. 协议契约、错误语义与远程安全红线（`PROTO-01` ~ `PROTO-04`）

### `PROTO-01` · Schema 唯一事实源

- 所有公开 RPC 方法的请求 DTO、响应 DTO、错误载荷与事件信封，**必须**在 `workstation-protocol` 定义强类型 `struct` / `enum` 并派生 `Serialize`、`Deserialize`、`JsonSchema`。
- 有意修改任意 RPC 协议结构后，**必须**执行 `make update-schemas` 同步刷新 [`contracts/workstation-server-schemas.json`](../../contracts/workstation-server-schemas.json)，并确保 `bash scripts/verify.sh` 的只读 Schema `diff -u` 阶段通过。
- 客户端与服务端**严禁**各自定义近似字段结构体并靠静默 `null_to_default` 吞掉缺失必填字段；新接口的必填字段缺失必须显式反序列化失败。

### `PROTO-02` · 强类型错误链与安全重试默认

- 领域错误**必须**建模为强类型 `workstation_domain::DomainError` 枚举，经 `workstation_application::AppError` 转换为 `RpcError` / `WireErrorPayload` 导出至传输层。
- **严禁**新增依赖 `"ERROR_CODE:message"` 字符串前缀拆分来判定错误类型的代码（`store/mod.rs` 中的 `map_anyhow_err` 仅允许优先 `downcast_ref::<DomainError>()`，其字符串回退仅兼容历史遗留）。
- `RpcError::internal` **必须**保持 `retryable = false`（由 `Guard 4` 强制校验）；只有明确可自愈的瞬态错误（如 `DomainError::StorageBusy`）允许通过显式构造器（如 `RpcError::transient`）标记 `retryable = true`。

### `PROTO-03` · 默认拒绝的鉴权与 Scope 策略

- 所有新增 RPC 方法**必须**在 `workstation-server/src/server/security.rs` 显式配置最小权限 Scope，遵循默认拒绝（fail-closed）原则。
- 远程会话（非本地全权限 UDS 连接）的高危参数覆盖校验（如驱动二进制覆写、移动构建命令覆写、目录池重置命令、工作流宿主路径与命令覆写、可读写配置键白名单），**必须**集中在 `workstation_application::security_policy` 纯函数中统一拦截，并配备针对性单元测试。

### `PROTO-04` · UTF-8 字符边界与大输出安全

- 对日志、命令输出、模型流式文本进行任何截断、前缀去重或窗口裁剪时，**必须**按 UTF-8 字符边界执行（如 `floor_char_boundary` 或 `truncate_chars`），**严禁**对 `String` / `&str` 使用裸字节下标切片 `&s[..n]`，防止中文等多字节字符触发运行时 panic。
- 大体量构建/测试日志的摘要提取与根因签名，**必须**复用 `workstation-log-digest`，避免将原始巨型输出直接写入事件表或内存广播队列。
