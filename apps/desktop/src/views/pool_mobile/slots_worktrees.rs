use crate::state::Store;
use crate::theme as t;
use crate::types::{PoolSlot, WorktreeEntry, status_label_zh, status_tone};
use crate::ui_kit as k;
use crate::ui_kit::card;
use nsh_core::prelude::*;

pub(super) fn pool_slots_section(st: Store) -> View {
    let st_im = st.clone();
    let st_list = st.clone();
    let st_empty = st.clone();
    view()
        .flex_1()
        .h_full()
        .flex_col()
        .gap(px(12.0))
        .child(
            card()
                .p(px(14.0))
                .flex_col()
                .gap(px(8.0))
                .child(k::heading(crate::ui_copy::POOL_IMPORT_HEADING, 12.5))
                .child(
                    view()
                        .flex_row()
                        .items_end()
                        .gap(px(8.0))
                        .child(
                            k::labeled_text_field(
                                "工程目录路径",
                                st.pool.pool_path,
                                crate::ui_copy::POOL_PATH_PLACEHOLDER,
                                "input-pool-path",
                                false,
                                34.0,
                            )
                            .flex_1(),
                        )
                        .child(k::btn(
                            "导入槽位",
                            k::BtnKind::Primary,
                            "btn-import-pool",
                            move || {
                                st_im.import_pool();
                            },
                        )),
                ),
        )
        .child(
            card().flex_1().h_full().child(
                scroll().w_full().h_full().child(
                    view()
                        .flex_col()
                        .gap(px(8.0))
                        .p(px(12.0))
                        .child(when(
                            move || st_empty.resources().get().pool_slots.is_empty(),
                            || {
                                k::empty_state(
                                    "",
                                    "暂无并行目录池槽位",
                                    "在上方输入工程目录并点击「导入槽位」即可启用并行隔离池",
                                )
                                .into_element()
                            },
                        ))
                        .child(each(
                            move || st_list.resources().get().pool_slots,
                            |p: &PoolSlot| p.id.clone(),
                            |item: ReadSignal<PoolSlot>, _| -> AnyElement {
                                pool_slot_row(&item.get()).into_element()
                            },
                        )),
                ),
            ),
        )
}

fn pool_slot_row(slot: &PoolSlot) -> View {
    let s = slot.clone();
    let lease = s
        .holder_task_id
        .as_ref()
        .map(|t| format!("占用任务：{t}"))
        .unwrap_or_default();
    let has_lease = !lease.is_empty();
    card()
        .p(px(12.0))
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            view()
                .flex_col()
                .gap(px(4.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(k::text_label(
                            if s.label.is_empty() {
                                s.id.clone()
                            } else {
                                s.label.clone()
                            },
                            12.8,
                            t::text(),
                        ))
                        .child(k::pill(
                            if s.project_mode.is_empty() {
                                "目录".to_string()
                            } else {
                                s.project_mode.clone()
                            },
                            "accent",
                        )),
                )
                .child(k::mono_label(s.root_path, 11.0, t::text_muted()))
                .when(has_lease, move |v| {
                    v.child(k::text_label(lease.clone(), 11.0, t::accent_soft()))
                }),
        )
        .child(k::pill(status_label_zh(&s.state), status_tone(&s.state)))
}

pub(super) fn worktrees_section(st: Store) -> View {
    let st_prune = st.clone();
    let st_ref = st.clone();
    let st_empty = st.clone();
    let st_list = st.clone();
    let st_row = st.clone();
    view()
        .flex_1()
        .h_full()
        .flex_col()
        .gap(px(12.0))
        .child(
            card()
                .p(px(14.0))
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    view()
                        .flex_col()
                        .gap(px(4.0))
                        .child(k::heading("Git Worktrees · 独立任务工作树与清理", 12.8))
                        .child(k::text_label(
                            "管理单仓任务自动创建的隔离工作树；存在未提交或领先提交的目录受脏状态保护，需显式强制移除",
                            11.2,
                            t::text_muted(),
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(k::btn_small(
                            "Prune 清理元数据",
                            k::BtnKind::Secondary,
                            "btn-worktree-prune",
                            move || {
                                st_prune.prune_worktrees();
                            },
                        ))
                        .child(k::btn_small(
                            "刷新",
                            k::BtnKind::Ghost,
                            "btn-worktree-refresh",
                            move || {
                                st_ref.refresh_resources();
                            },
                        )),
                ),
        )
        .child(
            card().flex_1().h_full().child(
                scroll().w_full().h_full().child(
                    view()
                        .flex_col()
                        .gap(px(8.0))
                        .p(px(12.0))
                        .child(when(
                            move || st_empty.resources().get().worktrees.is_empty(),
                            || {
                                k::empty_state(
                                    "",
                                    "暂无活跃或孤立 Git Worktree",
                                    "单仓任务以 worktree 模式运行时会自动在此展示，归档或删除时自动清理干净目录",
                                )
                                .into_element()
                            },
                        ))
                        .child(each(
                            move || st_list.resources().get().worktrees,
                            |w: &WorktreeEntry| w.path.clone(),
                            move |item: ReadSignal<WorktreeEntry>, _| -> AnyElement {
                                worktree_row(&item.get(), st_row.clone()).into_element()
                            },
                        )),
                ),
            ),
        )
}

fn worktree_row(wt: &WorktreeEntry, st: Store) -> View {
    let w = wt.clone();
    let title = if w.orphan {
        "孤立 Worktree（无关联任务）".to_string()
    } else {
        let name = w
            .task_title
            .as_deref()
            .filter(|s| !s.is_empty())
            .or(w.task_id.as_deref())
            .unwrap_or("未命名任务");
        match w.task_id.as_deref() {
            Some(tid) if tid != name => format!("{name} ({tid})"),
            _ => name.to_string(),
        }
    };
    let (state_label, state_tone) = if !w.exists {
        ("目录已缺失".to_string(), "warn")
    } else if w.clean {
        ("干净".to_string(), "ok")
    } else if w.dirty_count > 0 && w.ahead_of_repo_head > 0 {
        (
            format!("未提交 {} · 领先 {}", w.dirty_count, w.ahead_of_repo_head),
            "warn",
        )
    } else if w.dirty_count > 0 {
        (format!("未提交 {}", w.dirty_count), "warn")
    } else {
        (format!("领先 {} 提交", w.ahead_of_repo_head), "warn")
    };
    let repo_label = w
        .repo_root
        .as_deref()
        .map(|r| format!("源仓库：{r}"))
        .unwrap_or_default();
    let has_repo = !repo_label.is_empty();
    let can_open = w.exists;
    let needs_force = w.exists && !w.clean;

    let open_path = w.path.clone();
    let st_open = st.clone();
    let rm_path = w.path.clone();
    let rm_tid = w.task_id.clone();
    let st_rm = st.clone();

    card()
        .p(px(12.0))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(
            view()
                .flex_1()
                .flex_col()
                .gap(px(4.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(k::text_label(title, 12.6, t::text()))
                        .child(k::pill(state_label, state_tone))
                        .when(w.orphan, |v| v.child(k::pill("孤立", "bad"))),
                )
                .child(k::mono_label(w.path, 11.0, t::text_muted()))
                .when(has_repo, move |v| {
                    v.child(k::mono_label(repo_label.clone(), 10.5, t::text_sec()))
                }),
        )
        .child(
            view()
                .flex_none()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .when(can_open, move |v| {
                    let p = open_path.clone();
                    let s = st_open.clone();
                    v.child(k::btn_small(
                        "Finder 打开",
                        k::BtnKind::Ghost,
                        "btn-worktree-row-open",
                        move || {
                            s.open_path_in_finder(&p);
                        },
                    ))
                })
                .child(k::btn_small(
                    if needs_force {
                        "强制移除"
                    } else {
                        "移除"
                    },
                    if needs_force {
                        k::BtnKind::Danger
                    } else {
                        k::BtnKind::Secondary
                    },
                    if needs_force {
                        "btn-worktree-row-force-remove"
                    } else {
                        "btn-worktree-row-remove"
                    },
                    move || {
                        st_rm.remove_worktree(&rm_path, rm_tid.as_deref(), needs_force);
                    },
                )),
        )
}
