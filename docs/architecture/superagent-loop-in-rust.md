# Rust Super-agent 自主闭环设计（Supervisor 状态机与自修复机制）

> **生效日期**：2026-12-30  
> **实现位置**：`native/crates/workstation-server/src/supervisor/`（闭环与插话/门禁处理）、`verify.rs`（独立验收与防篡改）、`workstation-application::policy` + `workstation-cmd-guard`（权限策略）、`capsule.rs`（跨 Harness 胶囊）、`workspace.rs`（工作区隔离与租约）。  
> **目标**：「发送一个任务 → 自我设计、自我实现、独立验证、失败自修复 → 可核查交付」，把人工参与压缩到**只有高风险动作审批与真正语义停滞裁决**两处。

---

## 1. 设计哲学：不相信 Agent 自报完成

普通「单轮 prompt → agent 说做完了就结束」最大失败模式是 agent **谎报完成、改测试骗过验收、原地打转烧 token**。Workstation 的核心原则是：

1. **Core 独立验收优先于 Agent 自报**：即使 agent 宣称完成（`prompt_result.sessionSettled = true`），也必须进入 `verifying` 阶段，由 `workstation-server` 自己执行独立的验收 shell 命令。全部通过才允许进入 `done`。
2. **保护文件字节级快照与还原**：验收脚本与测试文件默认或显式列入 `protectedPaths`，每轮 agent 开始前对受保护文件做字节快照；验收前检查若被修改/删除/新建篡改，**先字节级还原再执行验收**，同时把本次验收判为 `failed` 并记录违规（防止「篡改测试通过验收」）。
3. **失败证据闭环回投**：验收失败时，把 `log-digest` 提取的根因摘要（非 50MB 原始日志）截断到 ≤4.2KB，连同「禁止篡改/删除测试断言」的纪律约束组成修复 prompt 驱动下一轮。
4. **语义停滞熔断**：不是无限重试，而是追踪 `failureSig`（由验收命令锚点 + 尾部错误特征行 SHA-256 计算，跨临时路径与行号稳定）和代码树哈希，一旦识别原地打转立即暂停并升级给人。
5. **高风险动作永远有人工裁决通道**：通过策略引擎（`cmd-guard`）把 Agent 权限请求分级，低风险在授权档位内自动放行，高风险/破坏性/外部可见动作必须开 Gate 等待人批准，批准内容带 `actionDigest` 防 TOCTOU。

---

## 2. 任务模式、自主档位与工作区隔离

发起参数（`LaunchRequest`）核心默认值：

- `mode`（闭环模式，默认 `autonomy`）：
  - `autonomy`：完整自修复闭环（计划工作单元 → 执行 agent → 独立验收 → 失败自修复直到 `done` / 停滞 / 预算上限）。
  - `workflow`：同样进入验收与修复闭环流程（兼容工作流发起语义）。
  - `session`：单轮对话/会话模式——agent 回合落定后状态回到 `ready` 并保留 driver 会话供下一轮 `prompt.submit` 继续对话，不强制进入多轮自修复。
- `autonomyProfile`（策略自主档位，默认 `A2`）：
  - `A1`（rank 1）、`A2`（rank 2，默认）、`A3`（rank 3）、`A4`（rank 4）。档位越高自动放行范围越宽；但 **`critical` 风险（rank 5）在任何档位下都不会自动放行**（`allowed = required_rank <= profile_rank && risk != "critical"`）。
  - 实际风险裁决规则（`policy.rs`）：
    - `critical` / rank 5（**任何档位都开 Gate**）：`rm -rf` / 递归强删、`sudo`、`mkfs`、`diskutil` 等破坏性信号；`gh pr merge` / `glab mr merge` 等远端合并 MR 操作（**明确绝不自动合并**）。
    - `high` / rank 4（A1/A2/A3 开 Gate，A4 可放行非 force 的 push）：`git push --force` / `--force-with-lease` / 强推信号、`reset --hard` 等高风险信号；普通 `git push` 也属于外部可见动作，在默认 `A2` 下必开 Gate。
    - `medium` / rank 3（A3/A4 可放行，A1/A2 开 Gate）：`git merge` / `git rebase`、带网络 URL 的 `curl`/`wget`/`npm`/`cargo` 等、`gh`/`glab` 非合并类操作、`rm`/`chmod` 等，以及 shell 语法解析不完整的命令。
    - `low` / rank 2（A2 及以上放行）：常规本地只读或工作区内普通命令（如 `cargo test`、`go test`、`ls`、读取代码等）。`cargo test` 在默认 `A2` 下自动放行已有测试验证。
- `isolationMode`（默认 `auto`）与工作区隔离策略（`workspace.rs`）：
  - `auto`：单 git 仓且没有嵌套子仓/`.gitmodules` → `worktree`（在 `<workstation_home>/worktrees/<taskId>` 建独立 worktree）；多 git 仓工程（如 `FutuClient` 壳仓+多子仓，禁止直接对整个多仓壳做 `git worktree`）→ 若目录池有空闲槽位用 `pool`，否则退回 `in-place`。
  - `worktree`：强制单仓 worktree 隔离，结束后若成功且无保留需求由 `release_workspace` 清理/回收。
  - `pool`：从 `pool_slots` 目录池分配一个空闲本地目录（如 `FutuClient2`），全程独占持有并 30 分钟 TTL 续约，冲突/池满报 `WORKSPACE_BUSY` 并开 `pool_exhausted` Gate（提供 `retry_pool` 重试分配 / `abort` 终止）。
  - `in-place`：直接在指定目录操作，但必须先获取 `repo:<canonical path>` 的 `writer_leases` 写者租约，确保同一目录同一时刻只有一个写者任务。
- **设备互斥**：`device_leases` 表管理模拟器/真机占用（带 TTL 与持有者校验），工作区租约之后获取，避免多任务抢同一台模拟器。

---

## 3. 闭环状态机

```
 launch (autoStart=true, 幂等 idempotencyKey 去重)
    │
    ▼
 prepare workspace (worktree / pool 槽位租约 / in-place writer 租约 + 30min TTL 心跳续约)
    │
    ▼
 ready ──► running (attempt=1) / repairing (attempt>1)
             │  1. 采集 protectedPaths 快照 (prot_snap) + base_tree (tree-hash)
             │  2. 确保 driver 存活 (omp RPC v2 / 通用 ACP v1)
             │  3. prompt.send (首轮原始目标 或 上轮失败证据修复 prompt)
             ▼
         pump_turn 消费 AgentEvent 流 ◄──────────────────────────┐
             │  · text_delta / thought_delta -> Hub 内存流式推送(不落库) │
             │  · UiRequest (权限/选择/写文件) -> Policy 自动放行 或开 Gate│
             │      Gate 开启: 任务状态置 waiting_gate, 等 gate_tx 通知    │
             │  · 支持插话中断标志 (interrupt_requested -> abort/cancel)  │
             │  · 回合判停: omp prompt_result.sessionSettled /            │
             │             session_settled + get_state 双确认;            │
             │             ACP session/prompt 响应 stopReason 映射         │
             ▼                                                      │
        (turn settled)                                              │
             │                                                      │
             ├── task.mode == "session" ──► 状态回 ready, 保留 driver 会话, 退出当前 loop 等下一条用户消息
             ▼
        verifying (执行独立验收: 先还原 prot_snap 违规文件 -> 跑 verifyCommands -> log-digest -> tree-hash)
             │
       ┌─────┴───────────────────────┐
       │                             │
     passed                   failed / 保护文件违规
       │                             │
       ▼                             ▼
     done                     更新 failureSig 与 repeatFailCount、记录 rejected 假设与证据
 (工作单元全部 done,               │
  释放工作区租约/资源)              ├─ repeatFail == 同 failureSig 连续 ≥3 次
                                   │   或代码树 tree 未变化且 repeatFail ≥2
                                   │      └─► 状态 stagnated + 开 high 风险 stagnation Gate 暂停自修复
                                   │
                                   ├─ attempt 达到 maxAttempts (默认 4，clamp 1..20；预算上限)
                                   │      └─► 状态 budget_exhausted + 开 budget Gate 询问是否追加轮次
                                   │
                                   └─ 未达到上限: 构造 ≤4.2KB 证据包 repair prompt, attempt+1, 回到 repairing
```

### 说明：maxAttempts 与预算 Gate 的实际联动

- `maxAttempts` 默认 **4**（可传 1..20）；超过 `maxAttempts` 时进入 `budget_exhausted`（或轮次上限暂停）并打开 `kind="budget"` 的 Gate。
- 用户批准 `continue_more`（或 `allow_once`）后，`handle_gate_resolved_followup` 会把 `maxAttempts` 在当前 `attempt` 基础上**再加 5 轮**并自动重新启动闭环；选择 `abort` 则取消任务。
- 在 `stagnated` 状态下选择 `retry_new_direction`（或 `allow_once`）：重置 `repeatFailCount = 0`，将 `maxAttempts` 提高到 20，并向 agent 发送明确的「换方向」指令——要求彻底放弃此前已证伪的实现思路（同时注入历史已证伪信息），采用不同方案继续修复。

---

## 4. 假设账本与工作单元（可核查交付物）

- `work_units`：
  - 任务发起时若 `acceptanceContract.criteria` 非空，自动把前 10 条验收标准种为 `wu_crit_<i>` 工作单元（初始 `pending`）。
  - 闭环中维护核心三段工作单元（`理解与设计` → `代码实现` → `独立验证与交付`），在 `running` / `verifying` / `done` 阶段更新状态；若 Agent 发来了 ACP `plan` / omp plan 更新事件，也会把其条目 upsert 为工作单元（最多前 20 条）实时映射到读模型 `plan`。
- `hypotheses`（假设账本）：
  - 每轮独立验收结果记入假设：验收通过 → 支持假设（`supported`）；验收失败或被防篡改拦截 → 记为 **`rejected`（已证伪假设）** 并附带失败证据与 `failureSig`。
  - UI `detail` 页的「假设账本」直接展示 `supported` 与 `rejected` 历史，让用户一眼看清 agent 试过什么、什么已被证伪，而不是只看到最终 diff。
- `decisions`：记录跨 Harness 切换等关键决策及理由（如切换时胶囊 token 估算与省略条数）。

---

## 5. 门禁（Gate）生命周期、TOCTOU 与多类型 Gate

- 所有 Gate 存于 `gates` 表，包含 `id`、`kind`、`riskClass`（`low`/`medium`/`high`/`critical`）、`title`、`summary`、`actionDigest`（对 `action` JSON 规范化后计算的 `sha256:` 摘要）、`choices`（`{id, label}` 列表）、`recommended`、`context_json`、`revision`（初始 0）、`status`（`open` / `resolved` 等）、`choice`。
- **并发与 TOCTOU 安全**：`gate.resolve` 在事务内校验 Gate 仍为 `open`（幂等键可选）；若请求携带 `actionDigest` 与 `expectedRevision`，必须与当前记录严格一致，否则返回冲突错误拒绝执行。测试 `stagnation_pauses_and_toctou_gate_resolution` 已验证错误 digest/revision 或重复处理被拒绝。
- **Gate 超时**：等待中的权限类 Gate 有 `gate_timeout_ms` 超时兜底，超时按拒绝/取消处理（绝不因超时默认放行高风险操作）。
- **审批后通知闭环**：`gate.resolve` 提交事务后立即做两件事：
  1. `supervisor.notify_gate_resolved(gate)`：通过 `gate_tx`（Tokio broadcast）唤醒正在 `wait_gate_choice` 中等待该 Gate 的回合协程，将批准的真实 omp option 字符串（如 `"允许一次"`）或 ACP `optionId`（通过 Gate `context.choiceMap` 精确映射）回写给 agent 子进程。
  2. `handle_gate_resolved_followup`：针对非阻塞型 Gate（`stagnation` / `budget` / `infra_paused` / `pool_exhausted` / `ask_user`）驱动后续恢复逻辑（见 §3）。

### ACP 权限选项映射安全保证（本轮专项修复）

- 之前旧式字符串猜测把 ACP 的英文 `"Cancel"` 映射为 `opt_0` 再被判为允许（严重审批绕过）。现已修复：
  - Gate choices 在创建时即生成显式的 **`context.choiceMap`**：`choiceId -> { optionId, kind, isAllow }`，每个 choiceId 保证唯一（`allow_once`、`allow_session`、`reject_once` 冲突时追加 `_i`）。
  - `isAllow` 由选项 `kind` 与明确的名称语义判定（`reject*`/`cancel`/`Cancel`/`never`/拒绝/取消 一律 `false`；未知 kind 默认 `false` 绝不默许）。
  - 用户点选任何 choice 后，服务端**直接从 `choiceMap` 查出该 choice 对应的原始 `optionId`** 回传给 ACP agent。因此点 `reject_once`（`Cancel`）精确回传 `cancel-opt`，绝无可能回成 `allow-opt`。
  - 已由真实 ACP stdio 端到端测试 `acp_host_fs_sandbox_and_permission_cancel_end_to_end` 验证（假 ACP agent 亲证收到 `optionId == "cancel-opt"`）。

---

## 6. 插话（Steer）与任务控制仲裁

`prompt.submit` 在任务正在运行（`loop_running || turn_in_flight`）时支持三种 `mode`：

| `mode` | 运行中行为 | 空闲/已完成/已停滞任务行为 |
|---|---|---|
| `interrupt`（打断重来） | 立即置 `interrupt_requested` 原子标志并调用 driver 中断（omp 发 `abort`，ACP 发 `session/cancel`）；将文本以 `__INTERRUPT__` 前缀存入 `steer_items`（高优先级先消费），`pump_turn` 中断当前轮后立即用该指令开启下一轮 | 重置失败计数并直接以该文本启动新回合（保留/恢复会话） |
| `steer`（转向插话） | 若当前回合在飞（`turn_in_flight`），优先调用 driver 原生 `steer`（omp RPC `steer` 立即注入当前流式回合）；omp 成功返回 `steered`；若 driver 不支持原生 steer（如通用 ACP v1 无 steer 原语，返回 `Ok(false)`）则**落入队列**（`steer_items` 状态 `queued`）在回合边界消费，**不会重复发送** | 同上：直接启动新回合 |
| `auto` / 其他（默认自动排队） | 安全入队到 `steer_items`（部分索引 `idx_steer_queued` 只索引 `queued` 行），在当前回合自然落定后的间隙按 FIFO（`limit` 批量）drain 合并进下一轮输入 | 重置 `repeatFailCount`/`failureSig` 并启动新回合 |

- 其他任务控制 RPC：`task.cancel`（置取消标志、关闭 driver 进程及其进程组、更新状态 `cancelled`、立即释放工作区/目录池租约）、`task.pause`、`turn.interrupt`（仅中断当前回合不取消任务）。
- 驱动进程崩溃自恢复：`pump_turn` 收到 `AgentEvent::Exited` 或事件流关闭时，把 driver 句柄丢弃，下一轮循环 `ensure_driver` 自动拉起新进程并携带交接提示重试（计入尝试预算，防止无限拉崩溃进程）。

---

## 7. 跨 Harness 上下文胶囊（Context Capsule）

用于在 `omp-rpc`（主力）与外部 ACP agent（`acp:*`）之间无损交接上下文，或在 omp 崩溃重建会话时避免丢失「哪些路已经试过且失败」的关键记忆。

- **胶囊内容结构**（`capsule.rs`）：
  - 任务目标与当前状态、验收命令与保护约束。
  - 最近关键对话/动作摘要与决策记录。
  - **显式独立章节 `## 已证伪方案（禁止重走）`**：把账本中 `rejected` 的假设陈述与证伪证据列出，防止新 Harness 上来又把别人刚证明走不通的方案再实现一遍。
  - 剩余未完成的计划工作单元。
- **Token 预算与省略统计**：最终 Markdown 交接摘要硬截断在 **28,000 字符**以内，`estimate_tokens` 估算 token 数并记录 `omitted_count`（省略了多少条早期历史事件）。
- **预览与执行分离**：
  - `context.preview`（只需 `local:read`）只生成并返回 `CapsulePreview`（`summaryMarkdown`、`estimatedTokens`、`omittedCount` 等），**不修改任何状态**，方便 UI 展示「切换 Harness 将带走什么上下文」。
  - `thread.switchDriver`（需 `local:control`）执行真实切换：保存胶囊到 `capsules` 表、写入一条 `decisions` 决策记录 → 关闭旧 driver → 更新 `driver_kind` 并清空旧 `threadId`（在新 Harness 中开全新原生会话）→ 以 `handoff_prompt`（含完整胶囊 Markdown）启动自修复闭环。
  - 测试 `cross_harness_capsule_preview_and_switch` 验证胶囊包含 `已证伪方案` 且切换后新驱动用交接 prompt 续跑至 `done`。

---

## 8. 独立验收、防篡改与 GitLab 交付边界

### 8.1 独立验收执行器（`verify.rs`）

- **命令探测（自动兜底）**：当 `verifyCommands` 为空且非 `session` 模式时自动识别：
  - `Cargo.toml` → `cargo test`
  - `Package.swift` → `swift test`
  - `go.mod` → `go test ./...`
  - `package.json` → 读取 scripts 中包含 `test` 的脚本（如 `npm test` / `pnpm test` 等）
  - Android/Gradle 工程 → 探测 `gradlew` 测试任务
- **执行环境**：通过 `/bin/zsh` 执行命令，在任务 `effective_cwd` 下运行；每条命令设置独立进程组（`process_group(0)`），超时上限 **`VERIFY_TIMEOUT_MS` = 10 分钟**，超时后对整个进程组发 `SIGKILL`（防止测试进程 fork 的孙进程成为孤儿继续残留）。
- **流式有界捕获**：stdout/stderr 各自异步读取，内存捕获上限各 **2 MiB**，子进程输出超出后继续 drain 丢弃避免管道写满阻塞子进程，但内存永不膨胀。
- **完整性计算**：使用进程内 `tree-hash` 计算工作区 Git tree OID（排除 `target`、`node_modules`、`.workstation`，与 `git write-tree` 在 100 个随机仓库夹具上 100% 一致——这是与 git 索引树对齐的严格验证），用于判断「修复失败后代码是否根本没动过」。
- **防篡改保护文件**：`protectedPaths` 当前按**相对文件路径**（拒绝含 `..` 或绝对路径以防逃逸）逐文件字节快照与还原：
  - 能捕获：修改字节、删除文件、原本不存在却被新建的同名文件。
  - **当前边界（如实说明）**：传目录路径不会递归遍历目录内所有文件做快照——若需保护整个测试目录，应在发起任务时传入具体测试文件列表，或使用验收脚本内 `git diff --exit-code -- <dir>` 自检命令。目录级递归快照已列入后续 backlog（作为后续扩展项）。

### 8.2 GitLab 集成（安全克制交付）

- `gitlab.rs` 通过环境变量读取 GitLab 地址与 token（`from_env()`），调用 GitLab REST API：
  - `gitlab.listMrs`：列出项目 MR。
  - `gitlab.getMrDiff`：拉取 MR 变更文件，利用 `expand_patch` 把 unified diff patch 展开为左右两侧的 `oldContent` / `newContent` 文本（未变更上下文行补齐对齐），直接喂给桌面 NSH 原生 `DiffView` 或 Tern 原生 diff 界面，无需 WebView 渲染 HTML diff。
  - `gitlab.createDraftMr`：创建 MR 时**强制 `Draft:` 前缀**（若标题尚不含 Draft），保证代码以草稿评审形态交付。
- **零自动合并**：Rust Server 中**故意不存在任何 merge MR 的接口或定时任务**；策略层对 `gh pr merge` / `glab mr merge` 也一律判为 `critical` 拦截开 Gate。最终合并永远由人在 GitLab 中完成。

---

## 9. 已验证测试矩阵（全部离线、零付费模型调用）

测试用 Python3 编写假 `omp` 脚本讲**真实 omp RPC v2 线协议**（`ready` → `negotiate_protocol` → `prompt` → `message_update`/`message_end` → `prompt_result` + `session_settled` → `get_state` 等）和假 ACP agent 讲**真实 ACP v1 JSON-RPC stdio 线协议**，配合真实 SQLite WAL、真实 git worktree 与真实 `workstation-server` 进程：

1. `autonomy_lie_then_self_repair_and_multi_client_fanout`：默认 `autonomy` 首轮 agent 撒谎写错结果（`result.txt != 42`）→ 独立验收判 `rejected` → 第 2 轮收到失败证据后自修复为 `42` → `done`；同时验证多客户端并发实时收事件。
2. `anti_cheat_protected_path_restored_and_rejected`：agent 篡改受保护的 `verify.sh` 企图让验收恒过 → 快照字节级还原 + 验收判违规失败 → 自修复遵守规则后通过。
3. `stagnation_pauses_and_toctou_gate_resolution`：连续相同 `failureSig` 触发 `stagnated` 停滞熔断并开 Gate；错误 `actionDigest` / `expectedRevision` 或并发重复 resolve 被拒绝；人工选 `retry_new_direction` 后恢复闭环。
4. `permission_policy_auto_allow_and_human_gate`：`cargo test` 在 A2 自动放行（0 个 Gate）；`git push` 在 A2 开 `high` Gate，批准并校验 TOCTOU 后，omp 子进程收到 `extension_ui_response` 且 value 精确为真实 option 字符串 `"允许一次"`。
5. `directory_pool_parallel_mutex_and_wrong_holder_release_blocked`：两个池任务分到不同目录槽位各自跑出结果并自动回收；第 3 个并发任务在 2 槽池满时报 `WORKSPACE_BUSY`；非持有者释放槽位被拒绝；worktree 模式生成独立目录。
6. `cross_harness_capsule_preview_and_switch`：胶囊含 `已证伪方案` 与 token 估算，`thread.switchDriver` 切换驱动并带胶囊续跑至 `done`。
7. `remote_ws_dpop_security_scopes_replay_and_stepup`：未登录 WS 拒绝调用；合法 Ed25519 DPoP 登录成功；`task:read` token 发起 `workstation.launch` 被拒；相同 `jti` 重放被拒；远程 high Gate 缺 step-up 被拒，凭正确 RFC 6238 TOTP `auth.stepUp` 获 5 分钟提权 token。
8. `storage_anti_bloat_keyset_pagination_and_sweep`：5000+ 事件键集分页无重无漏、`sweep_storage` 清理有效。
9. `acp_stdio_binary_bridges_tern_native_chat_to_rust_server`：独立 `workstation-server acp-stdio` 二进制接入 Tern ACP 协议完成初始化/会话/prompt 流式/收尾。
10. `tern_luau_bridge_pipe_syncs_live_with_second_client`：真实 `workstation-stdio-bridge` 原生二进制 + Tern Luau 桥协议跑通 `bridge.status`、快照 push 包装 `{kind:"snapshot", afterSeq, snapshot}`、launch 及事件实时推送，与第二个 UDS 客户端（模拟桌面客户端）并发同步。
11. `security_and_replay_regression.rs`（本轮新增 5 项）：
    - 非 loopback 无 TLS / `remote_enabled=false` / loopback 禁明文开关 3 类 fail-closed 拒绝启动。
    - 远程低权限 token 无法通过 `bridge.subscribe` 越权 `launch`/`pool.import`/`auth.createToken`/`snapshotMethod` 套取数据；无读权限 token 不能订阅事件。
    - 1,250 条历史 + 重放期间并发 120 条写入 + 实时事件的零断档零重复交接。
    - ACP `fs/*` 宿主路径沙箱拦截越界与符号链接逃逸及 `.ssh` 敏感目录。
    - 真实 ACP stdio 端到端：权限 Gate 拒绝精确映射 `cancel-opt`、工作区外读与符号链接读被拒返回 JSON-RPC error、保护文件写与工作区外写经 Gate 拒绝返回 JSON-RPC error 且磁盘文件未被改动，任务验收后 `done`。


---

## 10. 真实 omp 19.8.16 线协议联调修正与非阻塞对话框调度（2026-12-30 实测）

假脚本测试通过后，进一步对照真实 `omp` 19.8.16 二进制内嵌的 `wire/commands.ts` / `wire/state.ts` / `wire/frames.ts` Schema 并在本机直接启动真实 `omp` 探测，发现并修复了以下假脚本完全测不出的兼容问题：

1. **`PromptAck.agentInvoked == false` 契约（必现 30 分钟挂起 bug）**：omp 本地内建命令（如 `/dirs`）的 `prompt` 回包是 `{success:true, data:{agentInvoked:false}}`，且 Schema 明确规定 **之后不再发送 `prompt_result`**。实测真实 `omp` 确认仅发一条 `command_output` 和该 ACK。修复：驱动 writer 检测到 `agentInvoked == false` 时，在释放 `prompt()` ACK 之前先向事件队列投递 `TurnSettled { status: "completed" }`，`pump_turn` 立即收尾进入验收/下一轮；同时把 `command_output` 帧文本记为 `agent_message` 事件，确保回执内容落账。已有真实 `omp` 二进制 + Supervisor 零模型测试验证。
2. **区分免回包 UI 通知与交互弹窗**：omp 源码中 `notify`/`setStatus`/`setWidget`/`setTitle`/`set_editor_text`/`open_url` 直接 `output()` 发出，不注册 `pendingRequests`，**不应收到任何 `extension_ui_response`**。启动时 omp 就会推 `setWidget(autoresearch)`，旧实现把它转成 `ask_user` Gate 会卡死回合。现在：
   - `notify` / `setStatus` / `setWidget` / `set_editor_text` / `open_url`：转为轻量 `task_stream` 推送或事件记录（`open_url` 只展示链接供人点击，后台进程绝不自动打开浏览器抢焦点），不回包、不开 Gate。
   - `setTitle`：同步更新任务 `title` 并推送概览刷新，不回包。
   - `form`（HTML 表单，需要 WebView，而本项目禁止 WebView）与需显式开启的 `ask` 对话框：立即回传符合 Schema 的 `{"cancelled": true}` 并记审计事件，不开 Gate、不挂起回合。
3. **`method: "cancel"` 对话框关闭帧**：omp 的 `select`/`confirm`/`input` 在自身超时或 `AbortSignal` 中止时会发送 `{method:"cancel", targetId:<原请求id>}` 并删除 `pendingRequests[targetId]`。现在每个 Gate 的 `context.uiRequestId` 记录原始请求 id；收到 `cancel` 时把对应打开的 Gate 在 SQLite 中更新为 **`status='cancelled'`** 并广播 `gate_tx` 唤醒等待者，且**不再回传迟到的 `extension_ui_response`**。本地 Gate 等待超时（`min(自身上限, omp timeout - 250ms)`）也同步把 Gate 行置为 `cancelled` 并回传 `{"cancelled": true, "timedOut": true}`（omp `confirm` 源码确认该回包走 `false` + `onTimeout` 分支）。
4. **权限 `select` 与普通 `select` 分流**：
   - `approval: true`（或 `method == "confirm"`，或选项明显是允许/拒绝）走权限策略：真实 omp 选项文案为 `"Approve Once"` / `"Approve for session"` / `"Deny"`（`looks_allow`/`looks_reject` 兼容），批准回传选中的真实 option 字符串（如 `"Approve Once"`），`confirm` 回传 `{confirmed: bool}`。
   - 真实 `SelectUiRequest` 没有 `command` 字段，命令常嵌在 `title`（如 `"Bash: git push origin main"` 或反引号包裹片段）中。现在 `extract_command_candidates` 同时提取显式 command、`title`、`summary`、`: ` 后缀与反引号片段，`worst_policy_decision` 取**风险最高/最保守**的裁决，避免外壳文案掩盖 `git push` 等高危命令（有测试验证 `"Bash: git push origin main"` 在 A2 下正确开 `high` Gate）。
   - 普通非权限 `select`（如 `options: ["方案甲", "方案乙"]`）：Gate 直接呈现真实选项文案，用户选哪个就把哪个原字符串放进 `{"value": choice}` 回传，不折叠成允许/拒绝。
   - `input` / `editor`：开 `input_request` Gate，用户在 `gate.resolve` 的 `note`（或别名 `inputText` / `value` / `text`）里填写文本，回传 `{"value": <文本>}`；直接选提交且备注为空时使用 `prefill`，取消则回 `{"cancelled": true}`。
5. **回合终态状态保留与 prompt 拒绝处理**：`session_settled` 经 `get_state` 确认（`isSettled`/`!isStreaming`/`!isCompacting`/`!hasPendingAsyncWork`/`queuedMessageCount == 0`）后，使用本轮真实的 `prompt_result.status` 与 `error.message`（不再硬编码 `completed` 掩盖 `aborted`/`error`）；若 `prompt` 命令 ACK 返回 `success: false`，映射为 `PROMPT_REJECTED` 错误交 supervisor 修复重试，不再误进 `pump_turn` 空等。
6. **`pump_turn` 非阻塞对话框调度器（架构改进）**：
   - 旧实现 `pump_turn` 内联 `.await` 等待 Gate 结果，导致等待审批期间无法读取 `method:"cancel"`、无法感知子进程 `Exited`、无法处理用户取消/打断标志。
   - 现在引入轻量可克隆的 `UiResponder`（只持 `mpsc::UnboundedSender<DriverCmd>`），等待 Gate 的对话框以独立 `dialog_fut` 挂在 `tokio::select!` 分支上（多个并发对话框进 `pending_ui` 队列串行处理）；免回包通知内联快速处理。因此等待 Gate 期间事件循环照常每 200ms 处理取消/打断（立即清理任务所有 open Gate 并中断子进程）、`cancel`、回合完成与进程退出。
