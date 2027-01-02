# NSH 桌面工作台客户端实现文档（现行唯一桌面客户端）

> 状态日期：2026-12-30 · 已合入 `main` 并成为唯一桌面客户端
>
> 桌面客户端基于 **Native Shell（NSH `0.11.1`）+ 纯 Rust** 实现，是仓库唯一的桌面客户端。本文记录 `apps/desktop` 的现行实现、验证方式与各轮实测结论。
> **现行强制约束规范**：后续桌面端 MVI 切片、状态隔离与四层控件库重构规范一律以 [`../standards/02-desktop-mvi-and-feature-slices.md`](../standards/02-desktop-mvi-and-feature-slices.md) 与 [`../standards/03-ui-design-system-and-component-kit.md`](../standards/03-ui-design-system-and-component-kit.md) 为准。
> **最新一轮（动态 DAG 在线编辑、子门禁父级裁决、核心链路修复）见文末第 13 节**；正文第 7–12 节保留各历史轮次当时的实测记录。

---

## 1. 一句话结论

- 新客户端位于 `apps/desktop/`，**100% Rust 实现 UI 与客户端逻辑**（`nsh-core` / `nsh-base` / `nsh-platform-macos` 精确锁定 `=0.11.1`，`default-features = false` 按需开启 `editor`/`highlight`/`term`/`svg`）。
- **零 WebView、零 QuickJS / JavaScript 虚拟机**（不靠 Web 页面渲染）：
  - `cargo tree --edges normal` 检查无任何 `quickjs` / `nsh-js` 依赖；
  - `otool -L` 检查最终二进制只链接 `AppKit`、`QuartzCore`、`CoreText`、`CoreGraphics`、`Foundation`、`Security`、`IOSurface`、`Network` 等系统原生框架，**不链接 `WebKit` 与 `JavaScriptCore`**。
- 与 `workstation-server` 的架构关系：**Server 常驻持有任务/账本/审批/DAG/上下文，UI 是无状态客户端**。进程崩溃不影响后台 Agent 任务。
- 分支还顺带修复了 `workstation-server` 的一个真实崩溃 bug：中文 Agent 输出触发 `supervisor.rs` 按字节切片 `[..80]` 和 32KB `drain(..keep)` 落在 UTF-8 字符边界内部导致 tokio worker panic（详见第 6 节）。

---

## 2. 工程结构与 Clean 分层

`apps/desktop` 是独立的 Cargo 工作区（`Cargo.lock` 已锁定，不污染 `native/Cargo.toml` 工作区，零 WebView / 零 QuickJS）：

```
apps/desktop/
├── Cargo.toml / Cargo.lock     # nsh-* =0.11.1 精确锁定；default-features=false；零 QuickJS
├── nsh.json                    # 纯 Rust 根声明："rust": ".", "root": "App" + capabilities（windows / process.env / openUrl）
├── crates/
│   ├── workstation-desktop-core/ # 纯 Rust MVI Reducer、状态机与 ViewModel 核心（零 NSH / 零 IO）
│   └── workstation-ui-kit/       # 跨主题纯 NSH 设计令牌（tokens/generated.rs）、原语与复合控件（零业务依赖）
├── src/
│   ├── main.rs                 # 可执行入口：--server-socket、--self-test、--version、--fps、--background，run_app(AppSource::Rust)
│   ├── lib.rs                  # #[component] App 根组件、#[native_module("app/native")]、隐藏标题栏 WindowAttributes
│   ├── types/                  # 对齐 Server serde camelCase 的 DTO 模块目录
│   ├── dpop.rs                 # Ed25519 DPoP 密钥（0600 文件 desktop-dpop.key）、JWK、RFC7638 JKT、DPoP JWT Proof
│   ├── rpc.rs                  # RpcTransport trait + UDS NDJSON 客户端（自动重连）+ WSS 客户端（独立 tokio actor 线程、TLS/自定义 CA/DPoP/TOTP step-up/心跳）
│   ├── timeline.rs             # 纯函数：领域事件 -> TimelineItem（工具卡配对、验收/门禁/移动事件映射）+ 移动端步骤 DSL 解析
│   ├── pty.rs                  # 基于 forkpty 的真 PTY 会话（非阻塞读、写、TIOCSWINSZ、Ctrl-C/SIGHUP 清理防僵尸）
│   ├── state/                  # App Store 分域模块：子 Store、Intent 分发、RPC actions、推送合并与 workflow_studio/ 桥接
│   ├── theme.rs                # 宿主主题持久化适配（重导出 workstation-ui-kit::tokens）
│   ├── ui_kit.rs               # 应用级 UI 控件重导出（re-export workstation-ui-kit）与状态映射包装
│   └── views/
│       ├── shell.rs            # 主骨架、全局快捷键（⌘K/⌘B/⌘N）、主路由、底部状态条、Toast、独立多窗口控制器
│       ├── titlebar.rs         # 原生隐藏标题栏（TitleBar 自动避让红绿灯）+ 品牌 SVG 图标 + 面包屑 + 连接徽章
│       ├── task_nav.rs         # 任务第一维度侧栏：搜索、筛选（全部/待审批/进行中）、实时状态胶囊、底部功能导航、独立窗口入口
│       ├── task_workspace.rs   # 任务工作台：任务头、5 个子标签、跨子标签置顶 Gate 横幅、流式时间线、插话纠偏台
│       ├── diff_panel.rs       # 原生 DiffView（Split/Unified、单文件/全量 Patch、DiffViewApi 展开/折叠全部、文件导航）
│       ├── context_panel.rs    # Plan/WorkUnit、假设与决策、工作流 DAG 节点跳转、独立验收记录、跨 Harness 上下文胶囊预览
│       ├── pool_mobile.rs      # 并行目录池槽位导入与租约展示、iOS/Android 模拟器无头启停、移动验证记录与截图证据查看/放大
│       ├── mr_code.rs          # GitLab MR 列表/详情/MR Diff/创建 Draft MR + 代码浏览（repo.tree + 原生 Editor 语法高亮）
│       ├── settings.rs         # UDS/WSS 连接切换、CA 证书/显式跳过校验开关、DPoP JWK 与一键 Token 签发、GitLab 配置、FPS 面板、TOTP 提权弹窗
│       ├── terminal_view.rs    # 内嵌真 PTY 交互式终端（nsh-base Terminal + TerminalApi.write_bytes + 按键回写 + 重启/清屏/Ctrl-C）
│       ├── modals.rs           # 新建任务弹窗（完整参数/隔离/模式/ACP/移动验证选项）、⌘K Omni 快速派发、Draft MR 弹窗
│       ├── studio_modals.rs    # Workflow Studio 纯 MVI 弹窗视图
│       └── workflow_studio/    # Workflow Studio 三栏原生画布、属性检查器、预检诊断与模板库视图
├── tests/                      # 纯 Rust cargo test：单元、Headless UI、PTY、UDS 断线重连、TLS WSS+DPoP+TOTP 安全集成
├── App.test.tsx                # NSH 平台测试宿主冒烟用例
├── e2e/workstation_e2e.test.tsx         # 真实 AppKit 离屏 E2E 场景
├── e2e/theme_presets.test.tsx           # 7 套主题实时切换与跨实例持久化 E2E（12 张主题截图）
├── e2e/workflow_dynamic_e2e.test.tsx    # 动态 DAG 在线添加/自动执行/移除预览/重跑 E2E（截图 18–21）
├── e2e/workflow_studio_e2e.test.tsx     # Workflow Studio 画布编排与多窗口隔离 E2E（截图 22–37）
└── scripts/
    ├── demo_fixture.py         # 隔离演示/对比数据环境（真实 workstation-server + fake-omp，自修复任务 + 待审批高危门禁 + Swift/Kotlin Diff）
    ├── verify-e2e.sh           # 一键可重复全量验证（零 WebView/QuickJS 断言 → cargo test → 隔离 Server → 离屏 E2E → 截图检查）
    └── build-app.sh            # 打包 dist/desktop/Workstation.app（独立 Bundle ID、签名、二进制级安全检查）
```

### 2.1 线程与状态纪律（规避此前 Go 客户端踩过的坑）

1. **所有 `Signal` 只在引擎线程写**：RPC 调用统一走 `spawn(async move { let res = blocking(move || tr.call(...)).await; store.update(...); })`。`blocking` 是 NSH 官方封装的 tokio 阻塞线程任务，`.await` 回到引擎线程后才写 signal，**编译期与执行模型双重保证无线程竞争**。
2. **后台推送经无锁通道汇入引擎节拍器**：UDS 读线程与 WSS tokio 线程只往 `std::sync::mpsc::Sender` 投递事件；引擎上的 `set_interval`（70ms 收流式增量、150ms 合并 Domain 刷新）在引擎线程消费，`Signal` 自带 `PartialEq` 相同值不重绘。
3. **DTO 空值容错**：`#[serde(default, deserialize_with = "null_to_default")]` 统一把 `null` 或非预期缺失字段映射为类型默认值，避免 Server 字段为 `null` 时整次请求解析失败（例如 `DiffResponse.summary` 实测是 `{additions, deletions, files, cwd, isGitRepo}` 对象，已按真实结构建模）。
4. **定时器与 PTY 生命周期随 owner 回收**：`Stored`/`set_interval`/`cleanup` 绑定在 NSH 组件 owner 上；任务切换或弹窗关闭时 PTY 立即 `stop()` 并回收子进程，不残留孤儿 shell。

---

## 3. 核心能力一览

| 能力域 | NSH 原生桌面实现（`apps/desktop`） | 备注 |
|---|---|---|
| 任务优先侧栏（搜索/筛选/状态徽标/折叠） | ✅ SVG 矢量图标 + 状态色动态胶囊 + 弹簧/曲线过渡 | `⌘B` 切换，收起后内容区自动铺满 |
| 原生隐藏式标题栏 + 红绿灯避让 | ✅ `TitleBarStyle::Hidden` + `nsh_base::title_bar()` 自动测量避让 | 全屏切换系统控件收起/展开自动平滑跟随 |
| 会话时间线（用户/Agent/工具/验收/门禁/完成） | ✅ 流式 `TextView` `streaming: true` 增量 Markdown + CJK 避头尾 + 工具卡折叠/展开 | 支持实时 `text_delta` 流式气泡（脉冲点 + 未闭合语法补全显示） |
| 门禁 Gate 审批 | ✅ **跨 5 个子标签置顶横幅** + 风险等级色标 + 推荐选项置顶 + `actionDigest`/`expectedRevision` 校验 + 裁决 toast | E2E 已在 Diff 页保持置顶验证，并在 UI 点击「批准一次」后真实驱动 Server 完成门禁任务 |
| 远程高危 Gate TOTP 二次提权 | ✅ `step_up` 走 `auth.stepUp` 换绑定本机 DPoP 公钥的 5 分钟提权 Token，并在原 WSS 连接上重新 `auth.login` 原地更新 scope 后自动重试刚才的门禁 | 已通过真实 TLS WSS 集成测试验证错码拒绝、正码提权 |
| 代码 Diff 查看 | ✅ NSH `DiffView`：Split/Unified **prop 热切换不 remount**、单文件 / 全量 Patch 模式、`DiffViewApi` 展开/折叠全部、文件列表 `+/-` 分色统计 | 由响应式 Prop 原地更新 |
| 独立多窗口 | ✅ 原生 `window()` 声明式多窗口：**独立 Diff 审阅窗、独立交互终端窗、独立任务看板窗、独立编排窗**（与主窗口共享同一 Store 实时同步） | E2E 已验证开启、单独截图与 `pressClose` 关闭 |
| 内嵌交互终端 | ✅ **`forkpty` + `zsh` 真 PTY + NSH `Terminal` ANSI 渲染**（支持按键输入、中文输入、Ctrl-C、清屏、重启 Shell、独立窗口弹出） | 单元测试覆盖执行命令、Ctrl-C 打断 `sleep` 后继续执行、重复 `stop()` 幂等 |
| 跨 Harness 切换与上下文胶囊 | ✅ 胶囊 Markdown 预览（估算 token / 省略条数）+ 一键切回 `omp-rpc` 或交给 ACP 续跑（`thread.switchDriver`） | Server 侧同一契约 |
| 任务看板 / 多仓目录池 / 移动设备与验证 | ✅ 看板统计与 Attention Inbox 快捷审批、目录池导入（`FutuClient1` 多目录模式）与互斥租约展示、模拟器无头启停、移动验证记录与截图放大 | 模拟器操作全部显式按钮触发，不自作主张弹用户模拟器 |
| GitLab MR 与代码浏览 | ✅ MR 列表/筛选/搜索项目/MR Diff/Draft MR 创建与浏览器打开；代码树浏览 + **NSH `Editor` 50+ 语言原生语法高亮**（行号/折叠/缩进参考线） | 当前代码浏览为只读查看（未接 LSP 会话流） |
| 远程安全连接（UDS / WSS + DPoP + 自定义 CA + Scope） | ✅ UDS 断线自动重连与重订阅；WSS 独立 tokio actor 线程，支持自定义根 CA PEM、显式开关跳过 TLS 校验（带警告）、Token 一键签发、Scope 显示 | Rust WSS 安全集成测试全部通过 |
| 键盘快捷键与通知 | ✅ ⌘K Omni、⌘B 侧栏、⌘N 新建任务、Esc 关弹窗（原生 IME 组字优先）+ 弹簧入场 Toast 自动消隐 | 弹窗内 `Input` 原生走 `NSTextInputClient` |

---

## 4. NSH `0.11.x` 落地过程中核实的关键坑（对后续长期路线极有价值）

1. **一旦声明 `"capabilities"` 对象，未列出的能力默认收回，且「主窗口也没有特权」**：
   - `nsh-core/src/access.rs` 原话：`The first window needs the grant too: no window is privileged.`
   - 本分支在 `nsh.json` 只写 `capabilities.process.env` 时，主窗口 `<Window>`、`<Dialog>` 弹窗和额外 `window()` 全部因 `capabilities.windows` 未授权而被拒（日志 `windows of the app's own are not granted by capabilities.windows`），测试宿主随之报 `the window is not on screen`。
   - 解决：`nsh.json` 显式声明 `capabilities.windows`（`kinds` + `overlay: true`）与 `openUrl`；`process.env` 白名单控制测试脚本可用环境变量（如 `WORKSTATION_CORE_SOCKET` 与 `WORKSTATION_NSH_E2E_REPO`）。另外，业务弹窗（新建任务 / ⌘K / TOTP / 截图放大）统一采用**主窗口内的 `.absolute().inset(0)` 覆盖层**而非原生独立 `Dialog` 窗口：不新建 NSWindow、同步挂载卸载、主窗口截图天然包含弹窗、`Headless` 与真实窗口行为一致，实测更稳定。
2. **`TitleBar` 的 `.pl(insets.left)` 是内部响应式绑定**：在外层 `title_bar()` 上直接 `.px(...)` 会覆盖内部左右避让 padding，导致按钮叠到红绿灯上。正确做法是不动 `title_bar()` 外层 padding，把间距放在其 `.child(内部容器)` 内。
3. **`when(...)` 未激活时不产生子节点，影响父容器 `justify_between`**：把条件提示放在常驻的 `view().flex_1()` 容器里（或直接用 `justify_end`），就能保证右侧按钮组永远贴右，不会因条件区消失而跑到左边。
4. **动态字符串闭包传给 `text(...)` 必须产出 `SharedString`**：`text` 收 `IntoReactive<SharedString>`，`&'static str` 与 `String` 字面值可直接传，但 `Fn() -> String` 闭包不会自动转 `SharedString`，用 `SharedString::from(...)` 显式转换最稳；`Input` 的 `.value/.placeholder` 则直接收 `IntoReactive<String>`。
5. **`Input` 光标/占位符颜色收 `Hsla` 而非 `AdaptiveColor`**：取 `t::hsla(hex)` 即可。
6. **`nsh test --target macos --headless` 的窗口能力**：
   - 完全不显示窗口、无 Dock 图标、不抢键盘，真实 AppKit 以完整帧率离屏绘制，`app.screenshot()` 直接出 PNG（约 150–320KB/张）。
   - `open(entry, { clock: {} })` 才会提供 `app.clock`（默认 `clock` 为 `null`）。
   - 纯 Rust 应用在测试子目录里用 `open("..")`（相对于测试文件目录解析）即可挂载 `nsh.json` 指定的 Rust root。
   - 首次构建 NSH 测试开发宿主（含 dev 特性的独立 runner，不进生产包）在本机约 1 分 40 秒；**之后增量重建 0.1–0.2 秒，整套 E2E 约 35 秒跑完**。

---

## 5. 如何运行桌面客户端

### 5.1 日常使用（安装到本机）

```bash
bash scripts/install-local.sh
```
安装内容包括 release Rust Server 二进制与 launchd 常驻服务、NSH `~/Applications/Workstation.app`（双击即可连上本机 `~/.workstation/workstation.sock`）、Tern 插件桥接与 ACP `workstation-omp` 配置。安装完成后双击 `~/Applications/Workstation.app` 即可使用。

### 5.2 仅打包不碰系统配置

```bash
bash apps/desktop/scripts/build-app.sh          # 产出 dist/desktop/Workstation.app（签名、零 QuickJS 断言）
open dist/desktop/Workstation.app                 # 默认连 ~/.workstation/workstation.sock
# 或指定 socket：
./dist/desktop/Workstation.app/Contents/MacOS/Workstation --server-socket /path/to/workstation.sock
```

### 5.3 用丰富演示数据体验（不花模型钱、不动真实任务）

```bash
bash scripts/run-demo.sh            # 起隔离演示 workstation-server + 预置自修复/门禁/Diff 任务，并打开 Workstation.app
bash scripts/run-demo.sh --stop     # 关闭演示 App 并清理演示 Server
```

## 6. 附带修复：`workstation-server` 中文输出 UTF-8 切片 panic

在搭建演示环境时，我们的 fake-omp 输出中文助手消息触发了 Server 的 tokio worker panic：

```
thread 'tokio-rt-worker' panicked at crates/workstation-server/src/supervisor.rs:569:65:
end byte index 80 is not a char boundary; it is inside '独' (bytes 78..81 of string)
```

这会导致 Super-agent 循环卡死在 `running`，并持续占用工作区租约，使后续任务永远停在 `queued_lease`（排队等锁）。这同时影响 MyGo 和 NSH 客户端——真实中文模型回复稍长就会命中。

已在 `native/crates/workstation-server/src/supervisor.rs` 做了最小且安全的修复（外加单测 `supervisor::utf8_boundary_tests`）：

1. 助手消息去重前缀 `text[..text.len().min(80)]` 改为按字符边界向下取整的安全切片 `char_prefix_bytes(&text, 80)`；
2. `last_text` 超 32KB 时的 `drain(..keep)` 对 `keep` 同样做字符边界向下取整（`floor_char_boundary`）；
3. 门禁摘要里的 `action_digest[..14]` 改用安全的 `.get(..14).unwrap_or(...)`。

---

## 7. 验证命令与证据

### 7.1 NSH 客户端专属一键全量验证（零人工参与）

```bash
bash apps/desktop/scripts/verify-e2e.sh /tmp/workstation-nsh-gallery
```

包含 5 步，任一失败即非零退出：
1. `cargo tree` 断言生产依赖树零 `quickjs`/`nsh-js`；
2. 构建 `workstation-server` 并运行 `apps/desktop` 全部 `cargo test`（单元测试 + `nsh-testing` 纯 Rust `Headless` UI 交互测试 + PTY 终端测试 + UDS 断线重连集成测试 + 真实 TLS WSS+DPoP+TOTP 安全集成测试）；
3. 启动全新隔离演示 `workstation-server` 并预置自修复任务与待审批门禁（全程只跑 fake-omp，不调付费模型）；
4. 在真实 AppKit 离屏宿主上跑 `App.test.tsx` 与 `e2e/workstation_e2e.test.tsx`（7 个场景，覆盖跨标签 Gate 置顶、UI 批准 Gate 并完成任务、中文插话、弹窗真实发起任务、内嵌 PTY 终端、胶囊/看板/代码编辑器/设置、独立多窗口开启与关闭）；
5. 校验关键 PNG 截图均已产出。

### 7.2 全仓库一键离线验证

```bash
./scripts/verify.sh
# 或 make verify
```
覆盖 6 个阶段：① `workstation-server` 构建；② `native` 全 workspace Rust 测试；③ NSH 客户端纯度检查（零 QuickJS / 零 `web_view(`）+ 全部 `cargo test`；④ 打包 `dist/desktop/Workstation.app`、签名校验、`otool -L` 原生框架断言与 `--self-test`；⑤ `workstation` CLI 冒烟与 Schema 导出；⑥ Tern Luau 插件单元/冒烟/类型检查。通过时输出 `ALL_OFFLINE_VERIFICATION_PASSED`。

### 7.3 精选真实像素截图（运行实拍，非设计稿）

- 任务工作台 + 跨标签置顶高危 Gate 横幅：

  ![任务工作台与置顶 Gate](../screenshots/nsh/01-task-session-gate.png)

- 原生 `DiffView`（并排模式、Swift 词级高亮、Gate 横幅跨标签置顶）：

  ![DiffView 与置顶 Gate](../screenshots/nsh/02-diff-with-pinned-gate.png)

- 自修复时间线（失败工具卡、红色独立验收未通过、自修复重试、Markdown 回复）：

  ![自修复时间线](../screenshots/nsh/05-selfheal-timeline.png)

- 新建任务弹窗（窗口内覆盖层、原生输入框与分段选项）：

  ![新建任务弹窗](../screenshots/nsh/07-composer-modal-filled.png)

- 内嵌真 PTY 交互式终端：

  ![内嵌终端](../screenshots/nsh/09-embedded-pty-terminal.png)

- 代码浏览（NSH `Editor` Swift 语法高亮、行号与缩进参考线）：

  ![代码浏览器](../screenshots/nsh/12-code-browser-editor.png)

- 独立原生 Diff 窗口与独立终端窗口（共享同一 Store）：

  ![独立 Diff 窗口](../screenshots/nsh/16-detached-diff-window.png)

  ![独立终端窗口](../screenshots/nsh/17-detached-terminal-window.png)

### 7.4 全部 17 张截图与本地画廊页

全部 17 张运行实拍截图已随分支提交在 `docs/screenshots/nsh/` 下，也可直接用浏览器打开 [`docs/screenshots/nsh/gallery.html`](../screenshots/nsh/gallery.html) 网格翻阅（纯本地静态页，不联网）。

### 7.5 实测性能与体积指标（本机 Apple Silicon，macOS 27）

- 生产依赖树：`cargo tree --edges normal` 共 300+ crate，**零 `quickjs` / `nsh-js`**；`otool -L` 仅见系统原生框架（`AppKit`、`QuartzCore`、`CoreText`、`CoreGraphics`、`Foundation`、`Security`、`IOSurface`、`Network`、`Carbon` 等），**无 `WebKit` / `JavaScriptCore`**。
- 编译耗时（debug）：首次编译 NSH 核心依赖并链接可执行文件 **~33s**；改 UI 代码后增量 `cargo check` **~0.4–1.8s**。
- 编译耗时（release，含 `lto = "thin"`）：首次全量 **2m08s**（产物可执行文件约 **27 MB**）。
- 测试执行耗时：
  - 纯 Rust `cargo test` 全套（17 单元测试 + 2 `Headless` UI 交互测试 + 2 实时推送/流式订阅集成测试 + 1 真 PTY 测试 + 1 UDS 断线重连测试 + 1 真实 TLS WSS 安全测试）共 **24 项**，合计 **约 15–25s**（其中 `Headless` UI 测试本身 **0.08s**、实时同步集成测试含真实 `workstation-server` 与流式 fake-omp **~4s**、TLS WSS 安全测试 **~2.7s**）。
  - `verify-e2e.sh` 端到端流程（含隔离 Server 预置自修复与门禁任务、离屏 AppKit 测试宿主增量构建、8 个 `.test.tsx` 用例及 17 张像素截图产出）全程 **约 60s**（其中 7 个核心 E2E 场景约 **48s**）。

## 8. 实测验收结论汇总（全部 AI 自行跑通，零人工参与）

- `cargo test`（`apps/desktop`）：**24 项测试全部通过**（17 单元（含 4 组 Pipeline 轨道映射 + 2 组七套色板 WCAG/零撞色与明暗亮度测试）+ 2 纯 Rust `Headless` UI 交互 + 2 实时推送/流式订阅集成 + 1 真 PTY + 1 UDS 断线重连 + 1 TLS WSS+DPoP+Scope+TOTP 安全集成；另 `workstation-server` 内新增 UTF-8 边界单测通过）。
- `bash apps/desktop/scripts/verify-e2e.sh`：输出 **`ALL_NSH_VERIFICATION_PASSED`**；`App.test.tsx` 1/1 + 离屏 AppKit E2E **7/7 全过**，产出 **17 张像素截图**（全部保存在 `docs/screenshots/nsh/`）。
- 打包与签名：`apps/desktop/scripts/build-app.sh` 用 `workstation-desktop` release 二进制产出 **`dist/desktop/Workstation.app`**（包内可执行文件 `Contents/MacOS/Workstation`，标准 Bundle ID `dev.workstation.superagent`（沿用本机原安装身份），二进制约 **27 MB**，ad-hoc `codesign --verify` 通过，`.app` 二进制 `--self-test` 对临时真实 `workstation-server` 返回 `{"ok":true,"engine":"rust-workstation-server",...}`）。
- `.app` 真实事件循环浸泡测试：以 `--background`（不抢键盘焦点）连接演示 `workstation-server` 连续运行 **10 秒**存活正常，常驻 RSS **约 114 MB**，stderr **零 panic / 零 fatal**，`SIGTERM` 正常退出。
- 仓库全量回归 `bash scripts/verify.sh`：输出 **`ALL_OFFLINE_VERIFICATION_PASSED`**（native Rust 全 workspace 测试、NSH 纯度与测试、NSH `Workstation.app` 打包签名/依赖断言/自测、CLI、Tern Luau 单测/冒烟/类型检查全部通过）。
- 已合入 `main` 并成为仓库唯一桌面客户端，旧 MyGo Go 客户端与 `tools/uivet` 已删除。

---

## 9. 持续 Review 与打磨记录（第二轮，2026-12-30）

本轮对客户端代码、协议对接与交互细节做了一轮深入 Review，修掉了数个影响「实时同步、长期运行稳定性与切换正确性」的实质问题，并完成状态层模块化拆分与体验打磨。

### 9.1 核心漏项补齐：接入实时推送订阅（此前只靠自己拉取）

- **Review 发现**：此前客户端只调 RPC 请求-响应，**从未调用 `bridge.subscribe` / `live.subscribe`**。后果：① Agent 流式输出不经过 `text_delta` 实时气泡；② 外部客户端（CLI / Tern / 另一个 App 窗口）改动任务后，本窗口不会立即刷新，只能等手动点击或重开。
- **协议核实**（对照 `workstation-server/src/server.rs`）：
  - `bridge.subscribe` `afterSeq: 0` 会全量回放历史；catch-up 帧只有 `type` 字段，实时帧同时带 `type` 与 `kind`，载荷含 `taskId` 与 `seq`。
  - `live.subscribe` 每次调用服务端都会生成新 `sub_id`（忽略客户端传入的 `subscriptionId`，重复订阅会重复推流）；`data` 不注入 `_topic`，`text_delta` 载荷只有 `{kind, text}` 不带 `taskId`。
- **修复方案**：
  - 域事件订阅按连接代次 `conn_epoch` 去重：先查 `context.events {taskId, limit:1, tail:true}` 取最新 `seq` 作为 `afterSeq` 游标（零历史回放，服务端补齐间隙增量），再 `bridge.subscribe`。
  - 流式订阅按选中任务使用独立通道名 `workstation_stream:<taskId>` 订阅 `topic = task_stream:<taskId>`，以 `stream_sub_keys`（`"{epoch}:{taskId}"`）去重；断线重连时递增 `conn_epoch` 自动重订；远端 scope 禁止订阅时静默降级。
  - 原 70ms + 150ms 两个 `set_interval` 合并为单个 **110ms `engine_tick`**，统一驱动推送队列消费（`tick_pushes`）、刷新合并器（`tick_refresh_coalescer`）与 **3 秒兜底轮询**（远端禁订阅时仍能跨客户端同步）。
- **实测**：新增 `tests/live_sync_test.rs`（真实 `workstation-server` + 流式 Python `fake-omp`）验证两条链路：
  1. 外部第二个客户端发起新任务，NSH UI 自动出现该任务，实测延迟 **408ms**（远早于 3s 兜底轮询）；
  2. 运行中实时出现 `text_delta` 流式气泡（`"Agent 正在输出…"`），完成后正式消息上屏且流式气泡正确消失。

### 9.2 连接生命周期、资源泄漏与异步乱序竞态修复

- **UDS 连接代数（`conn_gen`）**：旧 socket 读线程迟到的断开回调不再误杀新连接的 writer 或把 `connected` 置回 `false`（有专门单测覆盖）。
- **线程与 fd 泄漏治理**：
  - UDS 生命周期管理线程改持 `Weak<UdsInner>`，打破 `Arc` 自引用导致的线程永不退出；实现 `Drop for UdsClient` -> 幂等 `close_inner()`（关闭写端唤醒阻塞读、立即 fail 全部 `pending` 请求、`on_status(false)` 只回调一次）。
  - WSS 新增 `WsCmd::Close` 与幂等 `close_transport()` / `Drop for WsClient`：切换回 UDS 或关闭客户端时立即发送 WS `Close` 帧退出，不再挂在 Server 上白等最长 25s 心跳超时。
- **异步响应乱序守卫**：为 Diff 加载、胶囊预览、代码文件选择、移动端运行记录与截图选择、MR 列表/详情/Diff 加载统一加上「响应返回时校验当前选中目标仍是发起时的目标」，快速连续点击时旧响应不再覆盖新界面；截图请求用 `last_shot_req` 单调令牌保证只应用最新一次。
- **剔除冗余请求与跨任务串数据**：
  - 删除所有视图都不读取的 `gates` Signal 与 `refresh_gates*` / `gate.list` 冗余轮询。
  - `select_task` 切换任务时立即清空 `diff_files` / `diff_patch` / `stream_text` / `capsule_md` / `mobile_shot_uri` 等任务私有缓存，杜绝切换瞬间闪现上一任务内容。

### 9.3 状态层模块化与纯逻辑抽离

原 1,686 行的单文件 `src/state.rs` 已删除并拆分为：

- `src/state/mod.rs`：`Store` / `StoreInfra` 核心结构、连接管理、推送订阅与 `engine_tick`、通用 RPC helper。
- `src/state/{task,gates,launch,diff_code,mobile_pool,gitlab,settings}.rs`：按领域划分的 `impl Store` 方法（72 个原有公开方法签名逐一核对无丢失），跨模块内部 helper 以 `pub(super)` 收敛可见性。
- `src/store_logic.rs`：纯函数逻辑（推送批次归并 `reduce_push_batch`、侧栏任务优先级排序 `sort_missions_for_sidebar`、全局 `⌘↵` 动作裁决 `resolve_mod_enter_action`），不依赖 UI 类型，全部配单元测试。
- `src/types.rs`：抽出 `deserialize_with = "nd"` 别名消除重复注解噪音；全 crate 统一 `cargo fmt`，`cargo check --all-targets` 0 warning。

### 9.4 交互与视觉细节打磨

- **待审批优先与一键聚焦**：侧栏按 `waiting_gate → 执行中 → 就绪 → 失败 → 完成` 排序（同级按 `updated_at` 降序）；有待审批门禁时侧栏顶部出现琥珀色横幅「`◆ N 个门禁待你裁决 · 一键聚焦`」（`btn-focus-gates`），一键切换门禁筛选。
- **时间线自动跟随**：`task_workspace` 时间线通过 `element_ref` + `effect` 监听消息数变化，新内容到达时平滑滚动到底部（用非响应式 `stored` 记录上次 `(task_id, len)`，不写 Signal，无 effect 自触发告警）。
- **键盘与焦点体验**：
  - 全局 `mod+enter`（`When::Always`）按「Omni 输入 > 新建任务弹窗 > 当前任务插话」优先级智能提交，输入框 placeholder 与快捷键提示同步标注 `⌘↵`。
  - 输入框补 `.focus` 发光描边 ring，按钮补 `.focus_visible` 键盘焦点环；`toggle_btn` 支持响应式 label，开关按钮统一显示 `✓ 已开启…` / `＋ 未开启…`。
- **上下文胶囊自动预览**：首次切到「跨 Harness 胶囊」子标签自动触发 `preview_capsule()`，无需再手动点一次预览。



---

## 10. 品牌标识、Graphite & Ember 视觉重设计与设计交付物（第三轮，2026-12-30）

本轮在 NSH 客户端上从零设计了品牌 Logo、视觉体系、UI 设计稿与可点击交互稿，并已全部落地到 `apps/desktop`：

- **Logo「经纬织梭 Loom W」**：左经线暖岩灰 `#A99B85` + 右纬线琥珀金 `#F2A33B` 连续三折 W，中峰高于两翼。使用可复现的 CoreGraphics 脚本 `apps/desktop/scripts/render-brand-icons.swift` 生成 `AppIcon.icns` 与 PNG；SVG 母版在 `docs/design/brand/`。
- **图标接入**：`build-app.sh` 将 `AppIcon.icns` / `AppIcon.png` 打入 `Contents/Resources` 并写 `CFBundleIconFile = AppIcon`（不设置 `CFBundleIconName`），每次打包自动 ad-hoc 重签；`main.rs` `resolve_app_icon()` 通过 `AppOptions.icon` 保证运行时 Dock 立即显示新图标；`nsh.json` 配置 `"icon"` 覆盖 `nsh run` / `nsh test` 开发宿主。应用内通过 `ui_kit::brand_tile()` / `brand_mark()` 用 `svg()` 渲染实色矢量 Logo（SVG 内不依赖 `<linearGradient>`，保证 NSH SVG 渲染一致）。
- **主题与组件**：`theme.rs` 切换为「墨岩与琥珀 Graphite & Ember」色板（画布 `#131210`、侧栏 `#191815`、卡片 `#1D1C19`、深井 `#0F0E0C`、琥珀主色 `#F2A33B` 配深墨暗字 `#1B1307`、验收青玉 `#3CC98A`、风险珊瑚 `#EF6461`），`THEME_JSON` 同步给 Markdown/DiffView/Editor。`ui_kit.rs` 重构按钮 5 种语义、输入框琥珀焦点环、分段控件、状态胶囊（带小圆点）与卡片/深井样式；替换各视图残留冷蓝硬编码色为暖灰系。
- **界面重构**：标题栏去重复状态胶囊与后缀，Omni 改为搜索框外观触发器，`+ 新建任务` 只保留顶部主按钮；侧栏改为等宽通栏分段筛选、任务行按优先级排序并仅对 `waiting_gate` 显示琥珀胶囊（其余显示相对时间）；工作台头部去卡片盒化，新增**四阶段 Pipeline 轨道**（`store_logic::mission_pipeline` 纯函数 + 4 组单元测试），子标签改为下划线激活样式；Gate 审批卡改为单一琥珀主按钮 + 暖灰次选项 + 珊瑚拒绝与深井命令块；时间线 Agent 消息去框、验收结论改为圆形图标徽章、底部插话 Dock 悬浮化。
- **测试断言兼容**：保留了全部 E2E 与 Headless 测试依赖的 `test_id` 与精确文本（如 `Workstation`、`批准一次`、`◆ N 个门禁待你裁决 · 一键聚焦` / `显示全部`）；顺带修复 `workstation_e2e.test.tsx` 截图目录原先硬编码 `/tmp/workstation-nsh-gallery` 的问题（现读 `WORKSTATION_NSH_SHOTS` 环境变量，已在 `nsh.json` 白名单声明，`verify-e2e.sh` 任意输出目录均可完整通过）。
- **交付物索引**：
  - 高保真 UI 设计稿 HTML：[`../../docs/design/workstation-v2-ui-design.html`](../../docs/design/workstation-v2-ui-design.html)（7 张 1480×940 像素稿已导出至 `docs/design/ui-previews-v2/`）。
  - 可点击交互稿 HTML：[`../../docs/design/workstation-v2-interactive.html`](../../docs/design/workstation-v2-interactive.html)（内嵌状态机模拟、一键自动闭环演示、TOTP/目录池互斥/胶囊/终端/多窗口交互；内嵌 `?selftest=1` 浏览器自测 8 组 24 条断言已全部通过）。
  - 规范文档：[`../../docs/design/workstation-v2-design-system.md`](../../docs/design/workstation-v2-design-system.md)。


---

## 11. 主题色系统设计（Theme System v3：Glacier 默认 + 四套可切换色板）与持久化（第四轮，2026-12-30）

用户反馈「主题色调整下，设计下主题色」后，我们重新审视了上一版 Graphite & Ember 的色板，发现一个关键语义缺陷：**主行动琥珀色 `#F2A33B` 与门禁警告色 `#F2B44A` 色相几乎相同**，使主按钮看起来像警示灯。为此设计并实装了完整的主题色系统：

> **注**：第 11 节记录的是第四轮（仅 4 套暗肤）的实现快照；现行已扩展为 **3 款白肤 + 4 款暗肤共 7 套**，最新设计与计数请以第 12 节为准。

### 11.1 四套色板与恒定语义规则

- **恒定语义**：无论选哪套主题，**琥珀金 `#F2B44A` 只代表门禁/人工裁决**，青玉绿只代表独立验收通过，珊瑚红只代表失败/高危/拒绝。
- **四套预设**（`theme::PALETTES`）：
  - `glacier` **冰川青蓝（新默认）**：画布 `#10151C`、侧栏 `#161D27`、主色 `#38BDF8`（配深海墨字 `#06202E`）；
  - `monochrome` **曜石月白**：纯中性灰 `#131416` + 月白主按钮 `#F0F4FA`（纯墨字 `#111317`），极简黑白灰；
  - `copper` **熔岩暖铜**：暖色进阶，主色改为赤铜橘 `#EE734A`（不再用黄琥珀），金黄 `#F2B44A` 仍归门禁；
  - `violet` **星云紫晶**：明亮薰衣草紫 `#9B8AFB` 配紫岩灰 `#13131A`（区别于旧版深靛蓝 `#6366F1`）。
- **数学级可访问性门禁**：单元测试 `theme::palette_tests::all_four_palettes_meet_wcag_contrast_and_zero_gate_color_collision` 对四套色板断言：主按钮文字对比度 ≥4.5、正文对画布 ≥7.0（AAA）、辅助文字/主色文字/验收文字 ≥4.5，且强制 `accent != warn` 且 `accent != ok`。

### 11.2 运行时架构与持久化

- **`theme.rs` 动态色板**：`Palette` 结构体封装全部 29 个颜色字段（另有 id/name/tagline/desc 四个元数据字段），`ACTIVE_IDX: AtomicUsize` 记录当前索引，`current()` 供 `bg()`/`accent()`/`tone_color()` 等全部访问函数读取；`theme_json()` 用当前色板动态生成 JSON 并 `set_tokens`，原生 Markdown/DiffView/Editor 同步换肤。原先散落在各视图里的暖褐色硬编码 hex（如 `0x2F2A22`、`0x262420`、`0x11100E`）已替换为 `track_bg()`/`seg_active()`/`btn_sec()`/`sub_card()`/`chip_bg()`/`modal_bg()` 等色板访问函数，因此换主题没有局部残留旧底色。
- **即时整树刷新**：`Store` 新增 `theme_epoch: Signal<u64>`、`theme_id: Signal<String>`、`theme_modal_open: Signal<bool>`。`set_theme_preset(id)` 写入色板与持久化文件后递增 `theme_epoch`；`lib.rs` 根节点用 `each` 以 epoch 字符串为 key 渲染 `app_shell`——epoch 改变触发 `app_shell` 整棵子树卸载并按新色板重新挂载，静态颜色与响应式颜色 100% 同步刷新。
- **持久化**：写入 `~/.workstation/desktop-theme`；`App()` 启动先调 `theme::init_from_storage()` 再 `apply_dark_theme()`。测试隔离环境变量 `WORKSTATION_THEME_FILE`（已加入 `nsh.json` 的 `process.env` 白名单）可指定其它路径，`verify-e2e.sh` 为所有测试传入隔离目录文件，绝不改动用户真实主题配置。
- **UI 入口**：`views/theme_picker.rs` 复用组件——① 标题栏 `btn-theme-picker` 按钮弹出 `modal-theme`（4 行带原生 UI 原语绘制的迷你工作台预览卡，点行立即换肤并关闭）；② 设置页第一张卡 `外观主题与性能` 内嵌列表（点击不换页不关闭列表，可连续对比，实时显示 `当前主题：...` 与 `使用中` 徽标）。

### 11.3 验证结果（本轮实跑）

- `cargo test`（`apps/desktop`，`--test-threads=1`）：**24 项全部通过**，`cargo check --all-targets` 0 警告。
- `bash apps/desktop/scripts/verify-e2e.sh`：新增 `e2e/theme_presets.test.tsx` 2 个平台测试（在真实 AppKit 离屏宿主上连切 4 套主题截图、再开一个全新 App 实例验证读到上一实例持久化的 `星云紫晶` 后重置回 `glacier`），连同原有 `App.test.tsx` 与主 E2E 共 **10/10 平台场景通过**；脚本额外断言 `desktop-theme` 最终内容为 `glacier` 以及 7 张主题截图存在，输出 `ALL_NSH_VERIFICATION_PASSED`。主画廊 17 张截图已全部更新为默认「冰川青蓝」主题，4 套主题原图归档在 `docs/screenshots/nsh/themes/`。
- HTML 交互稿自测扩为 **9 组 27 条断言**（新增主题 CSS 变量切换断言），无头 Chrome 实测 `SELFTEST_PASS`。设计稿 HTML 与交互稿 HTML 均已默认使用冰川青蓝并支持 4 套主题切换。


---

## 12. 白肤浅色皮肤（3 款）与原生 `Appearance::Light` 落地（第五轮，2026-12-30）

在 4 套暗肤基础上，新增 3 款完整白肤（浅色皮肤），主题选择器改为「白肤 · 浅色皮肤」+「暗肤 · 深色皮肤」分组列表：

- **三款白肤色板**（`PALETTES` 扩充至 7 款，`DEFAULT_IDX` 显式指向 `glacier` 保持默认暗肤不变）：
  - `porcelain` **瓷白冰川蓝**（白肤推荐）：画布 `#F5F8FC` 冷瓷白、卡片 `#FFFFFF`、主色 `#1C74D4` 冰川蓝配纯白字；
  - `ivory` **暖玉青碧**：纸感暖白 `#F8F5EF`、主色 `#0E7C6B` 青碧配纯白字；
  - `frost` **霜白曜石**：霜白 `#F7F8FA`、炭黑 `#1D222B` 主按钮配白字（与暗肤 `monochrome` 互为镜像）。
- **浅底层级与语义映射**：
  - `Palette` 新增 `is_light: bool`、`gate_bg: u32`、`code_fg: u32` 三个字段；`gate_card_bg()` 改为读取色板 `gate_bg`（白肤奶油底 `#FFF7E4`/`#FFF6DF`，暗肤 `#211D14`），Gate 命令文字读取 `code_fg()`（替代原硬编码浅米色 `0xEAE0CE`）。
  - `accent` / `accent_soft` / `accent_ink` 角色在白肤下分别映射为「深主色按钮底 / 深主色文字 / 纯白按钮字」，视图代码无需按明暗分支改写法；`warn` 在白肤加深为 `#9C5B00` 深金铜保证浅底对比。
  - 新增 `hover_tint(alpha)`：白肤下输出深色墨雾、暗肤输出白色雾，替换了全部视图里的 `t::ac(0xFFFFFF).opacity(...)` 固定白雾；`border()` / `hairline()` 在白肤提高 alpha 使浅底分隔线清晰；Pipeline Pending 节点底色改 `chip_bg()`。
- **原生 `Appearance::Light` 联动**：
  - `theme::apply_dark_theme()` 更名 `apply_active_theme()`（同步更新 `lib.rs` 与 `headless_ui_test.rs`），根据 `current().is_light` 调用 `set_color_scheme(Appearance::Light / Dark)` 并 `set_tokens`。`set_active_by_id` 改调 `apply_active_theme()`，保证切换白肤时原生窗口 `NSWindow.appearance` 切为 Aqua（红绿灯按钮原生浅色样式）、`DiffView` 与 Markdown 渲染浅底配色。
  - `main.rs` 启动在 `run_app` 前调 `init_from_storage()` 并按 `current().is_light` 选择初始 `AppOptions.appearance`，防止保存白肤的用户启动瞬间闪黑。
  - 顺带修掉 `titlebar.rs` 在上轮清理中遗漏的 4 处硬编码深色 hex（连接胶囊 `0x23201B`、Omni 搜索框 `0x11100E` 等，首轮白肤实拍时曾显示为黑底胶囊），现全部读取 `chip_bg()` / `track_bg()` / `btn_sec()`。
- **选择器与设置页分组**：`views/theme_picker.rs` 列表按 `p.is_light` 分成两组并加分组标题，弹窗加宽至 780px、列表区 590px 固定高度 + `scroll()` 支持平滑滚动；迷你预览缩略图使用各自色板的 `p.gate_bg` 与配色；弹窗在浅肤下本身也呈白色原生外观（有专门实拍验证）。
- **测试与实像素验证**：
  - `theme.rs` 色板测试扩充为对全部 7 套断言对比度（新增 `warn/gate_bg`、`code_fg/well`、`bad_soft/card` 三组 ≥4.5 断言）并新增 `light_skins_have_bright_surfaces_and_dark_text_and_dark_skins_stay_dark` 亮度极性测试；`cargo test` **24 项全部通过**。
  - `e2e/theme_presets.test.tsx` 扩展为连切 7 套主题截图，包含白肤下的会话 Markdown、白肤下的原生 `DiffView`（`theme-08-porcelain-diff.png`）、白肤激活时的浅色选择器弹窗（`theme-11-picker-light-modal.png`），外加跨实例持久化测试——平台测试仍为 **10 个场景全部通过**，`verify-e2e.sh` 输出 `ALL_NSH_VERIFICATION_PASSED` 并断言 12 张主题截图全部存在。原生主题画廊 `docs/screenshots/nsh/themes/index.html` 已更新为白肤优先的 12 图结构。
  - HTML 设计稿与交互稿均同步内置 7 套色板（交互稿主题变量只写到 `#proto-app` 作用域，不污染外层评审工具栏；`still=1` 禁用过渡与 `backdrop-filter` 保证确定性截图），交互稿浏览器自测保持 9 组、断言增至 **29 条全部通过**。


---

## 13. 动态工作流 DAG 与核心链路治理落地（2026-12-30 最新一轮）

本轮把工作流从「固定内置两节点、启动一次跑完」升级为 **人在回路可持续演进的动态 DAG（L1）**，并修复了核心链路审查中的一批 P0/P1/P2 问题（相关审查报告已核销归档于 Git 历史）。

### 13.1 桌面端新增能力（100% Rust + NSH 原生控件，主题色全部走 `t::*` 色板）

1. **「工作流 DAG」子页升级（`src/views/context_panel.rs`）**：
   - 顶栏展示实时图版本 `图 vN`、并发上限胶囊（`1/2/3/4/6/8 路`，对应 `wf-mp-1` 等 test_id）、`+ 添加节点`（`btn-wf-add-node`）与 `刷新`（`btn-wf-refresh`）。
   - 每张节点卡展示类型胶囊、标题、`尝试 N` 状态胶囊、依赖 chips、mono 命令块或 Goal 摘要、验收/执行摘要，以及按节点状态矩阵展示的动作按钮：
     - `打开子任务 →` / `wf-open-child-<nodeId>`（保留子任务跳转）；
     - 运行中子任务 `插话纠偏`（`wf-steer-<nodeId>`，跳转子任务会话直接 steer）；
     - `编辑`（`wf-edit-<nodeId>`，`pending`/`failed`/`done`/`skipped`/`cancelled` 可见）；
     - `重跑`（`wf-retry-<nodeId>`，`done`/`failed`/`skipped`/`waiting_gate`/`cancelled` 可见）；
     - `移除`（`wf-remove-<nodeId>`，非 `running` 可见）。
   - 非工作流任务显示空态说明与 `以工作流模式新建任务`（`btn-wf-new-workflow`，自动打开 Composer 并选中 `workflow` 模式）；若任务有运行时 `workflowNodes` 仍照常展示。
   - **旧后台降级兼容**：若连接的常驻 `workstation-server` 尚未升级到含新 RPC 的版本（返回 `METHOD_NOT_FOUND`），DAG 页显示琥珀色提示条，自动降级为基于 `workstation.mission.workflowNodes` 的只读节点卡片视图，不报错、不闪退。运行 `make install-local` 重启后台服务后即解锁完整编辑。
2. **两个新弹窗（`src/views/modals.rs`）**：
   - 节点编辑弹窗 `modal-wf-node`：节点 ID（新建可填可空自动生成，编辑态只读展示）、标题（`input-wf-node-title`）、类型 `wf-kind-command`/`wf-kind-agent`、命令 `input-wf-node-command`、Goal `input-wf-node-goal`、依赖 chips（`wf-dep-chip-<id>`，点选切换且过滤当前编辑节点防自依赖）+「接在末端之后」（`wf-deps-tail`）/「并行起点」（`wf-deps-root`）快捷按钮、编辑态「保存后立即重跑」开关（`wf-toggle-rerun`）、保存按钮 `btn-wf-save-node`（`btn-cancel-wf-node` 取消）。保存失败时弹窗保持打开、草稿不丢。
   - 移除确认弹窗 `modal-wf-remove`：展示被删节点 ID 与本地计算的 `bypass` 下游接线影响预览文本，底部 `取消`（`btn-cancel-wf-remove`）与 `确认移除并接线`（`btn-wf-confirm-remove`）。
3. **门禁备注输入与子门禁父工作台直接裁决（`src/views/task_workspace.rs`、`src/state/gates.rs`）**：
   - `workstation.mission` 新增 `childOpenGates`：当子任务弹出预算/权限/输入门禁时，父工作台顶部置顶区在父门禁下方显示 `子任务门禁 · 可直接在此裁决，无需进入子任务`（test_id `child-gates-banner`）并列出每张可交互 `gate_card`。门禁数量提示也合并计算 `open_gates + child_open_gates`。
   - 门禁卡对 `input_request` 与 `verify_required` 类型自动渲染备注输入框（test_id `input-gate-note-<gateId>`），点击选项按钮时通过 `resolve_gate_with_note` 把文本作为 `note` 一并传给 `gate.resolve`。这同时补齐了此前桌面端 `input_request` 无法输入自定义文本的问题，以及新 `verify_required`「补充命令后重验」的命令输入入口。
4. **状态管理（`src/state/workflow_edit.rs` 新增，`src/types.rs` 扩展）**：
   - `WorkflowNode` 扩展可选字段 `dependsOn`/`goal`/`command`/`locked`；新增 `WfGraphResp`（对应 `workflow.getGraph`）与 `Mission.childOpenGates`。
   - `refresh_workflow_graph` 拉取合并后的图节点（拓扑字段 + 运行态字段合并，启动前尚未生成运行时行的节点也能立即显示为 `pending`）。`refresh_ledger` 在工作流任务下自动触发图刷新（DAG 子标签打开或首次加载时），切任务时清空旧图缓存，避免串台。

### 13.2 实现过程中发现并修复的两个真实并发缺陷（重要架构经验）

1. **关闭弹窗连带取消后续刷新 RPC（NSH `Owner` 生命周期陷阱）**：
   - 症状：在节点编辑弹窗点保存后，toast 已显示「已保存（图 v2）」、弹窗已关闭，但 DAG 列表仍停留在旧节点与 `图 v1`；`Headless` 测试稳定复现。
   - 根因：NSH `spawn` 创建的 future 绑定在 `Owner::current()` 上（`removable_cleanup` 挂在该 owner 上）。保存回调先执行 `wf_node_modal_open.set(false)` 关闭了弹窗，随后回调内再调用 `rpc_silent` 嵌套 `spawn` 发起后续 `workflow.getGraph`，这些嵌套任务被挂在了正在销毁/随外层结束的弹窗组件 owner 下，在首次 poll 前就被取消。
   - 修复：`src/state/mod.rs` 新增 `rpc_spawn`（`Owner::detached().run(|| spawn(future))`），把 `state/` 下全部 8 处 Store 级 RPC 网络任务（`rpc_do`、`rpc_silent`、`resolve_gate`、`submit_step_up`、设置/资源页请求等）统一放到 detached Owner 下运行——网络请求的生命周期属于 Store，不应随某个按钮或弹窗的销毁而被取消。这一改动同时根治了「新建任务弹窗关闭后首次刷新偶发不触发」「TOTP 提权弹窗关闭后自动重试门禁偶发丢失」等同类潜在问题。
2. **乱序返回的旧图快照覆盖新图**：
   - 为防慢请求或并发轮询中较早发出的 `workflow.getGraph` 响应后到达而覆盖刚完成 mutation 的新图，`StoreInfra` 新增 `wf_graph_req_seq: AtomicU64`：每次发起 `refresh_workflow_graph` 递增序号，回调里仅当 `my_seq == current_seq` 且 `selected_id` 未变时才写入信号。

### 13.3 桌面端测试与实像素验证结果（本轮实跑）

- **Rust 测试（`cargo test --manifest-path apps/desktop/Cargo.toml -- --test-threads=1`）**：**28/28 全部通过**，`cargo check --all-targets` **0 警告**。
  - 单元测试 **20** 项：原 17 项（含 7 套色板对比度/亮度等）+ 新增 `state::workflow_edit` 3 项（依赖列表 toggle 去重、bypass 移除接线预览文案、节点状态中文标签）。
  - 集成测试 **8** 项：原 7 项（2 纯 Rust Headless、2 实时推送同步、1 PTY、1 UDS 重连、1 TLS WSS+DPoP+TOTP 安全）+ 新增 `tests/workflow_dynamic_ui_test.rs` 1 项全链路 Headless 测试（带状态 MockTransport 模拟真实 `workflow.getGraph`/`workflow.mutate`，验证：父 `verify_required` 门禁备注透传 `note`、子预算门禁在父工作台直接裁决、打开 DAG 页新增节点并收到 `addNode` payload、注入一次 `VERSION_CONFLICT` 后弹窗不关闭且提示「草稿已保留」、第二次保存成功且提交 payload 中 `node.title` 保留原输入、移除确认后卡片消失且 `ops[0]` 为 `bypass`）。
- **真实 AppKit 离屏 E2E（`bash apps/desktop/scripts/verify-e2e.sh`）**：输出 **`ALL_NSH_VERIFICATION_PASSED (screenshots: 21 ...)`**。
  - 平台测试 **11/11 通过**：`App.test.tsx` 1/1 + `workstation_e2e.test.tsx` 7/7 + `theme_presets.test.tsx` 2/2 + 新增 `workflow_dynamic_e2e.test.tsx` 1/1（在真实 `workstation-server` 与真实 AppKit 窗口上：选中预置 `autoStart:false` 的三态工作流 → 弹窗添加 `dyn_check` 节点 → 自动启动并共享集成目录跑完全部 3 个节点到 `done` → 打开移除预览弹窗确认 `bypass` 移除 → 点击卡片 `重跑` 使 `impl` 进入 `尝试 2`）。
  - 截图：**21 张主截图**（新增 `18-dynamic-wf-add-modal.png`、`19-dynamic-wf-after-add-done.png`、`20-dynamic-wf-remove-preview.png`、`21-dynamic-wf-after-remove-and-retry.png`）+ `themes/` 下 **12 张主题截图**，全部归档在 `docs/screenshots/nsh/`。新增截图已逐张肉眼复核（无遮挡、主题色一致、绿色状态胶囊正常）。
- **HTML 交互稿同步**：`docs/design/workstation-v2-interactive.html` 在「计划与上下文」下新增「动态 DAG 工作流」子页（本地模拟增删改、依赖 chip 切换、`bypass` 接线预览、循环依赖整批拒绝且原图不变、`done` 追加只跑新节点、重跑目标节点、并发上限调整），浏览器自测扩为 **10 组 40 条断言**，无头 Chrome 实测输出 `SELFTEST_PASS — 全部 10 组交互流程断言通过（共 40 条断言）`；支持直达参数 `?state=dag&still=1`。
