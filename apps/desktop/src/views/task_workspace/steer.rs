use crate::state::{DesktopIntent, Store};
use crate::theme as t;
use crate::ui_kit as k;
use crate::ui_kit::card;
use crate::views::attachments;
use nsh_core::prelude::*;

pub(super) fn steer_composer(st: Store) -> View {
    use workstation_desktop_core::ComposerTarget;
    let st_send = st.clone();
    let st_m = st.clone();
    let st_s = st.clone();
    let st_i = st.clone();
    let st_chips = st.clone();
    let st_picker = st.clone();
    let st_bar = st.clone();

    card()
        .w_full()
        .p(px(11.0))
        .bg(t::modal_bg())
        .border_color(t::modal_border())
        .rounded(px(14.0))
        .shadow_lg()
        .flex_col()
        .gap(px(8.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(k::text_label("插话纠偏 / 追加需求", 11.5, t::text_sec()))
                        .child(k::select_pills(
                            &[("auto", "自动"), ("steer", "引导"), ("interrupt", "打断")],
                            st.steer_mode(),
                            move |v| st_m.dispatch(DesktopIntent::SetSteerMode(v)),
                            "steer-mode-",
                        )),
                )
                .child(
                    text(move || {
                        let l = st_s.ledger().get();
                        let q = &l.steer_queue;
                        k::sh(workstation_desktop_core::format_steer_queue_status(
                            q.turn_in_flight,
                            q.queued_count,
                        ))
                    })
                    .text_size(px(10.5))
                    .font_family("SF Mono, Menlo, monospace")
                    .text_color(t::text_muted()),
                ),
        )
        .child(attachments::composer_attachment_chips(
            st_chips,
            ComposerTarget::Steer,
        ))
        .child(attachments::composer_mention_picker(
            st_picker,
            ComposerTarget::Steer,
        ))
        .child({
            let st_slash_cond = st.clone();
            let st_slash_list = st.clone();
            let st_slash_insert = st.clone();
            let st_slash_run = st.clone();
            when(
                move || {
                    let input = st_slash_cond.mission.steer_text.get();
                    if !workstation_desktop_core::is_slash_command_input(&input) {
                        return false;
                    }
                    let cmds = st_slash_cond.task_commands().get();
                    !workstation_desktop_core::filter_slash_commands(&cmds, &input).is_empty()
                },
                move || {
                    let sl = st_slash_list.clone();
                    let si = st_slash_insert.clone();
                    let sr = st_slash_run.clone();
                    k::well()
                        .w_full()
                        .p(px(8.0))
                        .flex_col()
                        .gap(px(4.0))
                        .test_id("slash-command-picker")
                        .child(k::text_label(
                            "Slash 命令（点击填充或直接执行）",
                            10.6,
                            t::text_muted(),
                        ))
                        .child(each(
                            move || {
                                let input = sl.mission.steer_text.get();
                                let cmds = sl.task_commands().get();
                                workstation_desktop_core::filter_slash_commands(&cmds, &input)
                                    .into_iter()
                                    .take(8)
                                    .cloned()
                                    .collect::<Vec<_>>()
                            },
                            |c: &workstation_desktop_core::SlashCommandMeta| c.command.clone(),
                            move |item: ReadSignal<workstation_desktop_core::SlashCommandMeta>,
                                  _|
                                  -> AnyElement {
                                let cmd = item.get();
                                let cmd_ins = cmd.clone();
                                let cmd_run = cmd.clone();
                                let s_ins = si.clone();
                                let s_run = sr.clone();
                                let badge = if cmd.source == "workspace" {
                                    "工作区"
                                } else {
                                    "内置"
                                };
                                let row_tid = format!("slash-cmd-{}", cmd.name);
                                let run_tid = format!("btn-run-slash-{}", cmd.name);
                                let ins_tid = format!("btn-insert-slash-{}", cmd.name);
                                view()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .px(px(8.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(t::border().opacity(0.16))
                                    .test_id(&row_tid)
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.0))
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .child(
                                                text(cmd.command.clone())
                                                    .text_size(px(12.0))
                                                    .font_family("SF Mono, Menlo, monospace")
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(t::accent()),
                                            )
                                            .child(k::text_label(badge, 10.2, t::text_muted()))
                                            .child(
                                                text(cmd.description.clone())
                                                    .text_size(px(11.3))
                                                    .text_color(t::text_sec())
                                                    .flex_1(),
                                            ),
                                    )
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(k::btn_small(
                                                "填充",
                                                k::BtnKind::Ghost,
                                                &ins_tid,
                                                move || s_ins.select_slash_command(&cmd_ins, false),
                                            ))
                                            .child(k::btn_small(
                                                "执行",
                                                k::BtnKind::Secondary,
                                                &run_tid,
                                                move || s_run.select_slash_command(&cmd_run, true),
                                            )),
                                    )
                                    .into_element()
                            },
                        ))
                        .into_element()
                },
            )
        })
        .child(
            view()
                .flex_row()
                .items_end()
                .gap(px(8.0))
                .child(view().flex_1().child(k::labeled_text_field(
                    "补充指令或纠偏内容",
                    st_i.mission.steer_text,
                    crate::ui_copy::STEER_INPUT_PLACEHOLDER,
                    "input-steer",
                    true,
                    52.0,
                )))
                .child(k::btn(
                    "发送指令",
                    k::BtnKind::Primary,
                    "btn-send-steer",
                    move || {
                        st_send.submit_steer();
                    },
                )),
        )
        .child(attachments::composer_attachment_toolbar(
            st_bar,
            ComposerTarget::Steer,
        ))
}
