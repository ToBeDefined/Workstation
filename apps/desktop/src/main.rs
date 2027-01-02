#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;

#[cfg(target_os = "macos")]
fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1).cloned())
}

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    env_logger::init();
    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--version") {
        println!(
            "workstation-desktop {} (Native Shell 0.11.1 pure Rust native UI, zero WebView, zero QuickJS)",
            env!("CARGO_PKG_VERSION")
        );
        return std::process::ExitCode::SUCCESS;
    }

    let socket = arg_value(&args, "--server-socket")
        .unwrap_or_else(workstation_desktop::state::default_local_socket);

    if args.iter().any(|a| a == "--self-test") {
        return match workstation_desktop::state::Store::run_self_test_rpc(&socket) {
            Ok(v) => {
                println!("{v}");
                std::process::ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("self-test failed: {e}");
                std::process::ExitCode::from(1)
            }
        };
    }

    workstation_desktop::theme::init_from_storage();

    let fps = args.iter().any(|a| a == "--fps") || std::env::var("NSH_FPS").as_deref() == Ok("1");
    let background = args.iter().any(|a| a == "--background");

    if args.iter().any(|a| a == "--ui-gallery") {
        return platform::run_app(
            platform::AppSource::Rust(platform::Root::of::<workstation_desktop::UiGalleryApp>()),
            platform::AppOptions {
                app_id: "dev.workstation.superagent".to_owned(),
                title: "Workstation UI Gallery".to_owned(),
                icon: resolve_app_icon(),
                size: (1280, 900),
                fps,
                background,
                appearance: if workstation_desktop::theme::current().is_light {
                    platform::Appearance::Light
                } else {
                    platform::Appearance::Dark
                },
                ..Default::default()
            },
        );
    }

    unsafe { std::env::set_var("WORKSTATION_CORE_SOCKET", &socket) };

    platform::run_app(
        platform::AppSource::Rust(platform::Root::of::<workstation_desktop::App>()),
        platform::AppOptions {
            app_id: "dev.workstation.superagent".to_owned(),
            title: "Workstation".to_owned(),
            icon: resolve_app_icon(),
            size: (1480, 940),
            fps,
            background,
            appearance: if workstation_desktop::theme::current().is_light {
                platform::Appearance::Light
            } else {
                platform::Appearance::Dark
            },
            ..Default::default()
        },
    )
}

#[cfg(target_os = "macos")]
fn resolve_app_icon() -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(p) = std::env::var("WORKSTATION_APP_ICON") {
        candidates.push(PathBuf::from(p));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(macos_dir) = exe.parent()
    {
        candidates.push(macos_dir.join("../Resources/AppIcon.png"));
    }
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/AppIcon.png"));
    candidates.into_iter().find(|p| p.is_file())
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("Workstation NSH desktop 当前在 macOS 上构建与验证；其它目标平台可经 nsh run 构建。");
}
