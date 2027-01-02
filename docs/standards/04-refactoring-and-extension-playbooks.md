# 04 · 存量巨石拆分路线与新功能准入清单（Playbooks）

> 所属总纲：[Workstation 架构与工程约束规范（总纲）](./README.md) · 本文规定存量架构债的渐进拆分路径、高频开发标准 SOP 与 PR 合入准入检查单。

---

## 1. 存量巨石拆分路线（Strangler Fig 绞杀者策略）

**严禁**拉长周期、无法及时合入主干的“推倒重写大分支”。所有重构**必须**采用小步、可独立编译、可离线自验的渐进拆分策略；每个重构 PR 完成后**必须**通过 `make preflight`、`bash scripts/architecture-guard.sh`，并同步收紧 [`scripts/architecture-guard-baseline.json`](../../scripts/architecture-guard-baseline.json)。

### 1.1 四个解耦演进阶段

```mermaid
flowchart LR
    P1["Phase 1: 控件库 2.0 + UI Gallery"]
    P2["Phase 2: 桌面视图瘦身 + Feature Slice MVI"]
    P3["Phase 3: 服务端 Store 统一 + 消除反向 Port"]
    P4["Phase 4: 后端三大插件化扩展点拆分"]

    P1 --> P2
    P2 --> P3
    P3 --> P4
```

| 阶段 | 核心交付物 | 退出标准（Exit Gate） |
| --- | --- | --- |
| **Phase 1：控件库基建** | 升级 L0 三层语义 Tokens；补齐 L1 布局原语（`HStack`/`VStack`/`SplitPane`/`Text`）与 L2 复合控件（`FormSection`/`FormField`/`Toolbar`/`TabBar`）；搭建独立 UI Gallery 与多主题截图套件。 | 控件库可独立覆盖表单、列表、工具栏、弹窗、空/加载/错态全部常见场景，无业务依赖。 |
| **Phase 2：桌面端解耦** | 抽取 L3 纯 Props Domain Widgets；将超大视图迁移至控件库 + `ViewModel/Intent`；拆分 `StoreInfra` 为垂直 Feature Slice 与通用 `RequestTracker`。 | 视图文件全部 `<= 500` 行；`guard3_view_signal_mutations` 清零；重新设计 UI 时仅需改 L0–L2。 |
| **Phase 3：后端持久化统一** | 将 `workstation-server/src/store/*` 完整迁入 `workstation-infrastructure` 并统一走 `SqliteUnitOfWork` + Outbox；消除 `app_runtime.rs` 中 `Weak<AppState>` 反向 Port。 | `guard4_non_server_append_event` 清零；内部 Port 告别裸 `serde_json::Value`。 |
| **Phase 4：后端扩展域拆分** | 拆分 `gitops.rs`（本地 Git 引擎 + `CodeHostPort`）、`drivers.rs`（`AgentDriver` 注册表）与工作流节点执行器注册表。 | 新增 Agent 驱动、工作流节点或代码托管平台均无需修改调度器/核心主干。 |

### 1.2 Top 存量巨石文件拆分落点表

> 行数基线源自本规范建立时的本地代码测量；依据 `BUDGET-02`，下表文件**只减不增**。

| 存量文件（重构前行数） | 目标拆解落点 | 预期收敛结果 |
| --- | --- | --- |
| `native/crates/workstation-server/src/gitops.rs`（6,591 行） | 本地 worktree/diff/index/rewind 下沉 `workstation-infrastructure::git`（基于 `workstation-git-cmd`）；远端托管抽离为 `CodeHostPort` 适配器 | 按 `repo_diff`、`worktree`、`checkpoint`、`commit_push` 拆分，单文件 `<= 500` 行 |
| `native/crates/workstation-server/src/drivers.rs`（3,611 行） | 抽象统一 `AgentDriver` 接口与 `DriverRegistry`；将 OMP RPC、ACP stdio 及环境探测拆为独立驱动模块 | Supervisor 不再感知具体驱动私有协议，单文件 `<= 500` 行 |
| `native/crates/workstation-server/src/app_runtime.rs`（3,485 行） | 仓储实现迁入 `workstation-infrastructure`；编排逻辑下沉 `workstation-application`；删除 `Weak<AppState>` 反向 Port | 退化为 `< 250` 行的纯依赖装配根 |
| `apps/desktop/src/views/task_workspace.rs`（2,885 行） | 拆出 L3 Widgets（`TimelineTurnCard`、`ToolExecutionCard`、`GateApprovalCard`、`PipelineStepper`）与子页签 Presenter；业务状态推导迁至 `desktop-core` | 每个子视图 `<= 400` 行，清零 5 处 Signal 写入棘轮 |
| `apps/desktop/src/rpc.rs`（2,588 行） | 拆分为 `transport_uds.rs`、`transport_wss.rs`、`push_hub.rs`、`rpc_errors.rs` 与抽象 `RpcGateway` 适配器 | 每模块职责单一，单文件 `<= 500` 行 |
| `apps/desktop/src/views/modals.rs`（2,108 行） | 使用 L2 `ModalOverlay` + `FormSection` + `FormField` 重构；按业务拆分为 `composer_modal`、`omni_modal`、`draft_mr_modal`、`shortcuts_modal` | 单文件 `<= 400` 行，表单校验迁入 `desktop-core` |
| `apps/desktop/src/views/diff_panel.rs`（1,604 行） | 拆出 `DiffFileTree` Widget 与 `diff_review` `ViewModel/Intent` | 单文件 `<= 450` 行，清零 1 处 Signal 写入棘轮 |
| `apps/desktop/src/views/settings.rs`（1,592 行） | 使用 L2 `FormSection` / `FormField` 按分区拆分为连接、安全/DPoP、GitLab、MCP/规则、外观密度子视图 | 单文件 `<= 400` 行 |
| `apps/desktop/src/state/mod.rs`（`StoreInfra` 70+ 字段） | 提炼通用 `RequestTracker<K>`；按 Feature Slice 拆分各域纯 Reducer 到 `workstation-desktop-core` | 宿主壳 `Store` 退化为轻量会话装配器 |

---

## 2. 三大高频开发场景标准 SOP

### Playbook A · 新增后端功能与 RPC 接口

1. **定义协议契约**：在 `workstation-protocol` 定义强类型请求/响应/事件 DTO（派生 `Serialize`、`Deserialize`、`JsonSchema`）；严禁新增裸 `Value` 接口。
2. **编写纯领域逻辑**：在 `workstation-domain` 添加聚合、状态转移或纯校验函数，失败统一返回 `DomainError` 枚举变体（禁止写字符串前缀错误码）。
3. **编写用例与安全策略**：在 `workstation-application` 实现 `*AppService` 与必要的细粒度 Port trait；涉及远程会话限制的校验放入 `security_policy.rs` 并补纯单测。
4. **实现基础设施适配器**：在 `workstation-infrastructure` 编写 SQLite 仓储、迁移 DDL 与 `SqliteUnitOfWork` 事务；状态变更与领域事件统一走 `outbox::emit_event_tx`。若涉及本地 Git，必须走 `workstation-git-cmd`。
5. **挂载薄 RPC 路由**：在 `workstation-server/src/server/security.rs` 配置最小权限 Scope；在对应路由文件新增 `<= 18` 非空行的薄 `match method` 分支，仅做鉴权、反序列化与委托调用。
6. **同步契约 Schema**：运行 `make update-schemas` 刷新 [`contracts/workstation-server-schemas.json`](../../contracts/workstation-server-schemas.json)。
7. **验证与测试**：补充 Domain 纯单测与 `workstation-server/tests/` 契约集成测试，运行 `bash scripts/architecture-guard.sh` 与 `make preflight`。

### Playbook B · 新增桌面端业务功能（Feature Slice）

1. **实现纯核心逻辑**：在 `workstation-desktop-core` 创建独立特性模块，定义 `State`、`Intent`、`Event`、`Effect`、`reduce`、`select_vm`，并编写零 UI 依赖的纯 Rust 状态机单元测试（覆盖正常路径、错误回退、异步乱序丢弃）。
2. **检查控件库完备性**：梳理所需 UI 控件；若 `workstation-ui-kit` 缺少通用布局、表单或反馈控件，**必须先按 Playbook C 补齐控件库**，禁止在业务视图中临时手搓。
3. **实现纯展示组件**：复杂或可复用的领域卡片先封装为 L3 纯 Props Domain Widget（零 `Store`）。
4. **编写 Presenter 视图**：在 `apps/desktop/src/views/<feature>/` 组合 `ui-kit` / Widgets，只读取 `ViewModel` 并 `dispatch(Intent)`；确保零裸 `px(...)`、零裸色值、零 `.set(`/`.update(`，单文件 `<= 500` 行。
5. **接入 Effect Adapter 与工作台注册表**：在宿主层执行异步 `Effect`（使用 `spawn` + `blocking` + 统一请求代次跟踪），绑定 `CapabilityState` 与正确的 `KeyScope`。
6. **验证与测试**：补充 `nsh-testing` Headless UI 交互测试，涉及核心界面时运行离屏 E2E 核验。

### Playbook C · 新增/改版 UI 控件或调整视觉体系

1. **定义/更新令牌**：在 [`design-system/tokens.json`](../../design-system/tokens.json) 中维护跨主题语义令牌（遵循 `accent` 与门禁琥珀色 `warn` 永久隔离、浅/暗色双态对比度达标）。
2. **同步跨端产物**：运行 `python3 design-system/sync_tokens.py` 自动更新 Rust 与 Tern CSS 生成文件，并跑通 `design-system` 单测。
3. **实现纯控件**：在 `workstation-ui-kit` 按 L1/L2 层级实现纯受控组件；间距/内边距/字号仅接收语义枚举；可交互图标按钮API 强制要求 `accessibility_label` 与 `test_id`；热区 `>= 24×24px`。
4. **入驻 UI Gallery 验证**：将新控件或其全状态矩阵（Default / Hover / Disabled / Loading / Error / 长文本）注册到 UI Gallery，在明/暗预设主题下核验视觉一致性。
5. **业务层按语义接入**：在业务视图中引用新语义角色/控件，**严禁**反向渗透任何业务特化逻辑进 `workstation-ui-kit`。

---

## 3. 提交与 Code Review 强制准入清单（Definition of Done）

每次 PR 提交或 Coding Agent 完成任务前，**必须**逐项核验：

- [ ] **架构边界**：`bash scripts/architecture-guard.sh` 六道防线全部输出 `ARCHITECTURE_GUARD_PASSED`。
- [ ] **体量预算**：新建生产 `.rs` 文件 `<= 500` 行；触碰存量 `> 800` 行大文件时原文件净行数未增加；新增 RPC arm `<= 18` 非空行。
- [ ] **后端契约**：无新增裸 `serde_json::Value` 业务契约；无新增 `Weak<AppState>` 反向 Port；无新增 `Store::append_event` 调用；若改动 RPC 协议已执行 `make update-schemas`。
- [ ] **桌面状态**：新业务逻辑与防乱序逻辑已写入 `workstation-desktop-core` 并附纯单测；无新增根 `StoreInfra` 散装 `*_req_seq` 字段；所有 `Signal` 写入仅在引擎主线程且已收口出 View。
- [ ] **UI 控件与设计系统**：新建/重构视图零裸 `px(...)`、零裸色值、零 `.set(`/`.update(`；纯符号按钮均提供 `.accessibility_label(...)`；如改动 `tokens.json` 已通过 `sync_tokens.py --check`。
- [ ] **棘轮只减不增**：未上调 `scripts/architecture-guard-baseline.json` 中任何数字或新增豁免；若已改善，已同步下调或移除键名。
- [ ] **品牌命名与质量门禁**：产品标识统一使用 `workstation` / `Workstation` / `WORKSTATION`；已通过 `make fmt-check`、`make lint` 与受影响工作区的 `make preflight` / 测试套件。
