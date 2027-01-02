use crate::composites::{
    callout_banner, form_field, form_section, page_header, select_pills, text_field_on_change,
    toolbar,
};
use crate::layout::{
    DividerWeight, Space, SurfaceTone, cluster, h_divider, hstack, scroll_area, surface_box, vstack,
};
use crate::patterns::{empty_state, error_state, loading_state};
use crate::primitives::{
    BtnKind, TextRole, btn, btn_loading, btn_small, icon_button, kbd_hint, pill, themed_svg_icon,
    ui_text,
};
use crate::tokens as t;
use nsh_core::prelude::*;
use std::rc::Rc;

/// Standalone pure UI Gallery showcasing L0 tokens, L1 layout/primitives, L2 composites,
/// and five-state panel feedback across every built-in light and dark theme.
pub fn ui_gallery_view(
    active_theme_id: ReadSignal<String>,
    on_select_theme: impl Fn(String) + 'static,
) -> View {
    let on_theme = Rc::new(on_select_theme);
    let sample_input = signal(String::from("https://api.example.local"));
    let sample_choice = signal(String::from("compact"));
    let sample_busy = signal(true);

    let mut theme_buttons = cluster(Space::Sm);
    for palette in t::palettes() {
        let pid = palette.id.to_string();
        let pid_active = pid.clone();
        let cb = on_theme.clone();
        let tid = format!("gallery-theme-{}", palette.id);
        let active_id = active_theme_id;
        let kind = if active_id.get() == pid_active {
            BtnKind::Primary
        } else {
            BtnKind::Secondary
        };
        theme_buttons =
            theme_buttons.child(btn_small(palette.name, kind, &tid, move || cb(pid.clone())));
    }

    let body = vstack(Space::Xxl)
        .w_full()
        .child(page_header(
            "UI Gallery · 控件画廊",
            "集中验证 L0 设计令牌、L1 语义布局与排版、L2 表单与工具栏复合控件及五态反馈",
            hstack(Space::Sm)
                .child(pill("L0–L2", "accent"))
                .child(kbd_hint("UI Kit 2.0"))
                .into_element(),
        ))
        .child(
            surface_box(SurfaceTone::Panel, Space::Lg)
                .w_full()
                .flex_col()
                .gap(Space::Sm.to_points())
                .child(ui_text(
                    "主题皮肤实时切换（3 白肤 + 4 暗肤）",
                    TextRole::SectionTitle,
                ))
                .child(theme_buttons),
        )
        .child(typography_and_surfaces_section())
        .child(buttons_and_badges_section(sample_busy.read_only()))
        .child(composites_section(sample_input, sample_choice))
        .child(panel_states_section());

    surface_box(SurfaceTone::Canvas, Space::None)
        .flex_1()
        .w_full()
        .h_full()
        .flex_col()
        .test_id("ui-gallery-root")
        .child(scroll_area(Space::Xxl).child(body))
}

fn typography_and_surfaces_section() -> View {
    let roles = vstack(Space::Xs)
        .child(ui_text("Display · 展示级标题", TextRole::Display))
        .child(ui_text("PageTitle · 页面主标题", TextRole::PageTitle))
        .child(ui_text("SectionTitle · 分区标题", TextRole::SectionTitle))
        .child(ui_text("BodyStrong · 强调正文", TextRole::BodyStrong))
        .child(ui_text("Body · 常规阅读正文", TextRole::Body))
        .child(ui_text("Caption · 辅助说明与标签", TextRole::Caption))
        .child(ui_text("Muted · 次要元信息", TextRole::Muted))
        .child(ui_text(
            "Code · fn render(props: Props) -> View",
            TextRole::Code,
        ));

    let tones = cluster(Space::Md)
        .child(tone_swatch("Canvas", SurfaceTone::Canvas))
        .child(tone_swatch("Sidebar", SurfaceTone::Sidebar))
        .child(tone_swatch("Panel", SurfaceTone::Panel))
        .child(tone_swatch("Elevated", SurfaceTone::Elevated))
        .child(tone_swatch("Sunken", SurfaceTone::Sunken))
        .child(tone_swatch("Gate", SurfaceTone::Gate));

    vstack(Space::Md)
        .w_full()
        .test_id("gallery-section-l1")
        .child(ui_text("L1 · 排版角色与表面层级", TextRole::SectionTitle))
        .child(h_divider(DividerWeight::Hairline))
        .child(surface_box(SurfaceTone::Panel, Space::Lg).child(roles))
        .child(tones)
}

fn tone_swatch(label: &str, tone: SurfaceTone) -> View {
    surface_box(tone, Space::Md)
        .min_w(px(120.0))
        .child(ui_text(label.to_string(), TextRole::Caption))
}

fn buttons_and_badges_section(busy: ReadSignal<bool>) -> View {
    let button_row = cluster(Space::Sm)
        .child(btn(
            "Primary",
            BtnKind::Primary,
            "gallery-btn-primary",
            || {},
        ))
        .child(btn(
            "Secondary",
            BtnKind::Secondary,
            "gallery-btn-secondary",
            || {},
        ))
        .child(btn("Ghost", BtnKind::Ghost, "gallery-btn-ghost", || {}))
        .child(btn("Danger", BtnKind::Danger, "gallery-btn-danger", || {}))
        .child(btn("Ok", BtnKind::Ok, "gallery-btn-ok", || {}))
        .child(btn_loading(
            "Submit",
            "Loading...",
            busy,
            BtnKind::Primary,
            "gallery-btn-loading",
            || {},
        ))
        .child(icon_button(
            Some(themed_svg_icon("settings", 14.0).into_element()),
            "",
            "Settings button",
            BtnKind::Secondary,
            "gallery-icon-btn",
            || {},
        ));

    let badge_row = cluster(Space::Sm)
        .child(pill("Neutral", "muted"))
        .child(pill("Accent", "accent"))
        .child(pill("Passed", "ok"))
        .child(pill("Gate Pending", "warn"))
        .child(pill("Failed", "bad"))
        .child(pill("Info", "info"));

    vstack(Space::Md)
        .w_full()
        .test_id("gallery-section-controls")
        .child(ui_text("L1 · 按钮与语义徽标", TextRole::SectionTitle))
        .child(h_divider(DividerWeight::Hairline))
        .child(button_row)
        .child(badge_row)
}

fn composites_section(sample_input: Signal<String>, sample_choice: Signal<String>) -> View {
    let choice_ro = sample_choice.read_only();
    let field_ok = form_field(
        "服务地址",
        true,
        "用于校验表单标签、必填星标与说明文案排版",
        None,
        text_field_on_change(
            "服务地址",
            sample_input,
            "https://...",
            "gallery-input-ok",
            false,
            34.0,
            move |s| sample_input.set(s.to_string()),
        )
        .into_element(),
    );
    let field_err = form_field(
        "校验错误态",
        true,
        "当存在错误时隐藏默认说明文案",
        Some("格式无效：请输入合法的 HTTPS 地址"),
        select_pills(
            &[("compact", "Compact"), ("comfortable", "Comfortable")],
            choice_ro,
            move |v| sample_choice.set(v),
            "gallery-density-",
        )
        .into_element(),
    );

    vstack(Space::Md)
        .w_full()
        .test_id("gallery-section-l2")
        .child(ui_text(
            "L2 · 表单、工具栏与反馈横幅",
            TextRole::SectionTitle,
        ))
        .child(h_divider(DividerWeight::Hairline))
        .child(form_section(
            "表单区块示例",
            "统一表面层级、节标题与垂直间距节奏",
            vec![field_ok.into_element(), field_err.into_element()],
        ))
        .child(
            surface_box(SurfaceTone::Sunken, Space::Md).child(toolbar(
                ui_text("Toolbar Leading Slot (flex_1 稳定占位)", TextRole::Body).into_element(),
                hstack(Space::Sm)
                    .child(btn_small(
                        "次操作",
                        BtnKind::Secondary,
                        "gallery-tb-sec",
                        || {},
                    ))
                    .child(btn_small(
                        "主操作",
                        BtnKind::Primary,
                        "gallery-tb-pri",
                        || {},
                    ))
                    .into_element(),
            )),
        )
        .child(callout_banner(
            "warn",
            "需要人工确认",
            "琥珀色横幅严格用于高风险决策与人工门禁，绝不与主行动色混淆。",
            Some(
                btn_small("查看详情", BtnKind::Secondary, "gallery-callout-btn", || {})
                    .into_element(),
            ),
            "gallery-callout-warn",
        ))
}

fn panel_states_section() -> View {
    vstack(Space::Md)
        .w_full()
        .test_id("gallery-section-states")
        .child(ui_text("L2 · 面板五态反馈", TextRole::SectionTitle))
        .child(h_divider(DividerWeight::Hairline))
        .child(
            hstack(Space::Md)
                .w_full()
                .child(
                    surface_box(SurfaceTone::Panel, Space::Md)
                        .flex_1()
                        .child(empty_state("box", "暂无记录", "空态提示与品牌标识")),
                )
                .child(
                    surface_box(SurfaceTone::Panel, Space::Md)
                        .flex_1()
                        .child(loading_state("正在同步数据…", "gallery-loading-state")),
                )
                .child(
                    surface_box(SurfaceTone::Panel, Space::Md)
                        .flex_1()
                        .child(error_state(
                            "加载失败",
                            "网络连接超时，请重试。",
                            "重试",
                            "gallery-retry-btn",
                            || {},
                        )),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_renders_without_panicking() {
        let rt = nsh_core::element::reactive::Runtime::default();
        let _guard = rt.enter();
        let active = signal(t::active_id().to_string());
        let _ = ui_gallery_view(active.read_only(), |_| {});
    }
}
