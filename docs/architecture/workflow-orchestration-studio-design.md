# 工作流编排工坊（Workflow Orchestration Studio）与动态工作流复查设计

> **日期**：2026-12-31  
> **状态**：✅ 已实现并通过全量离线验证与真实 AppKit E2E 验证（2026-12-31）  
> **HTML 设计稿 / 交互稿**：[`../design/workflow-studio-design.html`](../design/workflow-studio-design.html)（可点击/拖拽/连线/编辑/保存草稿/发布/回滚交互画布，`?selftest=1` 内置自检，已实测 31 组断言全过；`?embed=studio` 纯画布预览；[`预览 PNG`](../design/workflow-studio-prototype-preview.png)）  
> **前置与规范文档**：
> - 后端分层与协议约束：[`../standards/01-backend-and-protocol-constraints.md`](../standards/01-backend-and-protocol-constraints.md)
> - 桌面端 MVI 与切片约束：[`../standards/02-desktop-mvi-and-feature-slices.md`](../standards/02-desktop-mvi-and-feature-slices.md)
> - 桌面实现架构：[`nsh-desktop-client-implementation.md`](./nsh-desktop-client-implementation.md)
>
> **目标**：让 Super-agent 的工作流不仅能「运行中临时加减节点」，还具备完整的**编排 → 保存草稿 → 预检 → 发布版本 → 复用实例化 → 在线应用 → 版本回溯**闭环；桌面端提供原生可视化编排面板（NSH 纯 Rust，零 WebView / 零 JS），并修复复查中发现的动态工作流活性与数据膨胀隐患。

---

## 1. 动态工作流复查报告（本轮重新逐行核查的新发现）

上一轮已修复 DAG 原子变更、CAS 版本冲突、门禁按 `nodeAttempt` 消费、工作区目录互斥与启动恢复等问题。本轮围绕「长期编排、保存、面板编辑、复用」重新检查 `workflow.rs`、`workflow_edit.rs`、`store.rs`、`supervisor.rs`、`server.rs`、`db.rs` 与桌面 `launch.rs` / `workflow_edit.rs` / `context_panel.rs`，新确认 **10 项真实缺陷或能力缺口**：

| 编号 | 严重度 | 位置 | 问题与根因 | 本方案修复 |
| --- | --- | --- | --- | --- |
| **D-01** | **P0** | `workflow.rs:681,745`、`workflow_edit.rs:325`、`workflow.rs:518` | **`cancelled` 节点导致父循环永久空转死锁**：`cancelNode(remove=false)` 把节点写为 `cancelled`，子任务被外部取消或节点执行取消也把节点写为 `cancelled`；但调度器只调度 `pending`（`cur_st != "pending"` 跳过），完成判定 `row_is_terminal` 只认 `done\|skipped`，且不开门禁、不改父状态。结果：节点既不执行也不终态，父 loop 每 500ms 空转到永远，UI 永远 `running`。 | 引入「无出口非终态节点兜底恢复」不变量：每轮对无 open Gate、不在内存 `running` 集合中的 `cancelled`/`failed` 行统一走标准失败处理函数（自动重试 / `onFailure` 策略 / 开失败门禁），保证任何非终态节点都有确定出口。 |
| **D-02** | **P0** | `workflow.rs:574,479`、`supervisor.rs:1264` | **失败终止被错误记为 `cancelled`，从不发 `task_failed`**：节点失败门禁只有 `retry_node / skip_node / abort`；用户因验收失败点「终止整个工作流（abort）」会置 `cancel_requested=true`，循环顶部统一写 `status='cancelled'` 并发 `task_cancelled`。失败归因与任务成功率统计被污染。 | 区分「用户主动取消任务」（→ `cancelled` + `task_cancelled`）与「失败终止 / 门禁驳回 / 失败策略 `fail`」（→ 父 `status='failed'` + `task_failed` 事件 + push，运行中子任务安全取消、未跑下游标记 `skipped` 并注明原因）。失败 Gate 选项改为 `retry_node / skip_node / fail_workflow`（兼容旧 `abort` 映射到 `fail_workflow`）。 |
| **D-03** | **P1** | `workflow.rs:658-665,711`、`store.rs:599` | **用户插话指令被提前消费后丢弃**：循环每个 tick 无条件 `drain_queued_steer`（事务内立即标 `status='consumed'`），但文本只在「本 tick 恰好新 spawn 了 agent 节点」时拼进 prompt。若本 tick 只启动 command/mobile、并发槽满未启动、或节点已完成无新启动，这批用户指令已从 DB 标记消费却未送达任何 agent，永久丢失。 | 改为 `peek_queued_steer`（只读）+ `consume_steer_ids(ids)`：只有本 tick **确实把指令写入了至少一个启动的 agent 节点 prompt** 时才在 DB 标记 `consumed`；否则保留 `queued` 等后续 agent 节点启动。零丢失、崩溃安全。 |
| **D-04** | **P1** | `workflow.rs:527-540` | **一次失败立即停摆等人裁决，缺少节点级自动重试与失败策略**：任何非 optional 节点（包括偶发抖动的 command 测试、网络脚本）第一次失败就开 `workflow_node_failed` Gate 等人点「重试」，违背「减少人工参与成本」。 | `WorkflowNodeSpec` 新增 `autoRetry: Option<u32>`（0..=5，默认 0 保持旧兼容）与 `onFailure: Option<"gate"\|"skip"\|"fail">`（默认 `None`：非 optional 走 gate、optional 走 skip，完全兼容旧任务）。失败时先按 `autoRetry` 自动重跑并记录事件 `workflow_node_auto_retry`，耗尽后再按 `onFailure` 分流。 |
| **D-05** | **P1** | `store.rs:1041-1054,1148-1151`、`workflow.rs:585-601,637-651` | **幂等键与预算去重键无界写入 `meta` 表**：每次 `workflow.mutate` 把整份 result JSON（含完整 spec）写进 `meta` 键 `wf_mut:{tid}:{key}`，永不删除；预算门禁还写 `wf_budget_done:{gateId}` / `wf_budget_last:{taskId}` 永不清理；且每 tick `list_gates(resolved, 100)` 拉历史已解决门禁再内存过滤。`meta` 本应是小型系统 KV，被当成无限增长日志表。 | `meta` 彻底退出工作流幂等与预算去重：启动迁移一次性 `DELETE FROM meta WHERE key LIKE 'wf_mut:%' OR key LIKE 'wf_budget_done:%' OR key LIKE 'wf_budget_last:%'`；幂等记录与图历史统一存新表 `workflow_graph_versions`（`UNIQUE(task_id, idempotency_key)` 部分索引 + 每任务保留最近 100 版）；`gates` 增加 `consumed_at` 列与部分索引，未消费查询走 SQL `status='resolved' AND consumed_at IS NULL`，预算去重改查最近一条 `workflowBudget` Gate 的 `budgetBase`。 |
| **D-06** | **P1** | `store.rs:1088-1093` | **图拓扑历史覆盖丢失，无法查看旧版、Diff 或回滚**：`task_specs.workflow_spec_json` 每次原地覆盖，只递增 `graph_version` 数字，旧版拓扑无法找回；`workflow_graph_mutated` 事件有 `ops` 但无法还原完整某版快照做可靠 Diff。 | 新增 `workflow_graph_versions` 表（`(task_id, graph_version)` 主键，保存该版完整 `spec_json`、`previous_version`、`ops_json`、`actor`、`reason`、`idempotency_key`、`created_at`）；launch 时写入初始 v1；新增 `workflow.history` / `workflow.getVersion` / `workflow.diff` / `workflow.rollback`（回滚 = 以历史拓扑生成一个**新版本**，不篡改历史、版本号不倒退）。 |
| **D-07** | **P1** | 无模板表；`launch.rs:83-125`、`server.rs:570` | **模板与持久化编排完全缺失**：桌面 `build_launch_params` 从不传 `workflowSpec` 也不传模板参数，用户即使想编排新任务，composer 选 `workflow` 也只能跑硬编码 `builtin_workflow_with_verify`（固定 impl→check 两节点）。设计好的 DAG 无法命名保存、不能跨任务复用、没有版本管理。 | 新增 `workflow_templates` + `workflow_template_versions` 两张表，支持草稿（自动保存 + CAS）与发布版本（不可变快照 + `expectedHeadVersion` CAS + 每模板最多 50 版裁剪）分离；内置 6 个开箱模板（只读基准，可另存副本）；`workstation.launch` 支持 `templateId` / `templateVersion` 或显式 `workflowSpec` 并记录 `sourceTemplateId` / `sourceTemplateVersion` 与初始 `layout`。 |
| **D-08** | **P1** | `workflow.rs:110` | **预检校验太弱，必败配置要跑到一半才暴露**：`validate_dag` 只查空/数量/id 唯一/kind/依赖存在/环，不查 command 节点四路命令来源全空（`workflow.rs:398` 运行时才拒绝）、缺少独立验收锚点、互不相连孤岛子图、并行节点同 cwd 互斥排队、`isolationMode=worktree` 子节点代码不回流、超时/重试范围越界。 | 新增纯函数校验模块 `workflow_validate.rs`（上下文显式注入 `verifyCommands` / `detectedCommands` / `hasParentMobile` / `mode`，不直接碰文件系统，100% 可单测），区分 `errors`（阻断发布/编辑器运行应用）/ `warnings`（风险提示，需用户知情）/ `hints`（良性继承提示，如 command 继承父级验收命令）。RPC `workflow.validate` 返回详细报告 + 拓扑统计（层数、关键路径长度、边数、预计最长链路超时）。 |
| **D-09** | **P2** | `workflow.rs:169-182,672`、`workflow_edit.rs:370` | **节点上下文与 Inspector 信息不全**：① `merge_workflow_nodes` 只回传少数字段，漏 `driverKind` / `isolationMode` / `autonomyProfile` / `protectedPaths` / `mobile` / `notes`，桌面编辑面板拿不到完整初值；② 子任务卡在门禁时节点行仍是 `running`，DAG 卡片看不出「卡在子门禁」；③ agent 子任务 prompt 不含父工作流总目标，多节点协作缺少全局背景；④ `timeoutSec` 上限在引擎是 4h（14400s）、`UpdateNode` 却 clamp 到 3h（10800s），不一致；⑤ `spec.maxParallel` 为空时仍忽略 `settings.set` 的 `workflow.maxParallel`；⑥ `workstation.launch` 幂等复用分支硬编码 `"graphVersion": 1`。 | ① `merge_workflow_nodes` 补全全部 spec 字段；② `getGraph` / `applySpec` / `mutate` 返回中用一次 SQL（`tasks.parent_task_id` 索引）批量查子任务状态与 open Gate 数，写入 `childStatus` / `childOpenGates` / `blockedByChildGate`；③ agent prompt 注入精简「父工作流总目标」段（≤1500 字）+ `notes` 验收要点；④ 超时统一 clamp `10..=14400`；⑤ `max_parallel` 优先级 `spec.maxParallel` → `meta_get("workflow.maxParallel")` → 3，clamp `1..=16`；⑥ launch 复用分支返回真实 `get_workflow_graph_version`。 |
| **D-10** | **P2** | `workflow_nodes` removed 墓碑、`list_workflow_nodes` | **运行行墓碑与上下文拼接可长期累积**：每次 add 不同 id 再 remove 会留下 `status='removed'` 软删行；长期高频改图的单任务 `workflow_nodes` 行数无上界。 | `apply_planned_mutation_tx` 同事务清理该任务超额的 `removed` 墓碑（每任务最多保留最近 100 条 `removed` 记录，且 30 天前的 `removed` 记录清理；历史拓扑与审计已在 `workflow_graph_versions` / `events` 永久可追，运行表保持精简）。 |

> **实现复核修正说明（重要，覆盖上表中 D-01 / D-02 的初稿假设）**：在编写并运行真实测试时核实了两条既有测试明确锁定的契约——① 显式 `cancelNode` 后节点保留 `cancelled`、父任务保持 `running` 是**有意的人工接管等待重跑语义**（`running_node_guards_cancel_node_and_batch_edit_retry_recovery` 断言），因此不自动把 `cancelled` 节点转弹失败门禁，而是保留「重跑/编辑后重跑」恢复入口与清晰摘要；② `workflow_node_failed` 门禁的 `abort` 选项按既有测试契约继续映射到父 `cancelled`，失败终止改用新增的 `fail_workflow` 选项、`onFailure="fail"` 与审批驳回触发（落 `failed` + `task_failed`）。此外在集成测试中新抓到一个真正的 **P0 引擎缺陷**（原 `cancelNode` 对无 `child_task_id` 的 `command/mobile` 运行节点无法停止子进程、进程继续写文件且占用 cwd 互斥锁到超时），已用 **`node_cancels` 节点级取消令牌**彻底修复（详见 §10）。

### 1.1 节点运行态 Liveness 不变量（彻底消除「卡住无人知」）

循环每轮结束完成判定前必须满足以下不变式之一，否则进入兜底收敛：

1. **全部有效节点 `done | skipped` 且 `running` 内存表为空且无 open Gate** → 父任务 `done` + `task_done` 事件一次（循环返回，不会重复触发）。
2. **存在 open 门禁（`waiting_gate`）** → 父任务 `waiting_gate`（已有）；裁决后 `handle_gate_resolved_followup` 唤醒 `wf_notify`，若 loop 已死则重启 loop（`supervisor.rs` 对 `workflow_approval` 也走此分支）。
3. **存在 `pending` 节点**：
   - 依赖已满足且未超预算 → 在 `max_parallel` 与 `target_cwd` 互斥约束下调度；同 cwd 冲突的节点处于「互斥等待」状态（有其它 running 节点占用该 cwd，占用者结束后本节点必然变为可调度——不会死锁，因为同 cwd 占用者本身正在真实执行且受超时约束）；
   - 依赖中有非 `done/skipped` 上游 → 该上游必须属于「`running` 内存中 / `waiting_gate` 有 open Gate / `cancelled`·`failed` 无 open Gate（本轮立即被兜底处理）/ `pending`」之一。若整图没有任何 `running`、没有任何 open Gate、却有 `pending` 节点（说明其上游全是异常状态）→ 对无 open Gate 的异常节点先执行失败处理（开 Gate 或按策略跳过/终止），解锁后继链路。
4. **存在 `cancelled` 或 `failed`（非终态保留语义）行且无 open Gate** → 当轮立即由 `handle_node_failure` 收敛为 `pending`（自动重试）/ `skipped`（策略跳过）/ `waiting_gate`（开失败门禁）/ 触发 `fail_workflow`（父 `failed` 退出）。因此循环**不可能在零 running、零 open Gate、非全 done/skipped 的状态下空转超过一个 tick**。

---

## 2. 编排领域模型：四层分离，职责单一

```
┌─────────────────────────┐        实例化 (launch: templateId/templateVersion)
│  WorkflowTemplate       │ ───────────────────────────────────────────────┐
│  （可复用蓝图元数据）     │                                                 │
│  headVersion, published │        发布 (publish, 不可变快照, 保留50版)          │
│  Spec, Layout, Draft    │ ──► TemplateVersion(v1..vN)                       ▼
└─────────────────────────┘                                        ┌──────────────────────────┐
          ▲   另存为模板 / 从实例保存                                  │  WorkflowInstanceGraph   │
          └──────────────────────────────────────────────────────── │  task_specs +            │
                      在线编排画布编辑后原子应用 applySpec             │  workflow_nodes(运行行)  │
┌─────────────────────────┐  ┌─────────────────────────┐             │  + graphVersion          │
│  Draft（草稿）           │  │  Layout（布局）           │             │  + sourceTemplateId/Ver  │
│  编辑器自动保存          │  │  节点坐标/视口，独立保存    │             └──────────┬───────────────┘
│  不改 headVersion       │  │  不 bump graphVersion、  │                        │ 每次应用原子写入
│  不影响任何运行实例      │  │  不改任务 updated_at     │                        ▼
└─────────────────────────┘  └─────────────────────────┘             GraphVersion(v1..vN，保留100版)
```

### 2.1 核心概念

1. **WorkflowTemplate（模板）**：跨任务复用的编排蓝图。存纯 `WorkflowSpec`（不含 `status/childTaskId/summary/attempt` 等运行态）+ `WorkflowLayout`（节点 `x,y` 坐标与视口 `panX, panY, zoom`）+ 元数据（名称、描述、分类、标签、`builtin` 标记）。
2. **Draft（草稿）**：模板行上的 `draft_json`（`{ spec, layout, name, description, category, tags, baseVersion, savedAt }`）。
   - 用户在已有用户模板上编辑，停止输入约 1.2s 后自动调 `workflow.saveDraft` 防抖落盘；崩溃/重启后打开该模板自动恢复草稿并提示「已恢复未发布草稿（基于 v{N}）」。
   - 草稿 CAS：`expectedUpdatedAt` 乐观锁（客户端每次成功保存草稿后更新本地 `templateUpdatedAt` 时间戳）；冲突返回 `VERSION_CONFLICT`，客户端提示「其他窗口已修改草稿」，可「重新加载」或「强制覆盖保存」。
   - **内置模板（`builtin=1`）只读**：后端拒绝直接改 `saveDraft` / `publishTemplate` / `archiveTemplate`；前端在编辑内置模板时点「保存草稿/发布」会自动走「另存为我的模板」流程（`createTemplate` 一次落库发布 v1），保证内置基准永不被污染，未来服务端升级内置模板也不会覆盖用户副本。
3. **发布版本（TemplateVersion）**：不可变快照 `(template_id, version)`。`publishTemplate` 需通过 `validate_dag` + 模板模式预检（`errors` 为空），在单事务内完成 `version = head_version + 1`、写版本表、更新主表 `head_version / published_spec_json / layout_json`、清空 `draft_json`、裁剪超过 50 个的旧版本。`expectedHeadVersion` CAS 防两个窗口基于同一 `head_version` 重复发版（双击/并发必有一个收到 `VERSION_CONFLICT`）。
   - 回滚模板：`rollbackTemplate` 读取指定历史版本的 `spec/layout`，调用同一发布逻辑生成 `head_version + 1` 新版本，`note = "回滚自 v{K}"`，绝不修改或删除历史记录。
4. **WorkflowInstanceGraph（任务实例图）**：某次具体任务的当前生效 DAG，继续由 `task_specs.workflow_spec_json`（当前拓扑缓存）+ `tasks.workflow_graph_version`（权威版本号）+ `workflow_nodes`（运行行）构成。
   - `task_specs` 增加 `source_template_id TEXT`、`source_template_version INTEGER`、`layout_json TEXT NOT NULL DEFAULT '{}'`。实例记录自己派生自哪个模板的哪一版；当该模板发布了更高 `head_version` 时，实例编排面板显示「源模板已更新至 v{N}（当前基于 v{M}）」并提供「对比差异 / 将模板 v{N} 应用进来」（走同一个 `applySpec` 安全合并矩阵，已完成节点成果默认保留）。
5. **GraphVersion（实例图历史版本）**：每次拓扑或节点参数变更（`mutate` / `applySpec` / `rollback`）生成的新版本快照。布局微调（拖动卡片位置）**不产生新 GraphVersion**（只写 `layout_json`），避免挪一下卡片就刷出几十个历史版本。

### 2.2 画布坐标与拓扑分离

- `WorkflowSpec` 里不存像素坐标，拓扑（`depends_on`）是唯一事实来源。
- `WorkflowLayout` 结构：`{ "nodes": { "<nodeId>": {"x": 120.0, "y": 80.0} }, "panX": 0.0, "panY": 0.0, "zoom": 1.0 }`。
- 打开编辑器时布局解析优先级：`layout.nodes[id]` 已存在的坐标 → 否则用 `auto_layout`（拓扑分层 + 层内重心排序减少交叉）计算初始坐标。删掉节点后残留的坐标键在保存时过滤掉（只保留当前 `nodes` 中存在的 id），布局 JSON 不会无限积累死键。

---

## 3. 节点类型、参数与执行语义扩展

### 3.1 四种节点 `kind`

| `kind` | 中文标签 | 执行体 | 是否产生子任务 | 完成条件 |
| --- | --- | --- | --- | --- |
| `agent` | 智能体实现 | `mode=autonomy` 子任务（继承父 driver、autonomy、verifyCommands、protectedPaths，可被节点字段覆盖） | 是（`parent_task_id=父任务`） | 子任务闭环验收 `done`；`failed/cancelled` 进入失败策略 |
| `command` | 命令验证 | 在目标 cwd 执行 `command`（优先）或 `verifyCommands`（或继承父级 / 自动探测）+ 受保护文件快照比对 | 否（引擎内直接跑子进程，受 cancel 信号控制） | 退出码 0 且受保护文件未被篡改 → `done` |
| `mobile` | 移动端验收 | `mobile::run_mobile_verify`（iOS/Android 构建安装、启动、UI 步骤断言） | 否（占用设备租约） | `res.passed` → `done`，infra_busy 支持 `autoRetry` |
| `gate` | **人工审批门禁（新增）** | 纯引擎控制节点，不 spawn 子进程 | 否（直接创建父任务 `workflow_approval` Gate） | 调度即置 `waiting_gate` 并开 `workflow_approval` Gate：`approve`→`done`；`skip_node`→`skipped`（知情跳过留审计）；`reject`→驳回并终止工作流（父 `failed`）。门禁挂起期间**不阻塞无依赖关系的其它并行分支**，只阻塞本节点下游。 |

### 3.2 `WorkflowNodeSpec` 新增字段（全部 `#[serde(default)]`，旧 JSON 零迁移可读）

```rust
pub struct WorkflowNodeSpec {
    // 已有：id, title, kind, goal, cwd, driver_kind, isolation_mode,
    //       verify_commands, command, mobile, depends_on, optional,
    //       timeout_sec, autonomy_profile, protected_paths, locked, origin
    #[serde(default)] pub notes: Option<String>,         // 验收要点/注意事项（注入 agent prompt）
    #[serde(default)] pub auto_retry: Option<u32>,       // 失败后自动重试次数 0..=5（默认 0）
    #[serde(default)] pub on_failure: Option<String>,    // "gate"(默认) | "skip" | "fail"
}
```

- `autoRetry` 计数规则：第 `attempt` 次尝试失败（`attempt` 从 1 开始）且 `attempt <= autoRetry` 且非整流取消 → 不建 Gate，写事件 `workflow_node_auto_retry { nodeId, attempt, nextAttempt: attempt+1, maxAutoRetry, summary }`，节点回 `pending` 等待下一 tick 立即重跑，`summary` 保留上次失败原因（`execute_node_inner` 的 agent prompt 已会自动拼接 `prev_summary`「上一轮未通过原因」，自动重试天然带失败上下文自修复！）。
- `onFailure` 耗尽或不可自动重试时：
  - `skip`（或 `optional=true` 且未显式指定 `onFailure`）→ `skipped`；
  - `fail` → 节点 `failed`，级联将下游未完成的非 done 节点置 `skipped`（原因「因上游 X 失败终止而跳过」），取消仍在 `running` 的并行分支子任务，父任务置 `failed` 并发 `task_failed` 事件后退出循环（不等人点 Gate，适合无人值守批处理管线中的硬性卡口）；
  - `gate`（默认）→ 建 `workflow_node_failed` Gate 等人裁决（`retry_node` / `skip_node` / `fail_workflow`）。
- `id` 规则统一收敛进 `validate_dag`：`1..=64` 字符，仅允许 ASCII 字母数字与 `_ . -`（与 `AddNode` 原有规则一致），所有入口（launch、createTemplate、applySpec、mutate）共享同一套 id 约束。`timeoutSec` clamp 统一 `10..=14400`（10 秒～4 小时）。

### 3.3 模板变量插值（运行时解析，不污染模板拓扑）

模板/节点文本支持占位符（`interpolate_text` 纯函数）：

| 占位符 | 替换值 |
| --- | --- |
| `{{goal}}` 或 `{{task.goal}}` | 父工作流任务总目标 `tasks.objective` |
| `{{task.cwd}}` | 父工作流基础工作目录 `effective_cwd`（即节点默认共享的集成目录） |
| `{{node.id}}` | 当前节点 `id` |
| `{{node.title}}` | 当前节点 `title` |

- **为什么运行时插值而不是 launch 时替换字符串**：实例 `spec` 保留 `{{goal}}` 原文，后续做「实例与源模板 Diff」「同步模板新版本」时不会因总目标文本不同把每个节点都误判为参数已修改；用户在画布 Inspector 中也能看懂并编辑 `{{goal}}` 语义。编辑器 Inspector 提供「插入变量」快捷小按钮（点击把 `{{goal}}` 追加到光标/末尾）。

---

## 4. 存储 Schema v3 与防巨表设计

### 4.1 新增表与列（`db.rs` `init_schema` 幂等执行，`PRAGMA user_version = 3`）

```sql
CREATE TABLE IF NOT EXISTS workflow_templates (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    category TEXT NOT NULL DEFAULT 'custom',
    tags_json TEXT NOT NULL DEFAULT '[]',
    builtin INTEGER NOT NULL DEFAULT 0,
    head_version INTEGER NOT NULL DEFAULT 0,
    published_spec_json TEXT,
    layout_json TEXT NOT NULL DEFAULT '{}',
    draft_json TEXT,
    archived INTEGER NOT NULL DEFAULT 0,
    use_count INTEGER NOT NULL DEFAULT 0,
    last_used_at INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_wft_list ON workflow_templates(archived, category, updated_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS workflow_template_versions (
    template_id TEXT NOT NULL,
    version INTEGER NOT NULL,
    spec_json TEXT NOT NULL,
    layout_json TEXT NOT NULL DEFAULT '{}',
    note TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    PRIMARY KEY (template_id, version)
);
CREATE INDEX IF NOT EXISTS idx_wftv_time ON workflow_template_versions(template_id, created_at DESC);

CREATE TABLE IF NOT EXISTS workflow_graph_versions (
    task_id TEXT NOT NULL,
    graph_version INTEGER NOT NULL,
    previous_version INTEGER NOT NULL DEFAULT 1,
    spec_json TEXT NOT NULL,
    ops_json TEXT NOT NULL DEFAULT '[]',
    actor TEXT NOT NULL DEFAULT '',
    reason TEXT NOT NULL DEFAULT '',
    idempotency_key TEXT,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (task_id, graph_version)
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_wfgv_idem
    ON workflow_graph_versions(task_id, idempotency_key)
    WHERE idempotency_key IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_wfgv_task_time
    ON workflow_graph_versions(task_id, created_at DESC);
```

`ensure_column` 增列（可空或有常量默认值，老库平滑升级）：

- `task_specs`：`source_template_id TEXT`、`source_template_version INTEGER`、`layout_json TEXT NOT NULL DEFAULT '{}'`；
- `gates`：`consumed_at INTEGER`；
- 部分索引：`idx_gates_unconsumed ON gates(task_id, status, kind) WHERE consumed_at IS NULL`（只索引未消费行，体积极小；门禁消费后 `consumed_at` 非空自动退出该索引，这是 SQLite 部分索引标准用法）。

一次性清理（`init_schema` 内幂等执行）：

- `DELETE FROM meta WHERE key LIKE 'wf_mut:%' OR key LIKE 'wf_budget_done:%' OR key LIKE 'wf_budget_last:%';`

### 4.2 单表容量上界与查询复杂度账本

| 表 | 单行大小量级 | 单键行数上界 | 保留策略 | 主要查询与索引 |
| --- | --- | --- | --- | --- |
| `workflow_templates` | ~4–16 KB（含 published/draft JSON，列表查询不 SELECT 大字段） | 用户创建量（几十~几百行），单实例硬上限软保护：活跃模板建议 ≤5000，创建时检查未归档总数 >20000 拒绝并提示清理 | `archived=1` 软删除；列表默认过滤 `archived=0`，分页 `limit`（默认 50，最大 200）+ `offset` | `idx_wft_list(archived, category, updated_at DESC, id DESC)`，搜索 `name/description LIKE` 限制 `LIMIT` 分页 |
| `workflow_template_versions` | ~4–16 KB | **每模板硬上限 50 行** | 每次发布事务内 `DELETE ... WHERE template_id=? AND version <= new_version - 50` | 主键 `(template_id, version)` 精确 O(log n) 点查；`listTemplateVersions` 按 `version DESC LIMIT` |
| `workflow_graph_versions` | ~4–20 KB（含 spec/ops JSON） | **每任务硬上限 100 行**（幂等键也在这 100 行内） | 每次写入事务内 `DELETE ... WHERE task_id=? AND graph_version <= new_gv - 100` | 主键 `(task_id, graph_version)` 点查；唯一部分索引 `(task_id, idempotency_key)` 幂等 O(1) 查询；列表 `WHERE task_id=? ORDER BY graph_version DESC LIMIT ?` |
| `workflow_nodes` | ~1 KB | 有效节点 ≤64（`validate_dag` 硬上限）；`removed` 墓碑**每任务最多 100 条** | 每次变更事务内物理删除超出最近 100 条（或 `updated_at < now-30天`）的 `status='removed'` 行；审计不丢（在 `workflow_graph_versions` 与 `events`） | 主键 `(parent_task_id, node_id)` + `idx_wfn_parent(parent_task_id, status)`，单任务扫描行数 ≤ 约 200 行 |
| `gates` | 既有结构不变（仅多 8 字节可空列） | 既有 | 既有 | `idx_gates_unconsumed` 部分索引保证「未消费已裁决门禁」查询只扫未消费行（稳态接近 0 行），不再每 tick 拉 100 条历史 resolved 行 |
| `meta` | 既有 KV | **零新增工作流行**（迁移清理历史 `wf_mut:*` 等垃圾键） | 只存系统配置与少量开关 | 主键点查 |

**结论**：经过本轮改造，任何单张表都不会因「持续编排、持续改图、拖动画布、自动重试、幂等重发」而出现单行任务/单模板的巨型行堆或无限增长的 KV 膨胀；`meta` 回归纯配置用途。

### 4.3 事务原子性

`store.rs` 抽出统一内部事务函数 `apply_planned_mutation_tx`，`workflow.mutate`（GraphOp 批）与 `workflow.applySpec`（整图 diff 原子应用）与 `workflow.rollback` **共用同一个事务函数**：

1. 若带 `idempotencyKey`：先查 `workflow_graph_versions WHERE task_id=? AND idempotency_key=?`，命中则直接返回该版本已记录的 `spec` 与当前运行行合并结果，并标 `idempotentReplay: true`（不重写任何行、不新发事件、不重复递增版本）。
2. 校验 `mode='workflow'` 与 `expectedGraphVersion` CAS（不符 → `VERSION_CONFLICT`）。
3. 写 `task_specs.workflow_spec_json`（`task_specs.layout_json` 若随请求提供则一并更新，否则保留原布局）、`tasks.workflow_graph_version`。
4. 写 `workflow_nodes` 变更行；对 `cancel_gate_node_ids` 关闭 `kind IN ('workflow_node_failed','workflow_approval')` 的 open Gate（状态 `cancelled` 并发 `gate_cancelled` 事件）。
5. 插入 `workflow_graph_versions` 新版本快照 + 裁剪超过 100 版的旧快照 + 清理超额 `removed` 墓碑。
6. 父状态同步（有 `parent_should_run` 且非执行中则置 `ready` 以便 supervisor 拉起；`start=false` 时保留原终态/暂停态不拉起 loop）+ `emit_event_tx` 发 `workflow_graph_mutated`（payload 带 `graphVersion, previousVersion, actor, reason, diffSummary, opsCount, rewiredEdges, warnings`），事务提交后 `hub.publish_event` 推送。

---

## 5. RPC 契约总表

权限 scope 沿用现有模型：只读 `local:read`，改图与模板写入 `task:submit`。

| RPC | scope | 关键参数 | 返回与语义 |
| --- | --- | --- | --- |
| `workflow.listTemplates` | `local:read` | `category?`, `query?`, `includeArchived?`, `limit?`(默认50/上限200), `offset?` | `{ templates: [ { id, name, description, category, tags, builtin, headVersion, hasDraft, nodeCount, useCount, lastUsedAt, createdAt, updatedAt, archived } ], total }`（列表不携带大 JSON 字段，轻量秒开） |
| `workflow.getTemplate` | `local:read` | `id` | `{ template: { ..., publishedSpec, layout, draft, ... }, versions: [最近20个版本元数据] }`；草稿优先在编辑器载入（可一键切回已发布版） |
| `workflow.createTemplate` | `task:submit` | `id?`, `name`, `description?`, `category?`, `tags?`, `spec`, `layout?`, `publish?`(默认true) | 校验非内置 id 冲突、`validate_dag`；`publish=true` 时跑模板模式预检（无 errors）→ 建模板并发布 v1；`publish=false` → 存为纯草稿（`headVersion=0`） |
| `workflow.saveDraft` | `task:submit` | `id`, `spec`, `layout?`, `name?`, `description?`, `category?`, `tags?`, `expectedUpdatedAt?`, `force?` | 保存草稿到非内置模板；`expectedUpdatedAt` CAS 防多窗口互踩（`force=true` 可覆盖）；不改 `headVersion`、不碰已发布版 |
| `workflow.publishTemplate` | `task:submit` | `id`, `spec?`(默认取草稿), `layout?`, `note?`, `name?`, `description?`, `category?`, `tags?`, `expectedHeadVersion?` | 预检无 errors 后发布 `headVersion+1`，清空草稿，保留最近 50 版；返回 `{ id, version, headVersion, spec, layout, savedAt, validation }` |
| `workflow.listTemplateVersions` | `local:read` | `templateId`, `limit?`(默认30/最大50), `offset?` | `{ versions: [ { version, note, createdAt, nodeCount } ], total }` |
| `workflow.getTemplateVersion` | `local:read` | `templateId`, `version` | `{ templateId, version, spec, layout, note, createdAt }` |
| `workflow.rollbackTemplate` | `task:submit` | `templateId`, `version`, `note?`, `expectedHeadVersion?` | 以指定历史版本的 `spec/layout` 发布一个**新版本**（`head_version+1`） |
| `workflow.duplicateTemplate` | `task:submit` | `id`, `name?`, `version?`(默认已发布版/无发布版取草稿) | 另存为用户模板（`builtin=0`），立即发布 v1，返回新模板详情 |
| `workflow.archiveTemplate` | `task:submit` | `id`, `archived` | 软归档/恢复用户模板（内置模板拒绝归档） |
| `workflow.validate` | `local:read` | `spec`, `mode?`(`template`/`instance` 默认 instance), `cwd?`, `verifyCommands?`, `hasParentMobile?` | `{ ok, errors: [{code,nodeId,message}], warnings: [...], hints: [...], stats: { nodeCount, edgeCount, layerCount, criticalPathLength, components, maxParallel, estimatedTimeoutSec } }` |
| `workflow.diff` | `local:read` | `{ baseSpec, targetSpec }` 或 `{ taskId, baseGraphVersion?, targetGraphVersion? }`（后者省略 target 则对比当前图） | `{ addedNodes: [...], removedNodes: [...], modifiedNodes: [{id, title, fields: [...]}], addedEdges: ["a->b"], removedEdges: [...], unchangedCount, summary: { added, removed, modified, addedEdges, removedEdges } }` |
| `workflow.applySpec` | `task:submit` | `taskId`, `spec`, `expectedGraphVersion?`, `layout?`, `resetDoneNodeIds?`, `resetChangedDone?`(默认false), `forceLocked?`(默认false), `cancelNodeIds?`(允许取消并覆盖的 running 节点), `start?`(默认true) | **画布整图一次原子提交**：服务端 diff 当前图与目标图，bypass 接线已删除节点，按安全矩阵校验后单事务写新版本；返回 `{ taskId, graphVersion, previousVersion, spec, nodes, diff, rewiredEdges, warnings, applied }` |
| `workflow.mutate` | `task:submit` | 原有 `GraphOp` 参数不变（幂等与快照改为落 `workflow_graph_versions`） | 与现有兼容，额外返回最新 `layout`、完整 `nodes` 字段 |
| `workflow.getGraph` | `local:read` | `taskId` | 在现有基础上补全每个节点完整 spec 字段 + `childStatus` / `childOpenGates` / `blockedByChildGate`，并返回 `layout`、`sourceTemplateId`、`sourceTemplateVersion` |
| `workflow.saveLayout` | `task:submit` | `taskId`, `layout` | 只更新 `task_specs.layout_json`，**不递增 `graph_version`、不改 `tasks.updated_at`**，返回 `{ ok: true, savedAt }` |
| `workflow.history` | `local:read` | `taskId`, `limit?`(默认30/最大100) | `{ versions: [ { graphVersion, previousVersion, actor, reason, opsCount, nodeCount, createdAt, hasSnapshot } ] }`（`hasSnapshot=false` 表示超出保留窗口被淘汰的早期版本） |
| `workflow.getVersion` | `local:read` | `taskId`, `graphVersion` | `{ graphVersion, spec, actor, reason, createdAt, diffWithCurrent }` |
| `workflow.rollback` | `task:submit` | `taskId`, `targetGraphVersion`, `expectedGraphVersion?`, `resetDoneNodeIds?`, `start?` | 以历史版本拓扑为目标调用 `applySpec` 规划器，生成新 `graphVersion`（历史只追加） |

`workstation.launch` 扩展（向后兼容）：

- 新增可选字段 `templateId`、`templateVersion`、`workflowLayout`。
- `mode="workflow"` 时拓扑来源优先级：`req.workflowSpec`（画布当前编辑结果直接启动）→ `templateId` 指定模板（指定版本 / 最新发布版 / 若该模板只有草稿则报错提示先发布或显式传 spec）→ 现有 `builtin_workflow_with_verify`。
- 实例的 `graph_version` 一律从 `1` 开始（模板自身版本号与实例 `graph_version` 分开计）；`task_specs` 记录 `source_template_id` / `source_template_version` / 初始 `layout_json`；同事务（或紧随的初始快照写入）在 `workflow_graph_versions` 写入 `graph_version=1`（`actor="launch"`, `reason="从模板实例化"` 或 `"初始工作流拓扑"`）；首次创建（非 `reused`）且指定了 `templateId` 时 `use_count+1, last_used_at=now`。返回补充真实 `graphVersion` 与 `preflight` 报告摘要（不因良性提示阻断 launch，保持旧测试与自动化完全兼容）。

`workstation` CLI 扩展（`workstation workflow ...`）：

- 既有 `show / add / remove / retry / parallel` 保持不变；
- 新增 `templates [--category C] [--query Q]`、`template-get --id ID`、`template-save --file SPEC.json --name NAME [--id TPL] [--note N]`（有 `--id` 且模板已存在则发布新版本，否则创建并发布 v1）、`apply --task T --file SPEC.json [--no-start]`、`validate --file SPEC.json [--cwd DIR] [--template]`、`history --task T`、`rollback --task T --version N`。

---

## 6. 整图原子应用规划器 `plan_apply_spec` 安全矩阵

输入：`cur_spec`、`cur_rows: HashMap<String, NodeRuntimeInfo>`、`target_spec`（画布目标拓扑）、`opts: ApplySpecOptions { reset_done_ids, reset_changed_done, force_locked, cancel_node_ids, rewire_removed: "bypass"|"detach" }`。

输出：复用 `PlannedMutation`（外加 `diff: Value`），与 `GraphOp` 规划器共享落库事务。

1. **前置校验**：目标图非空、≤64 节点、通过 `validate_dag`（id 合法、kind ∈ agent/command/mobile/gate、依赖存在、无自环/环）；`max_parallel` 若给出须 `1..=16`。
2. **删除集合** `removed = cur_ids - target_ids`：
   - 若节点状态为 `running` 且不在 `cancel_node_ids` 中 → 报错（提示「节点 X 正在运行，如需删除请确认同时取消该节点」；客户端在确认弹窗里把这类节点自动放进 `cancelNodeIds` 并在用户确认后传入）；
   - 在 `cancel_node_ids` 中的 `running` 节点：将其 `child_task_id` 加入 `cancel_child_task_ids` 取消子任务；
   - 若 `cur.locked == true` 且 `!force_locked` → 报错（客户端弹确认框说明「关键锚点已锁定」，用户确认后传 `forceLocked=true`）；
   - 运行行写入 `status="removed", mark_removed=true`（软删，保留历史子任务指针与摘要）；若该节点 `waiting_gate` → 加入 `cancel_gate_node_ids` 联动关闭 open Gate。
3. **悬空依赖自动 bypass（针对 target 中保留节点）**：
   - 若保留节点 `t.depends_on` 里仍引用了 `removed` 中的 id `d`，说明用户在画布删了节点 `d` 但未手动摘掉这条边 → 自动将 `d` 替换为 `d` 在原图 `cur_spec` 中的 `depends_on` 上游集合（逐层展开直到只剩保留节点 id，去重、去自环）。若用户在画布已手动删掉指向 `d` 的线，`t.depends_on` 本就不含 `d`，绝不多接线（尊重用户手动断线意图）。记录 `rewired_edges` 供结果展示。`rewire_removed="detach"` 时直接剔除悬空引用不补上游。
4. **保留节点（交集）逐节点处理**：
   - 参数差异 `params_changed` 比较所有影响执行的字段（`title, kind, goal, cwd, driver_kind, isolation_mode, verify_commands, command, mobile, optional, timeout_sec, autonomy_profile, protected_paths, notes, auto_retry, on_failure`；`locked` 只是防误删保护标记，不算执行参数，改 `locked` 不要求重跑已完成节点）。
   - 依赖差异 `deps_changed`：`running` 或 `waiting_gate` 节点若 `deps_changed` 或 `params_changed` → 若该节点在 `cancel_node_ids` 中则先取消子任务/关 open Gate 并允许改（状态转 `pending`），否则报错（`INVALID_INPUT` 中文指明节点与字段）。
   - 已完成类（`done | skipped`）且 `params_changed`：
     - 若 `reset_changed_done || reset_done_ids.contains(id)` → 状态重置 `pending`（summary「参数已更新，等待重新执行」，旧 `child_task_id` 保留可追溯直到新子任务启动覆盖）；
     - 否则 → 保留原 `done/skipped` 状态（更新 `spec` 定义供后续显式重跑使用），写入 `warnings`：「节点 X 已完成且参数有更新，本次保留已完成结果未重跑；如需重跑请勾选重跑或使用节点重跑」。
   - `failed | cancelled` 且 (`params_changed` 或 `reset_done_ids.contains(id)`) → 自动重置为 `pending`（用户在 Inspector 改了失败节点的命令再点「应用并运行」，无需再手动多点一次「重跑」，一气呵成），`parent_should_run=true`。
   - `pending` 节点：更新定义与依赖，状态保持 `pending`。
5. **新增节点（`target_ids - cur_ids`）**：写入 `pending, attempt=0, summary=""`，`origin` 默认 `"user"`（未指定时），`parent_should_run=true`。
6. **版本与并发**：`next_spec.graph_version = cur_gv + 1`；`max_parallel = target.max_parallel.or(cur.max_parallel)`；`diff = diff_workflow_specs(cur_spec, next_spec)` 附入返回 JSON。

---

## 7. 桌面端 Workflow Studio 设计（NSH 纯 Rust 原生画布）

### 7.1 入口与打开方式

1. **左侧底部「工具与资源」新增「工作流编排」**（图标 `workflow` / 分支图符号，shortcut 提示 `⌘⇧F` 或点击）：打开主工作区顶级 tab `active_tab = "workflow_studio"`。默认进入「模板」模式；若当前 `selected_id` 是 `workflow` 任务也可一键切到该任务实例模式。
2. **上下文面板「工作流 DAG」子页**：
   - 顶部新增醒目主按钮「打开编排画布」（载入当前任务实例到 Studio 实例模式）、「存为模板」（把当前实例 spec 复制到 Studio 模板模式并打开「另存模板」弹窗预填节点与名称）；
   - 顶部新增「画布视图 / 列表视图」切换（`wf_dag_view_mode` 默认保持 `"list"` 以 100% 兼容现有 DAG 页与 `workflow_dynamic_e2e` 的按钮 id；切到 `"canvas"` 时展示实时只读拖拽排布的可视化 DAG 画布，节点状态灯/连线状态色实时更新，点击节点可选中查看快捷操作）。
3. **新建任务弹窗（Composer）**：当模式选 `workflow` 时，显示「编排蓝图」选择条（内置默认 + 常用模板 pills 或下拉 chips，从 `workflow.listTemplates` 加载，默认「标准双阶段交付」），以及「在编排工坊中设计 DAG」按钮（点击关闭 composer、打开 Studio 模板模式并载入所选模板/当前画布，提供「以此图新建任务」直达启动）。
4. **独立窗口**：Studio 工具栏「独立窗口」按钮设置 `wf_studio_window_open=true`，`shell.rs` `detached_windows` 使用 `app_window().id("nsh-detached-studio")` 打开 1440×900 独立原生窗口，内容与主区 Studio 共享同一个 `Store` 状态（复用同一 `studio_body(st)` 函数，天然多窗口同步）。

### 7.2 三栏布局与视觉层次（遵循 `t::*` 主题变量与现有 Loom/Glacier 设计语言）

整体 `flex_row` 撑满 `flex_1 h_full`，背景 `t::bg()`，卡片使用 `k::card()` / `k::flat_card()`，按钮 `k::btn / k::btn_small`（Primary 主行动 / Secondary 次行动 / Ghost 弱行动），状态色语义保持：琥珀色仅用于人工门禁/警告，主题 accent 用于主行动与选中连线，绿色 `t::ok()` 用于通过/预检健康，红色 `t::bad()` 用于错误/阻断。

- **顶部工具栏（56px，底部 1px hairline）**：
  - 左：模式分段切换 `模板工坊` | `实例编排`（`wf_st.mode` Signal）；模板模式显示当前模板名（或「未命名新模板」可编辑 input）、来源徽标（`内置模板 · 只读` / `草稿` / `v3`）与橙色未发布点 `●`；实例模式显示当前任务标题（或「选择工作流任务」下拉入口）、`图 v{N}` 徽标、未应用更改点 `●`。
  - 中：撤销 `↶` / 重做 `↷`（50 步快照栈，键盘 `mod+z` / `mod+shift+z`，`When::NotEditing` 避免抢输入框文字撤销）、「自动排版」、缩放控制 `-` / `100%`（点击恢复 100%）/ `+` /「适应画布」。
  - 右：预检状态按钮（`✓ 预检通过` 绿 / `N 警告` 琥珀 / `N 错误` 红，点击切右栏到「预检」tab）、「历史」按钮（切右栏「历史」tab）、「独立窗口」图标按钮；
    - 模板模式主行动：`保存草稿`（Secondary；内置模板则触发另存）+ `发布版本`（Primary；内置模板显示 `另存为我的模板`）；
    - 实例模式主行动：`放弃更改`（Secondary 重置回线上图）+ `仅保存图`（Secondary，`start=false`）+ `保存并运行`（Primary，`start=true`）。
  - 若实例线上图版本在编辑期间被外部改动（`serverVersion != baseGraphVersion`），工具栏下方出现一条细琥珀横幅：`线上图已更新到 v{server}（你的编辑基于 v{base}） · 保存时将做版本冲突保护` + `查看最新 Diff` / `放弃本地重载` 按钮。绝不静默覆盖他人或另一窗口的在线修改。

- **左栏（252px，`t::bg_side()`，右边线）**：顶部 segment 切换 `模板库` | `节点组件`（实例模式下也可切到 `模板库` 点选某模板「替换当前画布草稿 / 与当前画布合并追加」——默认「以模板替换未运行草稿预览」需确认；为保持简单直观，实例模式左栏顶部提供 `组件` tab 与 `套用模板` tab，`套用模板` 选择某模板后展示「应用到画布（替换画布草稿，不影响线上直到点保存）」按钮）。
  - `节点组件` tab：
    - 4 张组件卡（图标 + 名称 + 一句话职责说明 + 右侧 `+`）：智能体实现、命令验证、移动端验收、人工审批门禁。支持**点击添加**（插入到当前选中节点之后并自动接线；未选中节点则接在当前末端叶子之后）与**拖拽入画布**（`drag_value` 携带组件类型字符串，画布 `on_drop` 在落点精确放置）。组件卡带 `test_id = "studio-add-agent" / "studio-add-command" / "studio-add-mobile" / "studio-add-gate"` 便于点击与自动化测试。
    - 「快捷编排积木」分组（一键插入预连线子图并自动绕环检查）：
      - `修复闭环组`（诊断 Agent → 修复 Agent → 独立复验 command，追加到选中或末端节点后）；
      - `并行双验证`（并行 单测 command + 代码审查 agent → 汇入一个总验收 command 锚点）；
      - `交付与人工确认`（生成变更说明 Agent → 人工审批 gate → 交付检查 command）；
      - 每组带明确 `test_id`（`studio-pattern-repair`、`studio-pattern-fanout`、`studio-pattern-release`）。
  - `模板库` tab：搜索 input（防抖 300ms 调 `workflow.listTemplates`）、分类筛选 pills（全部/交付/iOS/Android/多仓/审查/自定义）、`+ 新建空白模板` 按钮、模板卡片列表（`each` 渲染：名称、`内置` 或 `v{N}` 徽标、`草稿` 琥珀点、节点数与分类、描述 2 行截断；点击载入模板进 Studio，模板卡上 `...` 或悬浮行内小按钮提供「另存副本」与「归档」（用户模板））。

- **中间画布区（`flex_1`, `relative`, `overflow_hidden`）**：
  - **底层绘制层**：全尺寸 `canvas(move || build_studio_painter(...))`，纯 CoreGraphics 原生回放（`Painter` API）：
    1. **点阵网格**：按当前 `panX, panY, zoom` 计算间距 `24 * zoom`（缩放过小时自适应为 `48*zoom` 避免密集闪烁）绘制网格圆点，颜色 `t::hsla_op(p.border, ...)` 随明暗主题自适应。
    2. **贝塞尔连线**：对每条 `from → to` 依赖，起点为 `(from.x + NODE_W, from.y + NODE_H/2)`，终点为 `(to.x, to.y + NODE_H/2)`，控制点水平偏移 `max(60, dx * 0.45)` 的三次贝塞尔曲线（`bezier_curve_to`），线宽 `2.0 * zoom`（或固定 2pt 视觉线宽，采用画布坐标变换 `save -> translate(pan) -> scale(zoom) -> draw -> restore`，所有线条宽度随缩放自然缩放）；默认色 `t::hsla(p.border)` 提亮或 `t::hsla_op(p.accent, 0.55)`；末端绘制实心三角箭头；若源节点在实例运行态为 `done` 则连线用 `t::hsla(p.ok)`（已打通路径绿线），`running` 用 accent 线，`waiting_gate` 用琥珀虚线（`line_dash(&[6,4])`）。
    3. **选中态强调**：选中的连线下方先画一条半透明粗线光晕（宽 10px、accent alpha 0.16），主线宽 2.8px 用 `t::hsla(p.accent)`。
    4. **连接中预览线**：当 `connect_from = Some(src)` 时，从 `src` 右端口到当前鼠标图坐标绘制 accent 色虚线贝塞尔曲线 + 端点小圆点，实时跟随 `on_mouse_move` 更新的 `cursor_pos`。
    5. **视图变换**：用 `Painter.translate(pan_x, pan_y).scale(zoom, zoom)` 让网格与曲线共用同一坐标系；命中检测在纯 Rust 函数 `hit_test_edge(nodes, pos_map, click_graph_xy, zoom)` 中对三次贝塞尔采样 40 段折线计算最小距离（阈值 `8.0 / zoom` 图单位），100% 纯函数可单测、不依赖平台离屏渲染差异。
  - **节点卡片层**：`each` 渲染当前画布节点列表，卡片 `.absolute().left(px(x_screen)).top(px(y_screen)).w(px(NODE_W*zoom)).h(px(NODE_H*zoom))`——为保证卡片内文字在任何缩放下清晰可读，采用**卡片位置随 pan/zoom 变换，卡片尺寸固定不缩放或按 zoom 缩放**？标准画布软件（Figma/n8n）节点整体缩放最自然。NSH `View` 有 `.scale(...)` transform 吗？检查过 `active(|s| s.scale(0.97))` 存在样式 transform，但布局 `.w/.h` 固定 + 手动按 `zoom` 缩放坐标位置与宽高最稳妥可预测，且测试点击 `test_id` 不受 transform 影响。我们固定 `NODE_W = 232.0, NODE_H = 112.0` 为逻辑坐标，渲染时屏幕位置 `sx = pan_x + x*zoom`、`sy = pan_y + y*zoom`，宽高 `NODE_W*zoom, NODE_H*zoom`（文字字号保持 11–12px 不缩放，只卡片外框与内边距适度缩放——为避免极端缩放下文字溢出，zoom 范围限制 `0.6..=1.6`，文字保持原生字号清晰可读，视觉足够精致且实现稳健）。其实更简单且视觉效果最好：**位置随 pan/zoom，卡片宽高也乘 zoom（范围 0.65–1.5 时内边距固定 10px、字号固定，完全容得下）**。逻辑连线端口计算用同一公式 `(pan_x + (x + NODE_W)*zoom, pan_y + (y + NODE_H/2)*zoom)`——为保证 Painter 用 `translate+scale` 画出的端口与卡片 DOM 端口位置**像素级重合**，我们让 Painter 用 `translate(pan_x, pan_y)` 然后 `scale(zoom, zoom)`，逻辑端口在 `(x+NODE_W, y+NODE_H/2)`，屏幕位置就是 `pan + logic*zoom`，与卡片 `.left(px(pan_x + x*zoom)).top(...)` 的左右中点公式严格一致！
  - 卡片外观：
    - `bg(t::card())`（选中时边框 `t::accent()` 1.5px + `shadow`；连接模式下作为目标候选时边框呼吸提示色），`rounded(12)`，`border_curve(Continuous)`，`.transition_all().duration(150)`。
    - 左侧 3px 类型色条（`agent` → `t::accent()`，`command` → `t::ok()`，`mobile` → `t::cyan()`，`gate` → `t::warn()`，均来自 `t::*`）。
    - 顶行：类型标签小胶囊 + （实例模式）运行状态点与状态字（或 `blockedByChildGate` 时显示琥珀色「子门禁待裁决」徽标）；右侧 `locked` 🔒 / `optional` `可选` / `autoRetry` `↻N` 小标记。
    - 标题行（12.5px SEMIBOLD 单行截断）。
    - 内容预览行（command → mono `$ cmd`，agent/gate → `goal` 摘要，mobile → `iOS · 步骤 N`）。
    - 底行（10px muted）：依赖数 / 超时 `15m` / cwd（默认 `集成目录`）或 attempt。
  - 端口（`Interactive` `View` 圆点，位于卡片左右边中点）：
    - 左输入端口 `.left(px(-6))`（绝对定位在卡片左边缘外侧 6px，20×20 热区包 9×9 圆点，方便点击）：`test_id = "studio-port-in-{id}"`。点击：若 `connect_from.is_some()` → 完成连线 `from → id`；否则选中此节点并提示可从右端口发起连线。
    - 右输出端口 `.right(px(-6))`：`test_id = "studio-port-out-{id}"`。点击：`connect_from` 已是自己则取消，否则设为 `connect_from = Some(id)`（若原先已有 `connect_from`，不串联多根，而是切换起点并提示）。`on_mouse_up` / 拖拽连线的简化：除点击-点击连线外，也支持在右端口按住拖到目标节点松开？点击-点击已覆盖确定性测试与触控板易用性，同时拖动连线可用 `press_down` 记 `connect_drag_from` 后 `mouse_up` 落在目标端口时完成连接（端口 `on_press_up` 携带坐标不直接给目标 id，交给目标节点/端口 `on_press_up` 处理——我们在目标端口 `on_press_up` 检查全局 `connect_drag_from` 完成连接，节点 `on_mouse_up` 检查也完成连接，实现「按下端口 → 拖到目标松开」与「点击端口 → 点击目标」双模式共存，互不冲突：松手时若位移 <5px 视为点击交由 `on_press` 逻辑处理，>5px 视为拖拽连接完成）。
  - 节点卡片主体点击 `.on_press`：若处于 `connect_from` 模式且非自身 → `connect_studio_nodes` 完成连线（成环/自连/重复立即中文提示，不清除起点方便重试目标）；否则选中该节点（右侧 Inspector 切到 `属性` tab 显示该节点）。
  - 节点移动拖拽：卡片顶部把手区域（或卡片非按钮主体 `.on_press_down` 记录 `drag_node: Option<(id, start_mouse_page_x, start_mouse_page_y, orig_node_x, orig_node_y)>`，并 `.on_press` 处理选中）+ 画布根容器 `.on_mouse_move`：若 `drag_node` 非空且鼠标左键按下（或处于拖拽态），按 `dx_page / zoom` 计算新逻辑坐标 `(orig_x + dx/zoom, orig_y + dy/zoom)` 并做 12px 网格吸附（`round(v/12)*12`，Shift 按住关闭吸附），实时写回 `wf_studio.nodes` 与坐标表（拖动过程标记 `layout_dirty`，不 push undo 每帧——只在 `on_press_down` 开始时 push 一次 undo 快照！）；画布根容器 `.on_mouse_up` 清空 `drag_node` 并触发 layout 防抖保存 / 模板草稿 dirty。`nsh test` 的 `app.drag("id:...", [dx, dy])` 发送 press-down → 多次 mouse-move → mouse-up，完整覆盖真实拖拽链路！
  - 画布空白处交互：
    - 点击画布背景（`canvas` 或底层背景 View `.on_press`）：先把点击屏幕坐标转逻辑坐标，调用 `hit_test_edge` 检测是否点中某条连线（阈值 `8/zoom`）；点中 → 选中该连线（`selected_edge = Some((from,to))`，`selected_node = None`，右侧切到属性 tab 显示连线详情与「删除连线」按钮）；未点中 → 取消节点与连线选择、若在连线模式则取消连线模式（或在连线模式下点空白只取消选择？惯例：连线模式点空白取消连线，提示可重新发起）。
    - 平移画布：鼠标中键/右键或按住空白拖动平移（`pan_drag` 状态：在背景 `.on_press_down` 记录起点并标记 `panning=true`——但注意空白 click 与 pan drag 冲突：位移 <4px 时 `mouse_up` 执行点击选择/取消逻辑，位移 ≥4px 只平移不触发取消选择！这是标准画布手势状态机，体验顺滑）。另外 `.on_wheel`：普通滚轮平移 `panX/panY`（deltaY 平移垂直、deltaX 平移水平），`⌘` 或 `Ctrl` + 滚轮以鼠标位置为中心缩放 `zoom`（保持鼠标下逻辑点不动），范围 clamp `0.6..=1.6`（`nsh-core` `on_wheel` 文档明确支持非 scroll 容器拦截滚轮做画布 pan/zoom，需设 `overflow_hidden` 且确保容器不包在垂直 scroll 内）。
    - 双击空白快速添加节点（可选增强，双击 `.on_press` 的 `e.click_count >= 2` 时在该点添加 command/agent 节点——`PressEvent` 有 click count 字段可确认后用）。

  - **画布浮动工具层**（`.absolute()` 不拦截空白事件）：
    - 左下角信息胶囊条：节点数 / 连线数 / 层数 / 关键路径长度 + 连线模式横幅（当 `connect_from` 非空时顶部居中悬浮提示条：`正在从「{title}」连线：点击目标节点或左侧圆点完成 · Esc 取消`，带「取消连线」按钮 `test_id="studio-cancel-connect"`）。
    - 选中连线时画布顶部或中点浮出小操作条：`已选连线 {from} → {to}` + `删除连线` 按钮（`test_id="studio-delete-edge-btn"`）——保证用户既能按 Delete 键、也能在右栏按钮、还能在画布直接一键删线。
    - 右下角逐层缩略导航（可选 MiniMap）：用一个小尺寸 `canvas`（150×100）画出所有节点的缩略色块与当前视口框，点击 MiniMap 跳转视口中心。MiniMap 实现纯函数投影坐标，成本很低、专业感极强，做！

- **右栏 Inspector（300px，`t::bg_side()`，左边线）**：顶部 segment 三个 tab：`属性` | `预检`（带错误/警告角标） | `历史`。
  - `属性` tab（`scroll` 垂直滚动）：
    - **未选中节点** → 显示「工作流全局设置」：工作流名称 input（模板名或实例 spec.name）、`maxParallel` 并发 pills（1/2/3/4/6/8）、默认变量说明卡（`{{goal}}` / `{{task.cwd}}` / `{{node.title}}`）、拓扑统计卡、提示「点击节点编辑属性；点击右侧圆点发起连线；拖动卡片空白处移动位置」。
    - **选中连线** → 显示源节点与目标节点标题、方向 `A → B`、两端业务说明、「删除此连线」危险按钮（`test_id="inspector-delete-edge"`，点击本地移除依赖，实例模式标记未应用更改而非直接改线上——实例模式本地编辑统一「应用」生效，安全可控）。
    - **选中节点** → 直接绑定当前选中节点的编辑草稿信号（与现有 modal 一致的 `.value(sig).on_change(...)`，但回调里实时把字段写回画布对应节点并 push undo（按字段合并防抖：记录最后一次编辑字段与时间，连续打字同一字段 800ms 内合并为一条 undo 记录））：
      - 基础：节点标题（`studio-input-node-title`）、节点 ID（`studio-input-node-id`，失焦/保存时校验重命名——实时同步重命名在打字中途会产生非法 id 报错，改为「输入框编辑草稿 id，点「重命名」或失焦提交」？更简单可靠：ID 输入框绑定草稿 signal，旁边小按钮 `改名` 或按 Enter 调 `rename_studio_node` 一次性原子改名并同步所有引用；非法/重名时提示且不破坏图，体验稳）；
      - 类型 pills：`agent 智能体` / `command 命令` / `mobile 移动端` / `gate 审批门禁`（切换 kind 时保留 title/goal/command 等其它字段，自动提示该类型需要填写的字段）；
      - 类型专属字段区（`when` 按 `kind` 显示）：
        - `agent`：职责目标 `goal`（多行 96px，`studio-input-node-goal`）+「插入 {{goal}}」小按钮、`notes` 验收要点（多行 56px）、`driverKind` pills（继承 / `omp-rpc` / `acp:claude` / `acp:codex`）、`autonomyProfile`（继承 / A1 / A2 / A3）、`verifyCommands`（多行每行一条，留空继承父级）；
        - `command`：执行命令 `command`（多行 64px，`studio-input-node-command`）、`verifyCommands`（多行备选命令）、说明「command 优先；留空依次使用 verifyCommands → 父任务验收命令 → 目录自动探测」；
        - `mobile`：平台 pills（ios / android）、scheme / bundleId（iOS）或 packageName（Android）、构建命令 `buildCommand`、UI 断言步骤文本（复用 `build_mobile_steps_from_text` 语法，存为文本草稿 signal，修改即解析为 `MobileStep` 列表写入节点 `mobile.steps`）、`skipBuild` 开关；
        - `gate`：审批说明（复用 `goal` 字段输入，placeholder「说明需要人工确认的事项、风险与放行标准」）、提示卡「到达此节点会暂停下游并发起审批门禁；审批人可批准继续 / 知情跳过 / 驳回终止」。`onFailure` 对 gate 节点不适用（reject 固定为终止），UI 隐藏 gate 的 `onFailure`。
      - 通用执行策略（对非 gate 节点显示）：
        - `autoRetry` 自动重试 pills：`0 次` / `1 次` / `2 次` / `3 次`；
        - `onFailure` 失败策略 pills：`gate 人工门禁` / `skip 自动跳过` / `fail 终止工作流`（`optional=true` 未显式设 `onFailure` 时默认跳过，UI 显示有效策略）；
        - 开关按钮组：`optional`（可选节点）、`locked`（关键锚点防误删），复用 `k::toggle_btn` 样式；
      - 通用运行上下文：前置依赖 chips 云（点击切换 `dependsOn` 并做防环检查——若用户点某 chip 会导致成环，直接拒绝并 toast 提示「添加该依赖会形成循环依赖」而不产生非法图！本地每次改依赖都过 `would_create_cycle` 纯函数检查，**保证编辑器画布里的图永远是无环 DAG**，保存时不会突然报环错误！）、`cwd` 相对目录 input、`timeoutSec` 超时秒 input（失焦/Enter 或「应用字段」时解析？为了即时生效又避免输入 `""` 中间态把 timeout 改成 0，绑定文本 signal `studio_timeout_text`，`on_change` 时若解析成功且在范围内立即更新节点，非法输入只在输入框边框/预检提示而不破坏节点值——同样处理 `timeoutSec`！），保护路径 `protectedPaths`（每行一个）。
      - 实例模式运行态区（若该节点在 `wf_studio_runtime` 中存在运行行）：状态 pill、`尝试 N 次`、`childStatus`（子任务门禁中则琥珀提示）、摘要 summary 文本、「打开子任务 →」按钮（`st.select_task(child_id)`）、「立即重跑此节点」按钮（直接调现有 `retryNode` mutate RPC 立即生效，不需要点整图应用——高频运维操作零摩擦！）。
      - 底部操作：「从此节点发起连线 →」、`删除此节点`（`test_id="studio-delete-selected-node"`，点击弹出 bypass 预览确认 Modal 显示受影响下游新依赖——复用并适配 `remove_bypass_preview` 逻辑到本地 `StudioNode` 切片）。
  - `预检` tab：
    - 顶部汇总卡（绿/琥珀/红底色）：`✓ 通过预检` / `发现 N 个错误、M 个警告` + 「重新预检」按钮（立即调本地即时校验 + 服务端 `workflow.validate` 交叉校验）+ 模式说明（模板模式 vs 实例模式 command 继承规则）。
    - `errors` 列表（红圆点 + 消息 + `点击定位节点` 按钮 `test_id="studio-issue-{code}-{nodeId}"`，点击选中该节点并居中视口 `panX, panY`）。
    - `warnings` 列表（琥珀圆点 + 消息 + 定位按钮）。
    - `hints` 提示列表（muted 圆点 + 消息）。
    - 统计卡：节点数、连线数、层数、关键路径节点数、关键路径预计超时合计、连通分量数、`maxParallel`。
  - `历史` tab：
    - 模板模式：显示当前模板 `已发布 v{N}` 与草稿状态；「版本对比」提示（当前编辑相对最新发布版的 `diff` 摘要：新增 X、删除 Y、修改 Z、边变更 W，逐条列出 `+ 节点`、`− 节点`、`~ 节点字段`、`+ a→b`）；下方版本列表（从 `workflow.listTemplateVersions` / `getTemplate.versions`）：每行 `v{version}` + `最新` 徽标 + note + 时间 + 节点数 + 操作按钮：`对比`（展示该历史版本与当前画布/最新发布版的 diff 详情展开区）、`载入预览`（把该版本 spec 载入画布预览——仅替换本地编辑草稿不直接发版，用户满意再点「发布版本」生成更新版本，天然就是「回滚草稿」！再加显式 `回滚发布` 按钮直接调 `workflow.rollbackTemplate` 一键生成回滚新版本）。
    - 实例模式：「本地未应用 Diff」（当前画布相对线上 `wf_studio_server_nodes` 的实时 diff 摘要——让用户在点「应用」之前清楚看到会改什么！）+ 线上图版本列表（`workflow.history`：`图 v{N}`、当前标记、`actor`、`reason`、节点数、时间 + `对比`（拉 `workflow.getVersion` 显示 `diffWithCurrent`）+ `回滚到此版本`（确认后调 `workflow.rollback`））。

### 7.3 模态弹窗（统一挂在 `modals.rs` `all_modals` 或 Studio overlay，使用 `k::modal_card`）

1. `studio_template_save_as_open`：**新建 / 另存为我的模板**弹窗：名称 input、分类 pills（custom/delivery/ios/android/fullstack/review）、描述多行 input、标签 input（逗号分隔）、「立即发布为 v1」开关（默认开，关掉则存为草稿）→ 调 `workflow.createTemplate`（或修改来源记录后切换 Studio 到该新用户模板）。
2. `studio_publish_open`：**发布新版本**弹窗：显示将发布的版本号 `v{head+1}`、相对上一版的自动 Diff 摘要（纯函数 `compute_studio_diff(published_spec.nodes, current_nodes)` 实时展示在弹窗里，自动生成建议 note 如「新增 2 节点，调整 3 处连线」）、版本备注 input `studio-input-publish-note` → `workflow.publishTemplate`（带 `expectedHeadVersion`）。
3. `studio_launch_open`：**以此图新建工作流任务**弹窗（模板模式、实例模式都可用）：任务总目标 `goal`（必填，`test_id="studio-launch-goal"`）、工作目录 `cwd`、`verifyCommands`（多行/分号）、`isolationMode`（`auto`/`in-place`/`worktree`/`pool`）、`driverKind`（继承当前默认 omp-rpc 或选择）、`autonomyProfile`（A1/A2/A3）、`budgetUsd` 预算、`autoStart` 立即运行开关（默认开）→ 调 `workstation.launch` 传 `mode="workflow"`, `workflowSpec=当前画布 spec`（若来源为未改动模板也可传 `templateId/templateVersion`，直接传当前画布 `spec` 更忠实于「所见即所得」，同时带上 `templateId/templateVersion` 记录血缘！）→ 成功后关闭弹窗并 `select_task(new_task_id)` 跳转到新任务并切到 DAG 子页或保持在 Studio 实例模式编辑新任务（跳转 `select_task` 符合用户「发任务看执行」习惯， toast 明确告知已创建并启动）。
4. `studio_apply_confirm_open`：**应用到运行中实例确认**（仅当 diff 包含删除节点、重置已完成节点或运行中节点取消时弹出；纯新增/普通 pending 修改可直接应用免打扰）：列出 Diff 明细 + 复选开关：
   - `重跑被修改参数的已完成节点`（默认勾选）；
   - `连带重跑受影响下游已完成节点`（默认不勾）；
   - 若有 `running` 节点将被删除/改参数 → 明确红字提示「将同时取消以下正在运行的节点：…」，确认后传入 `cancelNodeIds`；若有 `locked` 节点被删除 → 用户确认后传 `forceLocked=true`。
   → 确认后发送 `workflow.applySpec`（带 `expectedGraphVersion = baseGraphVersion` CAS、`layout`、`idempotencyKey`），成功后更新 `baseGraphVersion`、清空未应用标记并刷新 `nodes`/运行行。
5. `studio_leave_open`：**有未应用更改时切换对象/离开确认**：当模板模式有未保存更改（且自动保存未完成）或实例模式 `graph_dirty` 时切换模板/实例/新建 → 弹窗三按钮：`保留并继续（已自动存草稿）` / `放弃更改` / `取消`。
6. `studio_node_remove_open`：本地画布删除节点确认（显示 bypass 影响预览与 locked 警告，纯本地操作，确认后从画布移除并标记未应用/未发布）。

### 7.4 撤销 / 重做与键盘快捷键

- 历史栈存 `Vec<StudioSnapshot>`（`nodes: Vec<WorkflowNodeSpec>` + `positions: HashMap<String, (f64,f64)>` + `name: String`）与游标 `undo_cursor: usize`（信号 `undo_len` / `redo_len` 驱动按钮可用态）：
  - 所有结构性变更（加/删节点、连线、断线、自动排版、改名、插入积木、参数变更按字段 800ms 合并）执行前调用 `push_undo_snapshot()`（截断 `cursor` 之后的 redo 分支、push 深拷贝、超 50 步弹掉最老）；
  - `undo()`：当前态存入 redo 侧、恢复到上一快照；`redo()` 对称。实现方式：`undo_stack: Rc<RefCell<Vec<StudioSnapshot>>>` 或存在 `StoreInfra` 的 `Mutex<StudioHistory>`（跨回调可共享且非 Signal 不需要触发重绘，另用 `Signal<u64>` 版本号驱动按钮 disabled 状态）。
- 快捷键（在 `app_shell` 顶层注册，`When::NotEditing` 保护输入框文字编辑）：
  - `mod+z`：Studio 激活且无模态弹窗时 `undo`；`mod+shift+z`：`redo`；
  - `backspace` / `delete`：Studio 激活、无模态、未在连线模式时：选中连线 → 删除选中连线；选中节点 → 打开本地删除确认弹窗（不直接无确认删 locked/重要节点）；
  - `escape`（并入 shell 现有 escape 链最前或并列判断）：若 Studio 弹窗开着 → 关 Studio 弹窗；否则若 `connect_from` 非空 → 退出连线模式；否则若选中连线 → 取消连线选择；若 Studio 激活且未选模态则不影响其他全局弹窗。
  - `mod+shift+s` 或 `mod+shift+f` 可选作为打开 Studio 快捷键（检查与现有快捷键不冲突后选用；不绑生僻组合避免误触，侧栏按钮与 `⌘K` 命令面板入口已足够——可在 `omni` 命令面板加「打开工作流编排工坊」项？看 `omni_modal` 是快速派发输入框，保持不动，侧栏入口清晰即可）。

---

## 8. Clean 分层与模块职责

### 8.1 `workstation-server`（Rust，Native Core）

| 模块 | 职责 | 依赖边界 |
| --- | --- | --- |
| `db.rs` | Schema v3 DDL、列迁移、`meta` 旧垃圾键清理 | 仅 rusqlite，无业务逻辑 |
| `workflow.rs` | `WorkflowSpec/NodeSpec` 数据模型与校验 `validate_dag`、拓扑工具、`builtin_workflow`、`interpolate_text`、节点执行器 `execute_node`、父编排循环 `run_workflow_loop`（含 Gate 消费、`autoRetry/onFailure`、liveness 兜底） | 调 `store` / `supervisor` / `verify` / `mobile`；不依赖 HTTP/UI |
| `workflow_edit.rs` | 纯函数规划器：`GraphOp` 规划 `plan_graph_mutation`、`plan_apply_spec` 整图规划、`diff_workflow_specs`、bypass/detach 纯逻辑 | **零 I/O、零 DB、零 async**，输入输出纯数据结构，便于穷举单测 |
| `workflow_validate.rs` | 纯函数预检器 `validate_workflow_spec`（输入显式 `ValidateContext`）、拓扑统计计算 | **零 I/O**，文件系统命令探测由调用方预先算好放入 context |
| `workflow_templates.rs` | 内置 6 模板种子定义 `builtin_template_seeds()` + `impl Store` 模板/版本/图历史 CRUD 与 CAS 事务、初始快照写入 | 依赖 `store::Store` 的 `db`/`tx` 与 `workflow`/`workflow_validate` 纯函数；不依赖 RPC 层 |
| `store.rs` | 通用持久化 + `apply_planned_mutation_tx` 统一事务落库、`peek_queued_steer`/`consume_steer_ids`、`mark_gate_consumed`、`list_unconsumed_resolved_gates`、子任务状态聚合查询 | 复用 `self.tx` / `self.db.run` 与 `emit_event_tx` |
| `supervisor.rs` | `apply_workflow_spec` 编排（取消子任务、通知 loop、按需 `spawn_loop`）、`handle_gate_resolved_followup` 补 `workflow_approval` 分支与 `fail_workflow` 分支、`submit_prompt` 不变（依赖底层 steer peek/consume 修复） | 调 `store` 与 `workflow` |
| `server.rs` | 薄 RPC 适配层：解析参数、scope 校验（`local:read` / `task:submit`）、调用 store/supervisor/纯函数、统一错误映射（`map_anyhow_err` 识别 `INVALID_INPUT:` / `NOT_FOUND:` / `VERSION_CONFLICT:` 前缀） | 不写业务规则 |
| `types.rs` | `LaunchRequest` 增 `template_id` / `template_version` / `workflow_layout`；`export_json_schemas` 增补 `workflowValidation` / `workflowDiff` / 模板输入 schema | serde + schemars |

### 8.2 桌面端（`apps/desktop`，纯 Rust NSH）

| 模块 | 职责 | 依赖边界 |
| --- | --- | --- |
| `src/studio_model.rs` | **纯函数编排模型**（对应服务端 `WorkflowNodeSpec` 的桌面强类型 `StudioNodeSpec` 或直接复用 serde 结构）：增删改、重命名同步引用、连线与**防环检测**、bypass/detach 删除预览、拓扑分层与**自动排版算法**（最长路径分层 + barycenter 层内排序减交叉）、本地即时预检（与服务端同规则核心子集）、`compute_studio_diff`、快捷键积木片段生成、贝塞尔采样与 `hit_test_edge` 命中测试、网格吸附、`interpolate_preview`、Mobile 步骤文本 ↔ JSON 转换辅助 | **零 NSH UI 类型、零 RPC、零异步**，全量 `#[test]` 单测覆盖（这是画布正确性的核心保障） |
| `src/state/workflow_studio.rs` | `WorkflowStudioState`（信号集合，封装进 `Store.wf_studio`，避免 `Store` 根结构再膨胀上百个字段）+ `impl Store` 的 RPC 动作（模板 CRUD、草稿防抖自动保存、发布、回滚、实例载入与应用、布局防抖保存、预检交叉验证、历史列表与版本详情）、运行态 overlay 合并（只更新状态字段不动本地拓扑）、undo/redo 栈（存于 `StoreInfra` 的 `Mutex`） | 通过 `rpc_silent`/`rpc_do`（内部已用 `rpc_spawn` detached 调度）与 `store_logic`；状态变更纯函数尽量下沉到 `studio_model` |
| `src/views/workflow_studio.rs` | 纯视图渲染函数：`studio_root(st)`（供主区 tab 与独立窗口复用）→ 顶部工具栏、左栏组件/模板面板、中间 `canvas` + 绝对定位节点卡 + 浮动条 + MiniMap、右栏属性/预检/历史 Inspector | 只读 `Store` signals 调 `Store` 方法；颜色只用 `t::*` 与 `k::*`；不内嵌业务规则 |
| `views/context_panel.rs` | DAG 页新增「打开编排画布」「存为模板」按钮与画布/列表切换（画布模式复用 Studio 的节点画布渲染组件但绑定实例实时状态与直接操作） | 复用 `studio_canvas` 子组件（参数化只读/编辑模式或直接调用实例模式数据） |
| `views/modals.rs` | 挂载 Studio 的 6 个模态弹窗（与现有 modal 同层 `z_index(2000)`） | 调用 `Store` Studio 方法 |
| `views/task_nav.rs`、`views/shell.rs` | 侧栏工具区新增「工作流编排」入口；`main_router` 增加 `workflow_studio` 分支；`detached_windows` 增加 `nsh-detached-studio`；全局快捷键补 undo/redo/delete/escape 分支 | 最小侵入接线 |

---

## 9. 实施步骤与验收标准

### 9.1 实施顺序

1. `db.rs` Schema v3 + `types.rs` 请求字段与 schema 导出。
2. 纯逻辑模块 `workflow_validate.rs` 与 `workflow_edit.rs`（`applySpec`、diff、`kind="gate"`、`notes/autoRetry/onFailure`）+ `workflow.rs` 字段扩展与引擎活性/门禁/插话/插值修复 + 全部单测。
3. `workflow_templates.rs` 模板/版本/草稿/历史存储与内置种子、`store.rs` 统一事务与查询优化、`supervisor.rs` 编排调度与门禁 followup、`server.rs` RPC 路由、`bin/workstation.rs` CLI。
4. 服务端 `tests/workflow_studio_test.rs` 真实 UDS 集成测试（模板 CRUD/CAS/版本裁剪/另存/归档/插值、applySpec 原子与冲突、幂等与 meta 零污染、autoRetry/onFailure/gate 审批/取消恢复活性、steer 不丢、历史与回滚、布局不影响 graphVersion）→ 跑通全量 `cargo test -p workstation-server`。
5. 桌面 `studio_model.rs` 纯模型与单测 → `state/workflow_studio.rs` 状态与 RPC → `views/workflow_studio.rs` 画布与三栏 UI → 接线侧栏/shell/modals/DAG 页/composer。
6. 桌面单测 + `nsh test` Headless/AppKit E2E（新增 `e2e/workflow_studio_e2e.test.tsx`，真实服务端 + 真实 AppKit 离屏渲染截图）→ 肉眼复核截图并打磨视觉。
7. 独立 HTML 设计稿与交互稿 `docs/design/workflow-studio-design.html`（含架构分层图、ER/容量账本、状态机、RPC 表、可交互的三栏画布设计稿模型，支持连线演示/节点选中/预检切换等原型交互与 `?selftest=1` 自检断言）。
8. 更新 `README.md`、本设计文档实施状态、审计文档核销记录、`docs/screenshots/nsh` 与 `gallery.html`；跑通 `scripts/verify.sh` 与 `apps/desktop/scripts/verify-e2e.sh`；构建 release `Workstation.app` 更新到 `~/Applications/Workstation.app`（不重启用户常驻 launchd `dev.workstation.server`，明确告知重启生效方式）；本地 git commit（不 push）。

### 9.2 验收标准（必须全部真实通过）

- 服务端全量单测与集成测试 0 失败；新增功能有真实落库断言（不仅 mock），包括 `meta` 无 `wf_mut:*` 键、`workflow_graph_versions` 快照与幂等、`workflow_template_versions` 50 版裁剪与 CAS 冲突。
- 引擎活性回归测试证明：取消节点、失败 `autoRetry` 自愈、`onFailure=skip/fail`、`gate` 审批通过与驳回、steer 延迟到下一 agent 节点消费，全部在有限秒数内到达预期终态，无永久空转。
- 桌面 `cargo test -- --test-threads=1` 全过；`cargo check --all-targets` 0 警告；生产依赖树零 `quickjs`/`nsh-js`、二进制零 `WebKit`/`JavaScriptCore`。
- AppKit 真实渲染 E2E 覆盖：从侧栏进入「工作流编排」→ 模板库加载内置模板 → 打开 iOS/自定义模板 → 点击组件添加节点 → 端口连线（含拒绝成环提示）→ 画布选中连线删除 → 右侧 Inspector 改节点命令/超时/自动重试 → 自动排版 → 本地预检报告出现与定位 → 另存为我的模板发布 v1 → 修改后自动保存草稿并发布 v2 → 历史版本查看 Diff 与回滚发布 → 用当前图新建任务（真实写入 workstation-server 并以该自定义 DAG 启动执行到 done）→ 在实例模式编辑画布并「保存并运行」原子应用 → 生成 ≥5 张高分辨率真实截图并肉眼检查配色、间距、连线端口对齐、无文字溢出重叠。

---

## 10. 实施落地与验证结果（2026-12-31）

### 10.1 已实现清单（与本文设计对应）

- **存储 Schema v3（`db.rs`）**：新增 `workflow_templates`、`workflow_template_versions`、`workflow_graph_versions`（含幂等部分唯一索引）；`task_specs` 增 `source_template_id` / `source_template_version` / `layout_json`；`gates` 增 `consumed_at` 与未消费部分索引并回填历史非 open 行；`init_schema` 幂等清理 `meta` 历史 `wf_mut:*` / `wf_budget_*` 键，`PRAGMA user_version = 3`。
- **引擎修复与增强（`workflow.rs` / `supervisor.rs`）**：
  - `WorkflowNodeSpec` 新增 `notes`、`auto_retry`（0..=5）、`on_failure`（`gate`/`skip`/`fail`）；`kind` 支持第 4 类 `gate`（人工审批门禁，不占用 `maxParallel` 子任务槽位）。
  - `node_cancels` 节点级取消令牌：每次 spawn 节点建立 linked `eff_cancel`（50ms relay 合并父取消与单节点取消，完成即退出 relay），command 节点 `execute_verification_with_cancel` 收到后立即杀 `-pgid` 进程组；`applySpec`/`mutate` 删除或取消 running 的 command/mobile 节点会立即终止子进程并释放 `running` map 与 cwd 互斥锁。
  - steer 改为 `peek_queued_steer` + `consume_steer_ids`：只有确实拼进本批启动的 agent prompt 后才标 `consumed`。
  - 预算去重改查最近一条 `workflowBudget` Gate 的 `budgetBase`（不再写 `meta`）；门禁消费统一走 `list_unconsumed_resolved_gates` SQL 增量查询 + `mark_gates_consumed`。
  - `maxParallel` 优先级 `spec.maxParallel` → `meta_get("workflow.maxParallel")` → 3（clamp `1..=16`）；超时统一 `10..=14400`；`{{goal}}` 等变量运行时插值；agent prompt 注入父总目标（已内联则不重复追加）与 `notes`；子任务 `LaunchRequest` 补齐新字段。
  - 门禁 followup 补齐 `workflow_approval` 唤醒/重拉 loop、工作流预算门禁 loop 已死时的恢复或取消；`workflow_node_failed` 非 abort 恢复时正确重拉死掉的 loop。
- **纯函数与原子事务（`workflow_edit.rs` / `workflow_validate.rs` / `store.rs`）**：
  - `plan_apply_spec` 整图规划器（bypass 展开只针对被删节点引用，保留手动断线与未知节点引用——未知依赖留给 `validate_dag` 明确报错绝不静默吞掉；running/waiting_gate 保护、`cancel_node_ids` 确认取消、locked 保护、done 参数变更保留或重跑策略、`failed/cancelled` 参数修正自动回 `pending`）。
  - `Store::transact_workflow_graph` 统一原子事务供 `workflow.mutate` 与 `workflow.applySpec` / `workflow.rollback` 共用：快照表幂等回放（先于 CAS 检查）、版本与墓碑裁剪、合并门禁取消、`layout` 可选一并写入、`extra_result` 合并。
  - **no-op 保护**：拓扑、节点参数、依赖与布局完全无变化的 `applySpec` 返回 `noop: true`，**不递增 `graph_version`、不写历史快照**，但仍支持 `start=true` 唤醒待执行节点（通过 supervisor `has_pending` 判断）。
- **模板库与内置种子（`workflow_templates.rs`）**：6 个内置模板（标准双阶段交付、iOS 特性全链路交付、Android 特性全链路交付、多仓并行改造与集成验收、故障诊断与自愈回归闭环、安全审计与加固复验）启动幂等播种并按策展顺序排前；内置只读保护、另存副本、草稿 CAS（严格单调递增 `updatedAt` 消除毫秒同值竞态）、发布 `expectedHeadVersion` CAS、50 版/100 版裁剪、另存/归档/回滚发布。
- **桌面端（`apps/desktop`）**：
  - 纯模型 `studio_model.rs`：全部编辑/防环/bypass/重命名/自动排版（最长路径分层 + 重心排序减交叉 + 层内垂直居中）/碰撞避让 `find_free_pos` / 本地预检 / Diff / 移动端步骤文本无损往返 / 贝塞尔与跨层绕线走廊几何及命中测试 / 缩放聚焦适应计算。
  - 状态层 `state/workflow_studio.rs`（`Store.wf_studio` 独立信号子结构，避免根 Store 继续膨胀）：50 步撤销重做（输入打字 1s 合并、点击不误压栈）、草稿防抖自动保存、布局独立防抖保存、序号守卫（模板列表/图加载/运行轮询/预检交叉验证各自单调 seq）、实例后台轮询只更新 `runtime_map` 状态灯不覆盖本地未应用拓扑。
  - 视图 `views/workflow_studio.rs` + `views/studio_modals.rs`：三栏编排面板（工具栏、快速添加+模板库/积木左栏、`canvas(Painter)` 点阵网格与贝塞尔状态色曲线+箭头+连接预览虚线+跨层拱起绕行走廊、节点卡片端口/拖拽/省略截断、MiniMap 点击跳转、底部 34px 状态与选中操作栏；右栏属性/预检/历史 Inspector；6 个原生模态弹窗），支持独立窗口 `nsh-detached-studio` 共享同一 Store。
  - 跨入口打通：侧栏「工作流编排」（进入 Studio 自动全宽收起任务侧栏）、上下文 DAG 页「打开编排画布」「存为模板」按钮、Composer workflow 模式模板选择与「在编排工坊设计 DAG」、全局快捷键（`⌘Z` / `⌘⇧Z` / `Delete` / `Esc` 均以 `When::NotEditing` 保护输入框文本编辑）。
  - 跨层绕线与落点算法（截图复核后打磨）：相邻层保持水平 S 贝塞尔，跨层端口跨度超过 `LAYER_GAP_X*0.72` 时控制点向上拱起，使三次贝塞尔中点精确落在上一行底与下一行顶之间 38px 走廊的中点（`cy = base_top - 44` → `B(0.5).y = base_top - 19`），绘制与点击命中测试共用同一 `bezier_controls`；新增节点在锚点右侧前向落点 + `find_free_pos` 防重叠 + 视口自动平移露出新节点，杜绝叠卡、回弯与超出右缘。

### 10.2 新增测试清单

- 服务端单元测试：纯规划/预检/模板/种子/布局用例（含 `applySpec` bypass、locked/running 守卫、跨层拱起数学不在桌面而服务端校验在 `workflow_validate` 单测）。
- 服务端 UDS 集成测试 `native/crates/workstation-server/tests/workflow_studio_test.rs`（10 个真实 workstation-server 端到端测试）：内置种子只读与另存、草稿/发布双 CAS 与严格单调时间戳与 50 版裁剪、回滚生成新版本、归档与搜索、`templateId` 启动血缘/初始快照/`useCount` 与幂等、`{{goal}}` 运行时插值进子 agent prompt、`applySpec` 原子混合编辑/bypass/Diff/历史/回滚/幂等与 `meta` 零垃圾断言、no-op `applySpec`、CAS 冲突、运行中 command 节点删除的真实进程取消与防写文件、快照与墓碑上限裁剪、`autoRetry` 无门禁自愈、`onFailure=skip/fail` 与 `fail_workflow`（含并行分支取消与 `task_failed` 断言）、`workflow_approval` 批准/驳回/删除审批清理孤儿门禁与并行不阻塞、steer 延迟投递不丢、`workstation` CLI 模板与 apply/history/validate 全流程。
- **全量验证结果（最终代码实测通过）**：`bash scripts/verify.sh` → **`ALL_OFFLINE_VERIFICATION_PASSED`**，Rust 测试 **139 通过 / 0 失败**（native workspace 93 个：含 `workstation-server` 27 单测、18 动态工作流集成、10 新增编排集成测试等；桌面 46 个：含 36 lib 单测与 2 个新增 Headless Studio UI 测试）；release LTO `.app` 打包、codesign、`otool` 零 WebKit/JavaScriptCore、`.app --self-test` 全过；schema 导出刷新；Tern Luau 7 组单测 + smoke + 35 文件 typecheck 全过。`bash apps/desktop/scripts/verify-e2e.sh` → **`ALL_NSH_VERIFICATION_PASSED`**（平台 11 个测试场景、动态 DAG 与主题全过，主截图 35 张 + 主题 12 张）。HTML 设计交互稿 `?selftest=1` 31 组断言全过。
- 桌面测试：`studio_model.rs` 14 个纯函数单测、`state/workflow_studio.rs` 单测、`tests/workflow_studio_ui_test.rs` 2 个基于有状态 mock RPC 的真实 `nsh_engine::Headless` 全流程测试（模板编辑/防环提示/撤销重做/防抖草稿保存/发布回滚，以及实例冲突保留草稿/重定基再应用/布局保存不增版本）。
- 真实 AppKit E2E `apps/desktop/e2e/workflow_studio_e2e.test.tsx`：14 张真实离屏像素截图（编号 22–35，已肉眼复核打磨）。`theme_presets.test.tsx` 因含 7 套换肤整树重建与 12 张截图（原就贴近默认 30s 测试超时）显式声明 `90s/60s` 超时预算。
