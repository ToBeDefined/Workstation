# 远程安全模型（已实现与边界）与本机 macOS 安装运行手册

> **生效日期**：2026-12-30  
> **原则**：「远程控制能力，安全是第一要素」。宁可拒绝启动、拒绝连接、拒绝执行，也绝不为了「方便调试」降级鉴权、放开明文非回环监听或隐式放行高危操作。

---

## 1. 威胁模型与分层防线

Workstation 的远程能力指：**非本机进程通过 TCP WebSocket（WS/WSS）连接到 `workstation-server`**，执行查看任务、发起任务、审批 Gate 等操作。需要抵御：

1. 网络嗅探与中间人篡改（明文传输泄露 token / 代码 / 命令）。
2. 凭证泄露后的重放与跨设备盗用（抓到 token 后在别的机器用）。
3. 越权（BOLA/scope 绕过）：只读看板 token 发起写操作、远程自铸管理员 token、借内部桥接转发绕过 scope。
4. 暴力破解与撞库：高频猜测 token / TOTP 验证码。
5. 远程审批高危命令：攻击者拿到普通审批权限后批准 `rm -rf` / `git push --force`。
6. Agent 子进程逃逸滥用宿主能力：通过 ACP `fs/*` 宿主接口读取 `~/.ssh` 或 server 私钥、写工作区外文件或篡改验收测试。
7. 大报文/慢连接耗尽 Server 内存或文件描述符。

---

## 2. 当前代码已实现并测试的防线

### 2.1 网络暴露最小化与 Fail-Closed 启动（`server/`、`main.rs`）

- **默认零 TCP 端口**：不带 `--wss-bind` 启动时，`workstation-server` 只监听 Unix Domain Socket，本机网络外部无法建立任何 TCP 连接。
- **本地 socket 权限收紧**：启动时强制 `home` 目录权限为 `0700`、UDS socket 文件权限为 `0600`（仅本机同用户可连接）。
- **非 loopback 监听三重硬条件**（任一不满足立即报错拒绝启动，集成测试覆盖）：
  1. 必须同时配置 `--tls-cert`（PEM 证书链）与 `--tls-key`（PEM 私钥），由 `rustls`（`ring` 加密提供器）终止 TLS（TLS 1.2/1.3）。
  2. 必须 `remote_enabled = true`（CLI 中显式传 `--wss-bind` 即视为启用远程；库调用默认 `false` 必须显式开启）。
  3. 拒绝非 loopback 明文 WS（`ws://0.0.0.0:...` 无证书必失败）。loopback 明文也受 `wss_plain_loopback` 开关约束（CLI 需显式 `--allow-plain-ws`，默认拒绝）。

### 2.2 令牌存储、绑定与最小权限 Scope（`auth.rs`、`hub.rs`、`server/`）

- **Token 不明文落库**：`auth_tokens` 表只存 `SHA-256(token)` 哈希、scope 列表、`principal_id`、过期时间 `expires_at`、撤销位 `revoked`、绑定的 JWK 公钥指纹 `jwk_thumbprint`。数据库文件泄露不会直接泄露可用 token。
- **签发入口锁死在本地**：`auth.createToken` / `auth.createInvite` 强制检查 `auth.full`（仅本地 UDS 连接可调用）。远程连接即使拿着有效 token 也**永远无法自铸新 token 或扩大自己的 scope**（返回 `POLICY_DENIED`, `reasonCode: local_only`）。回归测试已验证通过 `bridge.subscribe` 间接调用 `auth.createToken` 同样被拒。
- **JWT / 签名密钥保护**：Server 的 Ed25519 签名密钥种子（32 字节，系统 `OsRng` 生成）存于 `home` 下私钥文件，权限 `0600`，目录 `0700`。
- **Scope 严格最小化**（完整表见 [`./protocol-and-rpc-contract.md`](./protocol-and-rpc-contract.md)）：
  - `task:read` / `gate:read` / `evidence:read` → 只读。
  - `task:submit` → 发起任务、插话、中断、运行验收（高权限）。
  - `gate:resolve` → 批准低/中风险 Gate。
  - `local:control` → 切驱动、目录池/设备租约管理、建 Draft MR、上下文预览等控制面。
  - 所有非公开 RPC 方法入口第一行即调用 `need_scope(auth, ...)`。

### 2.3 远程连接强制首消息鉴权与桥接调用隔离

- WS HTTP Upgrade 完成后连接处于 `pending-auth`（`authed_ok = false`）状态，**除 `auth.login` / `auth.dpopLogin` 外的任何消息**（包括 `bridge.ping`、`bridge.subscribe`）一律回 `UNAUTHENTICATED` 并忽略。
- `bridge.subscribe` / 快照 `snapshotMethod` 内部转发一律传入调用者的真实 `ConnAuth`（真实 scopes 与 `full`），杜绝借内部桥通道提权。本轮已修复旧实现中内部合成 `full=true` 身份的越权漏洞，并新增回归测试覆盖 6 种桥接滥用向量（`workstation.launch`、`pool.import`、`auth.createToken`、越权 `snapshotMethod`、包装 `live.subscribe`、`thread.switchDriver`）。
- 通用原生 `.subscribe` 直连接口（`events.subscribe` 等不经桥接的）当前仅允许本地 `full` 连接直接调用；远程统一走受 scope 约束的 `bridge.subscribe`。
- 订阅事件要求 `local:read` 读权限；每连接独立订阅表，`unsubscribe` 只能清理自己的订阅项，无法影响其他连接。

### 2.4 DPoP  sender-constrained 绑定（防凭证窃取后跨机重放）

- 支持 `auth.login` 携带 `token` + `dpop`（`typ: "dpop+jwt"`，`alg: "EdDSA"` 的紧凑 JWT）+ `htu`。
- 若 token 创建时绑定了 `jwk`（`auth.createToken` 传 `jwk` 参数，记录其 RFC 7638 JWK Thumbprint）：
  - 登录时必须携带 DPoP proof，否则直接拒绝。
  - 验证 DPoP JWT 的 Ed25519 签名，并验证 proof 中 `jwk` 的 thumbprint **等于 token 绑定的 thumbprint**——攻击者即使偷到 token 字符串，没有持有对应私钥的设备也无法登录。
- `dpop_verify` 强制校验项（`auth.rs`）：
  - 三段式格式、Header `alg == "EdDSA"` 且 `typ == "dpop+jwt"`。
  - `htu` 一致性：对比 JWT payload 中的 `htu` 与请求参数 `htu`（`auth.login` 参数，默认 `"/workstation"`）经 `normalize_htu` 规范化后的值（完整 URL 会归一协议并抽取路径部分为 `http://localhost<path>`，相对路径如 `"/workstation"` 原样保留），以及 `htm` 匹配 `"WS"`。**注意当前比对的是客户端两处传值的一致性而非服务端独立配置的外部 URL 常量**，因此客户端只需保证 proof payload 的 `htu` 与 `params.htu` 传同一个字符串（推荐固定用 `"/workstation"`），安全性核心由 token 绑定的公钥指纹（jkt）+ Ed25519 签名 + `jti` 防重放 + `iat` 窗口提供。
  - **`iat` 时间窗口**：`now - iat` 绝对值不得超过 **120 秒**（允许合理客户端时钟漂移，拒绝过期旧 proof）。
  - **`jti` 防重放**：`jti` 插入 SQLite `dpop_jti` 表（`INSERT OR IGNORE` 原子判重），**同一个 `jti` 第二次出现立即拒绝**（跨连接、跨进程重启都有效，因为落盘在 SQLite）。`dpop_jti` 每 30 秒清理 10 分钟前的旧记录（窗口 10 分钟远大于 120 秒容差，表大小有界）。

### 2.5 防暴力破解与 IP 速率锁定

- 以客户端来源 IP 为键维护失败计数：累计 **8 次**鉴权失败（token 无效、DPoP 签名错、`htu` 不符、`jti` 重放）即锁定该 IP **60 秒**；锁定期间 `auth.login` 直接返回 `RATE_LIMITED`（`reasonCode: "locked"`），不执行密码学验签（同时节省 CPU 防 DoS）。本轮修复了限流 key 中 `ws:` 前缀不一致的问题，使 TCP 接入前检查与登录期检查共用同一规范化 IP 键。
- 鉴权成功后清除该 IP 失败计数。

### 2.6 高危操作 Step-Up（二次提权）与「零自动合并」

- **远程高危 Gate 双重门槛**：调用 `gate.resolve` 时，若连接是远程（`!auth.full`）且目标 Gate 的 `riskClass` 为 `high` 或 `critical`，除了 `gate:resolve` scope 外，还必须持有短期提权 scope **`gate:resolve:elevated`**。否则返回 `POLICY_DENIED`（`reasonCode: "step_up_required"`），拒绝审批。
- **提权令牌获取（`auth.stepUp`）**：
  - 本地 UDS：可直接签发。
  - 远程：必须提供正确的 **RFC 6238 TOTP 验证码**（`totpCode`），由 Server 启动参数 `--totp-secret-hex` 配置的共享密钥（hex 编码字节）校验（30 秒步长、6 位数字、HMAC-SHA1，允许前/当前/后一个时间步即 ±30 秒时钟窗口，见 `verify_totp`）。
  - 成功后签发 **TTL 仅 5 分钟**的提权 token（同时含 `gate:resolve` 与 `gate:resolve:elevated` 两个 scope），可绑定调用者 `jwk`。用该 token 重新执行 `auth.login`（同一连接或新连接均可，`auth.login` 成功后会更新该连接的 scopes）即可在 5 分钟内审批 high/critical Gate；5 分钟过期后自动失效，缩小泄露窗口。集成测试已用该 token 真实登录并成功 resolve 了 `high` 风险 Gate。
- **远程 token 写权限收紧**：远程 WS 登录成功后强制 `full = false`（无论 token scopes 如何配置，都不会在远程连接上变成 UDS 式的 `full=true` 超级连接）。

### 2.7 Agent 子进程宿主接口安全（ACP `fs/*` 与 Shell 策略）

防「远程下发任务 → Agent 通过宿主接口读取私钥或改测试」：

- **`fs/read_text_file` 工作区沙箱**（`drivers.rs::read_workspace_file`）：
  - 规范化真实路径（`canonicalize` 解析所有符号链接），必须位于任务 `effective_cwd` 规范路径之内——**拦截 `../` 逃逸、绝对路径越界、以及工作区内部指向外部的符号链接**。
  - 明确禁止任何路径分量包含 `.ssh`、`.gnupg`、`.aws`、`.kube`、`.docker`（即便在工作区内也不给读）。
  - 仅允许常规文件且大小 **≤ 8 MiB**，防止读取巨型文件撑爆宿主内存。
  - 拒绝时返回标准 **JSON-RPC `error`（code `-32001`）**，Agent 无法把拒绝误当成空内容继续执行。
- **`fs/write_text_file` 双层防护**（`drivers.rs::resolve_write_path_in_workspace` + `supervisor.rs`）：
  - 路径解析以任务 `effective_cwd` 为基准（相对路径也按任务目录解析，不受 Server 进程 cwd 干扰）；解析后必须在工作区根目录内，禁止敏感凭据目录，规避符号链接目录逃逸。
  - 工作区内且非 `protectedPaths` 的普通文件：直接写入成功返回 `{}`；写失败返回 JSON-RPC `error`（`-32003`）。
  - 工作区外文件或 `protectedPaths` 受保护文件：**必须开 `high` 风险 Gate 等待人工批准**；批准后写指定绝对路径，拒绝/超时均回 JSON-RPC `error`（`-32001` 拒绝 / `-32004` 超时），**绝不返回伪装成成功的 `result`**（此问题已在本轮修复并测试）。
  - 独立验收执行前还会再对 `protectedPaths` 做逐字节快照比对与还原（纵深防御双保险）。

---

## 3. 如实声明的当前边界与未实现项（重要）

以下能力在历史设计文档（如 C1–C12 蓝图）中讨论过，但**当前纯 Rust `workstation-server` 尚未实现或刻意不做**，部署远程暴露时必须知晓并据此组网：

1. **Passkey / WebAuthn 硬件断言尚未接入**：当前远程 `step-up` 使用 **RFC 6238 TOTP**（App 验证码）与本地 UDS 确认，尚未集成 WebAuthn CTAP2 硬件密钥/ Touch ID 断言验证。如果需要抗钓鱼更强的硬件绑定，下一阶段可将 WebAuthn 断言验证加在 `auth.stepUp` 中。
2. **未实现 OAuth2 授权服务器与 Account 级多租户 BOLA 行级隔离**：当前 `auth_tokens` 的 scope 是能力级（`task:read`、`task:submit` 等），**没有按 principal 隔离「只能看自己的任务」这一行级 ACL**——持有 `task:read` 的远程 token 可以看到 Server 上所有任务的元数据与事件。**因此远程 token 只应发给互信的个人设备/协作者，不要作为多租户 SaaS 公开分发。** 如需团队多租户隔离，需要在 `tasks` / `events` 查询上加 `principal_id` 过滤层。
3. **无公网中继 / 打洞 / 内网穿透自带服务**：`workstation-server` 只负责直接监听 TLS WSS 端口。**不要直接把裸端口暴露到公网**：建议在受控内网、Tailscale/WireGuard 加密专网内使用，或前置一层已验证的反向代理（Nginx/Caddy/Envoy，负责公网 TLS 证书与限流，再转发到本机 `--wss-bind 127.0.0.1:<port>`）。使用前置反代时，将 Server 以 loopback 明文模式启动需显式 `--allow-plain-ws`（或给 Server 直接配证书走 TLS）。
4. **`iat` 时钟同步依赖**：DPoP `iat` 允许 ±120s 漂移，远程客户端设备应保持 NTP 自动校时，否则时间偏差超 2 分钟会登录失败。
5. **DPoP HTTP 方法与 URI 绑定说明**：WS 长连接鉴权在首条 `auth.login` 消息中完成（非 HTTP Authorization Header 每个请求独立验签），因此 `htm` 校验固定为 `"WS"`，`htu` 默认对 `/workstation` 路径规范化校验（客户端登录时传 `htu: "/workstation"`，与 Server 期望一致）。连接建立后的每条 RPC 依靠 WS 会话本身与已登录 `scopes` 鉴权；若底层使用反向代理 terminating TLS 后又转发明文 WS，反代与 Server 之间的 loopback 跳段应限制在本机。
6. **远程订阅与重连**：远程 `full = false` 连接目前用 `bridge.subscribe` 获取事件与快照；易失性流式 token topic（`task_stream:*`）主要面向本地 `full` 连接实时展示（远程断线后依靠 SQLite 持久化事件游标 `afterSeq` 补齐结果）。`sweep_storage` 清理旧事件后，持有极老 `afterSeq` 的离线客户端应重新拉快照（调用 `workstation.mission` / `task.list`）再追增量。
7. **故意不提供的能力**：无自动合并 MR 接口、无远程 token 自签发、无绕过策略层的 `eval` 任意命令直执行接口（`tools.exec` 只是策略风险分析别名，不执行命令）。

---

## 4. 本机 macOS 安装与运行手册（由用户自行执行）

> **状态更新（2026-12-30）**：用户在随后指令中明确要求「哪个方式更好？你自行决定，然后进行测试和验证能力」，已据此正式执行方式 A 安装并在真机完成非弹窗验证（launchd 常驻、`--self-test`、Tern 插件 `ready`、`workstation-omp` ACP 链路、`SIGKILL` 崩溃自愈）。脚本仍保留给用户复用/重装，日常不需要重复运行。全程没有主动弹出 GUI 窗口或操作用户屏幕。  
> 安装脚本与手动运行都**零付费模型调用验证逻辑除外**——真实任务一旦用真实 `omp` 跑起来，会消耗你自己 `omp` 账号的模型额度。

### 方式 A（推荐长期使用）：一键安装为常驻后台 + 原生 App + Tern 联动

在仓库根目录执行：

```bash
bash scripts/install-local.sh
```

这个脚本会做什么（全部明确可见，脚本内含 `set -euo pipefail`）：

1. **构建 release 版 Rust 二进制**并安装到 `~/.workstation/bin/`（目录 `chmod 700`）：
   - `workstation-server`（常驻内核与 Server）
   - `workstation`（Rust CLI）
   - `workstation-stdio-bridge`（Tern Luau 插件用的原生 UDS 管道）
2. **构建纯原生 NSH（Native Shell 纯 Rust）桌面 App**并复制到 `~/Applications/Workstation.app`（单 Rust 原生可执行文件，零 WebView/零 QuickJS，做 ad-hoc codesign；内含 `Info.plist` 声明 `workstation://` URL Scheme）。
3. **配置 Tern 插件连接（先自动备份/保留原配置）**：
   - 写入 `~/Library/Application Support/Tern/plugin-data/workstation/kv.json` 的 `localBridge` 字段（原有 JSON 字段保留）：指向 `~/.workstation/workstation.sock` 和 `~/.workstation/bin/workstation-stdio-bridge`（文件权限 `0600`）。
4. **配置 Tern 原生 ACP 聊天 agent（先备份 `settings.json` 到 `~/.workstation/backups/`）**：
   - 对照 Tern 源码 `app/tern/src/settings/agents.rs` 的真实格式，在 `~/Library/Application Support/Tern/settings.json` 的 `agents.custom` 数组中写入或更新：
     ```json
     {
       "id": "workstation-omp",
       "name": "Workstation (Rust Server native bridge)",
       "command": "/Users/<you>/.workstation/bin/workstation-server",
       "args": ["acp-stdio", "--socket", "/Users/<you>/.workstation/workstation.sock"]
     }
     ```
     （`id` 为小写字母+连字符、非内置保留名，符合 Tern `CustomAgent` 校验；`env` 有 `serde(default)` 可省略。）
   - 尝试执行 `tern plugin reload workstation` 热重载插件（若 Tern 未运行则忽略）。
5. **注册 launchd 后台常驻**：
   - 写入 `~/Library/LaunchAgents/dev.workstation.server.plist`（`RunAtLoad=true`、`KeepAlive=true`、标准错误日志输出到 `~/.workstation/server.log`）。
   - 立即通过 `launchctl bootstrap gui/$(id -u)` 启动，并等待 `~/.workstation/workstation.sock` 出现。

安装完成后：

- **打开原生桌面 App**：在 Finder 打开 `~/Applications/Workstation.app`，或 Spotlight 搜索 `Workstation`。它会自动连接默认 `~/.workstation/workstation.sock`（也可用环境变量 `WORKSTATION_CORE_SOCKET` 指定其他 socket）。
- **在 Tern 中使用**：
  - 打开 Workstation 插件面板（Mission Control），查看发起台、任务详情、Gate 审批（与桌面 App 看到的是同一个 Server 的实时数据）。
  - 使用 Tern 原生 ACP 聊天体验：在终端运行 `/Applications/Tern.app/Contents/MacOS/tern acp workstation-omp`（或 `command -v tern` 对应路径），或者在 Tern 的 agent 选择器中选 `Workstation (Rust Server native bridge)`。
- **CLI 检查**：
  ```bash
  ~/.workstation/bin/workstation --socket ~/.workstation/workstation.sock doctor
  ~/.workstation/bin/workstation --socket ~/.workstation/workstation.sock overview
  ```
- **卸载/停止后台**（如需）：
  ```bash
  launchctl bootout "gui/$(id -u)/dev.workstation.server"
  rm -f ~/Library/LaunchAgents/dev.workstation.server.plist
  ```

### 方式 B：不安装、临时体验（不改任何系统/Tern 配置）

1. 构建并启动临时 `workstation-server`（数据放在自定义临时目录，不碰 `~/.workstation`）：
   ```bash
   cargo build --manifest-path native/Cargo.toml -p workstation-server --bins
   mkdir -p /tmp/workstation-demo-home
   ./native/target/debug/workstation-server serve --home /tmp/workstation-demo-home --socket /tmp/workstation-demo-home/workstation.sock
   ```
   看到 stderr 输出 `WORKSTATION_SERVER_READY {...}` 即启动成功（保持该终端开着）。
2. 另开一个终端构建并启动原生 App 指向这个临时 socket：
   ```bash
   bash apps/desktop/scripts/build-app.sh
   open -na ./dist/desktop/Workstation.app --args --server-socket /tmp/workstation-demo-home/workstation.sock
   ```
   或者直接用编译好的原生可执行文件（不传 `--self-test` 即为正常打开窗口）：
   ```bash
   ./dist/desktop/Workstation.app/Contents/MacOS/Workstation --server-socket /tmp/workstation-demo-home/workstation.sock
   ```
3. 不用安装 `workstation-omp` 也可以在命令行用 `workstation` 发起任务验证：
   ```bash
   ./native/target/debug/workstation --socket /tmp/workstation-demo-home/workstation.sock launch --goal "写一个 hello.py 并验证输出" --cwd /tmp/workstation-demo-home
   ```

### 方式 C：开启受控远程访问（局域网/专网，谨慎开启）

1. 准备 TLS 证书与私钥（例如内部 CA 签发的服务证书 `server.pem` / `server-key.pem`），准备一个 TOTP 密钥（Base32 编码后转成 hex 字节字符串，例如 20 字节随机数的 hex）配置到认证器 App。
2. 在本机铸一个**最小权限**的远程 token（只读看板只需 `task:read`，不需要给 `task:submit`）：
   ```bash
   # 通过本地 UDS 调用 auth.createToken（例如用 workstation CLI 或一次性 rpc_pipe 客户端）
   ```
3. 启动带 TLS 的远程监听：
   ```bash
   ~/.workstation/bin/workstation-server serve \
     --home ~/.workstation \
     --socket ~/.workstation/workstation.sock \
     --wss-bind 0.0.0.0:9443 \
     --tls-cert /path/to/server.pem \
     --tls-key /path/to/server-key.pem \
     --totp-secret-hex <32~40位十六进制密钥>
   ```
   未提供 `--tls-cert`/`--tls-key` 时非 `127.0.0.1` 监听会直接拒绝启动。
4. 远程客户端连接 `wss://<主机地址>:9443/` 后首条发送：
   ```json
   {"id":"login","method":"auth.login","params":{"token":"<明文token>","dpop":"<Ed25519 DPoP JWT>","htu":"/workstation"}}
   ```
   之后按 scope 调用 RPC；批准 `high`/`critical` 门禁前先调 `auth.stepUp` 提交认证器上的 6 位 TOTP 码换取 5 分钟提权 token，然后**用提权 token 再发一次 `auth.login`（同一连接或新连接均可）**更新 scopes 后即可审批（含 DPoP proof 时请每次生成新的 `jti` 与当前 `iat`）。

---

## 5. 性能与稳定性要点补充

- **进程退出与孤儿清理**：Server 收到关闭信号时触发 `AppState::shutdown()`：广播关闭、置所有任务 `cancel_requested`、关闭所有活动 driver（`close` 发送 abort/session/cancel 并向进程组发 `SIGTERM`）、checkpoint WAL 后关闭 SQLite。验收命令超时按进程组 `SIGKILL`，避免孙进程泄漏。
- **背压与慢客户端隔离**：每个客户端连接的写队列由独立 writer task 消费；实时事件 forwarder 对慢连接使用 `try_send`（队列满时丢弃瞬时易失性帧而不阻塞全局广播总线），持久化事件靠客户端 `seq` 游标在重连/重同步时恢复，绝不让一个卡死的远程客户端拖慢 Agent 执行或其他客户端。
- **编译与运行资源**：NSH 桌面 App 为单 Rust 原生可执行文件（约 27 MiB），无 JVM、无 Chromium/WebView、无 QuickJS，仅链接 AppKit/CoreText 等系统框架；`workstation-server` release 二进制同为单 Rust 可执行文件，SQLite 页缓存固定 32 MiB 上限。


### 远程 TLS 加密链路的实测补充

新增集成测试 `real_wss_tls_encrypted_remote_with_dpop_and_scope` 使用 OpenSSL 生成带 `SAN=DNS:localhost, IP:127.0.0.1` 与 `basicConstraints=critical,CA:FALSE` 的自签终端证书，在仅允许 TLS 的端口（`wss_plain_loopback=false`）上验证：

- 明文 `ws://` 客户端连接 TLS 端口握手失败（证明无法降级明文）。
- 客户端仅信任该测试根证书通过 `wss://` 完成真实 TLS 握手后，未登录调用被拒（`UNAUTHENTICATED`）；JWK 绑定 token + Ed25519 DPoP 登录成功；`task:read` token 读概览成功但发起任务被拒（`POLICY_DENIED`）；远程自铸 token 被拒（`local_only`）；远程审批 `high` Gate 触发 `step_up_required`。
