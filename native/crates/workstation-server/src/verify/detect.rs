use super::*;

pub(in crate::verify) fn is_valid_xcode_scheme_stem(stem: &str) -> bool {
    !stem.is_empty() && !stem.starts_with('-') && !stem.chars().any(|c| c.is_ascii_control())
}

pub fn detect_verify_commands(cwd: &Path) -> Vec<String> {
    let mut cmds = Vec::new();
    let mut push = |c: String| {
        if !cmds.contains(&c) {
            cmds.push(c);
        }
    };
    if cwd.join("Cargo.toml").is_file() {
        push("cargo test".to_string());
    }
    if cwd.join("Package.swift").is_file() {
        push("swift test".to_string());
    }
    if cwd.join("go.mod").is_file() {
        push("go test ./...".to_string());
    }
    if cwd.join("package.json").is_file()
        && let Ok(txt) = std::fs::read_to_string(cwd.join("package.json"))
        && let Ok(v) = serde_json::from_str::<Value>(&txt)
        && let Some(t) = v
            .get("scripts")
            .and_then(|s| s.get("test"))
            .and_then(Value::as_str)
        && !t.contains("no test specified")
    {
        if cwd.join("pnpm-lock.yaml").exists() {
            push("pnpm test".to_string());
        } else if cwd.join("yarn.lock").exists() {
            push("yarn test".to_string());
        } else {
            push("npm test".to_string());
        }
    }
    if cwd.join("gradlew").exists() {
        push("./gradlew testDebugUnitTest".to_string());
    }
    if !cwd.join("Package.swift").is_file()
        && let Ok(rd) = std::fs::read_dir(cwd)
    {
        let mut xcode_name: Option<String> = None;
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(stem) = name.strip_suffix(".xcworkspace")
                && is_valid_xcode_scheme_stem(stem)
            {
                xcode_name = Some(stem.to_string());
                break;
            }
            if xcode_name.is_none()
                && let Some(stem) = name.strip_suffix(".xcodeproj")
                && is_valid_xcode_scheme_stem(stem)
            {
                xcode_name = Some(stem.to_string());
            }
        }
        if let Some(scheme) = xcode_name {
            push(format!(
                "xcodebuild build -scheme {} -destination 'generic/platform=iOS Simulator' CODE_SIGNING_ALLOWED=NO",
                shell_quote(&scheme)
            ));
        }
    }
    if cwd.join("verify.sh").is_file() {
        push("bash verify.sh".to_string());
    }
    cmds
}

pub(crate) fn extract_script_protected_paths(commands: &[String], cwd: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for cmd in commands {
        let normalized = cmd
            .replace("&&", " ")
            .replace("||", " ")
            .replace([';', '|'], " ");
        for raw in normalized.split_whitespace() {
            let tok =
                raw.trim_matches(|c| c == '"' || c == '\'' || c == '`' || c == '(' || c == ')');
            if tok.is_empty()
                || tok.starts_with('-')
                || tok.starts_with('/')
                || tok.contains("..")
                || tok.contains('$')
            {
                continue;
            }
            let mut clean = tok;
            while let Some(rest) = clean.strip_prefix("./") {
                clean = rest;
            }
            if clean.is_empty() || clean.starts_with('/') || clean.contains('=') {
                continue;
            }
            let script_like = clean.ends_with(".sh")
                || clean.ends_with(".py")
                || clean.ends_with(".rb")
                || clean.ends_with(".spec.ts")
                || clean.ends_with(".spec.js")
                || clean == "Makefile"
                || clean.ends_with("/Makefile")
                || clean == "justfile";
            if (script_like || (clean.contains('/') && cwd.join(clean).is_file()))
                && !out.iter().any(|x| x == clean)
            {
                out.push(clean.to_string());
            }
        }
    }
    out
}

pub(crate) fn tree_hash_of_sync(cwd: &Path) -> (String, u64) {
    let th = workstation_tree_hash::compute_tree_oid(
        cwd,
        &[
            "target".into(),
            "node_modules".into(),
            ".workstation".into(),
        ],
        workstation_tree_hash::ObjectFormat::Sha1,
    );
    match th {
        Ok(out) => (out.tree_oid, out.file_count as u64),
        Err(_) => (String::new(), 0),
    }
}

pub async fn tree_hash_of(cwd: &Path) -> (String, u64) {
    let Ok(permit) = tree_hash_semaphore().clone().acquire_owned().await else {
        return (String::new(), 0);
    };
    let cwd_owned = cwd.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        tree_hash_of_sync(&cwd_owned)
    })
    .await
    .unwrap_or_else(|_| (String::new(), 0))
}

pub(crate) async fn detect_verify_commands_async(cwd: &Path) -> Vec<String> {
    let cwd_owned = cwd.to_path_buf();
    tokio::task::spawn_blocking(move || detect_verify_commands(&cwd_owned))
        .await
        .unwrap_or_default()
}
