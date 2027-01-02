# 02 · 桌面客户端 MVI 状态机与垂直特性切片规范

> 所属总纲：[Workstation 架构与工程约束规范（总纲）](./README.md) · 适用范围：`apps/desktop/`

---

## 1. 原生纯度与物理分层边界（`DSK-01` ~ `DSK-02`）

### `DSK-01` · 零 WebView / 零 JS 引擎红线

- `apps/desktop` 生产代码与产物 `Workstation.app` **必须**保持 100% 纯 Rust + NSH 原生渲染。
- **严禁**引入 `nsh-js`、`quickjs`、`WebKit`、`JavaScriptCore` 或调用 `web_view(...)`。每次修改依赖或源码后由 `scripts/desktop-purity-check.sh` 与 `Guard 1` 自动断言。
- 仓库内 `apps/desktop/e2e/*.test.tsx` 与 `App.test.tsx` 仅作为 NSH 离屏测试驱动脚本使用，**严禁**被打包进生产 `.app`。

### `DSK-02` · 桌面 Workspace 分层职责矩阵

| 层级 / Crate | 核心职责 | 允许依赖 | 严禁依赖与禁止行为 |
| --- | --- | --- | --- |
| **`workstation-desktop-core`** | 纯 Rust MVI 状态机、Reducer、ViewModel 投影、表单校验、请求代次逻辑、快捷键决策与纯数据映射 | `workstation-domain`、`workstation-protocol`、`serde` 等纯库 | 禁 `nsh-*`、`tokio*`、`rusqlite`、`reqwest`、`hyper`、`std::fs`、`std::env`、`SystemTime::now` |
| **`workstation-ui-kit`** | 跨主题设计令牌、L1 布局/原子控件、L2 复合交互控件（详见 [03 规范](./03-ui-design-system-and-component-kit.md)） | `nsh-core`、`nsh-base`（纯 UI 基础库） | 禁任何 `workstation-*` 业务 crate、`tokio*`、`Store`、`rpc::`、`std::fs`、`std::env`、`SystemTime::now` |
| **`workstation-ui-widgets`**（目标独立 crate；过渡期可置于 `apps/desktop/src/widgets/` 纯模块） | L3 领域纯展示卡片（时间线、工具卡、Gate 裁决卡、Pipeline 轨道、Diff 文件项），只收纯 Props 与回调闭包 | `workstation-ui-kit`、只读展示类型 | 禁依赖全局 `Store`、`rpc::`、`tokio`、IO 副作用 |
| **`workstation-desktop`**（薄宿主壳） | 应用入口、窗口挂载、`nsh.json` 能力声明、Signal 投影桥接、后台 `Effect` 执行器（UDS/WSS/DPoP/PTY/通知/主题文件持久化） | 上述层 + `nsh-core` / `nsh-base` / `nsh-platform-macos` + `tokio` | 禁把业务规则写进 `views/`；禁引入 `workstation-server` / `workstation-infrastructure` / `workstation-application` / `nsh-js` / `quickjs` |

---

## 2. 单向 MVI 数据流铁律（`DSK-03`）

以当前已完整落地的 `workflow_studio` 为标准样板，桌面端所有新建与重构功能**必须**严格遵循单向 MVI 闭环：

```mermaid
flowchart LR
    V["View (Presenter / 只读 ViewModel)"]
    R["Reducer (workstation-desktop-core 纯函数)"]
    P["Signal Projector (引擎主线程批量更新)"]
    E["Effect Runner (RPC / Timer / PTY / OS Adapter)"]

    V -- "dispatch(Intent)" --> R
    R -- "新 State (select_vm)" --> P
    P -- "响应式绑定" --> V
    R -- "Vec<Effect>" --> E
    E -- "投递强类型 Event" --> R
```

### 标准 Feature Slice 代码契约骨架

每个功能切片在 `workstation-desktop-core` 中**必须**具备清晰、无 IO、可毫秒级单元测试的契约结构：

```rust
// workstation-desktop-core/src/<feature>/mod.rs（纯 Rust，零 NSH / 零 IO）
pub struct FeatureState { /* 不可变或值语义状态快照 */ }
pub enum FeatureIntent { /* 仅表达用户意图或宿主指令 */ }
pub enum FeatureEvent {
    Intent(FeatureIntent),
    Loaded { req_id: u64, data: FeatureDto },
    Failed { req_id: u64, error: WireErrorPayload },
    Tick { now_ms: u64 }, // 时间永远由外部传入，禁调用 SystemTime::now()
}
pub enum FeatureEffect {
    Fetch { req_id: u64, query: FeatureQuery },
    ShowNotice { tone: NoticeTone, text: String },
}
pub struct FeatureVm { /* 面向视图渲染的只读派生投影 */ }

pub fn reduce(state: &mut FeatureState, event: FeatureEvent) -> Vec<FeatureEffect> { /* ... */ }
pub fn select_vm(state: &FeatureState) -> FeatureVm { /* ... */ }
```

- **强制要求**：Reducer 内部不得执行任何 IO、网络请求、日志落盘或读取系统时钟；所有外部交互统一抽象为返回值 `Vec<FeatureEffect>`，执行结果以 `FeatureEvent` 回到同一 `reduce` 函数裁决。

---

## 3. 垂直特性切片（Feature Slice）与会话隔离（`DSK-04`）

### 3.1 严禁继续膨胀全局上帝对象

- `StoreInfra` 按会话装配运行时依赖。时间线、差异、工作流编辑器、全局搜索、截图与审批分别在 `state/feature_runtime.rs` 管理缓存和异步状态。**严禁**再为新功能向根 `Store` / `StoreInfra` 平铺散装 Signal 或手写 `*_req_seq` 字段。
- 桌面端按垂直特性域组织，推荐切片边界：
  - `mission`（任务列表、时间线、生命周期控制、插话纠偏）
  - `gates`（门禁审批队列、风险确认、远程 TOTP 提权）
  - `diff_review`（Diff 文件树、Hunk 审阅评论、补丁提交）
  - `workflow_studio`（模板工坊、实例画布、三方合并、撤销重做）
  - `pool_mobile`（并行目录池、租约状态、模拟器设备与验证证据）
  - `code_host`（GitLab MR / 未来 GitHub PR）
  - `code_browser`（仓库文件树与只读语法高亮代码预览）
  - `omnibox`（`⌘K` 快速派发与跨任务搜索）
  - `settings`（连接配置、主题偏好、DPoP/Token、MCP 与规则）
- 每个切片独立拥有：`desktop-core` 纯模块 + 宿主页 `Effect` 适配 + 独立 `ViewModel` + 纯 Presenter View。

### 3.2 全局共享缓存 vs 窗口/文档会话态严格分离

桌面端支持主窗口与独立多窗口（Diff 窗、终端窗、看板窗、编排窗）同时运行，**必须**严格区分两类状态生命周期：

| 状态类别 | 存放作用域 | 示例 | 禁止做法 |
| --- | --- | --- | --- |
| **全局共享缓存** | App 级共享容器 | `workstation-server` 连接状态、任务概览列表、目录池状态、主题偏好 | 在单个子窗口销毁时误清全局缓存 |
| **窗口/文档会话态** | 按 Window / Document Session 隔离 | 正在编辑的工作流草稿、Undo/Redo 栈、选中节点、本地确认弹窗、输入框聚焦、筛选关键字 | 做成全局唯一单例，导致主窗口与独立窗口弹窗错位或草稿互相覆盖 |

---

## 4. 线程纪律、防异步乱序与资源回收（`DSK-05` ~ `DSK-07`）

### `DSK-05` · 引擎单线程写 Signal

- 所有 NSH `Signal` **必须**仅在引擎主线程写入。
- 异步 RPC **必须**通过 `spawn` + `blocking` 将网络/UDS 调用放到后台阻塞线程，`.await` 回到引擎线程后投递 `Event` 经 Reducer 统一更新 Signal。
- 后台推送线程（UDS 读线程、WSS actor 线程）**严禁**持有或直接操作 `Signal`；它们只能往无锁 `std::sync::mpsc::Sender` 投递原始推送帧，由引擎主线程节拍器按合并窗口批量消费。

### `DSK-06` · 统一请求代次防异步乱序

- 凡是响应结果依赖“当前选中目标”（任务 ID、文件路径、Diff 目标、搜索词、截图路径、MR 详情）的异步请求，**必须**在发起时生成单调请求令牌（`req_id`）并绑定目标标识。
- 响应 `Event` 回到 Reducer 时，**必须**核对 `req_id` 与当前目标仍匹配，不匹配则直接丢弃，防止快速切换导致旧响应覆盖新界面。
- 新模块**必须**复用通用泛型请求跟踪器（`RequestTracker<K>` 思路：维护按 key 递增的 `seq` 与最新激活 key），**严禁**继续在 `StoreInfra` 中复制粘贴新的 `foo_req_seq: AtomicU64`。

### `DSK-07` · 宿主能力最小权限与资源生命周期

- `apps/desktop/nsh.json` 的 `capabilities` 遵循最小权限原则；**记住 NSH 机制：一旦声明 `capabilities`，包括主窗口在内的所有窗口都必须显式授权**，新增环境变量读取或外部 URL 打开必须显式加入白名单。
- UDS 连接线程应持有 `Weak` 引用避免 `Arc` 循环引用泄漏；WSS 切换或关闭时主动发送 Close 帧退出。
- PTY 会话、后台定时器与流式订阅**必须**绑定组件或窗口 owner 生命周期，在任务切换、弹窗关闭或窗口销毁时幂等 `stop()` / `Drop` 回收，确保零孤儿 shell 进程与零 fd 泄漏。
- 业务弹窗统一采用主窗口/所属窗口内 `.absolute().inset(0)` 覆盖层封装，保证离屏截图、焦点管理与真实窗口行为完全一致。

---

## 5. 插件化工作台注册机制（`DSK-08`）

随着功能模块增多，新增以下扩展入口**应当**通过声明式注册表描述符（Workbench Contribution Descriptor）接入，而不是在 `shell.rs` 或 `task_workspace.rs` 里继续硬编码散落的分支：

- 一级侧栏导航页（`id`、`label`、`icon`、`required_capability`、`render_fn`）
- 任务工作台详情子标签（`id`、`label`、`shortcut_index`、`required_capability`、`render_fn`）
- 独立窗口类型（`kind`、`title`、`default_size`、`session_factory`）
- `⌘K` Omnibox 命令与全局快捷键（显式绑定 `KeyScope` 与 `When::NotEditing / When::Always`，保证中文 IME 组字与输入框编辑不被误劫持）

所有依赖后端版本或远程 Scope 的功能入口，**必须**消费 `workstation_desktop_core::capabilities::CapabilityState` 驱动显隐或禁用提示，**严禁**在视图中通过字符串匹配错误消息来猜功能是否可用。
