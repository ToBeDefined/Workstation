use super::*;

pub(crate) fn mcp_servers_card(st: Store) -> View {
    let st_ref = st.clone();
    let st_transport = st.clone();
    let st_is_stdio = st.clone();
    let st_is_http = st.clone();
    let st_stdio_fields = st.clone();
    let st_http_fields = st.clone();
    let st_editing = st.clone();
    let st_cancel = st.clone();
    let st_save = st.clone();
    let st_stat = st.clone();
    let st_empty = st.clone();
    let st_list = st.clone();
    let st_toggle = st.clone();
    let st_edit = st.clone();
    let st_del = st.clone();

    card()
        .p(k::Space::Xl.to_points())
        .flex_col()
        .gap(Metric::InsetField.points())
        .test_id("mcp-servers-card")
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(k::heading("MCP Servers 工具注册表", 14.0))
                .child(k::btn_small(
                    "刷新列表",
                    k::BtnKind::Ghost,
                    "btn-refresh-mcp-servers",
                    move || st_ref.load_mcp_servers(),
                )),
        )
        .child(k::text_label(
            "为 ACP 会话注册 stdio、HTTP 或 SSE MCP 服务器；stdio 仅允许在本地 UDS 通道管理，环境变量与请求头在读取时自动脱敏。",
            11.3,
            Paint::Hint.color(),
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(Metric::InsetField.points())
                .child(k::select_pills(
                    &[
                        ("stdio", "stdio (本地命令)"),
                        ("http", "HTTP"),
                        ("sse", "SSE"),
                    ],
                    st.mcp_transport(),
                    move |v| st_transport.set_mcp_transport(v),
                    "mcp-transport-",
                )),
        )
        .child(
            view()
                .flex_row()
                .items_end()
                .gap(k::Space::Md.to_points())
                .child(
                    k::labeled_text_field(
                        "服务器名称",
                        st.settings.mcp_name,
                        "例如 filesystem 或 docs-mcp",
                        "input-mcp-name",
                        false,
                        34.0,
                    )
                    .flex_1(),
                )
                .child(
                    k::labeled_text_field(
                        "工作区作用域（留空为全局）",
                        st.settings.mcp_workspace,
                        "/path/to/workspace",
                        "input-mcp-workspace",
                        false,
                        34.0,
                    )
                    .flex_1(),
                ),
        )
        .child(when(
            move || st_is_stdio.mcp_transport().get() == "stdio",
            move || {
                let sf = st_stdio_fields.clone();
                view()
                    .flex_col()
                    .gap(k::Space::Md.to_points())
                    .child(
                        view()
                            .flex_row()
                            .items_end()
                            .gap(k::Space::Md.to_points())
                            .child(
                                k::labeled_text_field(
                                    "启动命令 (command)",
                                    sf.settings.mcp_command,
                                    "例如 npx 或 /usr/local/bin/mcp-server",
                                    "input-mcp-command",
                                    false,
                                    34.0,
                                )
                                .flex_1(),
                            )
                            .child(
                                k::labeled_text_field(
                                    "命令参数 (args，空格分隔)",
                                    sf.settings.mcp_args,
                                    "-y @modelcontextprotocol/server-filesystem .",
                                    "input-mcp-args",
                                    false,
                                    34.0,
                                )
                                .flex_1(),
                            ),
                    )
                    .child(k::labeled_text_field(
                        "环境变量（每行 KEY=VALUE，已脱敏值将自动保留）",
                        sf.settings.mcp_env,
                        "API_KEY=...",
                        "input-mcp-env",
                        true,
                        48.0,
                    ))
                    .into_element()
            },
        ))
        .child(when(
            move || st_is_http.mcp_transport().get() != "stdio",
            move || {
                let hf = st_http_fields.clone();
                view()
                    .flex_col()
                    .gap(k::Space::Md.to_points())
                    .child(k::labeled_text_field(
                        "服务 URL (http:// 或 https://)",
                        hf.settings.mcp_url,
                        "https://mcp.example.com/v1",
                        "input-mcp-url",
                        false,
                        34.0,
                    ))
                    .child(k::labeled_text_field(
                        "HTTP 请求头（每行 Header: Value，已脱敏值将自动保留）",
                        hf.settings.mcp_headers,
                        "Authorization: Bearer ...",
                        "input-mcp-headers",
                        true,
                        48.0,
                    ))
                    .into_element()
            },
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(k::Space::Md.to_points())
                .child(k::btn(
                    "保存 MCP 服务器",
                    k::BtnKind::Primary,
                    "btn-save-mcp-server",
                    move || st_save.save_mcp_server(),
                ))
                .child(when(
                    move || !st_editing.mcp_edit_id().get().is_empty(),
                    move || {
                        let sc = st_cancel.clone();
                        k::btn_small(
                            "取消编辑",
                            k::BtnKind::Ghost,
                            "btn-cancel-mcp-edit",
                            move || sc.cancel_edit_mcp_server(),
                        )
                        .into_element()
                    },
                )),
        )
        .child(k::text_label_dyn(
            move || k::sh(st_stat.mcp_status().get()),
            11.3,
            Paint::Secondary.color(),
        ))
        .child(k::divider())
        .child(when(
            move || st_empty.mcp_servers().get().is_empty(),
            || {
                k::text_label(
                    "暂无已注册 MCP 服务器。添加后将在启动或恢复 ACP 会话时自动注入。",
                    11.5,
                    Paint::Hint.color(),
                )
                .into_element()
            },
        ))
        .child(
            view()
                .flex_col()
                .gap(k::Space::Sm.to_points())
                .test_id("mcp-servers-list")
                .child(each(
                    move || st_list.mcp_servers().get(),
                    |s: &crate::types::McpServerEntry| s.id.clone(),
                    move |item: ReadSignal<crate::types::McpServerEntry>, _| -> AnyElement {
                        let srv = item.get();
                        let srv_toggle = srv.clone();
                        let srv_edit = srv.clone();
                        let sid = srv.id.clone();
                        let st_t = st_toggle.clone();
                        let st_e = st_edit.clone();
                        let st_d = st_del.clone();

                        let transport_badge = srv.transport.to_uppercase();
                        let status_badge = if srv.enabled { "已启用" } else { "已停用" };
                        let status_tone = if srv.enabled { "ok" } else { "muted" };
                        let target = if srv.transport == "stdio" {
                            let cmd = srv.command.clone().unwrap_or_default();
                            if srv.args.is_empty() {
                                cmd
                            } else {
                                format!("{} {}", cmd, srv.args.join(" "))
                            }
                        } else {
                            srv.url.clone().unwrap_or_default()
                        };
                        let scope_desc = srv
                            .workspace_root
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .map(|ws| format!("工作区: {ws}"))
                            .unwrap_or_else(|| "全局".to_string());
                        let meta_line = if srv.secret_count > 0 {
                            format!("{scope_desc} · {} 项密钥已脱敏", srv.secret_count)
                        } else {
                            scope_desc
                        };
                        let row_tid = format!("mcp-server-row-{}", srv.id);
                        let toggle_tid = format!("btn-toggle-mcp-{}", srv.id);
                        let edit_tid = format!("btn-edit-mcp-{}", srv.id);
                        let del_tid = format!("btn-delete-mcp-{}", srv.id);
                        let toggle_label = if srv.enabled { "停用" } else { "启用" };

                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(Metric::InsetField.points())
                            .px(Metric::InsetField.points())
                            .py(k::Space::Md.to_points())
                            .rounded(Metric::CornerControl.points())
                            .bg(Paint::Outline.color().opacity(0.18))
                            .border(Metric::StrokeOutline.points())
                            .border_color(Paint::Outline.color())
                            .test_id(&row_tid)
                            .child(
                                view()
                                    .flex_col()
                                    .gap(Metric::InsetCompact.points())
                                    .flex_1()
                                    .min_w(k::Space::None.to_points())
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap(k::Space::Sm.to_points())
                                            .child(
                                                text(srv.name.clone())
                                                    .text_size(Metric::TypeControl.points())
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(Paint::Body.color()),
                                            )
                                            .child(
                                                view()
                                                    .px(k::Space::Sm.to_points())
                                                    .py(Metric::InsetTight.points())
                                                    .rounded(Metric::CornerSmall.points())
                                                    .bg(Paint::Action.color().opacity(0.14))
                                                    .child(
                                                        text(transport_badge)
                                                            .text_size(Metric::TypeMicro.points())
                                                            .text_color(Paint::Action.color()),
                                                    ),
                                            )
                                            .child(
                                                view()
                                                    .px(k::Space::Sm.to_points())
                                                    .py(Metric::InsetTight.points())
                                                    .rounded(Metric::CornerSmall.points())
                                                    .bg(Paint::StatusSurface(status_tone).color())
                                                    .child(
                                                        text(status_badge)
                                                            .text_size(Metric::TypeMicro.points())
                                                            .text_color(Paint::Status(status_tone).color()),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        text(target)
                                            .text_size(Metric::TypeHint.points())
                                            .font_family("SF Mono, Menlo, monospace")
                                            .text_color(Paint::Secondary.color()),
                                    )
                                    .child(k::text_label(meta_line, 10.6, Paint::Hint.color())),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(k::Space::Sm.to_points())
                                    .child(k::btn_small(
                                        toggle_label,
                                        k::BtnKind::Ghost,
                                        &toggle_tid,
                                        move || st_t.toggle_mcp_server(&srv_toggle),
                                    ))
                                    .child(k::btn_small(
                                        "编辑",
                                        k::BtnKind::Secondary,
                                        &edit_tid,
                                        move || st_e.edit_mcp_server(&srv_edit),
                                    ))
                                    .child(k::btn_small(
                                        "删除",
                                        k::BtnKind::Danger,
                                        &del_tid,
                                        move || st_d.delete_mcp_server(&sid),
                                    )),
                            )
                            .into_element()
                    },
                )),
        )
}
