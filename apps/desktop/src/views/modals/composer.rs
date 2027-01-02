use crate::state::{DesktopIntent, Store};
use crate::theme as t;
use crate::ui_kit as k;
use nsh_core::prelude::*;

pub(super) fn new_task_composer(st: Store) -> AnyElement {
    let st_dismiss = st.clone();
    k::modal_card(
        st.composer_open(),
        "modal-new-task",
        720.0,
        620.0,
        move || st_dismiss.close_composer(),
        move || {
            let st_c1 = st.clone();
            let st_cancel = st.clone();
            let st_submit = st.clone();
            let st_busy = st.clone();
            let st_m = st.clone();
            let st_i = st.clone();
            let st_mode = st.clone();
            let st_model_opts = st.clone();
            let st_model_set = st.clone();
            let st_reason_set = st.clone();
            let st_adv_lbl = st.clone();
            let st_adv_bg = st.clone();
            let st_adv_set = st.clone();
            let st_adv_cond = st.clone();
            let st_adv_body = st.clone();

            let fields = view()
                .flex_col()
                .gap(px(11.0))
                .p(px(20.0))
                .child(crate::views::attachments::composer_attachment_chips(
                    st.clone(),
                    workstation_desktop_core::ComposerTarget::NewTask,
                ))
                .child(crate::views::attachments::composer_mention_picker(
                    st.clone(),
                    workstation_desktop_core::ComposerTarget::NewTask,
                ))
                .child(k::labeled_text_field_with(
                    "任务目标 Goal *",
                    st_m.launch.launch_goal,
                    crate::ui_copy::TASK_GOAL_PLACEHOLDER,
                    "input-goal",
                    true,
                    90.0,
                    |i| i.auto_focus(true),
                ))
                .child(crate::views::attachments::composer_attachment_toolbar(
                    st.clone(),
                    workstation_desktop_core::ComposerTarget::NewTask,
                ))
                .child(k::labeled_text_field(
                    "工程目录 CWD（留空默认当前目录）",
                    st_i.launch.launch_cwd,
                    "/Users/you/Git/project",
                    "input-cwd",
                    false,
                    34.0,
                ))
                .child(recent_repo_picker(st.clone(), "composer-repo-"))
                .child(option_row(
                    "运行模式",
                    k::select_pills(
                        &[
                            ("autonomy", "自主闭环"),
                            ("workflow", "工作流 DAG"),
                            ("session", "会话"),
                        ],
                        st.launch_mode(),
                        move |v| st_mode.dispatch(DesktopIntent::SetLaunchMode(v)),
                        "launch-mode-",
                    ),
                ))
                .child(option_row("先规划再执行", {
                    let st_pm_lbl = st.clone();
                    let st_pm_bg = st.clone();
                    let st_pm_set = st.clone();
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(k::toggle_btn(
                            move || {
                                if st_pm_lbl.launch_plan_mode().get() {
                                    "✓ Plan First（只读规划，审批后修改）".to_string()
                                } else {
                                    "Plan First（关闭 · 直接执行）".to_string()
                                }
                            },
                            move || st_pm_bg.launch_plan_mode().get(),
                            "btn-launch-plan-mode",
                            move || st_pm_set.dispatch(DesktopIntent::ToggleLaunchPlanMode),
                        ))
                        .child(k::text_label(
                            "开启后先只读分析并生成计划，经批准后再允许写入文件",
                            11.0,
                            t::text_muted(),
                        ))
                }))
                .child(when(
                    {
                        let sig = st.launch_mode();
                        move || sig.get() == "workflow"
                    },
                    {
                        let cb = st.clone();
                        move || {
                            crate::views::studio_modals::composer_workflow_tpl_picker(cb.clone())
                                .into_element()
                        }
                    },
                ))
                .child(option_row(
                    "模型预设",
                    k::select_pills_dynamic(
                        move || {
                            let acp = st_model_opts.launch.launch_acp_cmd.get();
                            let drv = if !acp.trim().is_empty() {
                                acp
                            } else {
                                st_model_opts.launch_driver().get()
                            };
                            workstation_desktop_core::model_presets_for_driver(&drv)
                        },
                        st.launch.launch_model.read_only(),
                        move |v| st_model_set.set_launch_model(v),
                        "launch-model-",
                    ),
                ))
                .child(k::labeled_text_field(
                    "自定义模型 ID（留空沿用驱动默认）",
                    st.launch.launch_model,
                    "例如 anthropic/claude-opus-4-1 或 gpt-5.3-codex",
                    "input-launch-model",
                    false,
                    34.0,
                ))
                .child(option_row(
                    "推理强度",
                    k::select_pills(
                        &[
                            ("", "默认"),
                            ("low", "Low"),
                            ("medium", "Medium"),
                            ("high", "High"),
                        ],
                        st.launch_reasoning_effort(),
                        move |v| st_reason_set.set_launch_reasoning_effort(v),
                        "launch-reasoning-",
                    ),
                ))
                .child(view().flex_row().pt(px(2.0)).child(k::disclosure_btn(
                    move || {
                        if st_adv_lbl.composer_advanced_open().get() {
                            "▾ 收起高级选项（验收命令、保护路径、隔离、自主级别、驱动、移动端）"
                                .to_string()
                        } else {
                            "▸ 高级选项（验收命令、隔离、自主级别、驱动、移动端）".to_string()
                        }
                    },
                    move || st_adv_bg.composer_advanced_open().get(),
                    "btn-composer-advanced",
                    move || {
                        st_adv_set.dispatch(DesktopIntent::ToggleComposerAdvanced);
                    },
                )))
                .child(when(
                    move || st_adv_cond.composer_advanced_open().get(),
                    move || {
                        let st_a = st_adv_body.clone();
                        let st_iso = st_adv_body.clone();
                        let st_auto = st_adv_body.clone();
                        let st_drv = st_adv_body.clone();
                        let st_ml = st_adv_body.clone();
                        view()
                            .flex_col()
                            .gap(px(11.0))
                            .p(px(12.0))
                            .rounded(px(10.0))
                            .bg(t::card_alt())
                            .border(px(1.0))
                            .border_color(t::border())
                            .child(k::labeled_text_field(
                                "独立验证命令 Verify Commands（每行或 ; 分隔）",
                                st_adv_body.launch.launch_verify,
                                "./verify.sh\ncargo test --workspace",
                                "input-verify",
                                true,
                                52.0,
                            ))
                            .child(k::labeled_text_field(
                                "保护路径 Protected Paths（防篡改测试脚本）",
                                st_adv_body.launch.launch_protected,
                                "verify.sh, guard.spec",
                                "input-protected",
                                false,
                                34.0,
                            ))
                            .child(option_row(
                                "工作区隔离",
                                k::select_pills(
                                    &[
                                        ("auto", "自动"),
                                        ("in-place", "原地"),
                                        ("worktree", "Worktree"),
                                        ("pool", "并行目录池"),
                                    ],
                                    st_adv_body.launch_iso(),
                                    move |v| st_iso.dispatch(DesktopIntent::SetLaunchIso(v)),
                                    "launch-iso-",
                                ),
                            ))
                            .child(option_row(
                                "自主级别",
                                k::select_pills(
                                    &[("A1", "A1 保守"), ("A2", "A2 标准"), ("A3", "A3 高度自主")],
                                    st_adv_body.launch_auto(),
                                    move |v| st_auto.dispatch(DesktopIntent::SetLaunchAuto(v)),
                                    "launch-auto-",
                                ),
                            ))
                            .child(option_row("Harness 驱动", {
                                let st_drv_opts = st_drv.clone();
                                let st_drv_p = st_drv.clone();
                                crate::views::shell::driver_picker(
                                    st_drv_p,
                                    move || st_drv_opts.driver_options(false),
                                    st_adv_body.launch_driver(),
                                    move |v| st_drv.dispatch(DesktopIntent::SetLaunchDriver(v)),
                                    "launch-driver-",
                                )
                            }))
                            .child(k::labeled_text_field(
                                "自定义 ACP 命令（可选）",
                                st_a.launch.launch_acp_cmd,
                                "例如 codex-acp（填写后走 acp:<cmd>）",
                                "input-acp-cmd",
                                false,
                                34.0,
                            ))
                            .child(when(
                                {
                                    let st_ml_c = st_ml.clone();
                                    move || {
                                        st_ml_c.supports_feature(
                                            workstation_desktop_core::DesktopFeature::MobileLaunch,
                                        )
                                    }
                                },
                                move || mobile_launch_section(st_ml.clone()).into_element(),
                            ))
                            .into_element()
                    },
                ));

            view()
                .flex_col()
                .h(px(580.0))
                .child(k::modal_header(
                    "新建 Super-agent 任务",
                    "发送目标，Agent 自主设计、实现、运行独立验证并自修复直至验收通过",
                    move || st_c1.close_composer(),
                    "btn-close-composer",
                ))
                .child(
                    view()
                        .flex_1()
                        .h_full()
                        .child(scroll().w_full().h_full().child(fields)),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px(px(20.0))
                        .py(px(14.0))
                        .border_t(px(1.0))
                        .border_color(t::border())
                        .child(k::live_status().flex_1().child(when(
                            move || st_busy.launch_busy().get(),
                            || {
                                k::text_label(
                                    "正在派发任务并启动 Super-agent 循环…",
                                    11.5,
                                    t::accent_soft(),
                                )
                                .into_element()
                            },
                        )))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(k::btn(
                                    "取消",
                                    k::BtnKind::Secondary,
                                    "btn-cancel-composer",
                                    move || {
                                        st_cancel.close_composer();
                                    },
                                ))
                                .child(k::btn_loading(
                                    "启动 Super-agent",
                                    "正在启动…",
                                    st.launch_busy(),
                                    k::BtnKind::Primary,
                                    "btn-launch-submit",
                                    move || {
                                        st_submit.launch_from_composer();
                                    },
                                )),
                        ),
                )
                .into_element()
        },
    )
}

pub(super) fn mobile_launch_section(st: Store) -> View {
    let st_on_bg = st.clone();
    let st_on_lbl = st.clone();
    let st_on_set = st.clone();
    let st_cond = st.clone();
    let st_body = st.clone();
    view()
        .flex_col()
        .gap(px(8.0))
        .child(view().flex_row().child(k::disclosure_btn(
            move || {
                if st_on_lbl.launch_mobile_on().get() {
                    "✓ 已附带移动端构建与 UI 验证".to_string()
                } else {
                    "＋ 附带移动端构建安装与 UI 验证".to_string()
                }
            },
            move || st_on_bg.launch_mobile_on().get(),
            "toggle-launch-mobile",
            move || {
                st_on_set.dispatch(DesktopIntent::ToggleLaunchMobile);
            },
        )))
        .child(when(
            move || st_cond.launch_mobile_on().get(),
            move || {
                let st_p_set = st_body.clone();
                let st_p_sel = st_body.clone();
                let st_a = st_body.clone();
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(k::field_label("目标平台").flex_none())
                            .child(k::select_pills_labeled(
                                "目标平台",
                                &[("ios", "iOS"), ("android", "Android")],
                                st_p_sel.launch_mobile_plat(),
                                move |v| {
                                    st_p_set.dispatch(DesktopIntent::SetLaunchMobilePlatform(v))
                                },
                                "launch-mplat-",
                            )),
                    )
                    .child(
                        k::labeled_text_field_inline(
                            "断言文本",
                            st_a.launch.launch_mobile_assert,
                            "留空仅启动并截图",
                            "input-launch-mobile-assert",
                            32.0,
                        )
                        .flex_1(),
                    )
                    .into_element()
            },
        ))
}

pub(super) fn option_row(label: &str, control: View) -> View {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(k::field_label(label.to_string()).w(px(86.0)).flex_none())
        .child(
            view()
                .flex_1()
                .flex_row()
                .justify_end()
                .child(control.label(label.to_string())),
        )
}

pub(super) fn recent_repo_picker(st: Store, id_prefix: &'static str) -> AnyElement {
    let st_cond = st.clone();
    let st_body = st.clone();
    when(
        move || !st_cond.recent_repo_candidates().is_empty(),
        move || {
            let st_list = st_body.clone();
            let st_chip = st_body.clone();
            view()
                .w_full()
                .flex_col()
                .gap(px(5.0))
                .child(k::text_label(
                    "最近工程目录（点击快速选择）",
                    10.8,
                    t::text_muted(),
                ))
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(6.0))
                        .child(each(
                            move || st_list.recent_repo_candidates(),
                            |p: &String| p.clone(),
                            move |item: ReadSignal<String>, idx: ReadSignal<usize>| -> AnyElement {
                                let path = item.get();
                                let label = std::path::Path::new(&path)
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .map(|name| format!("{name} ({path})"))
                                    .unwrap_or_else(|| path.clone());
                                let tid = format!("{id_prefix}{}", idx.get());
                                let p_sel = path.clone();
                                let p_bg = path.clone();
                                let p_bd = path.clone();
                                let p_tx = path.clone();
                                let p_press = path.clone();
                                let st_sel = st_chip.clone();
                                let st_bg = st_chip.clone();
                                let st_bd = st_chip.clone();
                                let st_tx = st_chip.clone();
                                let st_pr = st_chip.clone();
                                k::interactive_row(&tid, move || st_pr.select_recent_repo(&p_press))
                                    .flex_row()
                                    .items_center()
                                    .min_h(px(k::MIN_POINTER_TARGET_PX))
                                    .px(px(9.0))
                                    .py(px(4.0))
                                    .rounded(px(7.0))
                                    .border(px(1.0))
                                    .selected(move || {
                                        st_sel.launch.launch_cwd.get().trim() == p_sel
                                    })
                                    .bg(move || {
                                        if st_bg.launch.launch_cwd.get().trim() == p_bg {
                                            t::accent().opacity(0.18)
                                        } else {
                                            t::card_alt()
                                        }
                                    })
                                    .border_color(move || {
                                        if st_bd.launch.launch_cwd.get().trim() == p_bd {
                                            t::accent()
                                        } else {
                                            t::border()
                                        }
                                    })
                                    .child(
                                        text(label)
                                            .text_size(px(11.0))
                                            .font_family("SF Mono, Menlo, monospace")
                                            .text_color(move || {
                                                if st_tx.launch.launch_cwd.get().trim() == p_tx {
                                                    t::accent_soft()
                                                } else {
                                                    t::text_sec()
                                                }
                                            })
                                            .number_of_lines(1),
                                    )
                                    .into_element()
                            },
                        )),
                )
                .into_element()
        },
    )
    .into_element()
}
