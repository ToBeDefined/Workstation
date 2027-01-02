# 03 · UI 设计系统、四层控件库与视图解耦规范

> 所属总纲：[Workstation 架构与工程约束规范（总纲）](./README.md) · 适用范围：`design-system/`、`apps/desktop/crates/workstation-ui-kit/`、`apps/desktop/src/views/`、`clients/tern-plugin/tokens.css`

---

## 1. 核心目标：让“重新设计 UI”只需最小改动

本规范旨在通过**严格的四层 UI 抽象**，把未来可能的 UI 改版彻底隔离在可控边界内：

| 未来 UI 变革类型 | 预期改动范围 | 业务代码影响 |
| --- | --- | --- |
| **视觉风格焕新**（换配色、去边框化、圆角体系、阴影质感、字号与间距密度、按钮/表单皮肤） | **100% 收敛在 L0（`design-system/tokens.json`）与 L1/L2（`workstation-ui-kit`）内部** | 业务视图（`views/`）与 `workstation-desktop-core` **零行代码改动** |
| **信息架构与工作台布局重排**（例如从“左侧栏 + 顶 Tab”改为类 IDE 的“多栏可拖拽 Split / Dock 面板工作台”） | 仅重组顶层 `Shell` 布局骨架与面板插槽 | 功能面板内部 `ViewModel -> Domain Widget / UI-Kit` 与全部状态逻辑 **零改动** |

---

## 2. 四层 UI 架构矩阵（L0 ~ L3 + Presenter Views）

```mermaid
flowchart BT
    L0["L0: Design Tokens (tokens.json -> generated.rs + tokens.css)"]
    L1["L1: Layout & Atomic Primitives (workstation-ui-kit)"]
    L2["L2: Composite Interactive Controls (workstation-ui-kit)"]
    L3["L3: Stateless Domain Widgets (纯 Props + on_action 回调)"]
    VIEW["Presenter Views (仅绑定 ViewModel 并 dispatch Intent)"]

    L0 --> L1
    L1 --> L2
    L2 --> L3
    L3 --> VIEW
    L1 --> VIEW
    L2 --> VIEW
```

> 依赖铁律：严格自底向上单向依赖。下层**严禁**反向感知上层业务；业务视图**严禁**绕过 L0–L2 直接编写裸像素与裸色值样式。

---

## 3. L0：三层语义化 Design Tokens 规范（`TOK-01` ~ `TOK-04`）

### `TOK-01` · 跨端唯一事实源

- [`design-system/tokens.json`](../../design-system/tokens.json) 是桌面端 Rust（`apps/desktop/crates/workstation-ui-kit/src/tokens/generated.rs`）与 Tern 插件 CSS（`clients/tern-plugin/tokens.css`）的**唯一事实源**。
- 修改令牌后**必须**执行 `python3 design-system/sync_tokens.py` 重新生成产物，并通过 `Guard 5` 校验（`--check` + 单元测试）。
- **严禁**手动编辑任何生成文件；**严禁**在视图或 CSS 中绕过令牌硬编码十六进制色值。

### `TOK-02` · 三层令牌演进结构

控件库演进时，令牌体系**必须**按以下三层语义组织，避免“只有色板没有间距/层级/密度”：

1. **Primitive Tokens（基础刻度层）**：
   - 4px 基准间距阶梯（`0, 2, 4, 6, 8, 12, 16, 20, 24, 32, 40, 48`）
   - 字号/行高/字重阶梯与圆角阶梯（`None / Sm / Md / Lg / Full`）
   - 阴影层级、动效时长与弹簧/贝塞尔曲线
2. **Semantic Tokens（语义角色层）**：
   - **表面层级**：`canvas`（主画布）、`sidebar`（导航栏）、`surface`（常规面）、`elevated`（浮层/弹窗）、`sunken`（代码井/输入框底）、`overlay`（遮罩）
   - **文本层级**：`primary`、`secondary`、`muted`、`on_accent`、`code`
   - **边框层级**：`none`、`hairline`、`subtle`、`strong`、`focus`
   - **状态语义色**：`accent`（主行动）、`warn` / `gate`（人工裁决门禁）、`ok`（验证通过）、`bad`（失败/高危）、`info`（辅助信息）
3. **Component & Density Tokens（组件与密度度量层）**：
   - 统一控件高度档位（`Xs / Sm / Md / Lg`）、列表行高、表单项间距、面板默认内边距。
   - 面向未来支持全局密度预设切换（如 `Compact` 紧凑 IDE 密度 vs `Comfortable` 舒展阅读密度），无需改写业务视图。

### `TOK-03` · 语义色永久隔离与无障碍对比度

- **语义色铁律**：品牌主行动色 `accent` 与门禁待裁决色 `warn`（琥珀金）在**所有主题**中**必须**保持显著视觉隔离，绝不混用，确保用户形成“看到琥珀 = 需要人工拍板”的稳定心智。
- **明暗原生联动**：每个浅色/暗色主题**必须**同步设置 `is_light` 并联动原生 `Appearance::Light / Dark`；悬停雾面统一使用自适应 `hover_tint(...)`，**严禁**写死白色或黑色半透明悬停底。
- **对比度门禁**：新增或调整任何主题色板时，正文/次文/主按钮文字与对应底色**必须**满足 WCAG AA 对比度要求，并通过令牌单元测试验证。

### `TOK-04` · 去盒化（De-boxing）与视觉克制纪律

- **严禁**默认给每一层嵌套容器都叠加高对比度 `1px` 实线边框，避免出现“大卡片套小卡片再套描边胶囊”的视觉噪音。
- 界面分区**应当**优先依靠表面明暗层级差（`canvas` ↔ `surface` ↔ `sunken`）与间距留白建立呼吸感；仅在**键盘焦点态、高优待裁决门禁卡、弹层边界**或必须区分的分割线上使用显式边框。

---

## 4. L1 & L2：`workstation-ui-kit` 控件库完备性规范（`UI-01` ~ `UI-04`）

### `UI-01` · 控件库绝对纯度

- `workstation-ui-kit` **严禁**依赖任何 `workstation-*` 业务 crate，**严禁**出现业务领域命名（如 `Task`、`Gate`、`GitLab`、`Workflow`——领域名称归属上层 L3 Widgets 或应用适配器）。
- 控件 API **必须**保持无状态或纯受控（Props + 回调），零 IO、零全局业务状态。

### `UI-02` · L1 布局原语与基础原子标准清单

为彻底消灭业务视图中的裸 `view()` 与硬编码 `px(...)`，`workstation-ui-kit` 补齐并统一以下 L1 原语：

- **语义布局原语**：
  - `VStack` / `HStack` / `Cluster`（自动换行流式组）
  - `SplitPane`（可调分栏容器——为未来多栏 IDE / Dock 工作台重设计预留一等公民能力）
  - `ScrollArea` / `Container` / `Spacer` / `Divider(Hairline | Subtle)`
  - **强制参数约束**：间距 `gap` 与内边距 `padding` **必须**只接受语义枚举（如 `Space::None | Xs | Sm | Md | Lg | Xl`），**严禁**向业务视图暴露裸 `f32` 像素值参数。
- **排版与原子控件**：
  - `Text`（强制使用语义角色 `TextRole::{Display, PageTitle, SectionTitle, Body, BodyStrong, Caption, Code}`，业务层禁写 `.text_size(px(...))`）
  - `Button`（标准 `Variant × Size × State` 矩阵）
  - `IconButton`（**API 层强制要求传入 `accessibility_label` 与 `test_id`**）
  - `Badge / Pill`、`Switch`、`Checkbox`、`Radio`、`Kbd`、`Tooltip`
- **触控/指针热区**：所有可交互控件的最小点击热区**必须** `>= 24×24px`（复用 `tokens::MIN_POINTER_TARGET_PX`）。

### `UI-03` · L2 复合交互控件标准清单

业务页面的重复骨架**必须**沉淀到以下 L2 复合控件中：

- **壳层与导航**：`TitleBarShell`、`PageHeader`、`Toolbar`（内置 `leading / center / trailing` 固定槽位）、`SidebarList`、`NavItem`、`TabBar`、`SegmentedControl`、`StatusBar`。
- **表单编排体系**：`FormSection`、`FormField`（统一封装标签、说明文字、必填标记与校验错误提示，消除弹窗与设置页大量重复代码）、`TextField`、`TextArea`、`SearchInput`、`Select`、`TokenListInput`。
- **容器与状态反馈**：`PanelScaffold`（强制表达 `PanelState::{Idle, Loading, Empty, Error, Ready}` 五态，统一空态、骨架加载与错误重试）、`CalloutBanner`、`ModalOverlay`（主窗口内 `.absolute().inset(0)` 覆盖层标准封装）、`Drawer`、`CommandPaletteShell`、`ToastViewport`。

### `UI-04` · NSH 平台渲染与布局确定性铁律

1. **TitleBar 红绿灯安全避让**：`TitleBarShell` 内部使用 `nsh_base::title_bar()` 的响应式 `insets` 自动避让 macOS 红绿灯；**严禁**在 `title_bar()` 外层直接链式调用 `.px(...)` 覆盖内部避让间距，左右内边距**必须**施加在其内部子容器上。
2. **条件节点与对齐防抖**：NSH 的 `when(...)` 在条件为 `false` 时不产出子节点。**严禁**在依赖子节点分布的 `justify_between` 行内裸放单个可消失的 `when(...)`，否则条件隐藏时右侧按钮组会左跳；**必须**通过 `Toolbar` 固定槽位或常驻 `flex_1` 容器隔离。
3. **动态文本类型收口**：传给 `text(...)` 的动态闭包需产出 `SharedString`；`ui-kit` 控件内部**应当**统一完成转换封装，减少业务视图样板代码。

---

## 5. L3 领域纯展示组件与业务视图禁令（`UI-05` ~ `UI-07`）

### `UI-05` · L3 Domain Widgets 纯 Props 契约

跨页面复用或结构复杂的领域视觉单元（例如：`TimelineTurnCard`、`ToolExecutionCard`、`GateApprovalCard`、`PipelineStepper`、`DiffFileRow`、`ContextMeter`、`StatusPill`）**必须**封装为纯 Props 展示组件：

```rust
// ✅ 合规 L3 Domain Widget：零 Store、零 RPC、纯输入输出，可直接在 UI Gallery 中展示全状态
pub struct GateApprovalCardProps<'a> {
    pub title: &'a str,
    pub risk_label: &'a str,
    pub detail: &'a str,
    pub action_digest: &'a str,
    pub choices: &'a [GateChoiceVm],
    pub submitting: bool,
}

pub fn gate_approval_card(
    props: GateApprovalCardProps<'_>,
    on_choose: impl Fn(&str) + 'static,
) -> View { /* 仅组合 L1/L2 ui-kit 控件 */ }
```

### `UI-06` · 业务 Presenter 视图代码禁令清单

在 `apps/desktop/src/views/` 中编写或重构视图时，**必须**遵守以下铁律：

1. **严禁**调用 `.set(` / `.update(` 直接修改任何 Signal（`workflow_studio/` 与 `studio_modals.rs` 已强制清零；其余文件棘轮只减不增，目标清零）。
2. **严禁**发起 RPC、执行领域计算（如 `compute_local_diff`、`local_validate`、`plan_graph_mutation`）或拼装业务规则。
3. **严禁**直接调用未封装的底层 `nsh_base::input`；**严禁**创建无 `.accessibility_label(...)` 的纯图标/符号按钮。
4. **新建与重构后的业务视图文件，严禁出现裸 `px(...)`、裸十六进制色值 `0x...` 或直接调色板取色 `t::*()`**。若现有控件库缺少所需布局或变体，**必须先在 `workstation-ui-kit` 中抽象通用控件并补充测试，再回到业务视图引用**。

对照示例：

```rust
// ❌ 违规：手搓裸 view() + 裸像素 + 直接取色 + 直接写 Signal + 克隆全局 Store
let st_click = st.clone();
view()
    .flex_row()
    .gap(px(10.0))
    .px(px(14.0))
    .py(px(12.0))
    .bg(t::card())
    .border(px(1.0))
    .border_color(t::border())
    .child(text("标题").text_size(px(13.5)).text_color(t::text()))
    .on_click(move |_| st_click.active_tab.set("diff".into()));

// ✅ 合规：只消费 ViewModel + 语义控件库 + 派发 Intent
ui::surface_panel(SurfaceTone::Default, Pad::Md,
    ui::hstack(Space::Sm)
        .child(ui::text(vm.title, TextRole::SectionTitle))
        .child(ui::button("查看 Diff", BtnVariant::Secondary, "btn-open-diff", move || {
            dispatch(MissionIntent::OpenTab(DetailTab::Diff));
        })),
)
```

### `UI-07` · UI Gallery（独立控件画廊）驱动的改版工作流

- `workstation-ui-kit` 与 L3 Domain Widgets **应当**配套独立的 **UI Gallery（控件画廊视图 + Headless 自动化多主题截图）**，集中渲染全部控件在 `Default / Hover / Disabled / Loading / Error / 长文本截断` 等状态及明/暗预设主题下的真实像素效果。
- **未来重设计 UI 的唯一标准流程**：
  1. 在 `design-system/tokens.json` 调整色板、边框层级、圆角、间距或密度并运行 `sync_tokens.py`。
  2. 在 `workstation-ui-kit`（必要时含 L3 Widgets）调整控件视觉与布局实现。
  3. 在 UI Gallery 中核验全部控件状态与明/暗主题截图、WCAG 对比度与热区测试。
  4. 回归主应用端到端截图；业务视图无需批量手改像素与色值即可全局焕新。
