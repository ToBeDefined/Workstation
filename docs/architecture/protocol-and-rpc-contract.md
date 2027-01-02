# 线协议、订阅游标与 RPC 契约（现行 workstation-server）

> **生效日期**：2026-12-30  
> **单一事实源**：`native/crates/workstation-protocol/`、`native/crates/workstation-server/src/types.rs` 与 `native/crates/workstation-server/src/server/` 路由分发器（架构约束见 [`../standards/01-backend-and-protocol-constraints.md`](../standards/01-backend-and-protocol-constraints.md)）。  
> **Schema 导出**：执行 `native/target/debug/workstation-server schema`（或 RPC `system.schemas`）输出由 `schemars` 从 Rust 类型自动生成的 JSON Schema，已导出至 `contracts/workstation-server-schemas.json`（`scripts/verify.sh` 每次验证自动刷新并校验包含 ≥15 个 Schema）。当前导出的 15 个核心类型：`taskRecord`、`runRecord`、`hypothesisRecord`、`decisionRecord`、`workUnitRecord`、`verificationRecord`、`gateRecord`、`poolSlot`、`deviceLease`、`eventEnvelope`、`diffFileEntry`、`capsulePreview`、`launchRequest`、`promptSubmitRequest`、`gateResolveRequest`。

---

## 1. 传输与帧格式

### 1.1 UDS（本地 Unix Domain Socket）

- 默认路径 `~/.workstation/workstation.sock`（长度受 macOS `sun_path` 104 字节限制，测试中须用 `/tmp/workstationXXXX/workstation.sock` 短路径）。
- 编码：**UTF-8 NDJSON**（每行一个完整 JSON 对象，`\n` 结尾；兼容行尾 `\r\n`；跳过纯空白行）。
- 单行最大长度：**32 MiB**（`ndjson::DEFAULT_MAX_LINE = 32 * 1024 * 1024`），超限即断开该连接，防止恶意客户端发送无换行超长数据撑爆内存。
- 本地 UDS 连接默认 `full = true`（本机完全信任），所有方法免 token 直接可用。

### 1.2 WebSocket / WSS（可选远程接入）

- 只有启动参数 `--wss-bind <addr:port>` 显式指定时才开启 TCP 监听（默认完全关闭，仅监听 UDS）。
- **监听 fail-closed 规则**（`server/` 强制检查，已有回归测试覆盖）：
  - 非 loopback 地址（非 `127.0.0.1:` / `[::1]:` / `localhost:`）：必须提供 `--tls-cert` 与 `--tls-key` **且** `remote_enabled == true`（CLI 传 `--wss-bind` 即视为显式启用远程），否则 `start_server` 直接返回错误拒绝启动。
  - loopback 明文 WS：库调用默认 `wss_plain_loopback` 需显式开启；CLI `workstation-server serve` 只有显式传 `--allow-plain-ws` 才允许 loopback 无 TLS（仅本地联调用途），生产远程必须使用 TLS（rustls + ring，TLS1.2/1.3）。
- HTTP Upgrade 握手超时 10 秒；握手阶段不依赖自定义 Header 携带凭证（兼容标准 WS 客户端），**升级成功后必须先发送 `auth.login` 消息鉴权**：
  - 未完成 `auth.login` 前发送任何其他 RPC（包括 `bridge.*` 方法）一律返回 `UNAUTHENTICATED`（`reasonCode: "login_required"`）。

### 1.3 请求 / 响应 / 推送

请求（客户端 → 服务端）：
```json
{ "id": "req-1", "method": "workstation.overview", "params": { "limit": 50 } }
```
- 兼容字段别名：方法名也接受 `cmd`；参数也接受 `data`（默认 `{}`）。
- `id` 由客户端生成（字符串或数字），响应原样带回；同一连接内多个 RPC 并发处理（每个请求独立 `tokio::spawn`），响应可能乱序返回，客户端须按 `id` 匹配（桌面 NSH `RpcTransport`、Rust `RpcPipe` 均已实现 pending map）。

成功响应：
```json
{ "id": "req-1", "result": { "missions": [] } }
```

错误响应：
```json
{
  "id": "req-1",
  "error": {
    "code": "POLICY_DENIED",
    "domainCode": "POLICY_DENIED",
    "message": "missing required scope 'task:submit'",
    "reasonCode": "scope_missing",
    "retryable": false
  }
}
```
常见 `code` / `reasonCode`：
- `INVALID_INPUT` / `invalid`：参数缺失或格式错误
- `UNAUTHENTICATED`（`login_required` / `bad_credentials`）：未登录或 token/DPoP 校验失败
- `RATE_LIMITED`（`locked`）：同 IP 鉴权失败 8 次触发 60 秒锁定
- `POLICY_DENIED`（`scope_missing` / `local_only` / `step_up_required`）：scope 不足、仅本地 UDS 允许的操作、或远程高危 Gate 缺少 step-up 提权
- `NOT_FOUND`：任务/Gate 不存在
- `CONFLICT`：Gate 已处理或 TOCTOU `actionDigest` / `expectedRevision` 不匹配
- `WORKSPACE_BUSY`：目录池无空闲槽位或租约被占用
- `METHOD_NOT_FOUND`（`method_not_found`）：未知方法

推送（服务端 → 客户端，无 `id` 字段）统一包装为：
```json
{ "type": "push", "channel": "<channel名>", "data": { ... } }
```

---

## 2. 订阅模型与游标语义（防丢、防重、防断档）

系统有两类广播通道（`hub.rs` 进程内 Tokio broadcast）：

1. **持久化事件流（`events` topic）**：每个事件先落 SQLite `events` 表（分配全局递增 `seq` 与任务内递增 `task_seq`），事务提交后再广播。推送 `data` 结构：
   ```json
   {
     "seq": 1042, "taskSeq": 18, "taskId": "task_xxx",
     "type": "task_status_changed", "ts": 1798560000000,
     "payload": { ... }
   }
   ```
   - `seq`：**全局单调递增**（`INTEGER PRIMARY KEY AUTOINCREMENT`），客户端用它做 `afterSeq` 增量游标。
   - `task_seq`：**单任务内单调递增**（仅 `task_id IS NOT NULL` 的事件），用于单任务时间线排序。
2. **易失性实时推送（`push_tx` topic）**：不写入 SQLite、断线不重放，仅做在线实时体验：
   - topic `"overview"`：概览变更提示 `{ "reason": "verifying" | "gate_opened" | "gate_resolved" | "stagnation" | "budget" | ..., "taskId"?: ... }`（客户端收到后触发防抖刷新读模型）。
   - topic `"task_stream:<taskId>"`：流式 token/思考/plan 增量 `{ "kind": "text_delta" | "thought_delta" | "plan", ... }`。**这类高频 token 刻意不落库**，避免把 `events` 表撑成巨型表；持久化成果只写聚合后的 `agent_message` / `turn_completed` / 验收与假设事件。
   - topic `"task:<taskId>"`：任务级杂项通知。

### 2.1 订阅方式

**(A) `bridge.subscribe`（Tern Luau 桥与原生 `workstation-stdio-bridge` 使用，远程连接也可用）**
- 参数：
  - `channel`（必填语义名，推送帧的 `channel` 字段）
  - `subscriptionId`（可选，默认等于 `channel`）
  - `method` / `subscribeMethod`（默认 `"events.subscribe"`）
  - `params` / `subscribeParams`（透传给订阅方法的参数，如 `{ "taskId": "...", "topic": "overview" }`）
  - `afterSeq`（事件游标，也可用 `params.afterSeq`）
  - `snapshotMethod` + `snapshotParams`（可选）：订阅时先拉取一份读模型快照
- 行为顺序：
  1. 若指定 `snapshotMethod`：**使用调用者本人的真实 `ConnAuth`（真实 scopes 与 `full` 标志）** 调用该方法；若鉴权失败（如无权限）则**整个 `bridge.subscribe` 直接报错返回（fail-closed）**，不会推送任何越权快照，也不会建立订阅。
  2. 若 `core_method == "events.subscribe"`：要求 `task:read` scope（`local:read` 向下蕴含 `task:read`），否则返回 `POLICY_DENIED`。随后执行三段式**零断档交接**：
     - 第一段：在注册实时订阅前，循环分页读取 `events_after(afterSeq, 500)`（每批 500 条直到不足 500 条为止，突破 500 条无截断），仅发送满足 `ev.seq > last_seq.fetch_max(ev.seq)` 的事件。
     - 第二段：把 `last_seq` 这个 `Arc<AtomicI64>` 共享给该订阅项并放入连接订阅表，实时 forwarder 立即开始转发新事件（forwarder 发送前也执行同一个原子的 `last_seq.fetch_max(ev.seq)` 去重）。
     - 第三段：再次循环追平一次 SQLite 中在第一、二段间隙提交的新事件，重复项由共享的 `fetch_max` 原子去重。
     - **结果保证**：每条 `seq > afterSeq` 的事件在断线重连从 `afterSeq` 恢复时**不丢、不重**；跨 >500 条批量与实时交接窗口均无空洞。此性质由 `bridge_subscribe_replay_over_500_events_no_gap_no_duplicate_and_live_handoff`（1,250 条历史事件 + 重放期间并发写入 120 条 + 实时追加事件）集成测试验证。
  3. 若 `core_method` 是其他非 `.subscribe` 的 RPC：要求 `local:read` 且仅允许本地 UDS（`auth.full == true`）调用，远程连接与通配符 `topic == "*"` 均返回 `POLICY_DENIED`（`local_only`）。本地连接以**调用者真实 `auth`** 调用 `invoke_method` 成功后，才把 `params.topic`（默认 `channel`）映射为 `kind = "topic"` 的订阅，转发 Hub 上对应 topic 的易失性推送。不允许包装其他 `.subscribe` 方法或 `bridge.*` 方法。
- 权限说明：远程 `full = false` 连接也可使用 `bridge.subscribe`，但其内部每一次快照查询与业务调用都严格受该连接的 scope 约束（此前内部使用合成 `full=true` 身份的越权问题已修复并有专项回归测试）。

**(B) `events.subscribe` / `live.subscribe` / `overview.subscribe`（原生 RPC 订阅）**
- 出于安全收敛，`handle_generic_subscribe` 当前仅允许本地全权连接（`full == true`）直接调用（否则返回 `POLICY_DENIED`）。远程连接请统一使用 `bridge.subscribe`。
- `live.subscribe` / `overview.subscribe` 订阅 `"overview"` topic 并立即推送一次当前 `workstation.overview` 快照。

**(C) `bridge.unsubscribe` / `subscription.unsubscribe` / `unsubscribe`**
- 参数 `subscriptionId`（或 `channel` / `id`），仅操作当前连接自己的订阅表，返回 `{ "ok": true, "unsubscribed": true|false }`。

**(D) `bridge.ping` / `bridge.status`**
- 返回 `{ "ok": true, "connected": true, "subscriptions": <当前连接订阅数> }`，用于 `workstation-stdio-bridge` 与 Luau 插件探活。

### 2.3 `workstation-stdio-bridge` 原生管道

- 二进制 `workstation-stdio-bridge`（Rust 编写，`native/crates/workstation-server/src/bin/workstation-stdio-bridge.rs` + `bridge.rs`）：
  - 参数 `--socket <path>` 或环境变量 `WORKSTATION_SERVER_SOCKET` 指定 UDS 路径。
  - 功能是把 **stdin 收到的 NDJSON 字节原样转发到 UDS**，并把 **UDS 收到的 NDJSON 字节原样写到 stdout**（零 Node、零 JSON 重编码开销、零协议损耗）。
  - 因此 Luau 插件发给 `workstation-stdio-bridge` stdin 的 `bridge.subscribe` / `workstation.launch` / `gate.resolve` 等请求，与直接连 UDS 完全等价；返回的 `{type:"push",channel,data}` 推送原样到达 Luau。
- Luau 插件配置（`clients/tern-plugin`）：
  - 默认读取 `kv.json` 的 `localBridge` 字段：`{ "socketPath": "~/.workstation/workstation.sock", "bridgeBinary": "/Users/<you>/.workstation/bin/workstation-stdio-bridge" }`（或环境变量 `WORKSTATION_STDIO_BRIDGE_BIN`）。
  - 未显式配置 `WORKSTATION_STDIO_BRIDGE_PATH`（旧脚本路径）时，一律 spawn 原生 `workstation-stdio-bridge` 二进制。
- 同时 `workstation-server acp-stdio --socket <sock>` 提供 **ACP v1 stdio 服务端**：把 Tern 原生 ACP 聊天（`workstation-omp`）的 `initialize` / `session/new` / `session/load`（含历史消息回放）/ `session/prompt`（流式 `session/update` 文本增量 + `stopReason`）/ `session/cancel` 桥接到同一个 `workstation-server` 任务闭环。

---

## 3. RPC 方法清单与最小权限 Scope 表

`has_scope` 规则（`hub.rs`）：
- `full == true`（本地 UDS）：全部放行。
- `local:all` 或 `*`：放行所有 scope 检查（`gate:resolve:elevated` 检查在非 `full` 连接上传入 `has_scope(scopes, false, ...)`，因此仍需显式 `gate:resolve:elevated` scope）。
- 便捷映射（严格向下蕴含，窄只读 scope 绝不向上映射为 `local:read` 或跨领域互含）：
  - `local:read` 向下蕴含领域只读 scope：`task:read`、`gate:read`、`evidence:read`、`repo:read`、`gitlab:read`、`settings:read`。
  - 窄领域只读 scope（如 `gate:read`、`task:read`、`evidence:read`）仅访问自身领域的只读 RPC，无法访问 `local:read` 或其他领域的只读 RPC。
  - `local:control` 需显式 `local:control`。
  - `task:submit` 可由 `task:submit` 或 `local:control` 满足。
  - `gate:resolve` 可由 `gate:resolve`、`gate:resolve:elevated`（提权 scope 蕴含普通门禁审批能力）或 `local:control` 满足。

> **远程授权提醒**：`task:submit` 与 `local:control` 本质上允许在本机工作区运行 agent 与验收 shell 命令，属于**高权限能力**，只应发给受信操作者。只读看板/手机查看场景按需签发最小领域集合（如 `["task:read", "gate:read", "evidence:read"]`，可读任务/门禁/证据截图，不能读取仓库源码、GitLab、服务端配置，也不能发起任务或批准 Gate）。

| 方法名 | 功能说明 | 所需 scope | 额外约束 |
|---|---|---|---|
| `system.health` / `server.info` | 引擎标识（`engine: "rust-workstation-server"`）、版本、PID、运行时长、连接数、DB 统计 | `local:read` | — |
| `system.schemas` | 导出 15 个核心类型的 JSON Schema | 无（公开只读元数据） | — |
| `workstation.launch` | 发起任务（`goal` 必填；默认 `mode=autonomy`、`autonomyProfile=A2`、`isolationMode=auto`、`driverKind=omp-rpc`；支持 `idempotencyKey` 幂等、`autoStart` 默认 true） | `task:submit` | `mode` 取值 `autonomy` / `workflow` / `session`；空 `verifyCommands` 且非 session 时自动探测 Cargo/Swift/Go/npm 等验收命令，并自动把 `.sh` 验收脚本加入 `protectedPaths` |
| `workstation.overview` | 任务概览 + 注意力收件箱汇总（`missions`、`attention` 等） | `task:read` | `limit` 默认 100 |
| `workstation.mission` | 单任务完整详情读模型（`task`、`openGates`、`hypotheses`、`workUnits`、`verifications`、`runs`、`plan`、`steerQueue` 等） | `task:read` | 参数 `taskId` |
| `workstation.resources` | 目录池槽位、设备租约、资源概览 | `local:read` | 设备信息带 15s 缓存 |
| `task.list` | 任务列表（键集分页，返回 `{ tasks, gates, nextCursor, seq, version }`） | `task:read` | 参数 `status`（默认全部）、`limit`（默认 50，服务端 clamp 1..200）、游标 `cursorUpdatedAt`（毫秒整数）+ `cursorId`（字符串）；按 `updated_at DESC, id DESC`，把响应中的 `nextCursor.cursorUpdatedAt` / `nextCursor.cursorId` 作为下一页请求参数传入即可 |
| `thread.list` | 会话线程列表（按 `thread_id` 聚合任务） | `task:read` | — |
| `task.get` | 单任务详情（等价 `workstation.mission` 聚合视图） | `task:read` | 参数 `taskId` 或 `id` |
| `task.cancel` / `task.pause` / `turn.interrupt` | 取消任务 / 暂停 / 中断当前回合 | `task:submit` | 置取消/中断标志并通知运行中的 driver |
| `prompt.submit` | 向任务提交用户输入/插话 | `task:submit` | 参数 `text`（必填非空）、`taskId` 或 `threadId`、`mode`（`auto` / `steer` / `interrupt`） |
| `gate.list` | 门禁列表（可按 `status` / `taskId` 过滤） | `gate:read` | 返回 `{ gates: [...] }` |
| `gate.resolve` | 处理门禁（批准/拒绝等） | `gate:resolve` | **远程连接（非 `full`）若 Gate 的 `riskClass` 为 `high` 或 `critical`，还必须持有 `gate:resolve:elevated`**，否则返回 `reasonCode: step_up_required`；支持 `actionDigest` + `expectedRevision` 做 TOCTOU 防并发双批校验；`input`/`editor` 弹窗的文本内容放在 `note`（也接受别名 `inputText`/`value`/`text`）传入 |
| `context.preview` | 预览跨 Harness 交接胶囊（含已证伪假设段、估算 token 数、省略条数） | `task:read` | 参数 `taskId`/`threadId` + `targetDriverKind` |
| `context.events` / `events.history` | 查询任务上下文事件 | `task:read` | 支持 `threadId` / `taskId` 过滤与 `type` 字段；`tail: true` 且带 `taskId` 时按 `seq DESC LIMIT limit` 取最近事件后正序返回（供任务会话时间线） |
| `thread.switchDriver` | 切换任务 Harness（生成胶囊并切换驱动续跑） | `local:control` | 参数 `taskId`、`targetDriverKind`、`driverCommand` 可选 |
| `pool.list` | 目录池槽位列表（返回 `{ slots: [...] }`） | `local:read` | — |
| `pool.import` | 导入本地目录池槽位（如 `FutuClient1..N` 路径） | `local:control` | 参数 `paths: string[]`、`labels?: string[]`、`resetCommand?` |
| `pool.release` | 释放目录池槽位 | `local:control` | 仅当前持有者任务或管理员可释放 |
| `device.list` | 模拟器/设备租约列表 | `local:read` | — |
| `device.acquire` / `device.release` | 占用 / 释放设备租约（防并发抢同一模拟器） | `local:control` | 带 TTL |
| `repo.diff` / `repo.tree` / `repo.file` | 获取工作区 Diff、目录树、源码文件内容 | `repo:read` | 参数 `taskId` 或 `cwd`（远程受注册工作区隔离约束） |
| `mobile.devices` / `mobile.runs` / `mobile.artifact` | 移动验证设备列表、历史记录与 PNG 截图证据 | `evidence:read` | `mobile.artifact` 严格限制在服务端 artifacts 目录内 |
| `settings.get` / `settings.set` | 读写白名单配置键 | `settings:read` / `local:control` | `gitlab.baseUrl` 仅允许通过 `settings.get` 读取，禁止通过 `settings.set` 写入（仅限本地 UDS `gitlab.setConfig`） |
| `gitlab.listProjects` / `gitlab.listMrs` / `gitlab.getMr` / `gitlab.getMrDiff` / `gitlab.getConfig` / `gitlab.testConnection` / `mr.list` | GitLab 项目、MR 列表、详情、Diff、只读配置与连通性测试 | `gitlab:read` | `gitlab.baseUrl` 严格校验 `https://`（仅允许本机回环 HTTP 测试），禁止跨源重定向透传 `PRIVATE-TOKEN` |
| `gitlab.createDraftMr` | 创建 GitLab **Draft** MR（标题自动加 `Draft:` 前缀） | `local:control` | **故意不提供任何自动合并 MR 的 RPC** |
| `policy.analyzeCommand` / `tools.exec` | **纯策略评估**（调用进程内 `cmd-guard` + 风险规则，返回 `allowedWithoutGate`、`riskClass`、`reason`、`actionDigest`） | `local:read` | **不执行任何 shell 命令**（`tools.exec` 是策略评估的历史别名） |
| `verify.run` | 对指定任务立即执行一次独立验收（跑该任务的 `verifyCommands` 并做保护路径快照校验） | `task:submit` | 参数 `taskId`；单命令超时 10 分钟 |
| `driver.list` | 可用驱动列表（`omp-rpc` 含二进制解析结果与是否可用、`acp-v1`） | `local:read` | — |
| `doctor` | 自检项（SQLite WAL、git 可用性、omp 二进制路径、UDS socket 路径） | `local:read` | — |
| `auth.createToken` / `auth.createInvite` | 签发绑定 scopes/TTL/可选 JWK 指纹的访问令牌 | **仅本地 `full` 连接** | 远程一律返回 `POLICY_DENIED`（`reasonCode: local_only`），杜绝远程自铸 token |
| `auth.stepUp` | 高危操作提权：本地 UDS 直接签发 5 分钟 `gate:resolve:elevated` token；远程校验 RFC 6238 `totpCode`（需 Server 配置 `--totp-secret-hex`）后签发 5 分钟提权 token | 已登录连接或本地 | token 绑定可选 `jwk` 指纹与 principal |

---

## 4. 关键请求示例

### 4.1 发起一个默认自修复任务

```json
{
  "id": "l1",
  "method": "workstation.launch",
  "params": {
    "goal": "修复登录超时问题，补充单元测试并通过验证",
    "cwd": "/Users/tbd/Git/project-a",
    "mode": "autonomy",
    "autonomyProfile": "A2",
    "isolationMode": "auto",
    "verifyCommands": ["cargo test -p auth"],
    "protectedPaths": ["tests/"],
    "maxAttempts": 4,
    "idempotencyKey": "req-20261230-001"
  }
}
```
返回：
```json
{
  "id": "l1",
  "result": {
    "taskId": "task_...",
    "mode": "autonomy",
    "status": "running",
    "reused": false,
    "started": true,
    "threadId": null,
    "verifyCommands": ["cargo test -p auth"]
  }
}
```
- 相同 `idempotencyKey` 重复提交返回原任务且 `reused: true`，不重复起 agent。

### 4.2 带 TOCTOU 校验批准 Gate

```json
{
  "id": "g1",
  "method": "gate.resolve",
  "params": {
    "gateId": "gate_...",
    "choice": "allow_once",
    "actionDigest": "sha256:...",
    "expectedRevision": 0
  }
}
```
`task.list` / `workstation.mission` / `gate.list` 返回的每个 Gate 都带 `actionDigest` 与 `revision`，UI 批准时原样回传可防止两个客户端同时操作或操作内容已被更新导致误批。

---

## 5. 契约演进纪律

1. 新增或修改 `types.rs` 中的请求/响应结构体时，同步运行 `workstation-server schema > contracts/workstation-server-schemas.json` 并提交（`scripts/verify.sh` 会校验 Schema 完整性）。
2. Go 客户端模型在 `apps/desktop/internal/model/types.go` 中保持 `camelCase` JSON tag 与 Rust `types.rs` 对齐。
3. Luau 插件只消费 JSON 动态表，通过 7 个 `tests/*_spec.luau` 单测与 `smoke` 校验桥协议字段形状。
4. 任何新增的远程可访问 RPC 必须显式调用 `need_scope(auth, ...)`；任何内部回调 `invoke_method`（如桥接快照/订阅）必须传入**调用者的 `ConnAuth`**，严禁合成 `full: true` 身份代行。

- **Gate `status` 补充值**：除 `open` / `resolved` 外，当 omp 主动发来 `method: "cancel"`（对话框自身超时或被 abort）或本地 Gate 等待超时时，Gate 行会被更新为 `status: "cancelled"`，对应连接/回合收到唤醒但不再向已失效的 agent 对话框发送回包。


### 第三轮新增方法清单（移动流水线、DAG 工作流、代码浏览与 GitLab 配置）

| 方法 | scope | 关键参数 / 返回 | 说明 |
|---|---|---|---|
| `mobile.devices` | `local:read` | `platform?` (`ios`/`android`) → `{devices:[{id,udid,serial,avdName,name,platform,runtime,state,leaseKey,leaseState,holderTaskId}]}` | 合并实时设备状态与 SQLite 设备租约状态 |
| `mobile.verify` | `task:submit` | `taskId` 或 `spec`（`MobileVerifySpec`）+ `cwd?` + `background?`（默认 true） | `background:false` 同步返回完整 `MobileRunResult`；`true` 后台执行并实时发事件 |
| `mobile.runs` | `local:read` | `taskId?`, `limit?`（默认 20，clamp 1..100）→ `{runs:[...]}` | 按时间倒序 |
| `mobile.artifact` | `local:read` | `path` → `{path, bytes, base64}` | 仅限 `artifacts/` 目录内 `.png`（≤12MB），防路径逃逸 |
| `mobile.boot` | `local:control` | `deviceKey`（`ios:<udid>`）→ `{ok}` | 无头启动（baguette boot + bootstatus，不开 Simulator.app） |
| `mobile.shutdown` | `local:control` | `deviceKey`（`ios:<udid>` 或 `android:<serial>`）→ `{ok}` | 关闭对应模拟器/模拟器进程 |
| `workflow.nodes` | `local:read` | `taskId` → `{nodes:[{nodeId,title,kind,kindLabel,status,childTaskId,attempt,summary}], spec}` | 父工作流 DAG 节点状态查询 |
| `repo.tree` | `local:read` | `cwd`, `subdir?`, `limit?`（≤500）→ `{cwd, subdir, parent, entries:[{name,path,isDir,size}]}` | `path` 为相对工程根的路径；过滤 `.git`/`node_modules`/`target` 等；拒绝 `..` |
| `repo.file` | `local:read` | `cwd`, `path` → `{path, content, truncated, totalBytes, lines}` | 复用 `read_workspace_file` 工作区与敏感目录沙箱，超过 512KB 截断并标 `truncated:true` |
| `gitlab.getConfig` | `local:read` | → `{baseUrl, hasToken, tokenSource}` | 永不回传 Token 字符串 |
| `gitlab.setConfig` | `local:control`（仅限 `full` 本地 UDS） | `{baseUrl?, token?}` | Token 写入 `home/secrets/gitlab-token`（0600，目录 0700）；`baseUrl` 限 `https://` 或本机回环 |
| `gitlab.testConnection` | `local:read` | → `{ok, baseUrl, hasToken, tokenSource}` | 请求 GitLab API 测试地址与 Token |
| `gitlab.listProjects` | `local:read` | `search?` → `{projects:[{id,name,pathWithNamespace,webUrl}]}` | 搜当前用户 membership 项目 |
| `gitlab.getMr` | `local:read` | `projectId`, `iid` → MR 详情字段 | 包含 `sourceBranch`/`targetBranch`/`webUrl`/`author`/`description` |
| `settings.get` | `local:read` | `key`（白名单：`gitlab.baseUrl`/`gitlab.projectId`/`ui.defaultTab`/`workflow.maxParallel`）→ `{key,value}` | 非白名单键拒绝 |
| `settings.set` | `local:control` | `key`（同上白名单）+ `value` → `{ok:true}` | 防止借通用 KV 读写安全敏感 meta |

`workstation.launch` 新增可选参数：
- `mobile`（`MobileVerifySpec`）：持久化到 `task_specs.mobile_spec_json`，该任务每轮 shell 独立验收通过后自动追加执行移动流水线验证；失败并入自修复证据闭环。
- `workflowSpec`（`WorkflowSpec`，配合 `mode: "workflow"`）：自定义多节点 DAG；缺省自动生成「理解实现子任务 → 移动验证节点（若提供 `mobile`）或独立命令节点」内置 DAG，发起前做严格 DAG 合法性校验。
