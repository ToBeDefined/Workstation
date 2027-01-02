use super::super::MobileStep;
use super::super::devices::DeviceSession;
use super::super::ports::{MobileContext, run_tool_with};
use super::super::tools::{
    MobileToolBinsExt, format_adb_input_text, i_str, safe_name, shell_quote, svec,
    validate_android_keyevent,
};
use super::super::ui::{
    android_ui_nodes, ios_find_label_point, ios_tap_point, poll_text, take_screenshot, text_label,
};
use std::path::Path;
use std::time::Duration;
use workstation_application::mobile_policy::resolve_android_keyevent;

async fn exec_tap_text_step(
    sess: &DeviceSession,
    st: &MobileStep,
    text: &str,
    ctx: &MobileContext,
) -> (bool, String, Option<String>) {
    let target = if text.is_empty() {
        st.label.clone().unwrap_or_default()
    } else {
        text.to_string()
    };
    if target.is_empty() {
        return (false, "tap_text 缺少 text/label".into(), None);
    }
    if sess.platform == "ios" {
        let (c, _, e, _) = run_tool_with(
            ctx.runner.as_ref(),
            &sess.tools.baguette_bin_with(ctx.env.as_ref()),
            &svec(&["tap", "--udid", &sess.udid_or_serial, "--label", &target]),
            20_000,
        )
        .await;
        ctx.clock.sleep(Duration::from_millis(400)).await;
        if c == 0 {
            (true, format!("已按标签点击 '{}'", target), None)
        } else {
            // Fallback: coordinate tap from full tree matching label
            match ios_find_label_point(&sess.udid_or_serial, &target, &sess.tools, ctx).await {
                Some((x, y)) => ios_tap_point(sess, x, y, ctx).await,
                None => (
                    false,
                    format!("找不到可点击元素 '{}'（{}）", target, e),
                    None,
                ),
            }
        }
    } else {
        let nodes = android_ui_nodes(&sess.udid_or_serial, &sess.tools, ctx).await;
        let found = nodes
            .iter()
            .find(|n| n.0.contains(&target) || n.1.contains(&target))
            .map(|n| (n.2, n.3));
        match found {
            Some((cx, cy)) if cx >= 0 && cy >= 0 => {
                let _ = run_tool_with(
                    ctx.runner.as_ref(),
                    &sess.tools.adb_bin_with(ctx.env.as_ref()),
                    &svec(&[
                        "-s",
                        &sess.udid_or_serial,
                        "shell",
                        "input",
                        "tap",
                        &cx.to_string(),
                        &cy.to_string(),
                    ]),
                    15_000,
                )
                .await;
                ctx.clock.sleep(Duration::from_millis(500)).await;
                (
                    true,
                    format!("已点击文本 '{}' 中心坐标 ({},{})", target, cx, cy),
                    None,
                )
            }
            _ => (false, format!("未在屏幕控件中找到文本 '{}'", target), None),
        }
    }
}

async fn exec_tap_step(
    sess: &DeviceSession,
    st: &MobileStep,
    ctx: &MobileContext,
) -> (bool, String, Option<String>) {
    let x = st.x.unwrap_or(0.0);
    let y = st.y.unwrap_or(0.0);
    if sess.platform == "ios" {
        ios_tap_point(sess, x, y, ctx).await
    } else {
        let (c, _, e, _) = run_tool_with(
            ctx.runner.as_ref(),
            &sess.tools.adb_bin_with(ctx.env.as_ref()),
            &svec(&[
                "-s",
                &sess.udid_or_serial,
                "shell",
                "input",
                "tap",
                &i_str(x),
                &i_str(y),
            ]),
            15_000,
        )
        .await;
        ctx.clock.sleep(Duration::from_millis(400)).await;
        (
            c == 0,
            if c == 0 {
                format!("坐标点击 ({},{}) 成功", x, y)
            } else {
                e
            },
            None,
        )
    }
}

async fn exec_type_text_step(
    sess: &DeviceSession,
    text: &str,
    ctx: &MobileContext,
) -> (bool, String, Option<String>) {
    if text.is_empty() {
        return (false, "type_text 文本为空".into(), None);
    }
    if sess.platform == "ios" {
        let bg = sess.tools.baguette_bin_with(ctx.env.as_ref());
        if text.is_ascii() {
            let (c, _, e, _) = run_tool_with(
                ctx.runner.as_ref(),
                &bg,
                &svec(&["type", "--udid", &sess.udid_or_serial, "--text", text]),
                20_000,
            )
            .await;
            (
                c == 0,
                if c == 0 {
                    format!("已输入文本 ({} 字符)", text.chars().count())
                } else {
                    format!("输入失败: {}", e)
                },
                None,
            )
        } else {
            // Unicode via baguette paste (pasteboard + Cmd+V)
            let (c, _, e, _) = run_tool_with(
                ctx.runner.as_ref(),
                &bg,
                &svec(&[
                    "paste",
                    "--udid",
                    &sess.udid_or_serial,
                    "--text",
                    text,
                    "--press",
                ]),
                20_000,
            )
            .await;
            (
                c == 0,
                if c == 0 {
                    format!(
                        "已通过剪贴板输入 Unicode 文本 ({} 字符)",
                        text.chars().count()
                    )
                } else {
                    format!("Unicode 粘贴输入失败: {}", e)
                },
                None,
            )
        }
    } else {
        let escaped = match format_adb_input_text(text) {
            Ok(v) => v,
            Err(e) => return (false, e, None),
        };
        let (c, _, e, _) = run_tool_with(
            ctx.runner.as_ref(),
            &sess.tools.adb_bin_with(ctx.env.as_ref()),
            &svec(&[
                "-s",
                &sess.udid_or_serial,
                "shell",
                "input",
                "text",
                &escaped,
            ]),
            20_000,
        )
        .await;
        (
            c == 0,
            if c == 0 {
                format!("ADB 输入文本成功 ({} 字符)", text.chars().count())
            } else {
                e
            },
            None,
        )
    }
}

async fn exec_fill_step(
    sess: &DeviceSession,
    st: &MobileStep,
    text: &str,
    ctx: &MobileContext,
) -> (bool, String, Option<String>) {
    let label = st.label.clone().unwrap_or_default();
    if sess.platform == "ios" {
        let (c, _, e, _) = run_tool_with(
            ctx.runner.as_ref(),
            &sess.tools.baguette_bin_with(ctx.env.as_ref()),
            &svec(&[
                "fill",
                "--udid",
                &sess.udid_or_serial,
                "--label",
                &label,
                "--text",
                text,
            ]),
            25_000,
        )
        .await;
        (
            c == 0,
            if c == 0 {
                format!("输入框 '{}' 已填充", label)
            } else {
                e
            },
            None,
        )
    } else {
        let adb = sess.tools.adb_bin_with(ctx.env.as_ref());
        let nodes = android_ui_nodes(&sess.udid_or_serial, &sess.tools, ctx).await;
        if let Some((cx, cy)) = nodes
            .iter()
            .find(|n| n.0.contains(&label) || n.1.contains(&label))
            .map(|n| (n.2, n.3))
            && cx >= 0
        {
            let _ = run_tool_with(
                ctx.runner.as_ref(),
                &adb,
                &svec(&[
                    "-s",
                    &sess.udid_or_serial,
                    "shell",
                    "input",
                    "tap",
                    &cx.to_string(),
                    &cy.to_string(),
                ]),
                10_000,
            )
            .await;
        }
        let escaped = match format_adb_input_text(text) {
            Ok(v) => v,
            Err(e) => return (false, e, None),
        };
        let (c, _, e, _) = run_tool_with(
            ctx.runner.as_ref(),
            &adb,
            &svec(&[
                "-s",
                &sess.udid_or_serial,
                "shell",
                "input",
                "text",
                &escaped,
            ]),
            15_000,
        )
        .await;
        (
            c == 0,
            if c == 0 {
                "已填充文本".to_string()
            } else {
                e
            },
            None,
        )
    }
}

async fn exec_swipe_step(
    sess: &DeviceSession,
    st: &MobileStep,
    ctx: &MobileContext,
) -> (bool, String, Option<String>) {
    let x1 = st.x.unwrap_or(sess.screen_w * 0.5);
    let y1 = st.y.unwrap_or(sess.screen_h * 0.7);
    let x2 = st.end_x.unwrap_or(sess.screen_w * 0.5);
    let y2 = st.end_y.unwrap_or(sess.screen_h * 0.3);
    if sess.platform == "ios" {
        let (c, _, e, _) = run_tool_with(
            ctx.runner.as_ref(),
            &sess.tools.baguette_bin_with(ctx.env.as_ref()),
            &svec(&[
                "swipe",
                "--udid",
                &sess.udid_or_serial,
                "--start-x",
                &i_str(x1),
                "--start-y",
                &i_str(y1),
                "--end-x",
                &i_str(x2),
                "--end-y",
                &i_str(y2),
                "--width",
                &i_str(sess.screen_w),
                "--height",
                &i_str(sess.screen_h),
            ]),
            20_000,
        )
        .await;
        (c == 0, if c == 0 { "滑动成功".into() } else { e }, None)
    } else {
        let (c, _, e, _) = run_tool_with(
            ctx.runner.as_ref(),
            &sess.tools.adb_bin_with(ctx.env.as_ref()),
            &svec(&[
                "-s",
                &sess.udid_or_serial,
                "shell",
                "input",
                "swipe",
                &i_str(x1),
                &i_str(y1),
                &i_str(x2),
                &i_str(y2),
                "300",
            ]),
            15_000,
        )
        .await;
        (c == 0, if c == 0 { "ADB 滑动成功".into() } else { e }, None)
    }
}

async fn exec_key_or_button_step(
    sess: &DeviceSession,
    st: &MobileStep,
    action: &str,
    text: &str,
    ctx: &MobileContext,
) -> (bool, String, Option<String>) {
    let k = if text.is_empty() {
        st.label.clone().unwrap_or_else(|| "back".into())
    } else {
        text.to_string()
    };
    if sess.platform == "ios" {
        let bg = sess.tools.baguette_bin_with(ctx.env.as_ref());
        if action == "press_button"
            || k == "home"
            || k == "power"
            || k == "volume-up"
            || k == "volume-down"
        {
            let btn = if k == "back" { "home" } else { k.as_str() };
            let (c, _, e, _) = run_tool_with(
                ctx.runner.as_ref(),
                &bg,
                &svec(&["press", "--udid", &sess.udid_or_serial, "--button", btn]),
                15_000,
            )
            .await;
            (
                c == 0,
                if c == 0 {
                    format!("按键 {} 成功", btn)
                } else {
                    e
                },
                None,
            )
        } else {
            let code = match k.to_lowercase().as_str() {
                "enter" | "return" => "Enter",
                "backspace" | "delete" => "Backspace",
                "escape" | "esc" => "Escape",
                _ => k.as_str(),
            };
            let (c, _, e, _) = run_tool_with(
                ctx.runner.as_ref(),
                &bg,
                &svec(&["key", "--udid", &sess.udid_or_serial, "--code", code]),
                15_000,
            )
            .await;
            (
                c == 0,
                if c == 0 {
                    format!("键盘按键 {} 成功", code)
                } else {
                    e
                },
                None,
            )
        }
    } else {
        let code = resolve_android_keyevent(&k);
        if let Err(e) = validate_android_keyevent(code) {
            return (false, e, None);
        }
        let quoted_code = shell_quote(code);
        let (c, _, e, _) = run_tool_with(
            ctx.runner.as_ref(),
            &sess.tools.adb_bin_with(ctx.env.as_ref()),
            &svec(&[
                "-s",
                &sess.udid_or_serial,
                "shell",
                "input",
                "keyevent",
                &quoted_code,
            ]),
            15_000,
        )
        .await;
        (
            c == 0,
            if c == 0 {
                format!("Android 按键 {} 成功", code)
            } else {
                e
            },
            None,
        )
    }
}

pub(in super::super) async fn exec_step(
    art_dir: &Path,
    idx: usize,
    sess: &mut DeviceSession,
    st: &MobileStep,
    screenshots: &mut Vec<String>,
    ctx: &MobileContext,
) -> (bool, String, Option<String>) {
    let action = st.action.as_str();
    let text = st.text.as_deref().unwrap_or("").to_string();
    let timeout_ms = st.timeout_ms.unwrap_or(8_000).clamp(500, 120_000);

    match action {
        "wait" => {
            if text.is_empty() {
                ctx.clock
                    .sleep(Duration::from_millis(st.ms.unwrap_or(800).min(60_000)))
                    .await;
                return (true, format!("等待 {}ms", st.ms.unwrap_or(800)), None);
            }
            poll_text(sess, &text, true, timeout_ms, ctx).await
        }
        "assert_text" => poll_text(sess, &text, true, timeout_ms, ctx).await,
        "assert_not_text" => poll_text(sess, &text, false, timeout_ms, ctx).await,
        "screenshot" => {
            let fname = format!(
                "step{:02}-{}.png",
                idx + 1,
                safe_name(&text_label(st, "screen"))
            );
            let p = art_dir.join(&fname);
            match take_screenshot(sess, &p, ctx).await {
                Ok(path) => {
                    screenshots.push(path.clone());
                    (true, format!("截图已保存: {}", path), Some(path))
                }
                Err(e) => (false, e, None),
            }
        }
        "tap_text" | "tap_label" => exec_tap_text_step(sess, st, &text, ctx).await,
        "tap" => exec_tap_step(sess, st, ctx).await,
        "type_text" => exec_type_text_step(sess, &text, ctx).await,
        "fill" => exec_fill_step(sess, st, &text, ctx).await,
        "swipe" => exec_swipe_step(sess, st, ctx).await,
        "key" | "press_button" => exec_key_or_button_step(sess, st, action, &text, ctx).await,
        _ => (
            false,
            format!("不支持的移动端步骤 action '{}'", action),
            None,
        ),
    }
}
