# 数据模型、SQLite 存储与防巨型表设计（现行 workstation-server）

> **生效日期**：2026-12-30  
> **代码位置**：DDL 与连接池管理在 `native/crates/workstation-infrastructure/src/db.rs`；持久化仓储与事务 Outbox 在 `workstation-infrastructure`（及存量过渡层 `workstation-server/src/store/`）；读模型在 `read_model.rs`；清理与租约对账由 `lib.rs::spawn_maintenance` 每 30 秒自动驱动。  
> **用户核心关切**：长时间运行、多任务并发、海量事件与日志下，数据库是否会出现巨型表导致查询与写入性能低下？本篇给出当前落地实现的具体防线与测试证据。

---

## 1. SQLite 连接配置与并发模型

- **单连接专属线程**：`Db` 将 `rusqlite::Connection` 放在独立 OS 线程持有，所有 SQL 通过闭包任务（`db.run(...)`）串行执行。应用层写操作走 `Store::tx`（开启 `Transaction`，提交后返回结果并广播事件）。进程内只有一个 SQLite 写者，彻底消除多连接写锁争抢。
- **连接 PRAGMA**（`db.rs`）：
  - `journal_mode = WAL`：读写不互斥（本进程内单写者 + 事务短平快），读模型查询不阻塞写入。
  - `synchronous = NORMAL`：WAL 模式下兼顾安全与写入吞吐。
  - `foreign_keys = ON`、`busy_timeout = 5000`。
  - `cache_size = -32768`（约 32 MiB 页缓存，有界内存）、`temp_store = FILE`（临时排序/中间结果落临时文件而非撑爆内存）。
  - `mmap_size = 67108864`（64 MiB 地址空间映射上限，有界而非全库映射）。
  - `wal_autocheckpoint = 1000`（页数阈值自动 checkpoint）+ `journal_size_limit = 16777216`（WAL 文件上限 **16 MiB**，防止 WAL 无限膨胀）。
  - 服务关闭时执行 `PRAGMA wal_checkpoint(TRUNCATE)` 并关闭连接。

---

## 2. 表清单、用途与索引

共 **20 张逻辑表**（后续三轮新增的 3 张表均为 `CREATE TABLE IF NOT EXISTS` 纯增量建表，老库无需 `ALTER TABLE` 即可安全在线升级），`PRAGMA user_version = 1`（初始版本，直接以最终结构建表，未经历 TS 版迁移包袱）：

| 表名 | 内容与写入频率 | 主键 / 关键索引 | 防膨胀属性 |
|---|---|---|---|
| `meta` | 元信息 KV（如 `last_seq` 等） | 主键 key | 极小常量表 |
| `tasks` | 任务主记录：目标（截断 ≤32KB）、状态、模式、`driver_kind`、`cwd`/`effective_cwd`、隔离方式、`autonomy_profile`、验收命令 JSON、保护路径 JSON、预算、尝试次数、`last_task_seq`/`last_event_seq`、时间戳 | PK `id`；部分唯一索引 `idx_tasks_idem(idempotency_key) WHERE idempotency_key IS NOT NULL`；`idx_tasks_status_updated(status, updated_at DESC)`；**键集分页索引 `idx_tasks_updated_keyset(updated_at DESC, id DESC)`**；部分索引 `idx_tasks_thread(thread_id) WHERE thread_id IS NOT NULL` | 每任务一行；目标长度有 32KB 硬上限；列表查询走键集游标分页 |
| `runs` | 每轮执行记录（attempt、kind、状态、起止时间、摘要、tree_hash、failure_sig、verify_status、cost_usd） | PK `id`；`idx_runs_task_started(task_id, started_at DESC, id DESC)`；部分索引 `idx_runs_status(status) WHERE status IN ('running','verifying')`（活动轮次索引极小） | 单轮摘要截断存储；完整日志在文件系统 artifacts |
| `events` | 事件流：`seq`（全局自增 PK）、`task_id`、`task_seq`（任务内序号）、`run_id`、`kind`、`ts`、`payload_json` | **PK `seq`**；部分唯一索引 `idx_events_task_seq(task_id, task_seq) WHERE task_id IS NOT NULL`；**部分索引 `idx_events_task_global_seq(task_id, seq) WHERE task_id IS NOT NULL`**；`idx_events_kind_ts(kind, ts DESC)`；`idx_events_ts(ts)` | **最受关注的大表，有五重防膨胀硬措施（见 §3）** |
| `hypotheses` | 假设账本：假设陈述、状态（`proposed`/`supported`/`rejected` 等）、证据摘要 | `idx_hyp_task(task_id, updated_at DESC)` | 每任务假设数量有限（去重 upsert） |
| `decisions` | 关键决策与理由（如跨 Harness 切换原因） | `idx_dec_task(task_id, created_at DESC)` | 每轮少量条目 |
| `work_units` | 计划工作单元（`wu_crit_*` 来自验收标准前 10 条 + 理解/实现/验证阶段单元） | `idx_wu_task(task_id, updated_at DESC)` | 每任务固定数十行以内，upsert 覆盖 |
| `verifications` | 独立验收记录：状态、命令列表、tree_hash、baseline_tree_hash、保护违规列表、`log_digest` JSON、`log_artifact_id`（**落盘日志文件路径**） | `idx_ver_task(task_id, created_at DESC, id DESC)` | **完整验收 stdout/stderr 写文件到 `artifacts/<task_id>/`，DB 只存路径、摘要与 `log-digest` 提取的根因签名** |
| `gates` | 门禁：类型（`permission`/`stagnation`/`budget`/`infra_paused`/`ask_user` 等）、风险级别、`action_digest`、choices JSON、推荐项、`revision`、`status`、上下文 JSON | PK `id`；**部分索引 `idx_gates_open(created_at ASC, id ASC) WHERE status = 'open'`**（未关闭门禁通常只有几条，查询 O(小)）；部分索引 `idx_gates_task(task_id, created_at DESC)`；部分唯一索引 `idx_gates_idem` | 部分索引保证打开中的 Gate 查询永远只扫活跃少量行；关闭超 90 天的 Gate 自动清理 |
| `gate_notes` | 门禁备注 | 关联 gate_id | 少量 |
| `steer_items` | 插话队列：`task_id`、内容、模式（`auto`/`steer`/`interrupt`）、状态 | **部分索引 `idx_steer_queued(task_id, created_at ASC) WHERE status = 'queued'`** | 出队后状态更新，queued 索引保持极小 |
| `writer_leases` | 工作区/写者互斥租约（scope、holder_task_id、`expires_at`） | 主键 scope；`idx_wl_exp(expires_at)` | 单活跃任务一行，过期由 30s 对账回收 |
| `pool_slots` | 本地目录池槽位（如 `FutuClient1..N` 路径、label、state、holder_task_id、租约过期时间、reset 命令） | 主键 `id`；`idx_pool_state(state)` | 大小等于目录池目录数（几个到几十个槽位） |
| `device_leases` | 模拟器/真机租约（设备 id、holder_task_id、过期时间） | 主键 device_id | 设备数级小表 |
| `capsules` | 跨 Harness 上下文胶囊：`from_driver`/`to_driver`、Markdown 交接摘要、`est_tokens`、`omitted`、胶囊 JSON | `idx_cap_task(task_id, created_at DESC)` | 摘要长度有预算上限（按 token 预算裁剪并记录 `omitted` 条数） |
| `auth_tokens` | 远程访问令牌（SHA-256 哈希主键 `token_hash`、principal、scopes、过期时间、`revoked`、绑定 JWK thumbprint；明文 token 不落库） | PK `token_hash` | 默认 TTL 7 天、step-up token 5 分钟；每次验证检查 `revoked == 0` 且未过期；每 30 秒清理过期超 1 天或已撤销的 token 记录 |
| `dpop_jti` | DPoP 已见 `jti` 防重放记录（`jti` 主键、`seen_at`） | PK `jti`；`idx_jti_time(seen_at)` | 每 30 秒 `reconcile_leases` 通过 `idx_jti_time` 删除超过 10 分钟的 `jti`（远大于 `iat` ±120s 允许窗口，安全且表大小恒定） |
| `task_specs` | 任务扩展规格（`mobile_spec_json`、`workflow_spec_json`）—— 独立 1:1 侧表，避免改动核心 `tasks` 列布局与老库迁移 | PK `task_id`（每任务最多 1 行） | 单 JSON 分别截断 128KB / 256KB 上限；随任务一一对应 |
| `workflow_nodes` | 工作流节点状态（`parent_task_id`、`node_id`、类型、状态、`child_task_id`、`attempt`、摘要） | **复合主键 `(parent_task_id, node_id)`**；`idx_wfn_parent(parent_task_id, status)`；部分索引 `idx_wfn_active` 仅含活动节点 | 每工作流节点数硬上限 **64**（`validate_dag` 拒绝超限），所以表总行数与历史工作流数线性成正比且有界小行；`summary` 截断 ≤4KB |
| `mobile_runs` | 移动验证运行记录（平台、设备 ID、状态、摘要、`evidence_json` 步骤与截图路径列表） | PK `id`；`idx_mobile_runs_task(task_id, created_at DESC, id DESC)` | **截图 PNG 绝不入库**（存 `artifacts/` 文件）；每任务仅保留最新 **50 条**记录，`sweep_storage` 删除超量行时**同步删除磁盘截图文件**，防数据库和磁盘双重膨胀 |

---

## 3. 防「巨型表拖垮性能」的五重硬措施

用户问到的巨型表风险 90% 集中在事件表与日志表。我们针对 `events` 和日志做了五层物理隔离与有界治理：

### ① 高频流式 token 绝不落库

- Agent 的 `text_delta` / `thought_delta` / 实时 `plan` 增量通过 `state.hub.publish_push("task_stream:<taskId>", ...)` **只在内存广播给当前在线的 UI 订阅者**，不执行任何 SQL `INSERT`。
- 只有具备审计/回放价值的粗粒度事件（任务创建、状态流转、完整 assistant message（截断 4000 字符）、工具开始/结束（args 截断 800 字符）、验收结果摘要、Gate 变更、轮次完成与用量）才写 `events` 表。
- 这一条直接削掉了 agent 会话中 95% 以上的潜在写入量。

### ② 大日志/大产物落盘到文件系统，DB 只存引用与指纹

- 独立验收命令的单命令 stdout/stderr 捕获上限为 **2 MiB**（`verify.rs: MAX_CAPTURE_BYTES = 2 * 1024 * 1024`），内存中实时截断。
- 完整验收输出通过 `write_artifact(artifacts_dir, task_id, name, full_log)` 写入文件 `artifacts/<task_id>/<name>`，表 `verifications.log_artifact_id` 只保存**文件路径**；DB 内 `log_digest` 存的是 `log-digest` 内核流式压缩后的**根因签名与关键上下文行**（`log-digest` 自身测试已验证 50MB 输入流式处理 RSS < 32MB、500 个级联 import 错误归为 1 组 + 计数）。
- 注入回 agent 的自修复失败证据包也**硬截断 ≤ 4,200 字符**（`build_repair_prompt`），既省 token 又防上下文爆炸。

### ③ 严格键集分页（Keyset Pagination），禁止深 OFFSET 扫描

- `task.list`：`WHERE status = ? AND (updated_at < ? OR (updated_at = ? AND id < ?)) ORDER BY updated_at DESC, id DESC LIMIT ?`（`limit` 强制 clamp 在 1..200），命中 `idx_tasks_updated_keyset`，无论第几页都是 **O(log N + limit)** 索引定位，不用 `OFFSET` 从头扫描跳过的行。
- `events_after`（增量游标拉取）：
  - 全局游标：`WHERE seq > ? ORDER BY seq ASC LIMIT ?`（`seq` 是 INTEGER PRIMARY KEY，直接 B-tree 范围扫描，`LIMIT` clamp 1..500）。
  - 按任务过滤时：`WHERE task_id = ? AND seq > ? ORDER BY seq ASC LIMIT ?`，本轮专门新增了 **`idx_events_task_global_seq(task_id, seq)`** 索引——否则 SQLite 只有 `(task_id, task_seq)` 索引，面对全局 `seq` 排序要么临时排序任务全部历史，要么沿全局 `seq` 扫描大量其他任务的事件。有了 `(task_id, seq)` 复合索引，单任务按全局游标拉取是**纯索引有序范围扫描、零排序、零跨任务扫描**。
  - 批量上限：单次 `events_after` 最多返回 **500 条**；桥接订阅内部循环追平直到追平为止，不会让单条响应无限大。

### ④ 自动有界保留清理 `sweep_storage`（后台每 30 秒运行）

`spawn_maintenance` 每 **30 秒**自动执行 `reconcile_leases()` 与 `sweep_storage(20_000)`（已实现集成测试验证清理生效）：

- **每任务事件上限**：`cap` 默认 **20,000 条/任务**（参数 clamp 在 100..50,000）。超过该上限的最旧事件按 `(task_id, task_seq)` 索引定位 cutoff 后分批删除：
  - 每条 `DELETE` 带 `LIMIT 500`（走 `WHERE rowid IN (SELECT rowid ... LIMIT 500)`），**绝不用一条巨型 DELETE 锁住数据库数秒**。
  - 每任务每轮最多 40 小批；**全局每轮总删除数达 20,000 条立即收工**，剩余部分留给 30 秒后的下一轮 tick。因此清理任务本身的 IO/锁开销永远有硬上限，不会反过来造成写入抖动。
  - 最近最活跃的 **500 个任务**（`ORDER BY updated_at DESC LIMIT 500`）优先受检，冷任务不浪费扫描。
- **无任务归属的系统事件**：`task_id IS NULL` 且超过 **7 天**的事件删除。
- **历史门禁**：已关闭（`status != 'open'`）且 `COALESCE(resolved_at, created_at)` 超过 **90 天**的 Gate 删除。
- 已删除的 `task_seq` 不回填，`last_task_seq` 单调递增——因此客户端拿着旧的 `afterSeq`（全局 `seq`）重连时只会拉到仍保留的最新段，不会错位。

### ⑤ 查询总是走「小工作集」索引与部分索引

- 待批 Gate、活动运行、排队插话、未关闭租约等高频查询条件都建有**部分索引**（`WHERE status = 'open'`、`WHERE status = 'queued'` 等）。即使历史表有几十万行，这些核心交互查询只扫描当前活跃的几行/几十行。
- 概览读模型 `build_overview` 限制返回任务数（默认 `limit=100`），`build_mission` 中验收记录限制最近 **20 条**、runs 限制最近 **30 条**、openGates 限制 **100 条**、计划标准限制前 **10 条**——UI 单帧所需数据量有固定上界，不会随运行天数变卡。

### ⑥ 数据文件大小可观测

- RPC `system.health` 返回 `db` 字段（`store.db_stats()`）：`dbFileBytes`（数据库文件当前字节数）、`eventsMaxSeq`、`maxTaskEventSeq`、`openGates`、`activeTasks`，方便在 App/CLI `doctor` 中直接观测库体积。

---

## 4. 多工作区互斥锁与租约数据模型

### 锁粒度与全局锁顺序

为避免死锁，所有资源获取遵循固定顺序（代码注释与实现保持一致）：

1. **工作区互斥 / 目录池槽位锁**（`pool_slots` 或 `writer_leases`）：
   - `isolationMode = "pool"`：通过 `store.acquire_pool_slot` 原子占用一个空闲槽位（带 30 分钟 TTL），槽位状态、持有者、过期时间在同一事务更新；同时隐含该槽位的写者 scope（`slot:<id>`）。池耗尽时返回 `WORKSPACE_BUSY`，**绝不两个任务共用同一个本地目录**。
   - `isolationMode = "in-place"`：对 `repo:<canonical cwd>` 申请 `writer_leases` 写者租约（30 分钟 TTL），同一目录同一时刻只允许一个写者任务，冲突返回忙/等待。
   - `isolationMode = "worktree"`：每个任务创建独立 git worktree 目录 `~/.workstation/worktrees/<taskId>`，物理目录隔离；不同 worktree 目录天然不互踩工作区文件。
   - `isolationMode = "auto"`（默认）：若 `cwd` 是 git 仓库且**不含嵌套 git 子仓 / `.gitmodules` / ≥2 个子目录带 `.git`**（识别 `FutuClient` 这类壳仓多子仓工程）→ 使用 `worktree`；若是多仓工程且目录池有空闲槽位 → 优先使用 `pool`；否则退回 `in-place`（受写者租约互斥保护）。
2. **设备租约锁**（`device_leases`）：模拟器/真机占用放在工作区租约之后获取（如 iOS 模拟器 UDID 独占，避免两个任务往同一台模拟器装包/点按互相干扰）。
3. **释放纪律**：`release_pool_slot` 与 `release_device` 校验 `holder_task_id`——非持有者释放会被拒绝（已有测试 `directory_pool_parallel_mutex_and_wrong_holder_release_blocked` 覆盖）。

### 崩溃与过期恢复

- 所有租约都带 `expires_at`（毫秒时间戳）；任务运行期间由 supervisor 心跳调用 `renew_workspace_lease` 续约。
- 进程异常退出重启后：服务启动时及每 30 秒 `reconcile_leases()` 对账过期租约并回收卡死槽位，避免某个任务崩了导致 `FutuClient2` 永久锁死。
- 多客户端共享视图：Go App 的池列表与 Luau 插件池视图都订阅同一个 Server 读模型/推送，看到一致的槽位占用状态。

---

## 5. 测试证据

`native/crates/workstation-server/tests/superagent_integration.rs::storage_anti_bloat_keyset_pagination_and_sweep` 实测覆盖：

- 写入 **5,000+ 条事件**后，通过 `events_after` 分批拉取验证无重复、无遗漏、严格按 `seq` 递增。
- `task.list` 键集分页跨多页拉取无重复无遗漏。
- 调用 `sweep_storage` 后断言超上限的旧事件被清理且最新事件完整保留。
- 保护文件违规篡改后从快照字节级恢复（在 `anti_cheat_protected_path_restored_and_rejected` 测试中验证），大日志落盘与 DB 引用解耦路径生效。
