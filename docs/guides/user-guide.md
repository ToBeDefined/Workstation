# Workstation 使用指南

本文档介绍 Workstation 的功能细节、安装运行方式、CLI 命令、动态工作流 DAG、Workflow Studio 以及移动验证与截图工具。项目概览与快速上手见根目录 [`README.md`](../../README.md)。

## 核心特性详解

- **一个常驻大脑，多种平级界面**：任务闭环在后台 Rust 进程 `workstation-server` 中运行。关闭桌面 App 或 Tern，任务照常推进；重新打开任意客户端立即恢复现场并实时同步。
- **100% Rust 纯原生桌面 App（零 WebView / 零 QuickJS）**：`apps/desktop` 使用 [Native Shell (NSH)](https://github.com/longbridge/nsh)（精确锁定 `=0.11.1`，`default-features = false` 按需裁剪）原生 AppKit/CoreText 渲染。生产依赖树零 `quickjs`/`nsh-js`，二进制不链接 `WebKit` / `JavaScriptCore`（`verify.sh` 自动强制断言）。
- **原生标题栏与物理动效**：`TitleBarStyle::Hidden` 保留 macOS 原生红绿灯并由 `title_bar()` 自动测量避让、全屏切换平滑跟随；按钮/卡片过渡曲线与 `Motion` 预设（如 `FadeInUp`/`ZoomIn`）在 UI 线程原生播放，引擎繁忙也不卡顿；自动遵循系统减少动态效果设置。
- **「经纬织梭 W」品牌与七套主题色系统（3 款白肤 + 4 款暗肤）**：自绘 `.icns` 图标同时接入 `.app` 包与运行时 Dock。主题色上**主行动色与门禁色严格解耦**——默认冰川青蓝主色（`#38BDF8` 配深海墨字）负责操作，琥珀金专职门禁拍板，青玉绿专职独立验收；内置**白肤 3 款（瓷白冰川蓝 / 暖玉青碧 / 霜白曜石）+ 暗肤 4 款（冰川青蓝 / 曜石月白 / 熔岩暖铜 / 星云紫晶）共 7 套完整色板**：白肤通过 `Appearance::Light` 同步切换原生窗口红绿灯与浅色 Diff/Markdown；点标题栏「●●● 主题」按钮或设置页即可实时切换并自动记忆（`~/.workstation/desktop-theme`）。工作台头部带**四阶段自主闭环轨道**（方案设计 → 编码实现 → 独立验证 → 交付发布实时着色）。
- **任务第一维度（Task-First）界面**：左栏为可搜索/筛选的任务列表（待审批门禁优先排序 + 一键聚焦横幅、等宽通栏分段筛选，接入 `bridge.subscribe`/`live.subscribe` 实时推送，跨客户端改动毫秒级同步）；右栏为选中任务工作台——**Gate 审批横幅在全部 5 个子标签之上置顶可直接批准**（支持 `actionDigest`/`expectedRevision` 防重放与远程 TOTP 提权重试）；子标签聚合「会话与执行流（流式 `TextView` Markdown + 工具折叠卡 + 常驻插话栏）」「代码改动 Diff（原生 `DiffView`）」「移动端验证」「计划与上下文（Plan / 假设与决策 / DAG / 验收记录 / 跨 Harness 胶囊）」以及「内嵌终端」。
- **原生重型组件与独立多窗口**：内置 `DiffView`（Split/Unified 与单文件/全量 Patch 原地切换不 remount、`DiffViewApi` 展开/折叠）、原生 `Editor`（50+ 语言语法高亮代码浏览）、`Terminal` + 真 `forkpty` 交互式 Shell（支持 Ctrl-C / 清屏 / 重启 Shell），并支持声明式多窗口弹出独立 Diff 审阅窗、独立终端窗、任务看板窗。新建任务 / `⌘K` 快速派发 / Draft MR / 截图放大为窗口内覆盖层，ESC 快捷关闭。
- **扩展面板齐全**：目录池导入与互斥租约（适配 `FutuClient1..N` 多目录并行模式）、iOS/Android 模拟器无头启停与移动验证截图查看/放大、GitLab MR 列表/搜索/Diff/强制 Draft MR（Token 以 `0600` 权限文件安全存储）、原生语法高亮代码浏览器、连接与设置面板（本机 UDS 与远程 WSS+TLS+DPoP 切换、一键签发绑定本机公钥的 Token、TOTP 提权弹窗自动重试、自定义 CA 路径、显式 TLS 跳过开关、FPS 性能面板）。
- **Super-agent 自主闭环（默认 `autonomy` + `A2`）**：发送目标后自动探测/执行验收命令，独立验证 agent 产出（不信任 agent 自报），失败证据自修复回投，受保护测试/验收脚本被篡改时字节级还原并判违规，语义停滞自动熔断开 Gate 请求人工换方向。
- **iOS / Android 一体化移动验证**：移动验证模块（`workstation-infrastructure::mobile`）自动租用未启动模拟器并无头启动（不干扰正在使用的设备、不弹 Simulator 窗口），执行 xcodebuild/gradlew 构建、安装、启动与点击/输入/文本断言，截图落盘为原生证据，失败自动带证据回投自修复。也支持 `mode: "workflow"` 多节点 DAG 工作流引擎（有界并行子任务、上游摘要注入、失败节点 Gate）。
- **多 Harness 支持 + 上下文胶囊**：主力走 `omp` RPC v2 驱动（`omp-rpc`），同时支持任意 ACP v1 stdio agent（`acp-v1` / `acp:<cmd>`）；跨 Harness 切换时生成包含「已证伪方案（禁止重走）」的上下文胶囊无缝交接。
- **多工作区策略与互斥**：支持单仓 `worktree`、多本地目录池 `pool`（适配 `FutuClient1..N` 由根壳仓拉取子仓的管理模式）、原地 `in-place`（写者租约互斥）与自动识别 `auto`；模拟器/设备租约避免并发抢同一台模拟器。
- **安全第一**：
  - 默认只监听本机 Unix Domain Socket（`0600` 权限，目录 `0700`）。远程 WS/WSS 默认关闭；非 loopback 必须 TLS 证书 + 显式远程启用，否则拒绝启动（fail-closed）。
  - 远程连接强制 `auth.login`（Ed25519 DPoP 签名绑定 token、SQLite `jti` 防重放、`iat` 窗口、IP 失败限速锁定）。
  - `gate.resolve` 带 `actionDigest`/`expectedRevision` TOCTOU 校验；远程审批 high/critical 门禁必须 TOTP `auth.stepUp` 获取 5 分钟提权 token。
  - 只创建 GitLab **Draft MR**，故意不提供任何自动合并接口；策略层拦截 `gh pr merge` / `rm -rf` / `git push --force` 等高危命令。
- **防巨型数据库表**：流式 token 只在内存广播不落库；大日志落盘 `artifacts/` 文件、DB 只存路径与 `log-digest` 指纹；严格键集游标分页（配 `(task_id, seq)` 等复合索引）；每 30 秒有界分批清理超上限事件（默认每任务保留最近 2 万条事件，每小批 DELETE ≤500 行）。

## 安装与运行工作台

### 方式 A：本机长期使用（launchd 常驻）

```bash
make install-local
# 等价于：bash scripts/install-local.sh
```

该脚本会安装 release 二进制与 `Workstation.app`、配置并重启后台常驻服务、同步 Tern 插件配置：

- 后台常驻 Rust Server（launchd 服务 `dev.workstation.server`）：`~/.workstation/bin/workstation-server`，socket 位于 `~/.workstation/workstation.sock`（开机自启、崩溃自动拉起）。
- **升级生效提示**：本仓库代码更新后，需运行一次 `make install-local` 让新 RPC（如 `workflow.mutate` / `workflow.getGraph`）与启动恢复逻辑在常驻后台进程生效。未重启旧后台前，桌面 App 的 DAG 页会自动降级为只读展示并给出提示，不会报错或崩溃。
- 原生桌面 App：安装到 `~/Applications/Workstation.app`，双击即可打开并连接后台。
- Tern 插件热重载后，可在 Tern 命令面板执行 `Workstation: Open Attention Inbox`（打开 Mission Control）或 `Workstation: Open Cockpit in New Tern Window`（新开独立窗口），快捷键 `ctrl+alt+space` 打开 Omni。
- Tern 原生 ACP 聊天：运行 `/Applications/Tern.app/Contents/MacOS/tern acp workstation-omp`，或在 Tern 的 agent 选择器中选择 `Workstation (Rust Server native bridge)`。
- 旧安装自动迁移：`install-local.sh` 会注销并备份旧 launchd `dev.workbench.server`、将 `~/.workbench` 数据无覆盖合并迁入 `~/.workstation`、清理旧 `wb*` / `ws*` 二进制与陈旧 socket、迁移 Tern `plugin-data/workbench` 与旧 agent 引用、unlink 旧插件 `workbench` 并 link 新插件 `workstation`、清理旧 `~/Applications/Workbench.app` 并安装 `Workstation.app`。

完整安全模型、远程连接配置与卸载步骤见 [远程安全与本机 macOS 安装手册](../architecture/remote-security-and-macos-setup.md)。

### 方式 B：临时手动运行（不修改系统或 Tern 配置）

```bash
cargo build --manifest-path native/Cargo.toml -p workstation-server --bins
mkdir -p /tmp/workstation-demo-home
./native/target/debug/workstation-server serve --home /tmp/workstation-demo-home --socket /tmp/workstation-demo-home/workstation.sock &
# 等 stderr 出现 WORKSTATION_SERVER_READY 后，打包并启动指向该 socket 的 App：
bash apps/desktop/scripts/build-app.sh
./dist/desktop/Workstation.app/Contents/MacOS/Workstation --server-socket /tmp/workstation-demo-home/workstation.sock
```

也可以直接用脚本启动带丰富演示任务的隔离 Server + 桌面 App：

```bash
bash scripts/run-demo.sh
# 停止演示环境：
bash scripts/run-demo.sh --stop
```

## 命令行操作（`workstation` CLI）

编译后 CLI 位于 `native/target/debug/workstation`（`make install-local` 后安装于 `~/.workstation/bin/workstation`）。默认输出面向人工阅读的简洁英文摘要；传入全局 `--json` 选项可在 stdout 输出结构化 JSON，所有错误统一以英文（含恢复建议）输出到 stderr。

退出码约定：`0` 成功、`2` 参数或门禁校验错误、`3` RPC 业务错误、`4` 无法连接 `workstation-server` socket。

以下示例使用已安装的 `workstation`（未安装时可用 `cargo run --manifest-path native/Cargo.toml -p workstation-server --bin workstation --` 替代）：

```bash
# 健康检查、概览与发起任务（加 --json 输出机器可读 JSON）
workstation doctor
workstation --json list --status running
workstation launch --goal "修复 result 使其等于 42 并通过验收" --cwd /path/to/repo --isolation worktree --autonomy A3

# 任务生命周期控制与独立验收
workstation pause <taskId>
workstation resume <taskId>
workstation retry <taskId>
workstation interrupt <taskId>
workstation verify <taskId>
workstation archive <taskId>            # 恢复归档可加 --unarchive
workstation delete <taskId>
workstation cancel <taskId>

# 审批门禁查看与裁决
workstation gate
workstation gate resolve <gateId> --choice <choiceId>

# 仓库与 GitOps 写操作（顶层 `workstation diff` 仍作为 `repo diff` 兼容别名）
workstation repo diff --task <taskId>
workstation repo stage --task <taskId> <path>
workstation repo unstage --task <taskId> <path>
workstation repo discard --task <taskId> <path>
workstation repo commit --task <taskId> --message "feat: implement change"
workstation repo push --task <taskId> --remote origin --branch <branch>
workstation repo draft-pr --task <taskId> --source-branch <branch> --target-branch main --title "Draft: ..."

# 动态工作流 DAG 在线编辑（先查看图版本与节点，再增/删/重跑）
workstation workflow show --task <taskId>
workstation workflow add --task <taskId> --node sec_scan --kind command --command "./scripts/sec-scan.sh" --after impl
workstation workflow retry --task <taskId> --node verify --downstream

# 模板库与整图原子应用（Workflow Studio 对应能力）
workstation workflow templates
workstation launch --goal "实现导出功能" --mode workflow --tpl wft-builtin-delivery
workstation workflow apply --task <taskId> --file graph.json
workstation workflow validate --file graph.json --cwd /path/to/repo

# 离线导出 RPC JSON Schema（无需启动服务端）
workstation schemas
```

## 动态工作流 DAG（在线增删改、重跑与子门禁裁决）

1. **桌面端（NSH 原生）**：选中任意工作流任务 → 顶部「计划与上下文」→「工作流 DAG」子标签：
   - 右上角 `+ 添加节点`：填写标题、类型（命令验证 / 智能体实现）、命令或 Goal，点击依赖 chip 选择前置节点（或一键「接在末端之后」「并行起点」），保存后单事务写入并立即唤醒调度。
   - 每张节点卡支持 `编辑`（`pending`/`failed`/`done` 等可编辑态，已完成节点修改需勾选「保存后立即重跑」）、`重跑`（仅重跑该节点，保留其它已完成节点）、`移除`（弹窗实时预览 `bypass` 下游接线影响后确认，软删除保留历史审计）、运行中节点的 `插话纠偏`。
   - 顶部「并发上限」可在线调整 `maxParallel`；图版本号 `图 vN` 实时显示。若两个窗口同时编辑同一工作流，`expectedGraphVersion` 乐观锁（CAS）会拒绝后到的过期写并提示版本冲突、保留草稿，确认后再次保存即可。
   - 子任务预算/权限门禁会直接出现在父任务顶部 `子任务门禁` 区域，无需跳进子任务即可裁决；`verify_required`（无验收命令）门禁可在卡片备注框填入验收命令后点「补充命令后重验」，或显式确认「接受未验证交付」。
2. **CLI**：使用 `workstation workflow show / add / remove / retry / parallel`（支持 `--ver <expectedGraphVersion>` 做 CAS）。
3. **RPC**：`workflow.getGraph`（`local:read`，返回合并拓扑与运行态的 `nodes`、`graphVersion`、`layers`、`maxParallel`）与 `workflow.mutate`（`task:submit`，批量 `ops` 单事务提交、幂等键去重、版本 CAS，返回 `rewiredEdges`/`warnings`/`parentShouldRun`）。

深入设计见 [Workflow Studio 与动态工作流设计](../architecture/workflow-orchestration-studio-design.md)。

## 工作流编排工坊（Workflow Studio）

在 DAG 在线增删改之上，提供完整的「设计蓝图 → 自动保存草稿 → 预检 → 发布版本 → 实例化运行 → 在线改图继续跑 → 版本回溯」闭环。

1. **入口（NSH 纯 Rust 桌面客户端）**：
   - 左侧底部「工具与资源 → **工作流编排**」打开全宽 **Workflow Studio**（自动收起全局任务侧栏腾出画布宽度，也可一键切回任务）；
   - 任务「计划与上下文 → 工作流 DAG」页新增 **「打开编排画布」**（载入当前任务图到实例编排模式）与 **「存为模板」**（把当前任务图另存为可复用模板）；
   - 新建任务弹窗选 **「工作流 DAG」** 模式时可直接选择模板蓝图，或点击 **「在编排工坊设计 DAG →」**；
   - Studio 工具栏 **「独立窗口」** 或侧栏「独立窗口 → 编排」可把编排面板开成独立原生窗口（与主窗口共享同一 Store 实时同步）。
2. **三栏画布编辑面板**：
   - **左栏**：快速添加四类节点（智能体 / 命令验证 / 移动端验收 / 审批门禁），模板库（搜索、分类筛选、6 个内置只读基准模板、另存副本、归档）与「积木片段」（故障修复闭环、并行双路扇出、交付确认放行组，一键插入预连线子图）。支持点击添加或拖拽组件入画布。
   - **中间原生画布**：CoreGraphics 原生绘制的点阵网格、贝塞尔状态色连线（已完成路径绿线、门禁依赖琥珀虚线）与箭头、连接预览虚线；卡片可拖动（12px 网格吸附、Shift 自由移动、防重叠落点与自动平移露出）、跨层连线自动绕行走廊不穿过中间卡片；点击右侧圆点发起连线（**自动防自环/防循环依赖/防重复**并提示原因）、点击连线选中后删除（按钮或 Delete/Backspace 键）；支持滚轮平移、⌘/Ctrl+滚轮缩放、自动排版、适应画布、MiniMap 跳转与 **撤销/重做（`⌘Z` / `⌘⇧Z`，50 步）**。
   - **右栏 Inspector**：`属性`（按类型展示 goal/command/移动端参数/审批说明、自动重试 `autoRetry`、失败策略 `onFailure`、超时、cwd、依赖 chips、保护路径、实例运行态与子门禁提示及立即重跑/取消）、`预检`（errors/warnings/hints 分级报告 + 拓扑与关键路径统计 + 点击定位问题节点）、`历史`（本地与线上/已发布 Diff、历史版本对比/载入/回滚）。
3. **保存数据与版本模型（防巨表）**：
   - **草稿 Draft**：已有用户模板编辑后约 1.2s 自动防抖调 `workflow.saveDraft`（`expectedUpdatedAt` CAS 防多窗口互踩，严格单调时间戳），只改 `draft_json` 不动已发布版本，也不影响运行任务；重开自动恢复草稿。内置模板只读，修改后保存自动走「另存为我的模板」。
   - **发布版本 Release**：显式「发布版本」通过预检后生成不可变 `v(N+1)` 快照，清空草稿，`expectedHeadVersion` CAS 防重复发版；每模板**最多保留最近 50 版**。「回滚」永远以历史拓扑生成新版本，历史只追加不改写。
   - **实例图版本**：实例每次有效变更在 `workflow_graph_versions` 写快照（**每任务最多 100 版**）并支持幂等键去重（幂等命中先于 CAS 检查直接回放）；**画布布局/拖动单独走 `workflow.saveLayout`**，不递增 `graph_version`、不重排任务列表；完全无变化的 no-op `applySpec` 也不增版本。
4. **节点执行语义**：`kind` 支持 `agent` / `command` / `mobile` / `gate`（审批门禁，批准/知情跳过/驳回，不阻塞无关并行分支）；`autoRetry` 失败先自动重试免人工；`onFailure` 支持 `gate`（默认）/`skip`/`fail`（硬失败直接落 `failed` + `task_failed`）；`{{goal}}` 等模板变量运行时插值；子 Agent 自动继承父工作流总目标上下文。
5. **CLI 对应命令**：`workstation workflow templates`、`template-get`、`template-create`、`template-publish`、`apply --task T --file spec.json [--no-start]`、`validate --file spec.json [--template]`、`history`、`rollback --task T --version N`（`launch` 支持 `--tpl <templateId>` 与 `--version` 模板版本号）。

完整架构与存储设计见 [Workflow Studio 设计文档](../architecture/workflow-orchestration-studio-design.md)。

## 移动验证与 UI 审查截图

```bash
# 真机无头移动验证（真实编译 iOS .app 与 Android APK 并在无窗口设备跑点击断言截图）
make verify-live-mobile

# 生成真实 AppKit 离屏像素截图画廊（11 个平台测试场景，输出目录可指定）
bash apps/desktop/scripts/verify-e2e.sh /tmp/workstation-nsh-gallery
```
