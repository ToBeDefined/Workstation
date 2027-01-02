# 移动端一体化验证流水线与声明式 DAG 工作流设计（已实现并真机验证）

> **生效日期**：2026-12-30  
> **代码位置**：`native/crates/workstation-infrastructure/src/mobile/`、`native/crates/workstation-server/src/workflow.rs`（及 `workflow/`）；桌面客户端对应 `apps/desktop/src/views/pool_mobile.rs` 与 `apps/desktop/src/state/mobile_pool.rs`。  
> **验证方式**：离线确定性假工具链集成测试 + 本机真实 iOS 模拟器与真实 `-no-window` Android 模拟器端到端验证（`scripts/verify-live-mobile.sh`）。

---

## 1. 目标与闭环位置

移动端一体化验证直接嵌入 Super-agent 自主闭环的 **`verifying` 阶段**：

```
Agent 回合完成 → 运行 shell 独立验收命令（Cargo/npm/Swift/Gradle 等）
                        │ passed / none_configured
                        ▼
         若任务配置了 mobile（MobileVerifySpec）：
           1. 租约锁定专用 iOS 模拟器 / Android 设备（不碰用户正在用的设备）
           2. 无头 boot → 构建（xcodebuild / gradlew 或自定义 buildCommand）
              → 安装（simctl install / adb install -r）→ 启动（baguette launch / am start）
           3. 按 steps 执行 UI 操作与断言（点击/输入/滑动/按键/等待/文本断言/截图）
           4. 截图 PNG 写入 artifacts/<taskId>/，失败时自动追加现场截图
           5. 释放设备租约；只关闭由本任务自行拉起的设备
                        │
        ┌───────────────┴──────────────────┐
        ▼                                  ▼
   全部通过 → passed → done         失败 → status=failed + 证据摘要回投 agent 自修复
   （记录 mobile_runs 与验收记录）      （记录 rejected 假设、failureSig，下一轮自动修复重跑；
                                       连续同特征且代码树不变触发停滞熔断开 Gate）
```

若移动设备全部被其他任务租约占用导致 `infra_busy`：不开模型修复轮次烧 token，而是进入 `device_busy` Gate（提供「重试验证」与「终止任务」），人工重试或释放资源后继续。

---

## 2. 移动验证规格 `MobileVerifySpec`

`workstation.launch` 参数新增可选 `mobile` 字段（也持久化在 `task_specs.mobile_spec_json`，不改动原有 `tasks` 表结构，对已有数据库纯增量升级）：

```json
{
  "platform": "ios",
  "deviceId": "",
  "scheme": "",
  "workspace": "",
  "bundleId": "",
  "appPath": "",
  "apkPath": "",
  "packageName": "",
  "activity": "",
  "buildCommand": "",
  "skipBuild": false,
  "skipInstall": false,
  "skipLaunch": false,
  "shutdownAfter": true,
  "leaseWaitMs": 20000,
  "steps": [
    { "action": "assert_text", "text": "登录", "timeoutMs": 10000 },
    { "action": "screenshot", "label": "before_login" },
    { "action": "tap_text", "text": "立即登录" },
    { "action": "type_text", "text": "测试账号" },
    { "action": "assert_text", "text": "欢迎回来", "timeoutMs": 10000 },
    { "action": "screenshot", "label": "after_login" }
  ]
}
```

### 步骤 `action` 完整列表（跨 iOS / Android）

| `action` | 参数 | 说明 |
|---|---|---|
| `wait` | `ms`（默认 800）或 `text` | 仅给 `ms` 时定时等待；同时给 `text` 时按文本出现做轮询等待 |
| `assert_text` | `text`, `timeoutMs`（默认 8000） | 轮询当前屏幕可读文本直至包含目标文本；超时返回当前屏幕文本摘要作为失败证据 |
| `assert_not_text` | `text`, `timeoutMs` | 断言指定文本已不在当前屏幕上出现 |
| `screenshot` | `label` | 截图保存 PNG 到 `artifacts/<taskId>/step<NN>-<label>.png`，路径记入运行证据 |
| `tap_text` / `tap_label` | `text`（或 `label`） | iOS 用 `baguette tap --label` 无障碍直达（失败回退 `describe-ui` 树坐标中心点按）；Android 解析 `uiautomator` XML 的 `text`/`content-desc` 匹配节点 `bounds="[x1,y1][x2,y2]"` 并点击中心坐标 |
| `tap` | `x`, `y` | 按屏幕逻辑点坐标点击（iOS 自动读取 `describe-ui` 的 `screen.width/height` 传给 baguette） |
| `type_text` | `text` | iOS 纯 ASCII 走 `baguette type --text`，含中文等 Unicode 自动走 `baguette paste`（剪贴板 + Cmd+V）支持任意字符；Android 走 `adb shell input text` |
| `fill` | `label`, `text` | iOS `baguette fill --label --text` 精准填充输入框（原生支持多语言）；Android 定位对应控件中心点击聚焦后输入 |
| `swipe` | `x,y,endX,endY` | iOS `baguette swipe`、Android `input swipe` |
| `key` / `press_button` | `text`/`label`（如 `back`/`home`/`enter`/`power`） | iOS `baguette press --button` 或 `baguette key --code`；Android `input keyevent` |

App 界面还提供一个简洁的中文/英文行式 DSL 便于快速手写步骤（如 `点击:登录`、`断言:欢迎回来`、`截图:首页`），UI 层负责翻译为上述结构化 `steps` JSON 发给后端。

---

## 3. 设备选择、互斥与不干扰用户原则

1. **自动选择安全设备**：
   - iOS：解析 `xcrun simctl list devices available -j`，**优先选择当前处于 `Shutdown` 状态的未租用模拟器**，避免默认抢用户已经 Booted 正在交互的模拟器。
   - Android：优先选未被其他任务租用的已运行设备/模拟器；没有空闲运行设备时，从 `emulator -list-avds` 选择空闲 AVD。
2. **严格无头启动（不弹窗口）**：
   - iOS：用 `baguette boot --udid <udid>`（baguette 本身就是 Headless iOS simulator control）+ `simctl bootstatus -b` 等待启动完成，**绝不调用 `open -a Simulator`**，实测全过程 Simulator.app GUI 进程为 0。
   - Android：用 `emulator -avd <name> -port <port> -no-window -no-audio -no-boot-anim -no-snapshot-save` 启动，`-no-window` 强制无窗口渲染，实测全程屏幕上无任何模拟器窗口出现。
3. **四层互斥**：
   - 租约键：`ios:<udid>`、`android:<serial>` 或 `android-avd:<name>`，落 SQLite `device_leases` 表（`holder_task_id` + `lease_expires_at` 45 分钟 TTL，任务结束后立即释放）。
   - 全局锁顺序保持 `writer lease / pool slot → device lease`，先拿工作区再拿设备，无交叉死锁。
4. **非破坏性收尾**：
   - 只关闭**本任务自行启动（`booted_by_us == true`）**的设备（默认 `shutdownAfter: true`），用户原本就 Booted 的模拟器即使被显式指定也绝不替你关机。
   - `mobile.shutdown` 需指定明确 `deviceKey` 且设备处于非租约空闲状态，UI 上只对空闲设备展示关闭按钮。

---

## 4. 防证据膨胀与截图安全

- **截图落盘不入库**：PNG 文件写入 `<home>/artifacts/<taskId>/`（iOS 用 `baguette screenshot --scale 2 --format png` 适当降采样兼顾清晰度与体积，失败回退 `simctl io screenshot`；Android 用 `adb exec-out screencap -p` 二进制流直接写文件，校验 PNG 魔数与最小字节数）。
- **SQLite 只存摘要与路径**：`mobile_runs` 表每行仅存 `summary`（截断 ≤4KB）和结构化步骤/截图路径 JSON（`evidence_json`），截图二进制绝不入库。
- **双重有界清理**：每 30 秒维护任务（`sweep_storage`）对每个任务保留最新 **50 条** `mobile_runs`，清理旧记录时**同时删除对应的截图文件**（磁盘和数据库同步收口）；一次最多处理 200 个任务的小批次删除，不锁库。
- **截图读取沙箱**：RPC `mobile.artifact` 严格校验目标路径 `canonicalize` 后位于 Server `artifacts/` 目录内部、扩展名为 `.png`、大小 ≤12MB，否则拒绝（`/etc/passwd` 或 `../` 路径逃逸有测试拦截）。返回 base64 给 MyGo App 后，App 用官方 `ui.DecodeBitmapScaled` 解码为原生位图由 `ui.Image` 绘制，**全程零 WebView**。

---

## 5. 声明式 DAG 工作流引擎（`mode: "workflow"`）

### 5.1 工作流定义 `WorkflowSpec`

```json
{
  "name": "并行实现与移动交付",
  "maxParallel": 3,
  "nodes": [
    {
      "id": "module_a", "title": "模块 A 实现", "kind": "agent",
      "goal": "实现模块 A 并写测试", "dependsOn": []
    },
    {
      "id": "module_b", "title": "模块 B 实现", "kind": "agent",
      "goal": "实现模块 B 并写测试", "dependsOn": []
    },
    {
      "id": "mobile_verify", "title": "移动端构建与 UI 回归", "kind": "mobile",
      "mobile": { "platform": "ios", "skipBuild": true, "appPath": "..." },
      "dependsOn": ["module_a", "module_b"]
    }
  ]
}
```

- **节点类型 `kind`**：
  - `agent`：创建子任务（`parent_task_id` 指向工作流任务）进入完整 `autonomy` 自修复闭环，复用独立验收、防篡改还原、假设账本与自主档位；支持自定义 `driverKind`、`isolationMode`、`verifyCommands`。
  - `command`：在工作目录执行指定 `command`（或 `verifyCommands` 自动探测）做确定性 shell 验收（`exit=0` 为通过，非零读日志摘要），不消耗模型 token。
  - `mobile`：调用 §1 的移动验证流水线，自动受设备租约池互斥保护。
- **拓扑与并行调度**：
  - 启动前做严格校验（`validate_dag`）：非空、≤64 个节点、ID 不重复、依赖存在、无自依赖、Kahn 算法检测无环。校验失败在 `workstation.launch` 阶段直接返回 `INVALID_INPUT`，**不创建垃圾任务**。
  - 父工作流任务本身不持有代码目录写者租约（它只负责编排），各个子 `agent` 任务各自申请 `worktree` / `pool` 槽位 / 子目录 `in-place` 写者租约——因此**不同目录的并行子任务真正并发执行**，同一目录的并行写者由租约互斥保护。
  - 调度循环每 500ms 按依赖就绪（`dependsOn` 全部 `done` 或 `skipped`）与并发上限 `maxParallel`（默认 3，clamp 1..8）派发就绪节点，各节点异步执行并回报 `NodeOutcome` 通道。
- **上下文传递（上游 → 下游）**：
  - 每个完成节点把产出摘要（子任务最后一条 `agent_message` 说明 + 独立验收结论，取自专门按索引查询的事件而非会被覆盖的 runs.summary）汇总为 `上游节点交付摘要` 注入下游节点的 prompt。
  - 新启动子任务或新分支不依赖 native session 内部格式，天然支持跨 Harness 工作流（一个节点 omp-rpc、另一个节点 acp-v1）。
- **失败处理与人工 Gate**：
  - 非 `optional` 节点失败后开 `workflow_node_failed` Gate，提供三个明确选项：`retry_node`（重试此节点，`attempt` 递增）、`skip_node`（人工明确跳过，下游依赖视为满足可继续）、`abort`（终止整个工作流并取消正在运行的子任务）。
  - `optional: true` 的节点失败自动标 `skipped` 不阻塞下游。
  - 进度同时投影到父任务 `work_units`（在任务矩阵/详情计划列表直接可见节点进度）和 `workflow_nodes` 表（主键 `(parent_task_id, node_id)`，每工作流固定 ≤64 行），并发出 `workflow_node_done` / `task_done` 持久化事件实时推送给所有连接 UI。

---

## 6. 新增/扩展 RPC（本次全量收口）

| 方法 | scope | 说明 |
|---|---|---|
| `mobile.devices` | `local:read` | 返回 iOS 模拟器与 Android 设备/AVD 列表（含 boot 状态、租约占用、工具路径） |
| `mobile.verify` | `task:submit` | 执行移动验证。`background` 默认 `true`（立即返回后台运行中，进度经事件与 `mobile.runs` 获取）；传 `false` 同步等待结果（测试/脚本用）。可传 `taskId` 或内联 `spec` + `cwd` |
| `mobile.runs` | `local:read` | 按 `taskId`（可选）查询最近 `limit`（≤100）次移动运行记录 |
| `mobile.artifact` | `local:read` | 安全读取 `artifacts/` 内的 PNG 截图返回 base64（路径越界拦截） |
| `mobile.boot` / `mobile.shutdown` | `local:control` | 对指定 `deviceKey`（`ios:<udid>`）无头启动或关闭模拟器 |
| `workflow.nodes` | `local:read` | 查询某工作流任务的节点列表与解析后的 `spec` |
| `repo.tree` | `local:read` | 安全列出工程目录子目录内容（忽略 `.git`/`node_modules`/`target` 等，拒绝 `..` 越界） |
| `repo.file` | `local:read` | 沙箱读取文件文本（`drivers::read_workspace_file` 路径/敏感目录/符号链接保护 + 512KB 展示截断） |
| `gitlab.getConfig` | `local:read` | 返回非机密 GitLab 配置 `{baseUrl, hasToken, tokenSource}`（**永不返回 Token 明文**） |
| `gitlab.setConfig` | `local:control`（且仅限本地 `full`） | 写入 GitLab `baseUrl`（`https://` 或本机回环）与 Token 到 `home/secrets/gitlab-token`（目录 `0700`、文件 `0600`），绝不对远程连接开放 |
| `gitlab.testConnection` | `local:read` | 用当前配置请求 GitLab `/api/v4/projects?per_page=1` 验证地址与凭证可用性 |
| `gitlab.listProjects` | `local:read` | 按 `search` 搜索当前用户有权限的 GitLab 项目（自动映射为 App 易用的项目 ID 选择列表） |
| `gitlab.getMr` | `local:read` | 拉取单个 MR 详情（分支、作者、链接、描述摘要） |
| `settings.get` / `settings.set` | `local:read` / `local:control` | 白名单非机密设置 KV（`gitlab.projectId` 等，**严禁**读写 Token/密钥等敏感键） |

`workstation.mission` 读模型现在也额外返回 `workflowNodes`（该任务作为父工作流的 DAG 节点状态）和 `mobileRuns`（该任务最近 20 次移动验证记录），App 与 Tern 插件无需额外轮询即可同步展示。

---

## 7. 验证证据（真机与自动化）

### 7.1 真机无头验证（`scripts/verify-live-mobile.sh`，2026-12-30 在本机 M4 Max 实测通过）

脚本只用临时目录与专用临时端口/UDID，自带 `trap` 清理：
- **iOS**：用 `swiftc` 真编译 + ad-hoc `codesign` 一个最小 UIKit App（标签 `WORKSTATION_IOS_READY_42` + 按钮 `WORKSTATION_TAP_BTN`，点击后变为绿色 `WORKSTATION_IOS_TAPPED_OK`）。脚本挑选一台**原本处于 `Shutdown` 状态**的 iPhone 模拟器（避开用户原本 Booted 的两台模拟器），调用 `workstation-server` 的 `mobile.verify` 走完整流程：
  - 实测输出：`status: passed`，**7 个步骤全部成功，2 张截图证据**，耗时 **27.8 秒**（含模拟器无头冷启动、安装、启动与两次断言点击）。
  - 截图审查确认初始为 `WORKSTATION_IOS_READY_42` 黑字，点击后变为绿色 `WORKSTATION_IOS_TAPPED_OK`。
  - 结束后该测试模拟器已恢复 `Shutdown`，用户原本的两台 Booted 模拟器保持 Booted 且全程未被调用安装/点击/关机，`Simulator.app` GUI 进程数始终为 0。
- **Android**：用 `aapt2` + `javac --release 11` + `d8` + `zipalign` + `apksigner` 构建并验证签名 APK（按钮 `WORKSTATION_ANDROID_BTN` 点击后文本变为 `WORKSTATION_ANDROID_TAPPED_OK`）。以 `emulator -avd Pixel_10_Pro_XL -port 5588 -no-window ...` 启动**无窗口**模拟器（实测无任何模拟器窗口弹出），经 `mobile.verify`：
  - 实测输出：`status: passed`，**7 个步骤全部成功，2 张截图证据**，流水线本身耗时 **10.4 秒**（模拟器预启动另计）。
  - 截图审查确认初始 `WORKSTATION_ANDROID_READY` → 点击后变绿 `WORKSTATION_ANDROID_TAPPED_OK`。
  - 结束后 `emulator-5588` 被 `emu kill` 正常回收，`adb devices` 恢复为空。

### 7.1.1 本机真机截图与结果归档

真实模拟器运行前后的截图与完整 JSON 结果已归档在仓库内供直接查看（相对本文件的路径）：

- iOS 初始 `WORKSTATION_IOS_READY_42`：[`../screenshots/mobile-live/ios-screenshot-0.png`](../screenshots/mobile-live/ios-screenshot-0.png)
- iOS 点击后变绿 `WORKSTATION_IOS_TAPPED_OK`：[`../screenshots/mobile-live/ios-screenshot-1.png`](../screenshots/mobile-live/ios-screenshot-1.png)
- Android 初始 `WORKSTATION_ANDROID_READY`：[`../screenshots/mobile-live/android-screenshot-0.png`](../screenshots/mobile-live/android-screenshot-0.png)
- Android 点击后变绿 `WORKSTATION_ANDROID_TAPPED_OK`：[`../screenshots/mobile-live/android-screenshot-1.png`](../screenshots/mobile-live/android-screenshot-1.png)
- JSON 原始结果：同目录下 `ios-verify-result.json` 与 `android-verify-result.json`。

### 7.2 确定性集成测试（纳入 `make verify` / `scripts/verify.sh`）

`tests/mobile_workflow_gitlab_test.rs` 4 项测试全部通过：
1. iOS 全流程假工具链测试：验证自动挑选 Shutdown 模拟器而不碰 `UDID-ACTIVE`、中文 Unicode 输入走 `paste`、双截图落盘 PNG、用后即清理与释放租约、`mobile.artifact` 拒绝目录越界。
2. 移动端失败进 Supervisor 自修复闭环：第 1 轮移动端 `assert_text` 失败自动截图并记 `rejected` 假设，第 2 轮 agent 修复后移动端通过，任务 `done`；外加 Android `uiautomator` XML `bounds` 中心坐标点击测试（断言精确点击 `(200,230)`）。
3. DAG 工作流：循环依赖在发起阶段拒绝；两个并行子任务启动时间差 < 1.2s（各自耗时 1.4s）证明真并发、下游 JOIN 在全部上游结束后启动且 prompt 包含 `结果A=1` 与 `结果B=2` 上游产出；失败节点开 `workflow_node_failed` Gate，人工 `skip_node` 后下游正常执行到 `done`。
4. 真实本地 Python HTTP GitLab API 测试：`gitlab.setConfig` 本地写入 Token（0600 文件、非 SQLite、任何 RPC 不泄露明文）、真实 `reqwest` 客户端带 `PRIVATE-TOKEN` 头完成连接测试/项目搜索/MR 列表/详情/Diff `expand_patch`；`repo.tree`/`repo.file` 沙箱拦截 `.git` 读取、`..` 越界并支持大文件截断标记；设置 KV 白名单生效。
