mod gate;
mod labels;
#[cfg(test)]
mod tests;

pub use gate::{
    GateChoiceAction, GateChoiceGroups, format_gate_resolved_timeline, format_gate_resolved_toast,
    format_gate_summary, gate_choice_label, gate_choice_scope_hint, is_broad_auto_allow,
    is_deny_choice, is_high_or_critical_risk, is_single_use_allow, partition_gate_choices,
    risk_class_label, risk_class_tone,
};
pub use labels::{
    format_connection_error, format_rpc_error, format_verify_run_notice, gitlab_token_source_label,
    mr_state_label, mr_state_tone, policy_add_rule_error_message, transport_kind_label,
};

pub const STATUS_LOCAL_CONNECTED: &str = "本地服务已连接";
pub const STATUS_REMOTE_CONNECTED: &str = "远程服务已连接";
pub const STATUS_LOCAL_CONNECTING: &str = "正在连接本地服务…";
pub const STATUS_REMOTE_CONNECTING: &str = "正在连接远程服务…";
pub const STATUS_LOCAL_DISCONNECTED: &str = "本地服务未连接";
pub const STATUS_REMOTE_DISCONNECTED: &str = "远程服务连接已断开";
pub const STATUS_CONNECTING: &str = STATUS_LOCAL_CONNECTING;
pub const STATUS_SHORTCUTS: &str = "⌘K 快速派发 · ⌘B 侧栏 · ⌘N 新建任务";

pub const STEER_INPUT_PLACEHOLDER: &str = "给 Agent 输入补充指令或纠偏…";
pub const TASK_GOAL_PLACEHOLDER: &str = "输入任务目标：背景、约束、验收标准…";

pub const POOL_IMPORT_HEADING: &str = "导入本地工程目录到并行池";
pub const POOL_PATH_PLACEHOLDER: &str = "输入本地工程目录路径，例如 ~/workspace/my-project";
pub const POOL_IMPORT_EMPTY_NOTICE: &str = "请输入要导入的本地工程目录路径";
pub const WORKFLOW_SCHEME_PLACEHOLDER: &str = "例如 MyApp";

// Workflow Studio plain-Chinese copy registry (zero raw schema keys or protocol acronyms)
pub const STUDIO_FIELD_TPL_SEARCH: &str = "搜索模板";
pub const STUDIO_FIELD_GRAPH_NAME: &str = "工作流名称";
pub const STUDIO_FIELD_MAX_PARALLEL: &str = "最大并发节点数";
pub const STUDIO_FIELD_NODE_TITLE: &str = "节点标题";
pub const STUDIO_FIELD_NODE_ID: &str = "内部节点标识";
pub const STUDIO_FIELD_NODE_ID_HINT: &str =
    "用于连线依赖与模板变量引用的唯一标识；改名时会自动同步更新全部上下游引用。";
pub const STUDIO_FIELD_NODE_KIND: &str = "节点类型";
pub const STUDIO_FIELD_NODE_CWD: &str = "工作目录（留空则继承父任务目录，支持相对路径）";
pub const STUDIO_FIELD_NODE_TIMEOUT: &str = "超时时间（秒，10–14400，留空使用默认值）";
pub const STUDIO_FIELD_PROTECTED_PATHS: &str = "受保护文件路径（每行一个相对路径）";
pub const STUDIO_FIELD_NODE_GOAL: &str = "节点目标（支持 {{goal}} 引用总目标）";
pub const STUDIO_FIELD_NODE_NOTES: &str = "编排备注（附加到子任务说明中）";
pub const STUDIO_FIELD_VERIFY_COMMANDS: &str = "独立验收命令（每行一条，留空继承父任务）";
pub const STUDIO_FIELD_DRIVER: &str = "执行引擎";
pub const STUDIO_FIELD_DRIVER_CUSTOM: &str = "自定义执行引擎";
pub const STUDIO_FIELD_DRIVER_PLACEHOLDER: &str = "自定义执行引擎标识（留空继承父任务）";
pub const STUDIO_FIELD_AUTONOMY: &str = "自治档位";
pub const STUDIO_FIELD_COMMAND: &str = "执行命令（留空按下方顺序继承）";
pub const STUDIO_FIELD_FALLBACK_VERIFY: &str = "备选验收命令（每行一条）";
pub const STUDIO_FIELD_FALLBACK_VERIFY_PLACEHOLDER: &str = "执行命令为空时依次运行这些命令";
pub const STUDIO_FIELD_COMMAND_ORDER_HINT: &str = "命令查找顺序：节点执行命令 → 节点备选验收命令 → 父任务验收命令 → 目录自动探测（四者皆空时实例预检将阻断运行）。";
pub const STUDIO_FIELD_MOBILE_PLATFORM: &str = "目标平台";
pub const STUDIO_FIELD_MOBILE_ID_ANDROID: &str = "Package Name（应用包名）";
pub const STUDIO_FIELD_MOBILE_ID_IOS: &str = "Bundle ID（应用标识）";
pub const STUDIO_FIELD_MOBILE_ID_PLACEHOLDER: &str = "例如 com.example.app";
pub const STUDIO_FIELD_MOBILE_BUILD: &str = "构建命令（留空自动探测工程）";
pub const STUDIO_FIELD_MOBILE_STEPS: &str = "界面断言与操作步骤（每行一条）";
pub const STUDIO_FIELD_GATE_GOAL: &str = "审批说明（门禁详情与放行标准）";
pub const STUDIO_FIELD_GATE_HINT: &str = "执行到本节点时向父任务发起人工审批门禁：• 批准通过 → 本节点完成并放行下游；• 知情跳过 → 记录审计日志并放行下游；• 驳回 → 整个工作流标记为失败并终止。审批等待期间不阻塞无依赖的并行分支。";
pub const STUDIO_FIELD_AUTO_RETRY: &str = "失败后自动重试次数（免人工干预自愈）";
pub const STUDIO_FIELD_ON_FAILURE: &str = "重试耗尽后的失败策略";
pub const STUDIO_FIELD_ON_FAILURE_HINT: &str =
    "门禁=等待人工裁决（可重试/跳过/标失败/取消）；跳过=不阻塞下游；终止=直接标记工作流失败。";
pub const STUDIO_TOGGLE_OPTIONAL: &str = "可选节点";

pub const STUDIO_MODAL_SAVE_CATEGORY: &str = "分类";
pub const STUDIO_MODAL_SAVE_DESC: &str = "描述";
pub const STUDIO_MODAL_SAVE_TAGS: &str = "标签（逗号分隔，便于检索）";
pub const STUDIO_MODAL_PUBLISH_NOTE: &str = "版本备注（记录本次改动内容与原因）";
pub const STUDIO_MODAL_LAUNCH_SUBTITLE: &str = "把当前画布的编排图作为初始工作流创建新任务；智能体节点目标中的 {{goal}} 会自动替换为下方总目标";
pub const STUDIO_MODAL_LAUNCH_GOAL: &str =
    "任务总目标 *（自动填充 {{goal}}，也是子节点共享的整体上下文）";
pub const STUDIO_MODAL_LAUNCH_CWD: &str = "工程目录";
pub const STUDIO_MODAL_LAUNCH_VERIFY: &str =
    "父任务独立验收命令（每行一条；未单独配置命令的节点将继承）";
pub const STUDIO_MODAL_APPLY_SUBTITLE: &str =
    "服务端按当前线上图执行原子合并（删除节点自动桥接上下游、版本冲突保护、单事务生效）";
pub const STUDIO_MODAL_MERGE_SUBTITLE: &str =
    "双方修改已完成字段级三方合并；剩余分歧绝不静默丢弃，请逐项选择保留哪一侧";

pub const STUDIO_DIAG_FOOTER_HINT: &str = "保存草稿允许暂时存在警告；发布版本或「保存并运行」前会阻断所有错误。实例模式下的命令节点若未配置执行命令且无父级验收命令将报阻断错误。";

pub fn studio_validation_code_label(code: &str) -> &'static str {
    match code.trim() {
        "empty_graph" => "空工作流",
        "too_many_nodes" => "节点数量超限",
        "invalid_max_parallel" => "并发上限无效",
        "high_parallelism" => "并发度偏高",
        "invalid_node_id" => "节点标识无效",
        "duplicate_node_id" => "节点标识重复",
        "invalid_kind" => "节点类型无效",
        "invalid_timeout" => "超时配置无效",
        "invalid_auto_retry" => "自动重试次数无效",
        "invalid_on_failure" => "失败策略无效",
        "self_dependency" => "节点自依赖",
        "dangling_dependency" => "缺失前置节点",
        "cycle_dependency" => "循环依赖",
        "command_inherits_verify" => "继承验收命令",
        "command_missing_command" => "缺少执行命令",
        "agent_goal_default" => "使用默认目标",
        "mobile_no_steps" => "使用默认移动验收",
        "approval_no_notes" => "建议补充审批说明",
        "no_independent_verify" => "缺少独立验收节点",
        "disconnected_graph" => "存在独立子图",
        "parallel_cwd_contention" => "同目录并发互斥",
        "isolated_child_workspace" => "独立隔离目录",
        "dag_invalid" => "拓扑结构无效",
        _ => "校验提示",
    }
}

pub const DPOP_DESCRIPTION: &str = "设备私钥仅保存在本机受保护目录中，远程 Token 与设备公钥指纹绑定（沿用既有设备密钥，已签发 Token 继续有效）。";
pub const GITLAB_DESCRIPTION: &str =
    "凭证仅以受保护方式保存在本机服务端，仅允许在本机连接下修改凭证。";
pub const GITLAB_SAVED_NOTICE: &str = "GitLab 配置已保存。";
pub const APPEARANCE_DESCRIPTION: &str =
    "浅色 3 款 + 深色 4 款（点击立即切换主题并自动记忆，浅/深色系统外观同步切换）";
pub const DEV_DIAGNOSTICS_DESCRIPTION: &str =
    "默认关闭。开启后可查看渲染帧率面板、本地 UDS 路径与引擎构建信息，用于排障。";
pub const ENGINE_BUILD_DETAILS: &str = "桌面端版本：workstation-desktop 1.0.0 · 原生渲染引擎";

pub const MR_STATE_FILTERS: &[(&str, &str)] = &[
    ("opened", "进行中"),
    ("merged", "已合并"),
    ("closed", "已关闭"),
    ("all", "全部"),
];
