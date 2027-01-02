# 分层架构与数据交互设计（UI / 逻辑 / 数据严格分离）

> **日期**：2026-12-31（初稿设计 → 同日 Phase 0–3 实现核销）
>
> **状态**：**已实现并合入主干（Phase 0–3 全部落地）**，并配套 CI/verify 自动化架构守护与纯 Reducer 随机序列压测
>
> **现行强制约束规范**：本文记录 2026-12-31 分层改造的设计背景与 Phase 0–3 核销过程；后续所有新增代码、模块拆分与 UI 控件库的强制准入规则一律以 [`../standards/README.md`](../standards/README.md) 为准。
>
> **配套可视化设计稿**：[`../design/layered-architecture-data-flow.html`](../design/layered-architecture-data-flow.html)（交互式分层浏览器 + 竞态/误删模拟对比器，`?selftest=1` 验证内嵌 Reducer 与 merge3 模型，支持 `?theme=porcelain` 白肤与 `?only=<sectionId>` 单区块查看） · [预览 PNG](../design/layered-architecture-preview.png)
>
> **适用范围**：`native/crates/workstation-server`（Rust Core）、`apps/desktop`（NSH 原生桌面客户端）、Tern 插件 / `workstation` CLI / 未来远程客户端与 Agent 调用方
>
> **关联文档**：
> - 编排工坊实现设计：[`workflow-orchestration-studio-design.md`](./workflow-orchestration-studio-design.md)
> - 数据模型与防巨表：[`data-model-and-storage-bloat-guard.md`](./data-model-and-storage-bloat-guard.md)

---

## 1. 现状分层审计：为什么现在已经出现了「UI、逻辑、数据纠缠」的实证后果

本轮在「工作流编排工坊」完成后做了只读代码审查。功能闭环和底层测试是健全的，但从 **Clean Architecture（整洁架构）/ 六边形架构（Ports & Adapters）** 角度看，目前属于「物理文件分开了、逻辑职责没有分开」——典型表现是各文件越写越大、跨层直接改对方数据、用弱类型 JSON 字符串当进程间契约。下面每一项都有代码证据：

| 编号 | 耦合位置（实测代码证据） | 耦合方式 | 直接导致或加剧的缺陷 |
| --- | --- | --- | --- |
| **C-01 状态与逻辑巨型单文件** | `apps/desktop/src/state/workflow_studio.rs`（**2681 行**）、`state/mod.rs`（**951 行**，根 `Store` 上百个 Signal 字段跨域混在一起） | 一个 `impl Store` 里同时包含：① Signal 定义与初值；② RPC 请求 `json!` 拼装与响应解析；③ 业务规则（连线防环、dirty 判定、版本 CAS）；④ 异步回调副作用（Toast 文案、弹窗开关、定时器重置）；⑤ 撤销栈管理 | 任何回调都能改任何字段，出现「`applySpec` 回调无条件 `sw.nodes.set(...)` 覆盖在途编辑」「`saveDraft` 回调无条件清 `draft_dirty` 丢新输入」；多个 RPC 共用一个 `busy` 布尔互踩 |
| **C-02 View 直接改业务数据与跑业务计算** | `views/workflow_studio.rs`（2668 行）中 **20+ 处直接 `sig.set(...)`**（如 `:336` `c.wf_studio.right_tab.set(...)`、`:1335` `connect_from.set("")`、`:1054` `minimap_jump` 在 View 里算 `pan_x/pan_y`）；`:2467`、`:2577`、`:2588` **View 闭包里直接调 `m::compute_local_diff`**；`context_panel.rs:358-359` View 里串调 `open_composer(); launch_mode.set(...)` | UI 层绕过逻辑层直接写数据层状态、执行领域计算；界面组件可以任意读写其它业务域字段 | 同一业务操作（如「取消连线」）在按钮、快捷键、端口点击里各写一遍 `.set`，规则无法集中测试与保证一致 |
| **C-03 传输层写业务规则、基础设施层写状态机** | 服务端 `server.rs`（1491 行）：`workflow.diff`（`:1200-1213`）在 RPC arm 里算默认 `base_gv` 规则与跨版本快照读取编排；`workstation.launch`（`:570-660`）在 arm 里做模板解析、布局补全、播种运行行、写快照、`useCount` 等长串业务事务编排；`store.rs` `transact_workflow_graph`（`:1156` 起）在 SQLite 事务里做 `no-op` 业务判定与 `ready/running` 状态迁移 | Presentation（RPC 传输适配）→ Domain（业务规则）逆向跨层；Infrastructure（SQL 仓储）承担 Application（事务脚本/用例）与 Domain（状态机）职责 | `patch_task(..., "status", ...)` 在 `workflow.rs` + `supervisor.rs` 中散落 **42 处**手工改状态，出现「父状态 `done` 但图里有 pending 节点」的派生矛盾 |
| **C-04 弱类型 JSON 拼包 + 容错吞错反序列化** | 服务端 `workflow.rs` `merge_workflow_nodes` 用 `serde_json::json!` 动态拼键返回 `Vec<Value>`；`server.rs` 大量 handler 用 `params.get("...")` 手工取值拼 `Value`；桌面 `types.rs` 大面积 `#[serde(default, deserialize_with = "nd")]`（`null_to_default` 把 `null`/缺失静默转 `""`/`0`/`false`，`types.rs:5-11`） | 进程间契约没有强类型结构体与 `JsonSchema` 约束；同一份字段在 Rust 里存在 `WorkflowNodeSpec`、`WorkflowNode`、`StudioNodeSpec` **三套近似结构**，靠手写 mapper 来回转 | 服务端拼错一个键名编译器不报错，客户端 `nd` 把缺失静默吞成空字符串，UI 渲染出 `id=""` 的卡片而不是报错；新 RPC（`TemplateInput` 无 `JsonSchema`、`applySpec` 散装 `Value`）不进 `system.schemas`，调用方无法自发现 |
| **C-05 字符串前缀错误码 + 内部错误默认可重试** | `store.rs:1568-1581` `map_anyhow_err` 用 `e.to_string().split_once(':')` 把 `anyhow` 字符串前缀解析回 `INVALID_INPUT` / `VERSION_CONFLICT` 等错误码；`types.rs` `RpcError::internal` 固定 `retryable = true` | Domain 错误没有强类型枚举，通过字符串拼接跨层传递；所有未匹配前缀的错误一律归为 `INTERNAL_ERROR` 且标记 `retryable=true` | 领域错误若漏写 `"INVALID_INPUT:"` 前缀、或消息本身含冒号导致解析偏差，会被误判为「内部可重试错误」，远程客户端可能自动重试注定失败的非法参数请求 |
| **C-06 同一事件类型多种 payload 形状** | 同为 `"task_done"`：`supervisor.rs:506` 发 `{treeHash, summary}`；`supervisor.rs:1213` 发 `{summary, verificationKind,...}`；`workflow.rs:919` 发 `{summary, graphVersion}`；`update_task_status` 发整份 `TaskRecord` JSON | 事件（Event）没有统一的领域事件信封与版本化 payload schema，业务方手写 `append_event(kind, json!(...))` | 下游（桌面时间线 `timeline.rs`、Tern 插件、远程监听者）只能靠 `Value` 猜字段、取 `summary` 落空显示空文本；状态变更有时发事件有时不发，事件流不能作为状态投影的可靠事实源 |
| **C-07 无会话（Session）边界的全局可变状态** | 整个桌面客户端一个全局 `Store` 单例，`wf_studio` 是全局唯一信号集合；`all_modals` 全局挂载在 `app_shell`（主窗口），而快捷键 `KeyOptions` 默认 `KeyScope::Window` 也只绑主窗口 | UI 窗口、编辑会话（Document Session）、共享数据缓存没有区分；把「会话私有状态（正在编辑的画布、选中项、弹窗）」与「跨窗口共享状态（模板列表、实例运行态）」放在同一可变容器 | 主窗口 + 独立窗口同时编辑互相覆盖草稿；独立窗口弹窗飞到主窗口、快捷键失效；重试冲突时只改基准不改本地数据引发三方误删 |

**结论**：这些不是零散代码风格问题，而是**架构缺少「纯领域内核、用例编排层、不可变状态机 + 单向数据流、强类型边界契约、窗口/会话隔离」五个支柱**导致的系统性症状。下面的设计给出完整解决方案。

---

## 2. 目标分层架构（Clean / Hexagonal 落地到 Rust Core + NSH 桌面）

### 2.1 四层模型与严格单向依赖

```
┌──────────────────────────────────────────────────────────────────────────┐
│ Layer 4 · Presentation（表现层）                                           │
│ 桌面：NSH View（.rs）/ 画布 Painter / 组件库 / Modal Host / 快捷键绑定         │
│ CLI：ws 参数解析与文本/JSON 格式化；Tern：Luau 视图渲染                         │
│ 职责：把 UI 事件翻译成强类型 Intent 发出；订阅只读 ViewModel 渲染；绝不改业务状态 │
└───────────────────────────────┬──────────────────────────────────────────┘
                                │ 只传 Intent / 读 ViewModel
                                ▼
┌──────────────────────────────────────────────────────────────────────────┐
│ Layer 3 · Application（应用/用例层）                                        │
│ 桌面：StudioSession Reducer (state, event)->(state,effects)、SessionManager、│
│       UseCase Service（执行 Effect：调 Transport Port、调度防抖 Timer）      │
│ Core：TemplateAppService、InstanceGraphAppService（编排用例、定义事务边界、    │
│       组装 DomainEvent）、仓储与传输 Port trait（依赖倒置，接口在此层定义）     │
│ 职责：编排业务流程、控制副作用、维护会话状态机；不包含 SQL、NSH、HTTP/UDS 细节  │
└───────────────────────────────┬──────────────────────────────────────────┘
                                │ 只调用 Domain 纯函数 / 实现 Port trait
                                ▼
┌──────────────────────────────────────────────────────────────────────────┐
│ Layer 2 · Domain（领域内核 · 纯 Rust）                                       │
│ 聚合与值对象：WorkflowGraph、NodeSpec、TemplateBlueprint、GraphLayout、       │
│   Revision/CAS、GraphVersion 版本值对象、RunStatus 状态枚举                  │
│ 纯函数规则：validate_dag、preflight、plan_apply、plan_mutate、diff、          │
│   merge3(base,local,remote)、derive_task_status、状态机转移表、变量插值        │
│ 类型：DomainError（强类型错误枚举）、DomainEvent（领域事件枚举）               │
│ 依赖：仅 std + serde + schemars（serde 仅用于 DTO 映射也可抽离；禁 tokio/      │
│       rusqlite/nsh/文件系统/环境变量/当前时间 SystemTime::now() —— 时间通过参数传入）│
└──────────────────────────────────────────────────────────────────────────┘
                                ▲ 被 Infrastructure 实现其接口（依赖倒置）
┌──────────────────────────────────────────────────────────────────────────┐
│ Layer 1 · Infrastructure（基础设施与适配器）                                 │
│ Core：SQLite Repository 实现（SqliteTemplateRepo / SqliteGraphRepo /          │
│       SqliteIdempotencyRepo）、SqliteUnitOfWork（事务执行器）、执行器适配      │
│       （tokio 子进程 / driver spawn / mobile verify）、Outbox 广播器           │
│ 桌面：NSH SignalStore 适配器（把不可变 State 快照绑定到 NSH Signal 做订阅）、   │
│       RpcTransport 实现（UDS / TLS WSS+DPoP）、Clock/Timer 实现                │
│ 职责：把 Port 接口落到具体 IO 技术；不写业务判断                              │
└──────────────────────────────────────────────────────────────────────────┘
```

### 2.2 编译期强制分层：用 Cargo Crate 边界替代口头约定

现在 `native/crates/workstation-server` 和 `apps/desktop` 各自都是单 crate、模块全 `pub`，编译器无法阻止 `views` 直接调 `store.db` 或 `domain` 引用 `rusqlite`。建议直接拆成**有 Cargo 依赖约束的 crate**（Rust 最可靠的分层手段就是 crate 依赖图）：

#### Core 侧 workspace（`native/Cargo.toml`）

| 目标 Crate | 包含内容 | `Cargo.toml` 允许依赖 | 禁止依赖 |
| --- | --- | --- | --- |
| **`workstation-domain`** | `workflow` 图/节点/模板/布局/快照模型、`GraphOp`、`plan_apply`、`plan_mutate`、`diff`、`preflight`、`merge3`、任务/节点状态机 `derive_task_status` 与 `reduce_node_transition`、`DomainError`、`DomainEvent`、`PatchValue<T>` | `serde`、`serde_json`（仅 DTO 序列化辅助）、`schemars` | `tokio`、`rusqlite`、`reqwest`、任何 `ws-*` 上层 crate |
| **`workstation-application`** | 用例服务（`TemplateAppService`、`InstanceGraphAppService`）、Port trait（`TemplateRepo`、`GraphRepo`、`IdempotencyStore`、`EventOutbox`、`UnitOfWork` 事务闭包接口）、命令/查询 DTO（`CreateTemplateCmd`、`ApplyGraphCmd` 等） | `workstation-domain`、`serde`、`schemars`、`async-trait` | `rusqlite`、`tokio::fs`/`process`（可依赖 `tokio` 的 sync 原语或抽象 clock）、`nsh` |
| **`workstation-infrastructure`** | SQLite 各 Repo 实现、SQL 事务与 `emit_event` outbox 持久化、迁移 DDL、进程/移动验证/文件探测适配器 | `workstation-domain`、`workstation-application`、`rusqlite`、`tokio` | 反向被 domain 依赖 |
| **`workstation-server`**（薄壳） | `server.rs` RPC 路由（DTO 反序列化、scope 鉴权、调用 AppService、DTO 序列化）、`supervisor.rs` 进程闭环、auth、bridge/wss、CLI `workstation` | 以上三者 + `tokio` | 不直接拼 SQL（除启动迁移入口调 infra），不在 arm 里写业务分支 |

#### 桌面侧 workspace（`apps/desktop` 或 `crates/desktop-core`）

| 目标 Crate / 模块 | 包含内容 | 允许依赖 | 关键收益 |
| --- | --- | --- | --- |
| **`workstation-desktop-core`**（**纯 Rust 新 crate，零 NSH 依赖**） | 桌面领域类型与 Mapper、强类型 Intent / Event 枚举、`StudioSessionReducer`（纯函数 `(state, event) -> (state, effects)`）、`SessionManager`（多会话路由）、保存状态机、`merge3`、ViewModel 构建器、全部 Port trait（`RpcGateway`、`Clock`、`Scheduler`） | `workstation-domain`（或共享协议 crate `workstation-protocol`）、`serde`、`schemars` | **业务逻辑 100% 不依赖 `nsh-core`**：几千组状态机随机序列测试毫秒级跑完，不需要 `nsh_engine::Headless` 睡 12 秒真实时间；同时可供未来其它前端复用 |
| **`workstation-protocol`（共享契约 crate，可选但强烈推荐）** | 所有 Wire DTO（请求/响应/事件 payload）+ `JsonSchema` 导出清单 | `serde`、`schemars` | Core、桌面、CLI、测试共用同一套 DTO，杜绝两端各写一套 struct 字段漂移 |
| **`apps/desktop`**（薄 NSH 壳 crate） | `views/`（纯 View + Intent dispatch）、`adapters/nsh_signals.rs`（把 State 快照映射到 NSH Signal 绑定）、`adapters/rpc_gateway.rs`（把 `workstation-desktop-core` 的 `RpcGateway` Port 落到 UDS/WSS）、`adapters/scheduler.rs`（落到 NSH `set_interval` / `spawn`） | `workstation-desktop-core`、`workstation-protocol`、`nsh-core`、`nsh-base` | `views` 里不再有任何业务计算或 `.set` 改业务状态 |

> **过渡期务实说明**：如果不想立刻拆 Cargo workspace（担心改动面大），Phase 1 也可先在 `apps/desktop/src/core/` 内建纯 Rust 子模块并用 `scripts/architecture-guard.sh` 静态检查 `core/` 下禁止 `use nsh_`、`use crate::state`、`use crate::rpc`，效果等价；但**长期推荐拆成 `workstation-desktop-core` 独立 crate**，让 Cargo 在编译期强制保证。

---

## 3. 桌面端：MVI 单向数据流 + 纯函数 Reducer + 显式 Effect

### 3.1 核心数据流（永不回流、永不交叉写）

```
用户操作（点击/输入/拖拽/快捷键/定时器tick）
   │
   ▼  ① UI 只做一件事：构造 Intent（不执行逻辑）
┌─────────────┐
│   Intent    │  AddNode{kind} / Connect{from,to} / EditField{field, value} /
└──────┬──────┘  SaveDraftRequested / PublishRequested{note} / ApplyRequested{start}
       │ dispatch(intent)
       ▼  ② 纯函数 Reducer 把 Intent 翻译成领域状态变更 + 副作用描述（零 IO！）
┌────────────────────────────────────────────┐
│ reduce(state: &State, msg: Msg) -> (State, Vec<Effect>) │  ← 内部消息 Msg 与外部 Intent 统一或分开枚举
└──────┬─────────────────────────────────────┘
       │ ③ 产生新的不可变 State 快照 → 通知 NSH 适配层批量绑定更新 ViewModel
       │ ④ 返回的 Vec<Effect> 交给 EffectRunner（Infrastructure/Application 边界执行）
       ▼
┌──────────────────────────────────────────────┐
│ EffectRunner：RpcGateway.call(req) / Scheduler │  ← 副作用只在这里发生
└──────┬───────────────────────────────────────┘
       │ ⑤ 副作用完成后不直接改 State！而是投递一个强类型 Event（Msg）回 dispatch 队列
       ▼
   回到 reduce(state, Event::DraftSaved{...}) —— 由 Reducer 统一根据状态机裁决是否采纳
```

### 3.2 强类型 `Intent`、`Event`、`Effect` 契约（核心代码骨架）

用 **enum + 纯函数 Reducer** 替代现在 2681 行里散布的 `rpc_silent` 闭包回调。所有会修改状态的路径都收敛到唯一的 `reduce` 函数，可以用静态审查和穷举测试保证一致性：

```rust
// workstation-desktop-core/src/studio/intent.rs（Application 层，纯类型无 IO）
pub enum StudioIntent {
    SelectTemplate { template_id: String },
    NewTemplate,
    AddNode { kind: NodeKind, anchor: AnchorPolicy },
    ConnectPorts { from: NodeId, to: NodeId },
    RemoveNodeRequested { node_id: String, confirmed: bool },
    EditNodeField { node_id: String, field: NodeFieldEdit }, // NodeFieldEdit 是强类型 enum，不是 patch JSON
    RenameNode { node_id: String, new_id: String },
    MoveNode { node_id: String, to: Point, commit_undo: bool },
    Undo, Redo,
    SaveDraft { force: bool, silent: bool },
    PublishTemplate { note: String, expected_head: i64 },
    ApplyInstance { start: bool, policy: ApplyConfirmPolicy },
    RebaseAndMerge,                 // 明确表达「三方合并」而不是覆盖 base_version
    ResolveMergeConflict { resolution: MergeResolution },
    SelectTemplateTab(TemplateTab), // UI 状态切换也走 Intent，View 不再 sig.set(...)
    DismissModal(ModalKind),
}

// 内部事件（副作用返回、时钟 tick、服务端推送全部转成 Event/Msg 进入同一 reduce）
pub enum StudioEvent {
    Intent(StudioIntent),
    DraftSaveCompleted { session_id: SessionId, sent_local_rev: u64, result: Result<DraftSavedDto, WireError> },
    ApplyCompleted { session_id: SessionId, sent_local_rev: u64, result: Result<ApplyGraphResp, WireError> },
    LayoutSaveCompleted { session_id: SessionId, sent_local_rev: u64, result: Result<(), WireError> },
    AutosaveTick { now_ms: u64 },
    RemoteGraphPushed { task_id: String, remote: GraphSnapshotDto }, // 服务端事件推送或轮询快照
}
```

**为什么这比闭包回调强？**
1. `DraftSaveCompleted` 携带 `sent_local_rev`（发出请求那一刻的本地编辑修订号 `state.local_revision`）。Reducer 收到它时执行纯函数判断：

```rust
// Reducer 中的处理（纯函数，一目了然，可穷举测试）：
StudioEvent::DraftSaveCompleted { sent_local_rev, result: Ok(dto), .. } => {
    state.draft_updated_at = Some(dto.updated_at);
    state.in_flight_draft = None;
    match state.sync_draft_after_save(sent_local_rev) {
        // 不变量：只有 local_revision == sent_local_rev 才允许从 Dirty 转 Clean！
        // 在途期间用户又打字（local_revision > sent_local_rev）→ 仍是 Dirty，Effect 立即排下一次保存。
        SyncDecision::Clean => (state.clean_draft(), vec![]),
        SyncDecision::StillDirty => {
            state.mark_dirty_needs_resave();
            (state, vec![Effect::ScheduleAutosave { after_ms: 0 }])
        }
    }
}
```
    对比现在 `state/workflow_studio.rs:903-905` 无条件 `draft_dirty.set(false)`：**状态机用不变量保证绝不丢更新，而不是靠程序员每次记得加 if**。

2. 撤销栈也属于 Reducer 内部实现细节：只有领域变更类 Intent 会生成 undo 快照（`EditNodeField` 由 Reducer 内聚做 1s 合并），View 不再关心何时 push undo。

### 3.3 View 层的约束与 ViewModel 分离

- **View 只能做两件事**：① 从 `ViewModel`（只读结构体快照，已格式化好中文文案、颜色 tone 字符串、坐标、是否禁用按钮布尔值）取数据渲染；② 在回调里调用 `dispatch(Intent::...)`。
- **View 禁止事项（由架构守护脚本强制检查）**：
  - 禁止直接对 Store 业务 `Signal` 调 `.set()` 或 `.update()`；
  - 禁止调用领域计算函数（如 `compute_diff`、`local_validate`、`merge3`）；
  - 禁止直接调 `transport.call` 或 `rpc_silent`；
  - 禁止拼接面向用户的业务错误文案（错误文案与恢复按钮由 Application 层的 `RecoveryAction` 提供）。
- **ViewModel Mapper（纯函数）**：把 `State` 映射为 `StudioViewModel`：

```rust
pub struct StudioViewModel {
    pub title: String,
    pub mode_label: String,
    pub version_badge: String,          // "已发布 v3" / "图 v2 · 在线实例"
    pub dirty_badge: Option<String>,    // None 表示隐藏，Some("● 未应用更改")
    pub can_undo: bool, pub can_redo: bool,
    pub preflight_badge: BadgeVm,       // { text, tone }
    pub cards: Vec<NodeCardVm>,         // { id, title, kind_label, kind_tone, status_label, status_tone, sx, sy, sw, sh, selected, has_error_dot }
    pub edges: Vec<EdgeVm>,             // 预计算好的逻辑端口坐标与控制点（或 painter 直接消费的不可变点集）
    pub right_panel: RightPanelVm,      // PropsFormVm | PreflightReportVm | HistoryListVm —— 强类型三选一 enum
    pub banner: Option<BannerVm>,       // { text, recovery_actions: Vec<RecoveryActionVm> }
    pub active_modals: Vec<ModalVm>,    // 属于本 Session 的弹窗列表，由所属窗口 ModalHost 渲染
}
```

这样 `views/workflow_studio.rs` 里直接 `compute_local_diff`（`:2467`、`:2577`）和 `minimap_jump` 算坐标（`:1054`）全部下沉到纯函数 Mapper，View 只剩声明式组件拼装。

---

## 4. 会话（Session）与多窗口隔离设计

解决「全局单例 Store + 全局 Modal + 窗口级快捷键」错配的根本办法是引入明确的 **Session 所有权模型**：

### 4.1 三层状态所有权分离

| 状态类别 | 例子 | 归属与共享方式 | 生命周期 |
| --- | --- | --- | --- |
| **共享只读查询缓存 `SharedQueryCache`** | 模板列表摘要、任务 Overview、GitLab 配置状态、实例运行态快照投影 | 全局单份，按 `QueryKey` 索引（如 `Templates{category,query}`），携带 `fetchedAt` / `etag` / `version`；Session 只读订阅它，由 QueryService 去重与刷新 | 跟随连接生命周期；断线重连失效刷新 |
| **文档编辑会话 `StudioSession`**（可多实例） | 当前正在编辑的画布 `nodes`、坐标、`local_revision`、undo/redo 栈、`SyncStatus`、当前选中节点/边、连线模式、Inspector 输入草稿 | 每个打开的画布上下文一个 `SessionId`；由 `SessionRegistry` 管理；持有方是逻辑层，View 通过 `SessionId` 绑定 | 显式打开/关闭；切换目标前由 Reducer 判定是否需要保存确认 |
| **窗口外观局部状态 `WindowUiState`** | 窗口尺寸、sidebar 折叠、当前活动 Session 指针、窗口级 Toast 队列、窗口焦点中的 Modal | 每个窗口一个（`window_id -> WindowUiState`），Modal 与 Toast 渲染在该窗口 root 内 | 跟随窗口创建与关闭 |

### 4.2 窗口、Session 与输入路由

```
主窗口 main (window_id="main")                独立窗口 (window_id="studio-detach-1")
  └─ 渲染 Session S_A 的 ViewModel               └─ 渲染 Session S_A 的同一 ViewModel（只读共享）
     + 本窗口的 ModalHost(S_A.modals)               + 本窗口的 ModalHost(S_A.modals)
     + 本窗口快捷键绑定(KeyScope::Window)            + 本窗口快捷键绑定(KeyScope::Window)
              │                                              │
              └──────── dispatch(Intent, target_session: S_A) ┘
                              │
                    SessionRegistry 按 session_id 路由到对应 Session 的 Reducer
```
- **弹窗归属规则**：`ModalState` 存在 `StudioSession` 内，**哪个窗口触发了打开弹窗的 Intent，就在该窗口的 `ModalHost` 显示**（或在 `StudioSession` 记录 `owner_window_id: WindowId`，ModalHost 过滤 `modal.owner_window_id == self.window_id`）。这样即使在两个窗口同时看同一 Session，点发布也只在用户点的那个窗口弹窗，绝不出现在另一个窗口！
- **快捷键归属规则**：每个渲染 Studio 的窗口（包括独立窗口）都在自己的窗口 content 根上注册 `KeyScope::Window` 快捷键，闭包内只 dispatch `Intent::Undo / Intent::DeleteSelection / Intent::Escape` 并携带 `window_id`；由 Application 层解析「当前窗口聚焦的 SessionId」。同时把连线模式、缩放快捷键集中在 Reducer 处理，`When::NotEditing` 继续保护输入框文字撤销。

---

## 5. 数据交互设计（跨进程契约、DTO、Patch 语义、错误与事件）

这是「UI、逻辑、数据分离」中「数据之间如何交互」的核心。原则：**Domain 类型、Wire DTO、ViewModel 三者分离，边界处用纯函数显式转换，禁止把 `serde_json::Value` 当通用数据结构在层间传来传去。**

### 5.1 三种数据模型各司其职

| 类型 | 定义位置 | 命名与字段风格 | 序列化与 Schema | 谁能依赖它 |
| --- | --- | --- | --- | --- |
| **Domain Model** | `workstation-domain` | 表达业务语义（如 `NodeId`、`GraphVersion(pub i64)` 新类型、`NonEmptyVec` 或不变量构造器）；用 Rust 类型保证合法（例如 `ValidNodeId` 私有字段 + `parse()` 构造，编译期防止空 id 流通） | 不直接给外部 JSON 用（可内部 derive，但边界显式转 DTO） | Domain、Application |
| **Wire DTO**（`workstation-protocol`） | 独立协议 crate | `#[serde(rename_all = "camelCase", deny_unknown_fields? 谨慎选择)]`；所有请求/响应实现 `Serialize + Deserialize + JsonSchema` | 统一注册进 `system.schemas` 与 `contracts/workstation-server-schemas.json` | 所有层 + 客户端/CLI/Tern 外部可见 |
| **ViewModel** | `workstation-desktop-core`（`vm` 模块） | 面向展示（已格式化文案、中文 label、颜色 tone、预计算坐标与显隐布尔） | 不序列化（内存结构） | Presentation 只读 |

- **废弃动态 `json!` 拼响应**：`workflow.getGraph` 不再返回 `json!({...})`，而是返回强类型 `GetGraphResp`：
  ```rust
  #[derive(Serialize, Deserialize, JsonSchema)]
  #[serde(rename_all = "camelCase")]
  pub struct GetGraphResp {
      pub task_id: String,
      pub mode: String,
      pub supported: bool,
      pub graph_version: i64,
      pub spec: Option<WorkflowSpecDto>,
      pub layout: GraphLayoutDto,
      pub nodes: Vec<NodeViewDto>,        // 强类型：node_id/title/kind/status/depends_on 全部显式字段
      pub source: Option<TemplateOriginDto>,
      pub server_time_ms: i64,
  }
  ```
  只要 DTO 字段名写错，编译直接失败；导出 schema 时自动生成 JSON Schema 供远程客户端/TS/Luau 校验。
- **收敛 `nd`（`null_to_default`）容错反序列化的使用边界**：
  - 网络 DTO 反序列化时，关键标识字段（如 `task_id`、`node_id`、`id`、`kind`、`status`）**禁止 `default` 和 `nd`**——缺失就是协议错误，应当显式报 `DECODE_ERROR` 并记录日志，绝不能用空字符串兜底渲染 UI；
  - 只有明确可空的字段用 `Option<T>`，明确有默认值的非关键展示字段用 `#[serde(default)]`。
  - 同时保留读取旧 SQLite JSON 时的宽容迁移解析器（DB 迁移专用 `LegacySpecJson` 结构），**DB 兼容逻辑不要污染运行时 RPC DTO**（现在 `types.rs` 的 `nd` 两者混用）。

### 5.2 Patch（部分更新）语义：用三态类型消除「没传 vs 传 null vs 传值」歧义

当前 `timeoutSec` 留空清不回默认、`mobile: null` 与未传 `mobile` 在 `Option<Value>` 下分不清，根源是 serde 的 `Option<T>` 只有两种状态，而 Patch 需要三种：

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum PatchValue<T> {
    Set(T),          // JSON: 具体值（字符串/数字/对象）
    Clear,           // 用自定义表示：显式 null -> Clear；或用显式 tag 结构
}
```
在 serde 中更稳健的可读写法是显式 **三态枚举 + tag**（推荐用于新协议，自文档化）：
```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", tag = "op")]
pub enum FieldPatch<T> {
    Keep,              // 或默认跳过序列化 Option 字段 None
    Set { value: T },
    Clear,             // 明确清回默认（如 timeoutSec 恢复 None）
}
```
更简单且兼容 JSON 直觉的工程方案：`Option<Option<T>>` + 自定义 helper `double_option`（`None` = 未传不改；`Some(None)` = 显式清空为 null；`Some(Some(v))` = 设置为 v），配套 `timeoutSec` 文本输入框的 ViewModel Mapper 在文本为空时发 `FieldPatch::Clear`（Reducor/Service 据此把 `timeout_sec` 设为 `None`），而不是 `if let Ok` 不生效。

### 5.3 Command / Query / Event 三通道与版本一致性协议

| 通道 | 命名规范 | 权限 Scope | 语义与契约要求 | 示例 |
| --- | --- | --- | --- | --- |
| **Command（写）** | 动词过去/祈使：`workflow.applyGraph`、`workflow.publishTemplate`、`workflow.saveDraft` | 写 scope（`task:submit` 或细分的 `workflow:write`） | **必须携带 `baseVersion`（CAS，核心写不再可选！）** + `idempotencyKey`（客户端 ULID）+ `clientMutationId`；服务端单事务执行并写 Outbox 事件；返回 `{ ok, newVersion, applied, noop, warnings, serverTimeMs }` | `ApplyGraphCmd { task_id, base_graph_version: i64, target: WorkflowSpecDto, layout: GraphLayoutDto, options: ApplyOptionsDto, idempotency_key: String, client_mutation_id: String }` |
| **Query（读）** | `get` / `list` / `validate` / `diff` / `history` | `local:read` | **绝不产生状态变更**（不写 `meta`、不更新 `last_used_at` 等副作用！——注意核查点：查询必须纯只读），分页用 keyset 或 limit/offset，返回强类型 DTO | `workflow.getGraph`、`workflow.listTemplates`、`workflow.validate` |
| **Event（事件推送）** | `DomainEvent` 枚举，`kind` 字符串稳定兼容 | 订阅按通道 scope（`local:read`） | 统一事件信封，payload 强类型带 `schemaVersion`，事件只表达**已发生的事实**，由统一出口产生 | `GraphMutatedV1`、`NodeStatusChangedV1`、`TaskStatusChangedV1` |

**幂等键的存储独立（架构落点）**：`workstation-application` 定义 `IdempotencyStore` Port，`workstation-infrastructure` 用独立表 `workflow_idempotency(task_id, idem_key, first_response_json, created_at)` 实现，按 `created_at < now - 7 days` 定期清理；**绝不与 `workflow_graph_versions`（100 版滚动裁剪）共用同一份生命周期**。这样快照再裁剪，7 天内的迟到重试依然安全幂等。

### 5.4 错误交互契约：从字符串前缀升级为强类型 `DomainError`

**Domain 层**直接返回 `Result<T, DomainError>`，不使用 `anyhow` 字符串编码业务错误：

```rust
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "code", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DomainError {
    ValidationFailed { issues: Vec<ValidationIssueDto> },
    VersionConflict { expected: i64, actual: i64 },
    TemplateNotFound { id: String },
    SnapshotNotFound { task_id: String, graph_version: i64 },
    NodeLocked { node_id: String },
    NodeRunningProtected { node_id: String },
    PolicyDenied { rule: String },
    InvalidTransition { from: String, to: String },
    Internal { safe_message: String }, // 永不带 SQL/路径等敏感细节给远程
}

impl DomainError {
    pub fn retryable(&self) -> bool {
        matches!(self, DomainError::Internal { .. }) // 仅内部暂态/IO 类可默认重试，或显式 Infrastructure Busy
    }
}
```
- `workstation-server` 传输边界统一把 `DomainError` 映射为 JSON-RPC error `{ code, message, domainCode, reasonCode, retryable, details }`，其中 `details` 就是 `DomainError` 序列化后的结构化字段（如 `VersionConflict` 的 `details.expected` / `details.actual` 供桌面端自动展示「期望 v3 / 线上 v5」并提供一键三方合并按钮，无需正则解析中文消息！）。
- 基础设施错误（SQLite IO、进程退出）在 Repository 实现里包装为明确的 `InfraError { kind, retryable }`，**只有显式标记暂态的才 `retryable=true`**，彻底改掉 `RpcError::internal` 一律 `retryable=true` 的危险默认。
- 桌面 Application 层把 `WireError` 转成 `UiError { title, detail, severity, recovery: Vec<RecoveryAction> }`，`RecoveryAction` 是 enum（`ReloadRemote`、`MergeRemote`、`ForceSaveDraft`、`FocusNode(String)`、`OpenPreflight`），View 只负责把按钮渲染出来并 dispatch 对应 Intent，不再用 `e.message.contains("冲突")` 判断显示哪个按钮（现在 `views/workflow_studio.rs` 的 `studio_banner` 的 `when` 条件正是字符串 `contains` 匹配：`s.banner.get().contains("草稿冲突")`、`contains("线上图")`、`contains("headVersion")` —— 把中文提示语当作程序分支判断条件，文案一改按钮就消失，属于典型的数据驱动 UI 反模式，换成强类型 `BannerKind` enum + `RecoveryAction` 列表后彻底根治）。

### 5.5 统一领域事件信封与事务性 Outbox（修复 `task_done` 四种 payload）

**现状问题**：`events` 表 `kind` 相同但 payload 4 种形状，状态写入散落 42 处，事件流无法当状态的事实源。

**目标设计**：
1. 所有状态迁移只通过 Domain 状态机 `transition(prev, cmd) -> Result<(next, Vec<DomainEvent>), DomainError>`，持久化层只持久化状态结果和收集到的事件，不允许业务层直接手调 `patch_task(status=...)`。
2. 统一 `EventEnvelope`：
   ```json
   {
     "seq": 10231, "taskSeq": 88, "taskId": "task_xxx", "runId": null,
     "kind": "task_done", "schemaVersion": 1, "occurredAt": 1798660000000,
     "correlationId": "cmd_ulid_...", "actor": "workflow_engine",
     "payload": { "summary": "...", "graphVersion": 4, "verificationKind": "command", "treeHash": "..." }
   }
   ```
   `TaskDonePayload { summary: String, graph_version: Option<i64>, verification_kind: Option<String>, tree_hash: Option<String> }` 固定字段全集（可空字段用 `Option` 但结构体固定，字段含义单一），不再每次手拼不同键。
3. 事务边界只走 Application 层的 `UnitOfWork::execute(closure)`：
   - closure 内由 `SqliteGraphRepo` / `SqliteTemplateRepo` 写聚合表 + 写 `idempotency` 表 + 写 **Outbox（现有 `events` 表同时承担 outbox 与审计流）**；
   - `UnitOfWork` 在事务 commit 成功后统一从 outbox 收集本次新增事件调用 `hub.publish_event` 并触发 `overview` push（不再每个函数自己记着「`tx.commit()?; for ev in emitted { hub.publish_event(ev); }`——任何一处漏写就状态变了但 UI 不刷新」！把「commit 成功后广播」放进基础设施的提交包装器里，从机制上杜绝漏发）。

### 5.6 实例父状态唯一派生函数（替代 42 处手写 `patch_task`）

Domain 层定义唯一的纯函数，任何时刻任务状态只能从当前事实计算出来：

```rust
pub struct WorkflowFacts {
    pub node_states: BTreeMap<NodeId, NodeRunState>, // pending/running/done/skipped/failed/cancelled/waiting_gate
    pub active_executing_nodes: usize,               // 内存 running 数（或租约事实）
    pub open_gate_count: u32,
    pub cancel_requested: bool,
    pub failure_summary: Option<String>,
    pub lifecycle: LifecycleIntent,                  // running / paused_by_user / completed
}

pub fn derive_workflow_status(f: &WorkflowFacts) -> TaskStatus {
    if f.cancel_requested { return TaskStatus::Cancelled; }
    if let Some(_) = &f.failure_summary { return TaskStatus::Failed; } // fail 终止事实
    if f.open_gate_count > 0 { return TaskStatus::WaitingGate; }
    let all_success_terminal = !f.node_states.is_empty()
        && f.node_states.values().all(|s| matches!(s, NodeRunState::Done | NodeRunState::Skipped));
    if all_success_terminal && f.active_executing_nodes == 0 {
        return TaskStatus::Done; // 只有没有 pending/running 节点才可能是 done！
    }
    if f.lifecycle == LifecycleIntent::PausedByUser { return TaskStatus::Paused; }
    TaskStatus::Running // 或 Ready（有 pending 未启动 loop 时，由 loopRunning 事实细分为 Ready）
}
```
这个纯函数直接保证「**只要图里还有 pending 节点，父状态绝不可能是 `done`**」——从类型与不变量层面消灭第 5 项 P1 问题，也消除了 42 处手写状态 patch 漂移。

---

## 6. 核心并发与合并数据流设计

### 6.1 三快照模型（Base / Local / Remote）与三方合并 `merge3`

任何支持本地编辑的文档 Session 都持有三个明确的版本快照（`Versioned<T>` 携带版本号与内容）：

```
base   = 上次与服务端确认一致的那份快照（加载时 = 线上图 v1；保存成功且期间无新编辑时推进到返回版）
local  = 用户当前画布（基于 base 修改）
remote = 最近一次从服务端读到的线上图（初始 = base；后台轮询/冲突时更新）
```
- **干净（Clean）时收到 `remote` 更新**：若 `local == base`（用户没有本地修改），直接快进 `base = local = remote`（客户端静默同步最新图，仅合并保留用户未动的坐标布局）；
- **脏（Dirty）时收到 `remote` 更新**：不覆盖 `local`！更新 `remote` 快照并标记 `remote_ahead = remote.version > base.version`，UI 显示「线上有更新（可合并）」；
- **保存冲突或用户点「对齐合并」**：调用 Domain 纯函数 `merge3(base, local, remote)`：
  - **节点集合**：`added_by_local`（在 local 不在 base）、`added_by_remote`（在 remote 不在 base）→ **双方都保留并集**（从根上杜绝误删 B 窗口新增的 X）；`removed_by_local`（在 base 不在 local）且 `unchanged_in_remote`（remote 与 base 相同）→ 删除；若「本地删了但远端改了同一节点」→ 列入冲突项；反之亦然。
  - **字段级合并**：对每个共有节点逐字段执行标准三方规则：`local_val == base_val` → 取 `remote_val`（本地没改，听线上的）；`remote_val == base_val` → 取 `local_val`（线上没改，听本地的）；两者相等 → 任取；**三者互不相等** → 记入 `Vec<FieldConflict>`，绝不静默丢弃一方！
  - **连线（依赖边）合并**：以边的集合视角做三方并集/差集合并（本地删的边且远端没动 → 删；远端加的边且本地没删 → 保留），合并后统一跑 `topo` 环检测：若三方合并引入循环依赖 → 将相关边列入 `conflicts` 让用户裁决，绝不写入非法图。
  - **坐标 Layout 合并**：分别记录「本地移动过的节点 id 集合」和「远端版本间位置变化的节点 id 集合」；未移动的节点不覆盖别人坐标，双方都移动的节点取本地坐标并记为轻微冲突提示（位置不阻塞拓扑合并）。

`merge3` 是纯函数 → 可以直接写 **Property-based 随机测试**（随机生成 base、随机分别生成 local 和 remote 修改序列，断言：`merge3` 从不丢失任何一方新增的节点，除非该方自己删除；若无字段级冲突，结果同时包含双方所有非冲突修改）。这类不变量用现在 2681 行闭包回调写法几乎没法测，纯函数内核下几十行测试代码就能覆盖上万随机场景。

### 6.2 本地编辑版本号（`local_revision`）与保存状态机

每个 `StudioSession` 维护单调递增 `local_revision: u64`（任何修改 `local` spec/layout 的 Reducer 分支都 `local_revision += 1`），以及显式 `SyncStatus`：

```rust
pub enum SyncStatus {
    Clean,
    Dirty { pending_since_ms: u64 },
    Saving { sent_local_rev: u64, base_version: i64, kind: SaveKind },
    Conflict { remote_version: i64, remote_snapshot: VersionedSpec, conflicts: Vec<FieldConflict> },
}
```
- 当处于 `Saving { sent_local_rev, .. }` 时用户继续编辑：Reducer 只更新 `local` 与 `local_revision`（仍大于 `sent_local_rev`），状态保持 `Saving`（或在 `saving_dirty_flag` 标记）；
- 收到 `SaveSucceeded { sent_local_rev, new_version }` 事件时：
  - 把 `base` 推进到新版本（但注意：若 `local` 包含在途后的新修改，`base` 仍是「服务端已确认的 `sent_local_rev` 内容」——所以 `base` 存的是**发送那一刻的 spec 快照 `sent_snapshot`**，而不是服务端返回后的最新 `local`！这点非常关键：如果直接把 `base` 设成返回时的 `local`，会把未保存的在途新修改误算进已保存基准，导致 dirty 消失！**正确做法：Reducer 发起保存时在 `Saving` 里存一份 `sent_snapshot: Spec`（或 `sent_snapshot_rev` 对应内容快照），收到 ack 时 `base = sent_snapshot`；然后比较 `local == base` → 相等则 `Clean`，不等则 `Dirty` 立即续排下一次保存**。用「快照比对」而不是比较 revision 数字更稳健，连撤销回原点都能正确识别为 Clean！）
  - 这一不变量——**`base` 永远等于「最近一次被服务端确认的那份快照」，`Clean ⇔ (local == base)`**——是状态同步最核心、最简洁的正确性定理。

---

## 7. 服务端分层与用例交互设计

### 7.1 端口（Port）与依赖倒置接口

Application 层只定义 trait，不知道 SQLite 存在：

```rust
// workstation-application/src/ports.rs
pub trait TemplateRepository {
    fn find_by_id(&self, tx: &mut dyn Tx, id: &str) -> Result<Option<TemplateRecord>, RepoError>;
    fn list(&self, q: &TemplateListQuery) -> Result<Page<TemplateSummary>, RepoError>;
    fn insert(&self, tx: &mut dyn Tx, rec: &TemplateRecord) -> Result<(), RepoError>;
    fn update(&self, tx: &mut dyn Tx, rec: &TemplateRecord) -> Result<(), RepoError>;
    fn insert_version(&self, tx: &mut dyn Tx, v: &TemplateVersion) -> Result<(), RepoError>;
    fn prune_versions(&self, tx: &mut dyn Tx, id: &str, keep_latest: i64) -> Result<u64, RepoError>;
}
// 类似 GraphRepository、IdempotencyRepository、EventOutbox、UnitOfWork

pub trait UnitOfWork {
    // 事务闭包在 Application 层编排多个 Repo 写入与 Domain 规则；提交成功后基础设施统一广播 Outbox 事件
    fn run<T>(&self, work: impl FnOnce(&mut dyn Tx, &mut Vec<DomainEvent>) -> Result<T, AppError> + Send) -> Result<T, AppError>;
}
```
> Rust 落地细节：为了减少 `dyn` 生命周期样板，可以用具体泛型参数或关联类型（`trait UnitOfWork { fn with_tx<T, F>(&self, f: F) -> Result<T, AppError> where F: FnOnce(&mut UnitOfWorkTx<'_>) -> Result<T, AppError>; }`，`UnitOfWorkTx` 是 Application 层定义的轻量上下文句柄，持有 `&dyn TemplateRepo` 等对象安全方法引用），保证 Domain 依然零 IO 类型。

### 7.2 应用服务（Use Case）与 RPC 薄适配示例

以 `workflow.applySpec` 为例看四层如何协作（替代现在 `server.rs` arm 30 行拼装 + `store.rs` 里做业务判断）：

```rust
// Application 层：InstanceGraphAppService::apply_graph
pub fn apply_graph(&self, cmd: ApplyGraphCmd, actor: &ActorContext) -> Result<ApplyGraphResult, AppError> {
    // 1. 鉴权与 Actor 策略（Application 层职责！）——agent 调用方禁止 forceLocked、禁止删受保护验收锚点
    let policy = GraphMutationPolicy::for_actor(actor);
    let outcome = self.uow.run(|tx, events| {
        // 2. 独立幂等仓储查询（不受 100 版快照裁剪影响）
        if let Some(prev) = self.idempotency.find(tx, &cmd.task_id, &cmd.idempotency_key)? {
            return Ok(ApplyGraphResult::replay(prev));
        }
        // 3. 读聚合当前状态与运行行
        let cur = self.graphs.load_for_update(tx, &cmd.task_id)?; // 不存在 -> DomainError::NotFound
        // 4. 纯领域规划（Domain 层，无 IO）：校验 CAS、actor policy、拓扑、bypass、状态矩阵、no-op 判定
        let plan = plan_graph_replace(&cur, &cmd.into_domain_request(), &policy)?; // -> PlannedGraphChange 或 NoOp
        // 5. 仅根据规划结果写 Repo，不在 SQL 里写业务判断
        self.graphs.apply_plan(tx, &cur.id, &plan)?;
        // 6. 领域状态机派生父任务状态并持久化 + 收集领域事件
        let next_status = derive_workflow_status(&plan.facts_after(cmd.start));
        self.tasks.update_status_from_domain(tx, &cmd.task_id, next_status)?;
        events.extend(plan.domain_events(actor, next_status)); // GraphMutatedV1 / NodeResetV1 ...
        Ok(ApplyGraphResult::applied(plan))
    })?; // UnitOfWork 在 commit 后自动广播 events 到 hub
    // 7. 事务外副作用（Application 服务继续编排）：取消运行节点令牌、按需拉起 loop（通过 EngineControl Port）
    self.engine.cancel_nodes(&cmd.task_id, &outcome.cancel_node_ids);
    self.engine.notify_graph_changed(&cmd.task_id, outcome.should_start_loop);
    Ok(outcome.into_dto())
}
```
`server.rs` 里对应的 RPC arm 缩成标准 6 行：反序列化 `ApplyGraphCmd` → 取 `auth` 构造 `ActorContext` → 调 `app.apply_graph(cmd, &actor)` → `Ok(to_value(resp))`（`Value` 只在最终 JSON-RPC 序列化出口出现）。

---

## 8. 分阶段迁移路线图（不大爆炸重写，平滑兼容现有测试）

采用 **绞杀者模式（Strangler Fig）**：每一步保持外部 RPC 名称、JSON 字段与事件 `kind` 向后兼容，现有 139 个 Rust 测试与 AppKit E2E 全程护航。为降低迁移风险，每一步独立可提交、独立可验证。

### Phase 0：协议与错误契约加固（1–2 天，先做「数据之间交互」地基）

1. 新建共享契约类型模块（先放 `native/crates/workstation-server/src/protocol/` 或独立 `workstation-protocol` crate）：
   - 定义强类型 `GetGraphResp`、`MergedNodeDto`、`TemplateDto`、`TemplateDetailDto`、`TemplateVersionDto`、`ApplyGraphRequest`、`ApplyGraphResponse`、`PreflightRequest`、`HistoryResponse` 等，全部 derive `JsonSchema` 并纳入 `export_json_schemas()`；`server.rs` 对应 handler 改为强类型反序列化入参、强类型序列化出参（内部先写 `impl From<...> for Dto` mapper，替换 `json!` 拼包；保留原 JSON 字段名确保现有测试字段断言不变）。
2. 引入 `DomainError` / `AppError` 强类型错误与结构化 `details`（`VersionConflict` 带 `expected/actual`），替换 `map_anyhow_err` 字符串 `split_once(':')` 解析；`RpcError::internal` 默认 `retryable=false`，显式暂态错误单独构造函数。
3. 引入 `PatchValue<T>`（或 `double_option`）修掉 `timeoutSec` 清空无效与 `mobile` 清除语义。
4. 独立 `workflow_idempotency` 幂等表与 `workflow_graph_versions` 快照解耦。

### Phase 1：桌面端纯 Rust 内核抽离（2–3 天，直接消灭 P1 竞态与多窗口问题）

1. 建纯 Rust crate `workstation-desktop-core`（或先模块 + 静态守护）：迁移 `studio_model.rs` 的领域纯函数（或改为依赖 `workstation-domain` 复用服务端同一份规划/预检/merge 函数，避免两端规则写两遍！——**强调：桌面 `local_validate`、`auto_layout`、`connect_nodes`、`compute_diff` 目前与服务端 `workflow_validate.rs`、`workflow_edit.rs` 各写了一份 Rust 实现，长期会产生规则漂移！抽到共享 `workstation-domain` 后桌面与 Core 用同一个 crate 的纯函数，本地预检与服务端预检天然 100% 一致**！这是拆共享 domain crate 的最大红利）。
2. 定义 `StudioSession` 状态（含 `base/local/remote` 三快照、`local_revision`、`SyncStatus`、独立 `busy` 按操作计数、Session 内 `modals` 与 `owner_window_id`）与纯函数 `reduce(state, event) -> (state, Vec<Effect>)`。
3. 实现 `merge3` 三方合并纯函数替换 `studio_rebase_to_latest_server` 的覆盖逻辑；实现基于 `sent_snapshot` 的保存状态机替换手动清 dirty。
4. NSH 适配层：`SessionHost`（维护 `SessionRegistry` + 窗口 `WindowUiState`），每个窗口用自己的 `ModalHost` 渲染 `owner_window_id` 匹配的弹窗并在本窗口注册 `KeyScope::Window` 快捷键 dispatch Intent。
5. 视图改造：`views/workflow_studio.rs` 中所有 `.set(` 与 `compute_local_diff`/`minimap_jump` 逻辑移入 Mapper/Reducer，View 只收 `StudioViewModel` 并调 `session.dispatch(intent)`。

### Phase 2：Core 领域与仓储/用例分层（2–3 天）

1. 抽 `workstation-domain`（`workflow.rs` 的纯数据结构与状态机派生 `derive_workflow_status` + `workflow_edit.rs` + `workflow_validate.rs` + `merge3` + `DomainError` + `DomainEvent`）。
2. 抽 `workstation-application`（`TemplateAppService`、`InstanceGraphAppService`、Repo/Outbox/UnitOfWork/EngineControl Port traits）。
3. 从 `store.rs` 拆出 `workstation-infrastructure` 的 `SqliteTemplateRepo`、`SqliteGraphRepo`、`SqliteIdempotencyRepo` 与 `SqliteUnitOfWork`（把 `commit` 后广播 Outbox 事件收敛进 `UnitOfWork` 包装器）；`store.rs` 保留通用任务查询逐步下沉，禁止 SQL 层写 `ready/running` 状态机判断。
4. `workflow.rs` 引擎循环改为订阅领域命令与调用 AppService 方法，状态迁移统一走 `transition` + `derive_workflow_status`；`task_done`/`task_failed`/`task_cancelled` 等事件统一强类型 payload 结构与 `schemaVersion`。

### Phase 3：架构守护进 CI 与随机序列测试（0.5–1 天）

在 `scripts/verify.sh` 中加入可自动执行的架构守护脚本 `scripts/architecture-guard.sh`（或者写成一个 Rust 集成测试读源码 AST/行检查）：

| 守护规则 | 可执行检查方式 |
| --- | --- |
| `workstation-domain` 零 IO/框架依赖 | `cargo tree -p workstation-domain --edges normal` 断言不含 `rusqlite`、`tokio`、`nsh-` |
| `workstation-desktop-core` 零 NSH 依赖 | `cargo tree -p workstation-desktop-core --edges normal` 断言不含 `nsh-core`/`nsh-base` |
| View 不直接写业务信号、不跑业务函数 | 扫描 `apps/desktop/src/views/*.rs` 不含 `.set(`（除白名单纯局部 UI 输入辅助，后续全消除）与 `compute_local_diff` / `local_validate` / `plan_` |
| RPC 路由薄适配 | 统计 `server.rs` 单个 match arm 行数（或用 `syn` AST 统计函数体行数超阈值报警），禁止新增 `append_event(` 在 `server.rs` |
| 统一 `task_done` 等事件 schema | 断言 `server.rs`、`store.rs`、`workflow.rs`、`supervisor.rs` 不再手写 `"task_done"` `json!` payload，全走 `DomainEvent::TaskDone` 构造 |
| 桌面与 Core 预检/规划一致性 | 既然共用 `workstation-domain`，增加跨 crate 对照测试断言同一输入输出字节一致 |

**纯 Reducer 解锁随机序列测试（Property-based / Deterministic Simulation）**：在 `workstation-desktop-core` 测试中，用一个简单的确定性随机数生成器生成 10,000 组随机 `Event` 序列（夹杂用户打字、网络延迟后到达的旧 `DraftSaveCompleted`、外部 `RemoteGraphPushed`、CAS 冲突、Undo/Redo、乱序 `ApplyCompleted`），对每次序列结束后断言以下核心不变量：
1. 若 `local == base` 则 `sync_status == Clean`（绝不脏标丢失）；
2. 若 `sync_status == Clean` 则 `local` 必定包含所有曾被确认保存过的最后本地内容（**永不丢失任何用户已输入但尚未被服务端确认的文字**）；
3. `graph` 永远无环、无重复 id；
4. 三方合并后任何一方新增的节点绝不被静默删除。
这种毫秒级跑上万序列的测试能力，是纯 Reducer 架构最直接的质量红利。

---

## 9. 设计决策摘要（需要评审确认的关键取舍）

1. **是否引入共享 `workstation-domain` / `workstation-protocol` crate 让桌面与 Core 复用同一份校验/拓扑/合并逻辑？**
   - 强烈推荐。目前桌面 `studio_model.rs` 与服务端 `workflow_validate.rs`/`workflow_edit.rs` 存在两份平行的 Rust 规则实现（如 `local_validate` 里 command 检查、`compute_local_diff` 与服务端 `diff_workflow_specs`），已经出现规则细节漂移（如 `command_missing_command` 本地与服务器提示文案不同、超时错误码规则）。共用 `workstation-domain` 后单一事实来源。
2. **桌面状态管理从「Signal 字段容器 + 闭包回调」迁移到「Session 不可变 State + 纯 Reducer + Effect 值」是否过激？**
   - 不是激进重写，而是精准替换最容易出 bug 的部分：先把 `workflow_studio`（2681 行、竞态最集中、交互最复杂）按此模式落地，其它页面（设置、GitLab）继续用现有模式运行，用绞杀者方式逐域迁移，不一次性推翻整个 App。
3. **NSH Signal 在新架构里扮演什么角色？**
   - NSH 的响应式 `Signal` 依然用于**驱动视图渲染**（NSH 渲染器原生需要它），但它被限制在 **Infrastructure/适配层（`NshBinding`）**：Reducer 产出新不可变 `State` 后，适配层把 ViewModel 里变化的字段 `.set()` 到对应 Signal；业务代码（Reducer/Domain）完全不 import、不触碰 NSH Signal。这样既保留 NSH 原生丝滑局部更新性能，又做到 UI 与逻辑解耦。
4. **事件溯源（Event Sourcing）做到什么程度？**
   - 不做全量事件溯源回放重建任务状态（对现有 SQLite 任务模型改动太大且不必要）；采用 **「领域事件信封统一 + 事务性 Outbox 保证状态与事件原子一致 + 读模型投影缓存」** 的务实路线。

---

## 10. Phase 0–3 落地实现核销（设计 → 代码精确对照）

本节记录本次实际落地的 crate、模块、行为修复、与设计的工程取舍（**绞杀者模式边界如实说明，不夸大覆盖范围**），以及自动化验证证据。

### 10.1 新增/拆分的 Cargo Crate 与依赖方向

所有共享 crate 位于 `native/crates/`（属于 `native` workspace 成员），桌面 workspace（`apps/desktop`，保持独立 lockfile/workspace）通过 `path` 依赖直接复用 `workstation-domain` 与 `workstation-protocol`；桌面纯内核 `workstation-desktop-core` 位于 `apps/desktop/crates/workstation-desktop-core`（桌面 workspace 成员，`default-members = ["."]`）。由此 Core 与桌面共享完全相同的 Rust 类型与纯函数，零规则双写。

| Crate | 路径 | 实际内容 | 允许的依赖（由 `cargo tree` 守护） |
| --- | --- | --- | --- |
| **`workstation-domain`** | `native/crates/workstation-domain` | 共享模型 `WorkflowNodeSpec`/`WorkflowSpec`/`MobileVerifySpec`/`MobileStep`/`GraphOp`（Core 原模块 `pub use` 再导出，旧路径与字面量构造零改动）；纯规划器 `planner.rs`（完整迁入原 `workflow_edit.rs` 纯函数与其全部单测：`plan_graph_mutation`/`plan_apply_spec`/`diff_workflow_specs`，返回类型从 `anyhow` 升级为 `DomainError`）；`FieldPatch<T>`/`double_option`；`merge3`（字段级三方规则 + `depends_on` 逐边集合三方合并 + 合并后环检测门禁 + 显式 `MergeResolution` 裁决 + 坐标合并）；`DomainError`；`derive_workflow_status`/`can_mark_workflow_done` | 仅 `serde`、`serde_json`、`schemars`（`cargo tree` 断言无 `tokio`/`rusqlite`/`nsh-`） |
| **`workstation-protocol`** | `native/crates/workstation-protocol` | `FieldPatch` 与 `double_option` 再导出；`NodeViewDto`（31 个强类型字段，`merge_workflow_nodes_dtos` 直接构造强类型 DTO 再序列化）；`GetGraphResp`、`ApplyGraphRequest`、`WorkflowMutateRequest`、`WorkflowValidateRequest`、`WorkflowDiffRequest`、`SaveLayoutRequest/Response`、`TemplateListQuery`、`TemplateInput`（补齐 `Serialize + JsonSchema` 并纳入 `system.schemas`）；`WireErrorPayload`、`TaskDonePayload`、`EventEnvelope`（含 `schemaVersion`，默认 1）与 `TASK_DONE_KIND` 常量 | `workstation-domain`、`serde`、`serde_json`、`schemars`（无 `tokio`/`rusqlite`/`nsh-`） |
| **`workstation-application`** | `native/crates/workstation-application` | `UnitOfWork`/`UnitOfWorkTx`（领域语义端口方法，零 rusqlite 类型泄漏）/`OutboxEvent`/`Clock`/`EventBroadcaster`/`TemplateGateway`/`IdempotencyRepository` 等 Port；`AppError`；`ActorContext`/`ActorKind`/`GraphMutationPolicy`（Agent/远程 actor 禁止 `forceLocked` 与 `force=true` 覆盖草稿/发布）；`InstanceGraphAppService`（`apply_spec`/`mutate`/`diff` 全部事务内业务编排在 `uow.run` 闭包完成：幂等回放优先 → CAS 结构化冲突 → 纯规划器 → DAG 校验 → 纯 no-op 判定 → 写节点/取消门禁/裁剪历史/写版本/恢复状态 → 收集 Outbox 事件 → 同事务写幂等响应 JSON）；`TemplateAppService` | `workstation-domain`、`workstation-protocol`、`serde`、`serde_json`、`schemars`（无 `tokio`/`rusqlite`/`nsh-`） |
| **`workstation-infrastructure`** | `native/crates/workstation-infrastructure` | `Db` 单写线程 SQLite 连接管理器（从 `workstation-server::db` 迁入并再导出，原路径兼容）；DDL 新增独立 `workflow_idempotency(scope, task_id, idem_key, first_response_json, created_at)` 表与 `created_at` 索引（`IF NOT EXISTS` 随打开库自动幂等建表）；`SqliteUnitOfWork`（事务内写聚合 + 通过 `emit_event_tx` 把收集到的 `OutboxEvent` 写进 `events` outbox → `tx.commit()` → **`db.run` 成功返回后由基础设施统一 `bus.broadcast` 派发全部事件**）；`SqliteIdempotencyRepo`（7 天 TTL，`sweep_storage` 定期清理）；`SystemClock` | `workstation-domain`、`workstation-application`、`workstation-protocol`、`rusqlite`、`tokio(rt)`、`parking_lot`、`anyhow` |
| **`workstation-desktop-core`** | `apps/desktop/crates/workstation-desktop-core` | `StudioSessionState`（`base`/`local`/`remote` 三快照 `DocSnapshot`、`local_revision`、按 `request_id` 跟踪的 `draft_inflight`/`layout_inflight`/`apply_inflight` 在途表、`draft_conflict`/`apply_conflict_remote_version`/`pending_merge`、强类型 `BannerKind`、带 `owner_window_id` 的 `modals: BTreeMap<ModalKind, ModalRecord>`、UI 字段）；纯函数 `reduce(&mut StudioSessionState, StudioEvent) -> Vec<Effect>` 与 `StudioIntent`/`StudioEvent`/`Effect`；`StudioViewModel`/`BannerVm` Mapper（diff 直接调用共享的 `workstation_domain::diff_workflow_specs`）；`minimap_jump_pan` | `workstation-domain`、`workstation-protocol`、`serde`、`serde_json`（**零 NSH 依赖**，由 `cargo tree` 守护） |
| **`workstation-server`（薄壳）** | `native/crates/workstation-server` | 新增 `app_runtime.rs`（`HubEventBroadcaster`、`StoreTemplateGateway`、`graph_app_service`/`template_app_service` 组装）；`server.rs` 工作流与模板 RPC arm 改为强类型 DTO 解析并委托 AppService / `Supervisor` 瘦入口；`workstation.launch` 主体提取为独立函数使 match arm 只剩鉴权 + 一行委托；`store.rs` 删除旧 `transact_workflow_graph` 与 `store.apply_workflow_mutation` 双份实现（单一路径）；`Store::append_task_done` 为 `task_done` 唯一构造入口 | 依赖全部新 crate |

### 10.2 各阶段已落地核销项

- **Phase 0（协议与错误契约加固）**：
  - `GetGraphResp`/`NodeViewDto` 强类型序列化返回；`ApplyGraphRequest`/`WorkflowMutateRequest`/`WorkflowValidateRequest`/`WorkflowDiffRequest`/`SaveLayoutRequest`/`TemplateListQuery` 强类型反序列化入参；`TemplateInput` 等 16 个新 schema 全部纳入 `export_json_schemas()` 与 `contracts/workstation-server-schemas.json`（schema 数量由 **24 → 39**）。
  - `DomainError` 实现 `std::error::Error`，Domain/规划器/事务闭包通过 `anyhow::Error` 原生类型 downcast 传递，`store.rs` `map_anyhow_err` **先 downcast `DomainError`/`AppError` 再兼容旧字符串前缀**，彻底摆脱对新代码字符串编码的依赖。
  - `RpcError` 增加 `domain_code` 与 `details`；`to_value()`/`ndjson::response_err_rpc` 统一输出 `domainCode`/`details`。为向后兼容保留 RPC `code` 粗粒度兼容值（如 `INVALID_INPUT`、`VERSION_CONFLICT`），同时 `domainCode` 与 `details.code` 给出细粒度领域码（如 `DRAFT_VERSION_CONFLICT`），`details` 携带结构化 `expected`/`actual`/`issues`。
  - **`RpcError::internal` 默认 `retryable=false`**，仅显式 `RpcError::transient` 与 `DomainError::StorageBusy`（SQLite Busy/Locked 映射）返回 `retryable=true`；`Internal` 错误使用安全摘要，存储错误不向远程泄露 SQL 细节。桌面 `rpc.rs` 同步解析并暴露 `details`。
  - `FieldPatch<T>`（支持 tagged `{"op":"set","value":120}` / `{"op":"clear"}` / `{"op":"keep"}` 与直觉简写 `120` / `null`）接入 `NodePatch` 的 `timeoutSec` 与 `mobile`：`null`/`Clear` 真正清空为 `None`，`Keep` 不触发参数变更与重置判断。桌面 Inspector 超时输入框留空同步改为清空 `timeout_sec = None`。
  - 独立 `workflow_idempotency` 表记录首次响应 JSON，回放发生在 CAS 检查之前且不受 100 版快照裁剪影响；提供旧 `workflow_graph_versions` 幂等键回退查询以兼容升级前在途键；7 天 TTL 清理接入 `sweep_storage`。
- **Phase 1（桌面纯内核与多窗口 Session 隔离）**：
  - `workstation-desktop-core` 落地纯 Reducer；桌面通过新增 `state/studio_bridge.rs` 绞杀者桥接适配：在短暂持锁内执行纯 `reduce`，**释放锁后**再把变化的 ViewModel/字段同步到既有 NSH Signal 渲染镜像，并在**锁外**执行 `Effect`（因此即便 `rpc_silent` 在未连接时同步回调也不会重入死锁或 panic）。既有 NSH Signal 细粒度重绘与动画性能完整保留。
  - **保存状态机修复**：`DraftSaveAck` 只把 `base` 推进到该请求的 `sent_snapshot`（且 `updatedAt` 单调），**绝不改 `local`**；只要 `local != base` 就保持派生 Dirty 并返回 `ScheduleAutosave(0)` 自动补发；未知或重复 `request_id` 的迟到/重复 Ack 直接忽略。模板位置变更纳入模板 `draft_dirty` 派生。`LayoutSaveAck` 用 `base_layout_rev` 防乱序旧 Ack 覆盖新位置并在位置仍不一致时自动续排保存。
  - **`applySpec` 竞态修复**：`ApplyCompleted` 记录 `sent_local_rev`；仅当在途期间无本地新编辑时才用服务端规范化结果刷新 `local`，否则保留用户在请求期间的新修改并把 `graph_dirty` 保持为真（绝不回调 `nodes.set` 覆盖画布）。`noop` 分支行为与提示保持不变。
  - **三方合并替换误删式 rebase**：`studio_rebase_to_latest_server` 改为 `RebaseAndMerge` → `FetchRemoteGraph` → 调用共享 `workstation_domain::merge3_specs_with_resolutions`。零冲突时合并双方新增节点与各自修改进 `local`，将 `base` 设为线上新版本快照（下一次 CAS `expectedGraphVersion` 即最新线上版），本地未上线部分继续显示待应用，并支持撤销合并。存在字段/删除/连线冲突时不静默选边，而是打开归属触发窗口的 **`merge_conflict_modal`** 冲突裁决弹窗，用户逐项点击「采用本地 / 采用线上 / 保留节点 / 确认删除」后才应用。
  - **额外发现并修复一个严重 P1 缺陷（2.5 秒轮询覆盖画布）**：原 `apply_instance_graph_resp(g, false)` 被 `studio_refresh_instance_runtime` 每 2.5 秒调用，旧实现无条件用线上节点覆盖 `s.nodes` 并把 `graph_dirty` 置 `false`，用户未应用的本地修改会在 2.5 秒内被轮询抹掉。现改为 `RemoteInstancePolled` Reducer 分支：Clean 且非 Apply 在途时干净快进；Dirty 或 Apply 在途时**只更新 `remote` 与运行时状态表，绝不动 `local` 画布节点与 dirty 标记**，线上版本领先时显示带三方合并入口的横幅。
  - **多窗口与弹窗隔离**：`modal_card` 泛型放宽为 `impl IntoReactive<bool>`；新增 `studio_modals_for_window(st, window_id)` 挂载 7 个 Studio 弹窗（含新合并裁决弹窗），按 `core.modals[kind].owner_window_id == window_id` 过滤并订阅 `modal_owner_epoch` 响应式刷新。主窗口渲染 `"main"`，独立窗口 `nsh-detached-studio` 的 `content` 内挂载自己的 ModalHost 与本地 Toast，并在 `.content` 内按 NSH 官方模式注册 `KeyScope::Window` 快捷键（`escape`/`mod+z`/`mod+shift+z`/`backspace`/`delete`，编辑类快捷键使用 `When::NotEditing`）。`Escape` 只关闭归属本窗口的顶层弹窗（没有本窗口弹窗时才处理连线模式/选中边）。修复主窗口快捷键 `|| window_open` 越窗串键（主窗口在非 Studio tab 按 Delete/Backspace 不再误删 Studio 节点）。所有 View 弹窗触发点设置 `window_hint`，异步拉取后的合并弹窗通过 Effect 显式携带点击时的 `owner_window_id` 路由回原触发窗口。
  - **View 纯化**：`views/workflow_studio.rs` 与 `views/studio_modals.rs` 做到 **0 处 `.set(`、0 处 `.update(`、0 处 `compute_local_diff`/`local_validate`、0 处 `rpc_silent`**；`studio_banner` 改用 `banner_kind` 强类型代码判断按钮显隐（替代中文 `contains`），关闭横幅/取消连线/小地图跳转/视口尺寸均走 Store 方法或 Intent；全部 `views/*.rs` 不再直接调用 `compute_local_diff` 或 `local_validate`，diff 预览统一走共享 `workstation_domain::diff_workflow_specs`。`context_panel.rs` 串调合并为单个 Store 方法。
- **Phase 2（Core 领域与仓储/用例分层）**：
  - `workflow.applySpec`、`workflow.mutate`、`workflow.diff` 与模板 `create/saveDraft/publish/rollback` 全部接入 `InstanceGraphAppService`/`TemplateAppService`（经 `UnitOfWork` 端口事务执行）。`store.rs` 旧 `transact_workflow_graph`/`apply_workflow_mutation` 与 `supervisor` 内联事务规划删除，**只有一条事务写路径**；commit 后的引擎节点取消、loop 唤醒、运行时节点合并与预检附加保留在 `Supervisor` 既有经过验证的收尾段中。
  - `Server.rs` 中不再有任何直接 `append_event(` 调用（移动端 adhoc 完成事件移入 `Store::record_mobile_adhoc_done`）。
  - `task_done` 统一由 `Store::append_task_done(..., TaskDonePayload)` 发出（3 处业务点全部替换，`server.rs`/`store.rs`/`workflow.rs`/`supervisor.rs` 不再出现 `"task_done"` 字面量，overview push reason 引用 `workstation_protocol::event::TASK_DONE_KIND` 常量），所有 `EventEnvelope` 携带 `schemaVersion: 1`。
  - `workflow.rs` 引擎完成分支接入 `workstation_domain::derive_workflow_status`（结合 `WorkflowFacts` 判定：取消/失败/未决门禁优先，全部节点 `done/skipped` 且执行中数为 0 才允许进入 `Done`），保留既有 `row_is_terminal` 条件与测试行为。
- **Phase 3（架构守护进 CI/verify 与随机序列压测）**：
  - 新增可执行脚本 `scripts/architecture-guard.sh`，已接入 `scripts/verify.sh`（第 1 步）、`apps/desktop/scripts/verify-e2e.sh`、`.github/workflows/ci.yml` 与 `Makefile test`。守护内容全部实测通过：
    1. `cargo tree --offline --edges normal` 断言 `workstation-domain`、`workstation-protocol`、`workstation-application`、`workstation-desktop-core` 不含 `tokio*`、`rusqlite`、`nsh-*`（`workstation-domain` 额外禁 `reqwest`/`hyper`）。
    2. 静态扫描 `workstation-domain`/`workstation-application`/`workstation-desktop-core` 源码不含 `rusqlite`/`tokio::`/`nsh_core` 等导入。
    3. `views/workflow_studio.rs` 与 `views/studio_modals.rs` 禁 `.set(`、`.update(`、领域规划/diff 函数、`rpc_silent(`、`banner.get().contains(`；全部 `views/*.rs` 禁直调 `compute_local_diff`/`local_validate`/`plan_*`。
    4. `server.rs` 禁 `append_event(`；4 个核心文件禁 `"task_done"` 字面量；4 个关键 RPC arm 行数 ≤ 18 行且必须委托 Supervisor/AppService；`map_anyhow_err` 必须 downcast `DomainError`；`RpcError::internal` 不含 `retryable = true`；桌面状态必须走 Reducer Intent 且内核调用 `merge3_specs_with_resolutions`。
  - `scripts/verify.sh`、`apps/desktop/scripts/verify-e2e.sh`、`ci.yml`、`Makefile` 的桌面测试命令统一升级为 `cargo test --workspace -- --test-threads=1`，确保 `workstation-desktop-core` 的纯 Rust 测试每次都随主测试套件运行。
  - **随机序列压测**：`workstation-domain` 含 4,000 组随机 `merge3` 三方合并组合测试（新增永不丢、双方非冲突修改保留、冲突可裁决清零且确定性一致）；`workstation-desktop-core` 含 **48,000 步**纯 Rust 确定性随机事件序列测试（在途打字、乱序/重复 Ack、CAS 冲突、外部写服务端与推送、Undo、多窗口 Modal 打开/Escape），断言 Ack 不篡改在途 `local`、`base` 恒等于已确认快照、弹窗不跨窗，并周期性执行排空收敛断言（停手后必定收敛到 `local == base`、无冲突、服务端等于最后确认快照）。整套纯内核测试在本地毫秒级（约 0.1–0.2 秒）完成，无需 NSH Headless 睡真实时钟。

### 10.3 新增专项测试清单

- `native/crates/workstation-server/tests/architecture_contracts_test.rs`（5 个测试，真实 SQLite 落盘）：
  - `domain_error_maps_to_rpc_with_structured_details_and_safe_retryable`：`DomainError` → `RpcError`/`ndjson` 错误帧携带 `details.expected/actual`，`RpcError::internal` `retryable=false`，`StorageBusy` 可重试。
  - `update_node_field_patch_clears_timeout_and_mobile`：`timeoutSec: null` 与 `{op:"clear"}` 清空、`Keep` 保留、`mobile: null` 清空、`Set` 设置。
  - `uow_outbox_broadcasts_after_commit_and_envelope_has_schema_version`：Outbox 事件同事务落库且 commit 后广播、`schemaVersion == 1`；CAS 冲突回滚事务 **0 事件广播**。
  - `idempotency_table_survives_100_version_snapshot_pruning`：连续 112 次图变更触发 100 版快照裁剪后，最早幂等键仍能精确回放（`idempotentReplay=true`、`graphVersion` 保持原版本且不产生新版本）——直接验证旧架构丢幂等记录的缺陷已被根治。
  - `app_service_agent_force_policy_and_task_done_payload_shape`：Agent actor `forceLocked` 被 `PolicyDenied` 拦截；`task_done` 统一 `TaskDonePayload` 字段形状与 `schemaVersion`；全部新 schema 非空导出。
- `apps/desktop/tests/workflow_studio_ui_test.rs` 新增 `studio_window_modal_owner_escape_and_timeout_and_poll_guards`（NSH 引擎线程内执行 Store 断言）：验证 Inspector 清空 `timeoutSec` 同步 core、独立窗口打开的弹窗在主窗口真实渲染树中不泄露、主窗口 Escape 不关独立窗口弹窗而独立窗口 Escape 关闭自己的弹窗、本地未应用修改在外部改图后经历运行时轮询仍完整保留且 `graph_dirty` 为真。
- `apps/desktop/e2e/studio_multiwindow_e2e.test.tsx`（已接入 `verify-e2e.sh`）：在真实 AppKit 多窗口 + 真实 `workstation-server` 上打开独立 Studio 窗口，从独立窗口点击按钮触发弹窗，断言弹窗标题出现在独立窗口 `texts()` 而主窗口 `texts()` 不含，分别截取 `36-studio-detached-modal-owner.png` 与 `37-studio-main-no-detached-modal.png` 并点击独立窗口弹窗取消按钮关闭、最后干净关闭独立窗口。

### 10.4 设计取舍与绞杀者边界说明（如实记录）

1. **桌面其余非 Studio 页面保留现有 Signal Store 模式**：本次按设计「先治理竞态最集中、最复杂的编排工坊 `workflow_studio`」原则，未一次性重写根 `Store`（`state/mod.rs`）其它业务域（GitLab、门禁、Pool 等）的 Signal 容器；这些页面继续正常运行，`workstation-desktop-core` 模式已验证可复用。
2. **桌面纯内核与既有画布交互模型的分工**：`studio_model.rs` 本身已是纯 Rust（零 NSH）的图操作/防环/本地预检函数，继续在桌面 `studio_model` 中被 State/Reducer 调用；跨端共享的图规划、全量 diff、DAG 校验、合并 `merge3` 与父状态派生已统一进 `workstation-domain` 消除双端规则漂移。
3. **`DomainError` 双层错误码字段**：`WireErrorPayload` 中 `code` 保持既有 RPC 调用方（桌面/Tern/CLI/测试）断言的兼容粗粒度码，`domainCode`/`details.code` 携带细粒度领域码；`details` 为结构化领域字段。这是为了绞杀者迁移期外部零破坏而做的显式工程决策。
4. **桌面 Reducer 与既有 `infra.studio_history` 撤销栈桥接**：桌面 UI 撤销/重做沿用现有快照撤销栈（大量既有测试依赖其行为），core 内部的 `undo_stack` 在 `merge3` 合并前通过 `Effect::PushUndoSnapshot` 先压入既有撤销栈保证合并可撤销；`workstation-desktop-core` 自有的 `undo_stack`/`redo_stack` 在纯内核测试中独立覆盖。
5. **未执行自动重启常驻后台服务**：`verify.sh` 与 `verify-e2e.sh` 全部在临时 home / 独立 socket 与离屏 AppKit Headless 下运行，不触碰用户常驻 `~/.workstation` 数据库与正在运行的桌面会话。

### 10.5 全量验证实测结果

- **`bash scripts/verify.sh`（全量离线验证）→ `ALL_OFFLINE_VERIFICATION_PASSED`**：
  - `scripts/architecture-guard.sh` 输出 `ARCHITECTURE_GUARD_PASSED`（4 组守护全过）。
  - Native workspace + 桌面 `--workspace` 共 **51 个 Cargo 测试目标/套件全部 `test result: ok`，累计 210 个 Rust 测试通过、0 失败**（含全部既有单测/集成测试、新契约测试、多窗口 Store 测试与 `workstation-desktop-core` / `workstation-domain` 属性测试）。
  - `Workstation.app` 打包与 `codesign --verify` 通过，`otool -L` 检查无 `WebKit`/`JavaScriptCore`；`.app --self-test` 实返 `{"ok":true,"engine":"rust-workstation-server","ui":"NSH (Native Shell) pure Rust, zero WebView, zero QuickJS",...}`。
  - `workstation` CLI doctor/launch/overview smoke 通过；`workstation-server schema` 重新导出 39 个 schema 通过断言；Tern Luau 插件 7 个单测文件全部 `unit OK`、`smoke OK`、`typecheck OK: 35 Luau files checked (luau-lsp)`。
- **`bash apps/desktop/scripts/verify-e2e.sh /tmp/workstation-nsh-gallery-arch`（真实 AppKit 离屏 E2E）→ `ALL_NSH_VERIFICATION_PASSED`**：全部 Rust 桌面 `--workspace` 测试再次通过；主流程 7/7、主题色 2/2、动态 DAG 1/1、Workflow Studio 全流程 1/1、新增多窗口弹窗归属隔离 E2E 1/1 全过；产出 **37 张主截图 + 12 张主题截图（共 49 张）**全部落盘校验非空，并新增同步到 `docs/screenshots/nsh/gallery.html`（含 36/37 多窗口隔离实像素证据，已肉眼复核）与 `docs/screenshots/nsh/themes/index.html`。
