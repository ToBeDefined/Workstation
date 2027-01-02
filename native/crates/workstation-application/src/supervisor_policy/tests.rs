use super::*;
use serde_json::json;

#[test]
fn lifecycle_transition_guards_enforce_state_rules() {
    assert!(validate_pause_transition("t1", "running").is_ok());
    assert!(validate_pause_transition("t1", "done").is_err());
    assert!(validate_resume_transition("t1", "paused").is_ok());
    assert!(validate_resume_transition("t1", "running").is_err());
    assert_eq!(plan_retry_transition("t1", "failed", 3, 3).unwrap(), 4);
    assert_eq!(plan_retry_transition("t1", "stagnated", 1, 5).unwrap(), 5);
    assert!(plan_retry_transition("t1", "running", 1, 5).is_err());
    assert!(validate_archive_transition("t1", "done", false).is_ok());
    assert!(validate_archive_transition("t1", "running", false).is_err());
    assert!(validate_archive_transition("t1", "ready", true).is_err());
    assert!(validate_archive_transition("t1", "ready", false).is_ok());
    assert_eq!(pause_target_status("session"), "ready");
    assert_eq!(pause_target_status("autonomy"), "paused");
}

#[test]
fn steer_partition_and_turn_prompt_precedence() {
    let (ints, norms) = partition_steers(vec![
        ("s1".into(), "normal steer".into()),
        ("s2".into(), "__INTERRUPT__stop and pivot".into()),
    ]);
    assert_eq!(ints, vec!["stop and pivot".to_string()]);
    assert_eq!(norms, vec!["normal steer".to_string()]);

    let p_int = build_turn_prompt("obj", "next", &ints, &norms, Some("ev"));
    assert!(p_int.contains("stop and pivot"));
    let p_norm = build_turn_prompt("obj", "next", &[], &norms, Some("ev"));
    assert!(p_norm.contains("normal steer"));
    assert!(p_norm.contains("ev"));
    let p_rep = build_turn_prompt("obj", "next", &[], &[], Some("ev"));
    assert!(p_rep.contains("obj") && p_rep.contains("ev"));
    assert_eq!(build_turn_prompt("obj", "next", &[], &[], None), "next");
}

#[test]
fn stagnation_and_driver_switch_policies() {
    assert!(!is_stagnated(1, true));
    assert!(is_stagnated(2, true));
    assert!(!is_stagnated(2, false));
    assert!(is_stagnated(3, false));
    assert_eq!(
        resolve_switched_driver_kind("acp", Some("custom-acp"), false),
        "acp-v1"
    );
    assert_eq!(
        resolve_switched_driver_kind("acp", Some("custom-acp"), true),
        "acp:custom-acp"
    );
    assert_eq!(
        resolve_switched_driver_kind("omp-rpc", None, false),
        "omp-rpc"
    );
}

#[test]
fn acp_and_omp_option_selection_and_shell_control_detection() {
    let opts = vec![
        json!({ "optionId": "always", "kind": "allow_always", "name": "Always allow" }),
        json!({ "optionId": "once", "kind": "allow_once", "name": "Allow once" }),
        json!({ "optionId": "deny", "kind": "reject_once", "name": "Deny" }),
    ];
    assert_eq!(pick_acp_option(&opts, true).as_deref(), Some("once"));
    assert_eq!(pick_acp_option(&opts, false).as_deref(), Some("deny"));
    let (choices, _) = build_choices_from_acp(&opts);
    assert_eq!(choices.len(), 3);

    assert!(contains_shell_control_or_subshell("echo a && echo b"));
    assert!(contains_shell_control_or_subshell("echo $(id)"));
    assert!(!contains_shell_control_or_subshell("cargo test --lib"));
    assert_eq!(
        first_command_token("\"/usr/local/bin/omp\" --rpc"),
        "/usr/local/bin/omp"
    );
}

#[test]
fn plan_mode_phase_guards_and_prompt_wrappers() {
    assert!(is_plan_write_blocked(true, Some("planning")));
    assert!(is_plan_write_blocked(true, Some("awaiting_plan_approval")));
    assert!(!is_plan_write_blocked(true, Some("implementing")));
    assert!(!is_plan_write_blocked(true, None));
    assert!(!is_plan_write_blocked(false, Some("planning")));

    assert!(is_in_planning_phase(true, Some("planning")));
    assert!(!is_in_planning_phase(true, Some("awaiting_plan_approval")));
    assert!(!is_in_planning_phase(true, Some("implementing")));
    assert!(!is_in_planning_phase(false, Some("planning")));

    let initial = build_plan_mode_prompt("Refactor auth middleware", None);
    assert!(initial.contains("READ-ONLY PLAN MODE"));
    assert!(initial.contains("Refactor auth middleware"));

    let revised = build_plan_mode_prompt(
        "Refactor auth middleware",
        Some("Keep backward compatibility with legacy JWTs"),
    );
    assert!(revised.contains("READ-ONLY PLAN MODE"));
    assert!(revised.contains("Keep backward compatibility with legacy JWTs"));
    assert!(revised.contains("Refactor auth middleware"));

    let approved = build_plan_approved_prompt("Refactor auth middleware");
    assert!(approved.contains("只读写入限制现已解除"));
    assert!(approved.contains("Refactor auth middleware"));
}
