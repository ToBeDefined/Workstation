use super::*;

#[test]
fn mcp_record_redacts_secrets_and_preserves_on_placeholder_edit() {
    let mut env = BTreeMap::new();
    env.insert("API_KEY".into(), "super-secret-value".into());
    let rec = validate_and_build_record(
        McpServerUpsertInput {
            id: None,
            name: "local-tool".into(),
            transport: "stdio".into(),
            enabled: true,
            workspace_root: None,
            command: Some("/usr/local/bin/mcp-tool".into()),
            args: vec!["--serve".into()],
            env,
            url: None,
            headers: BTreeMap::new(),
        },
        None,
    )
    .unwrap();

    let view = rec.redacted_view();
    assert_eq!(
        view.env.get("API_KEY").map(String::as_str),
        Some(REDACTED_SECRET)
    );
    assert!(view.has_secrets);
    assert_eq!(view.secret_count, 1);

    // Editing with REDACTED_SECRET preserves the stored secret
    let mut edit_env = BTreeMap::new();
    edit_env.insert("API_KEY".into(), REDACTED_SECRET.into());
    edit_env.insert("EXTRA".into(), "plain".into());
    let updated = validate_and_build_record(
        McpServerUpsertInput {
            id: Some(rec.id.clone()),
            name: "local-tool".into(),
            transport: "stdio".into(),
            enabled: false,
            workspace_root: None,
            command: Some("/usr/local/bin/mcp-tool".into()),
            args: vec!["--serve".into()],
            env: edit_env,
            url: None,
            headers: BTreeMap::new(),
        },
        Some(&rec),
    )
    .unwrap();
    assert_eq!(
        updated.env.get("API_KEY").map(String::as_str),
        Some("super-secret-value")
    );
    assert_eq!(updated.env.get("EXTRA").map(String::as_str), Some("plain"));
    assert!(!updated.enabled);
}

#[test]
fn to_acp_v1_wire_formats_stdio_http_and_sse() {
    let mut env = BTreeMap::new();
    env.insert("TOKEN".into(), "abc".into());
    let stdio = validate_and_build_record(
        McpServerUpsertInput {
            id: Some("m1".into()),
            name: "fs".into(),
            transport: "stdio".into(),
            enabled: true,
            workspace_root: None,
            command: Some("npx".into()),
            args: vec!["-y".into(), "mcp-fs".into()],
            env,
            url: None,
            headers: BTreeMap::new(),
        },
        None,
    )
    .unwrap();
    let w = stdio.to_acp_v1_wire();
    assert_eq!(w["name"], "fs");
    assert_eq!(w["command"], "npx");
    assert_eq!(w["args"], json!(["-y", "mcp-fs"]));
    assert_eq!(w["env"], json!([{ "name": "TOKEN", "value": "abc" }]));

    let mut headers = BTreeMap::new();
    headers.insert("Authorization".into(), "Bearer xyz".into());
    let http = validate_and_build_record(
        McpServerUpsertInput {
            id: Some("m2".into()),
            name: "remote".into(),
            transport: "http".into(),
            enabled: true,
            workspace_root: None,
            command: None,
            args: vec![],
            env: BTreeMap::new(),
            url: Some("https://mcp.example.com/v1".into()),
            headers,
        },
        None,
    )
    .unwrap();
    let wh = http.to_acp_v1_wire();
    assert_eq!(wh["type"], "http");
    assert_eq!(wh["url"], "https://mcp.example.com/v1");
    assert_eq!(
        wh["headers"],
        json!([{ "name": "Authorization", "value": "Bearer xyz" }])
    );
}

#[test]
fn discover_instructions_and_commands_confine_to_workspace_and_redact_omp_mcp() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("SECRET.md"), "do not leak").unwrap();

    std::fs::write(dir.path().join("AGENTS.md"), "# Agents Guide\nUse cargo.").unwrap();
    std::fs::write(dir.path().join("CLAUDE.md"), "# Claude Guide").unwrap();
    std::fs::create_dir_all(dir.path().join(".claude/commands")).unwrap();
    std::fs::write(
        dir.path().join(".claude/commands/review-pr.md"),
        "---\ndescription: Review pull request carefully\n---\nCheck tests and diffs.",
    )
    .unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            outside.path().join("SECRET.md"),
            dir.path().join(".claude/commands/escape.md"),
        )
        .unwrap();
    }
    std::fs::create_dir_all(dir.path().join(".omp")).unwrap();
    std::fs::write(
        dir.path().join(".omp/mcp.json"),
        r#"{"mcpServers":{"s1":{"command":"foo","env":{"SECRET":"top-secret"}}}}"#,
    )
    .unwrap();

    let files = discover_instructions(dir.path().to_str().unwrap());
    let rels: Vec<&str> = files.iter().map(|f| f.relative_path.as_str()).collect();
    assert!(rels.contains(&"AGENTS.md"));
    assert!(rels.contains(&"CLAUDE.md"));
    assert!(rels.contains(&".claude/commands/review-pr.md"));
    assert!(rels.contains(&".omp/mcp.json"));
    assert!(!rels.contains(&".claude/commands/escape.md"));

    let omp = files
        .iter()
        .find(|f| f.relative_path == ".omp/mcp.json")
        .unwrap();
    assert!(!omp.preview.contains("top-secret"));
    assert!(omp.preview.contains(REDACTED_SECRET));

    let cmds = discover_commands(dir.path().to_str().unwrap(), "omp-rpc");
    let review = cmds.iter().find(|c| c.name == "review-pr").unwrap();
    assert_eq!(review.command, "/review-pr");
    assert_eq!(review.source, "workspace");
    assert_eq!(review.description, "Review pull request carefully");
    assert!(cmds.iter().all(|c| c.name != "escape"));
    assert!(
        cmds.iter()
            .any(|c| c.command == "/compact" && c.source == "builtin")
    );
}
