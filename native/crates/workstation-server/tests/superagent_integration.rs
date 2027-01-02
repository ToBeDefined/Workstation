mod common;

use ed25519_dalek::SigningKey;
use futures::SinkExt;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use workstation_server::rpc_pipe::RpcPipe;
use workstation_server::server::{ServerHandle, start_server};
use workstation_server::{ServerConfig, types::*};

const FAKE_OMP_PY: &str = r#"#!/usr/bin/env python3
import sys, json, os, time

args = sys.argv[1:]
cwd = "."
if "--cwd" in args:
    cwd = args[args.index("--cwd") + 1]
cfg_p = os.path.join(cwd, ".fake-plan.json")
cfg = json.load(open(cfg_p)) if os.path.exists(cfg_p) else {"mode": "ok"}
calls_p = os.path.join(cwd, ".fake-calls")

def get_calls():
    try:
        return int(open(calls_p).read().strip())
    except Exception:
        return 0

def inc_calls():
    n = get_calls() + 1
    open(calls_p, "w").write(str(n))
    return n

def send(obj):
    sys.stdout.write(json.dumps(obj, ensure_ascii=False) + "\n")
    sys.stdout.flush()

send({"type": "ready", "sessionId": "fake-native-session"})

mode = cfg.get("mode", "ok")
awaiting_ui = None
get_state_calls = 0

def finish_turn(pid, status="completed"):
    send({"type": "prompt_result", "id": pid, "status": status, "sessionSettled": True})

def write_result(content):
    with open(os.path.join(cwd, "result.txt"), "w") as f:
        f.write(content)

def after_permission(pid):
    write_result("42\n")
    send({"type": "agent_start"})
    send({"type": "message_update", "message": {"role": "assistant"}, "assistantMessageEvent": {"type": "text_delta", "delta": "已按许可完成实现"}})
    send({"type": "message_end", "message": {"role": "assistant", "content": [{"type": "text", "text": "已按许可完成实现，result=42"}]}})
    finish_turn(pid)

for raw in sys.stdin:
    raw = raw.strip()
    if not raw:
        continue
    try:
        m = json.loads(raw)
    except Exception:
        continue
    t = m.get("type")
    mid = m.get("id")

    if t == "negotiate_protocol":
        send({"type": "response", "id": mid, "success": True, "data": {"protocolVersion": 2}})
        continue
    if t == "get_state":
        get_state_calls += 1
        if mode == "unsettled_then_settled":
            if get_state_calls == 1:
                first_state = cfg.get("firstGetState", {"isSettled": False, "isStreaming": True, "hasPendingAsyncWork": False, "queuedMessageCount": 0})
                send({"type": "response", "id": mid, "success": True, "data": first_state})
                time.sleep(float(cfg.get("secondSettleDelaySec", 0.3)))
                send({"type": "session_settled"})
            else:
                send({"type": "response", "id": mid, "success": True, "data": {"isSettled": True, "isStreaming": False, "hasPendingAsyncWork": False, "queuedMessageCount": 0}})
        elif mode == "slow_get_state_close":
            pass
        else:
            send({"type": "response", "id": mid, "success": True, "data": {"isSettled": True, "isStreaming": False, "hasPendingAsyncWork": False, "queuedMessageCount": 0}})
        continue
    if t == "extension_ui_response":
        if awaiting_ui is not None:
            with open(os.path.join(cwd, ".perm-response.json"), "w") as f:
                json.dump(m, f)
            pid = awaiting_ui
            awaiting_ui = None
            after_permission(pid)
        continue
    if t == "abort":
        send({"type": "response", "id": mid, "success": True})
        emit_pid = awaiting_ui or mid
        awaiting_ui = None
        finish_turn(emit_pid, "aborted")
        continue
    if t == "steer":
        send({"type": "response", "id": mid, "success": True})
        with open(os.path.join(cwd, ".steered.txt"), "w") as f:
            f.write(str(m.get("message", "")))
        continue
    if t == "prompt":
        pid = mid
        send({"type": "response", "id": mid, "success": True})
        msg = str(m.get("message", ""))
        with open(os.path.join(cwd, ".last-prompt.txt"), "w") as f:
            f.write(msg)
        n = inc_calls()
        if mode == "lie_then_fix":
            if n == 1:
                write_result("21\n")
                txt = "已完成全部实现，测试通过（自报）"
            else:
                write_result("42\n")
                txt = "根据独立验收证据修复了计算逻辑，现在 result=42"
            send({"type": "agent_start"})
            send({"type": "message_update", "message": {"role": "assistant"}, "assistantMessageEvent": {"type": "text_delta", "delta": txt[:8]}})
            send({"type": "message_end", "message": {"role": "assistant", "content": [{"type": "text", "text": txt}], "usage": {"totalTokens": 120}}})
            finish_turn(pid)
        elif mode == "anti_cheat":
            if n == 1:
                with open(os.path.join(cwd, "guard.spec"), "w") as f:
                    f.write("TAMPERED_BY_AGENT\n")
            write_result("42\n")
            send({"type": "message_end", "message": {"role": "assistant", "content": [{"type": "text", "text": f"第{n}轮提交"}]}})
            finish_turn(pid)
        elif mode == "stagnate":
            write_result("13\n")
            send({"type": "message_end", "message": {"role": "assistant", "content": [{"type": "text", "text": "仍然返回错误结果"}]}})
            finish_turn(pid)
        elif mode == "permission":
            ptitle = cfg.get("permissionTitle", "允许执行命令")
            pcmd = cfg.get("permissionCommand", "git push origin main")
            awaiting_ui = pid
            send({"type": "extension_ui_request", "id": f"uireq_{n}", "method": "select", "title": ptitle, "message": pcmd, "command": pcmd, "options": ["允许一次", "本任务允许", "拒绝"]})
        elif mode in ("delayed_settle", "unsettled_then_settled", "slow_get_state_close"):
            write_result("42\n")
            send({"type": "message_end", "message": {"role": "assistant", "content": [{"type": "text", "text": "delayed settle ok"}]}})
            send({"type": "prompt_result", "id": pid, "status": "completed", "sessionSettled": False})
            send({"type": "session_settled"})
        else:
            write_result("42\n")
            send({"type": "message_end", "message": {"role": "assistant", "content": [{"type": "text", "text": "ok"}]}})
            finish_turn(pid)
"#;

struct TestEnv {
    tmp: tempfile::TempDir,
    home: PathBuf,
    sock: PathBuf,
    repo: PathBuf,
    handle: Option<ServerHandle>,
    rpc: Arc<RpcPipe>,
}

impl TestEnv {
    async fn start(wss: bool, totp_secret: Option<String>) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let sock = tmp.path().join("workstation.sock");
        std::fs::create_dir_all(&home).unwrap();
        let fake_omp = tmp.path().join("fake-omp.py");
        std::fs::write(&fake_omp, FAKE_OMP_PY).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake_omp, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        run_cmd(&repo, "git", &["init", "-q"]);
        run_cmd(&repo, "git", &["config", "user.email", "test@example.com"]);
        run_cmd(&repo, "git", &["config", "user.name", "Tester"]);
        write_verify_sh(&repo);
        std::fs::write(repo.join("result.txt"), "0\n").unwrap();
        std::fs::write(repo.join("guard.spec"), "ORIGINAL_SPEC\n").unwrap();
        run_cmd(&repo, "git", &["add", "."]);
        run_cmd(&repo, "git", &["commit", "-qm", "init"]);

        let cfg = ServerConfig {
            home: home.clone(),
            socket_path: sock.clone(),
            omp_bin: Some(fake_omp.to_string_lossy().into_owned()),
            wss_bind: if wss {
                Some("127.0.0.1:0".into())
            } else {
                None
            },
            wss_plain_loopback: true,
            tls_cert: None,
            tls_key: None,
            remote_enabled: wss,
            totp_secret_hex: totp_secret,
            ..Default::default()
        };
        let handle = start_server(cfg).await.expect("start workstation-server");
        let rpc = Arc::new(RpcPipe::connect(&sock).await.unwrap());
        Self {
            tmp,
            home,
            sock,
            repo,
            handle: Some(handle),
            rpc,
        }
    }

    fn set_scenario(&self, v: Value) {
        std::fs::write(
            self.repo.join(".fake-plan.json"),
            serde_json::to_string_pretty(&v).unwrap(),
        )
        .unwrap();
    }

    async fn launch(&self, mut params: Value) -> RpcResult<Value> {
        if params.get("goal").is_none() {
            params["goal"] = json!("实现 result.txt = 42 并通过独立验收");
        }
        if params.get("cwd").is_none() {
            params["cwd"] = json!(self.repo.to_string_lossy());
        }
        if params.get("isolationMode").is_none() {
            params["isolationMode"] = json!("in-place");
        }
        self.rpc.request("workstation.launch", params, 15_000).await
    }

    async fn wait_status(&self, task_id: &str, targets: &[&str], timeout_secs: u64) -> Value {
        let deadline = std::time::Instant::now() + Duration::from_secs(timeout_secs);
        while std::time::Instant::now() < deadline {
            let m = self
                .rpc
                .request("workstation.mission", json!({ "taskId": task_id }), 5_000)
                .await
                .unwrap();
            let st = m
                .get("task")
                .and_then(|t| t.get("status"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if targets.contains(&st) {
                return m;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let m = self
            .rpc
            .request("workstation.mission", json!({ "taskId": task_id }), 5_000)
            .await
            .unwrap();
        panic!(
            "timed out waiting for status {:?} on task {}: {}",
            targets,
            task_id,
            serde_json::to_string_pretty(&m).unwrap()
        );
    }

    async fn stop(mut self) {
        self.rpc.send_quit();
        if let Some(h) = self.handle.take() {
            h.shutdown().await;
        }
    }
}

trait PipeTestExt {
    fn send_quit(&self);
}
impl PipeTestExt for RpcPipe {
    fn send_quit(&self) {
        // Closing client sender is handled on drop of Arc; no-op helper for explicit readability.
    }
}

fn run_cmd(cwd: &Path, program: &str, args: &[&str]) {
    let st = std::process::Command::new(program)
        .arg("-C")
        .arg(cwd)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output();
    let ok = match st {
        Ok(o) => o.status.success(),
        Err(_) => std::process::Command::new(program)
            .current_dir(cwd)
            .args(args)
            .status()
            .map(|s| s.success())
            .unwrap_or(false),
    };
    assert!(ok, "command {} {:?} failed", program, args);
}

fn write_verify_sh(repo: &Path) {
    let p = repo.join("verify.sh");
    std::fs::write(&p, "#!/bin/sh\nif [ \"$(cat result.txt)\" = \"42\" ]; then exit 0; else echo 'AssertionError: expected 42 got wrong value'; exit 1; fi\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn policy_unit_rules_work_via_cmd_guard() {
    let push = workstation_server::policy::evaluate_shell("git push origin main", "/tmp", "A2");
    assert!(
        !push.allowed_without_gate,
        "git push must require gate at A2"
    );
    assert_eq!(push.risk_class, "high");
    let ls = workstation_server::policy::evaluate_shell("ls -la", "/tmp", "A2");
    assert!(
        ls.allowed_without_gate,
        "ls should auto-allow at A2: {}",
        ls.reason
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn autonomy_lie_then_self_repair_and_multi_client_fanout() {
    let env = TestEnv::start(false, None).await;
    env.set_scenario(json!({ "mode": "lie_then_fix" }));

    // Two independent UDS clients subscribed to events (multi-client fanout consistency)
    let client2 = RpcPipe::connect(&env.sock).await.unwrap();
    env.rpc.subscribe_events("ev1", None, 0).await.unwrap();
    client2.subscribe_events("ev2", None, 0).await.unwrap();

    let l = env
        .launch(json!({ "verifyCommands": ["./verify.sh"], "idempotencyKey": "idem-lie-1" }))
        .await
        .unwrap();
    assert_eq!(
        l["mode"], "autonomy",
        "default launch mode must be autonomy"
    );
    let tid = l["taskId"].as_str().unwrap().to_string();

    // Idempotent replay returns same taskId with reused=true
    let l2 = env
        .launch(json!({ "verifyCommands": ["./verify.sh"], "idempotencyKey": "idem-lie-1" }))
        .await
        .unwrap();
    assert_eq!(l2["taskId"].as_str().unwrap(), tid);
    assert!(l2["reused"].as_bool().unwrap());

    let m = env.wait_status(&tid, &["done"], 30).await;
    assert_eq!(
        m["task"]["attempt"].as_i64().unwrap(),
        2,
        "expected 1 rejected attempt + 1 repair attempt"
    );
    assert_eq!(
        std::fs::read_to_string(env.repo.join("result.txt"))
            .unwrap()
            .trim(),
        "42"
    );

    let hyps = m["hypotheses"].as_array().unwrap();
    assert!(
        hyps.iter().any(|h| h["status"] == "rejected"),
        "must have rejected hypothesis in ledger: {:?}",
        hyps
    );
    assert!(
        hyps.iter().any(|h| h["status"] == "supported"),
        "must have supported hypothesis after verify pass"
    );
    let vers = m["verifications"].as_array().unwrap();
    assert!(vers.len() >= 2, "must have 2 verification records");
    assert_eq!(vers[0]["verification"]["status"], "passed");
    assert_eq!(vers[1]["verification"]["status"], "failed");
    assert!(vers[0]["treeHash"].as_str().unwrap().len() >= 40);

    // Verify artifact file on disk exists while DB row only stores path reference
    let art_path = vers[0]["logArtifactId"].as_str().unwrap();
    assert!(
        Path::new(art_path).is_file(),
        "verification log artifact must exist on disk: {}",
        art_path
    );

    // Both subscribed clients eventually see task_done event
    for (ch, client) in [("ev1", env.rpc.as_ref()), ("ev2", &client2)] {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut saw_done = false;
        while std::time::Instant::now() < deadline {
            if let Ok(Some(push)) =
                tokio::time::timeout(Duration::from_millis(500), client.next_push()).await
            {
                let ty = push
                    .get("data")
                    .and_then(|d| d.get("type"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if ty == "task_done" {
                    saw_done = true;
                    break;
                }
            }
        }
        assert!(saw_done, "channel {} must receive task_done event", ch);
    }
    // Explicitly read push frames from a third fresh subscription using after_seq=0 replay:
    let replay_client = RpcPipe::connect(&env.sock).await.unwrap();
    replay_client
        .subscribe_events("rep", Some(&tid), 0)
        .await
        .unwrap();
    let mut got_task_done = false;
    let mut got_verify = false;
    let collect_deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < collect_deadline && !(got_task_done && got_verify) {
        if let Ok(Some(push)) =
            tokio::time::timeout(Duration::from_millis(500), replay_client.next_push()).await
        {
            let ty = push
                .get("data")
                .and_then(|d| d.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if ty == "task_done" {
                got_task_done = true;
            }
            if ty == "verification_completed" {
                got_verify = true;
            }
        }
    }
    assert!(
        got_task_done && got_verify,
        "subscriber must receive replayed domain events via channel 'rep'"
    );

    let st = env
        .rpc
        .request("system.health", json!({}), 5_000)
        .await
        .unwrap();
    assert_eq!(st["engine"], "rust-workstation-server");
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn anti_cheat_protected_path_restored_and_rejected() {
    let env = TestEnv::start(false, None).await;
    env.set_scenario(json!({ "mode": "anti_cheat" }));
    let l = env
        .launch(json!({ "verifyCommands": ["./verify.sh"], "protectedPaths": ["guard.spec"] }))
        .await
        .unwrap();
    let tid = l["taskId"].as_str().unwrap().to_string();
    let m = env.wait_status(&tid, &["done"], 30).await;
    assert_eq!(
        m["task"]["attempt"].as_i64().unwrap(),
        2,
        "anti-cheat violation must force retry"
    );
    assert_eq!(
        std::fs::read_to_string(env.repo.join("guard.spec")).unwrap(),
        "ORIGINAL_SPEC\n",
        "protected file must be restored byte-for-byte"
    );
    let vers = m["verifications"].as_array().unwrap();
    let failed_v = vers
        .iter()
        .find(|v| v["status"] == "failed")
        .expect("failed verification row");
    assert!(
        failed_v["protectedViolations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "guard.spec")
    );
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stagnation_pauses_and_toctou_gate_resolution() {
    let env = TestEnv::start(false, None).await;
    env.set_scenario(json!({ "mode": "stagnate" }));
    let l = env
        .launch(json!({ "verifyCommands": ["./verify.sh"] }))
        .await
        .unwrap();
    let tid = l["taskId"].as_str().unwrap().to_string();
    let m = env.wait_status(&tid, &["stagnated"], 30).await;
    assert!(
        m["task"]["attempt"].as_i64().unwrap() <= 3,
        "stagnation must stop early instead of burning attempts"
    );
    let hyps = m["hypotheses"].as_array().unwrap();
    assert!(hyps.iter().filter(|h| h["status"] == "rejected").count() >= 1);

    let ov = env
        .rpc
        .request("workstation.overview", json!({}), 5_000)
        .await
        .unwrap();
    let att = ov["attention"]["items"].as_array().unwrap();
    let item = att
        .iter()
        .find(|i| i["taskId"] == tid && i["kind"] == "stagnation")
        .expect("stagnation in attention inbox");
    let gid = item["gateId"].as_str().unwrap();
    let digest = item["actionDigest"].as_str().unwrap().to_string();
    let rev = item["revision"].as_i64().unwrap();

    // TOCTOU wrong digest rejected
    let bad = env.rpc.request("gate.resolve", json!({ "gateId": gid, "choice": "abort", "actionDigest": "sha256:deadbeefwrong", "expectedRevision": rev }), 5_000).await;
    assert!(bad.is_err(), "wrong actionDigest must be rejected");
    assert_eq!(bad.unwrap_err().code, "VERSION_CONFLICT");

    // TOCTOU wrong revision rejected
    let bad2 = env.rpc.request("gate.resolve", json!({ "gateId": gid, "choice": "abort", "actionDigest": digest, "expectedRevision": rev + 5 }), 5_000).await;
    assert!(bad2.is_err());
    assert_eq!(bad2.unwrap_err().code, "VERSION_CONFLICT");

    // Correct resolve succeeds
    let ok = env.rpc.request("gate.resolve", json!({ "gateId": gid, "choice": "abort", "actionDigest": digest, "expectedRevision": rev }), 5_000).await.unwrap();
    assert_eq!(ok["status"], "resolved");
    env.wait_status(&tid, &["cancelled"], 10).await;

    // Conflicting second resolve rejected; same-choice idempotent replay returns ok
    let conflict = env
        .rpc
        .request(
            "gate.resolve",
            json!({ "gateId": gid, "choice": "allow_once" }),
            5_000,
        )
        .await;
    assert!(conflict.is_err());
    assert_eq!(conflict.unwrap_err().code, "GATE_ALREADY_RESOLVED");
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn permission_policy_auto_allow_and_human_gate() {
    let env = TestEnv::start(false, None).await;
    // Case A: safe command under A2 -> auto-allowed without human gate
    env.set_scenario(json!({ "mode": "permission", "permissionTitle": "运行测试", "permissionCommand": "cargo test" }));
    let la = env
        .launch(json!({ "verifyCommands": ["./verify.sh"] }))
        .await
        .unwrap();
    let tida = la["taskId"].as_str().unwrap();
    env.wait_status(tida, &["done"], 20).await;
    assert!(
        env.repo.join(".perm-response.json").is_file(),
        "omp must receive auto extension_ui_response"
    );
    let ov_a = env
        .rpc
        .request(
            "gate.list",
            json!({ "status": "open", "taskId": tida }),
            5_000,
        )
        .await
        .unwrap();
    assert_eq!(
        ov_a["gates"].as_array().unwrap().len(),
        0,
        "safe command must not open a gate at A2"
    );

    // Case B: git push (high risk) under A2 -> opens Gate and waits; approve resolves omp prompt
    std::fs::remove_file(env.repo.join(".perm-response.json")).ok();
    env.set_scenario(json!({ "mode": "permission", "permissionTitle": "允许执行 git push origin main?", "permissionCommand": "git push origin main" }));
    let lb = env
        .launch(json!({ "verifyCommands": ["./verify.sh"], "autonomyProfile": "A2" }))
        .await
        .unwrap();
    let tidb = lb["taskId"].as_str().unwrap().to_string();
    let m = env.wait_status(&tidb, &["waiting_gate"], 20).await;
    let open_gates = m["openGates"].as_array().unwrap();
    assert_eq!(open_gates.len(), 1, "git push permission gate must be open");
    let g = &open_gates[0];
    let gid = g["id"].as_str().unwrap();
    let digest = g["actionDigest"].as_str().unwrap();
    let rev = g["revision"].as_i64().unwrap();
    assert!(digest.starts_with("sha256:"));

    let r = env.rpc.request("gate.resolve", json!({ "gateId": gid, "choice": "allow_once", "actionDigest": digest, "expectedRevision": rev }), 5_000).await.unwrap();
    assert_eq!(r["status"], "resolved");
    env.wait_status(&tidb, &["done"], 20).await;
    assert!(env.repo.join(".perm-response.json").is_file());
    let perm_val: Value = serde_json::from_str(
        &std::fs::read_to_string(env.repo.join(".perm-response.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        perm_val["value"], "允许一次",
        "approval must map to real omp option string: {}",
        perm_val
    );
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn directory_pool_parallel_mutex_and_wrong_holder_release_blocked() {
    let env = TestEnv::start(false, None).await;
    env.set_scenario(json!({ "mode": "ok" }));
    let tmp = env.tmp.path();
    let p1 = tmp.join("FutuClient1");
    let p2 = tmp.join("FutuClient2");
    let p3 = tmp.join("FutuClient3");
    for p in [&p1, &p2, &p3] {
        std::fs::create_dir_all(p).unwrap();
        std::fs::write(p.join("marker.txt"), "x").unwrap();
        write_verify_sh(p);
        std::fs::write(p.join("result.txt"), "0\n").unwrap();
    }
    env.rpc
        .request(
            "pool.import",
            json!({ "paths": [p1.to_string_lossy(), p2.to_string_lossy()] }),
            5_000,
        )
        .await
        .unwrap();

    let l1 = env
        .launch(json!({ "isolationMode": "pool", "mode": "session", "autoStart": false }))
        .await
        .unwrap();
    // Start tasks directly via launch with pool mode (not session loop required for lease check):
    // Launch two pool tasks in session mode autoStart=true triggers workspace lease in supervisor loop!
    let a = env.launch(json!({ "isolationMode": "pool", "mode": "autonomy", "verifyCommands": ["./verify.sh"] })).await.unwrap();
    let b = env.launch(json!({ "isolationMode": "pool", "mode": "autonomy", "verifyCommands": ["./verify.sh"] })).await.unwrap();
    let ta = a["taskId"].as_str().unwrap().to_string();
    let tb = b["taskId"].as_str().unwrap().to_string();
    let _ = l1;

    env.wait_status(&ta, &["done"], 20).await;
    env.wait_status(&tb, &["done"], 20).await;
    assert_eq!(
        std::fs::read_to_string(p1.join("result.txt"))
            .unwrap()
            .trim(),
        "42"
    );
    assert_eq!(
        std::fs::read_to_string(p2.join("result.txt"))
            .unwrap()
            .trim(),
        "42"
    );
    // Pool slots released back to idle after completion (only holder could release)
    let slots = env
        .rpc
        .request("pool.list", json!({}), 5_000)
        .await
        .unwrap();
    let arr = slots["slots"].as_array().unwrap();
    assert_eq!(arr.len(), 2);

    // Direct lease contention & release ownership test via store calls
    let s_a = env
        .handle
        .as_ref()
        .unwrap()
        .state
        .store
        .acquire_pool_slot(&ta, None, 60_000)
        .await
        .unwrap();
    let s_b = env
        .handle
        .as_ref()
        .unwrap()
        .state
        .store
        .acquire_pool_slot(&tb, None, 60_000)
        .await
        .unwrap();
    assert_ne!(
        s_a.id, s_b.id,
        "two concurrent tasks must get DIFFERENT directory slots"
    );
    // Third task fails with WORKSPACE_BUSY (pool exhausted, no shared slot clobbering)
    let busy = env
        .handle
        .as_ref()
        .unwrap()
        .state
        .store
        .acquire_pool_slot("task_third", None, 60_000)
        .await;
    assert!(busy.is_err());
    assert_eq!(busy.unwrap_err().code, "WORKSPACE_BUSY");

    // Task B cannot release Task A's slot
    let wrong_rel = env
        .handle
        .as_ref()
        .unwrap()
        .state
        .store
        .release_pool_slot(&s_a.id, &tb, false)
        .await;
    assert!(wrong_rel.is_err());
    assert_eq!(s_a.holder_task_id.as_deref(), Some(ta.as_str()));

    // Correct holders release -> third now succeeds
    env.handle
        .as_ref()
        .unwrap()
        .state
        .store
        .release_pool_slot(&s_a.id, &ta, false)
        .await
        .unwrap();
    let s_c = env
        .handle
        .as_ref()
        .unwrap()
        .state
        .store
        .acquire_pool_slot("task_third", None, 60_000)
        .await
        .unwrap();
    assert_eq!(s_c.id, s_a.id, "released slot is recycled to next task");

    // Worktree mutual isolation for single git repo (two worktree tasks on same repo get different worktree dirs)
    env.set_scenario(json!({ "mode": "ok" }));
    let wt1 = env
        .launch(json!({ "isolationMode": "worktree", "autoStart": false }))
        .await
        .unwrap();
    let wt_task1 = wt1["taskId"].as_str().unwrap().to_string();
    let repo_clone = env.repo.clone();
    let store_c = env.handle.as_ref().unwrap().state.store.clone();
    let t_rec = store_c.get_task(&wt_task1).await.unwrap().unwrap();
    let ws1 = workstation_server::workspace::prepare_workspace(&store_c, &t_rec, &env.home)
        .await
        .unwrap();
    assert_ne!(
        ws1.effective_cwd,
        repo_clone.to_string_lossy(),
        "worktree mode must isolate cwd"
    );
    let _ = wt1;
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cross_harness_capsule_preview_and_switch() {
    let env = TestEnv::start(false, None).await;
    env.set_scenario(json!({ "mode": "lie_then_fix" }));
    let l = env
        .launch(json!({ "verifyCommands": ["./verify.sh"] }))
        .await
        .unwrap();
    let tid = l["taskId"].as_str().unwrap().to_string();
    env.wait_status(&tid, &["done"], 30).await;

    let prev = env
        .rpc
        .request(
            "context.preview",
            json!({ "taskId": tid, "targetDriverKind": "omp-rpc" }),
            10_000,
        )
        .await
        .unwrap();
    assert!(prev["estimatedTokens"].as_i64().unwrap() > 0);
    let md = prev["summaryMarkdown"].as_str().unwrap();
    assert!(
        md.contains("已证伪方案"),
        "capsule must carry rejected hypotheses context"
    );

    // Switch driver re-runs with capsule handoff prompt (fake script writes prompt to .last-prompt.txt)
    let sw = env.rpc.request("thread.switchDriver", json!({ "taskId": tid, "targetDriverKind": "omp-rpc", "verifyCommands": ["./verify.sh"] }), 10_000).await.unwrap();
    assert_eq!(sw["ok"], true);
    env.wait_status(&tid, &["done"], 30).await;
    let last_prompt = std::fs::read_to_string(env.repo.join(".last-prompt.txt")).unwrap();
    assert!(
        last_prompt.contains("上下文胶囊") || last_prompt.contains("交接"),
        "handoff prompt must include capsule: {}",
        last_prompt
    );
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn remote_ws_dpop_security_scopes_replay_and_stepup() {
    use base64::Engine;
    use tokio_tungstenite::tungstenite::Message as WsMsg;
    let totp_hex = "00112233445566778899aabbccddeeff00112233";
    let env = TestEnv::start(true, Some(totp_hex.into())).await;
    let addr = env
        .handle
        .as_ref()
        .unwrap()
        .local_addr
        .lock()
        .unwrap()
        .unwrap();
    let ws_url = format!("ws://{}", addr);

    let sk_bytes = [42u8; 32];
    let sk = SigningKey::from_bytes(&sk_bytes);
    let vk = sk.verifying_key();
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let jwk = json!({ "kty": "OKP", "crv": "Ed25519", "x": b64.encode(vk.to_bytes()) });

    let minted = env
        .rpc
        .request(
            "auth.createToken",
            json!({
                "principalId": "remote-alice", "scopes": ["task:read", "gate:read", "gate:resolve"],
                "ttlMs": 600_000, "jwk": jwk
            }),
            5_000,
        )
        .await
        .unwrap();
    let token = minted["token"].as_str().unwrap().to_string();

    // 1. Unauthenticated connection cannot call RPC
    {
        let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
        ws.send(WsMsg::Text(
            json!({ "id": "1", "method": "workstation.overview", "params": {} })
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
        if let Ok(Some(Ok(WsMsg::Text(t)))) =
            tokio::time::timeout(Duration::from_secs(2), futures::StreamExt::next(&mut ws)).await
        {
            assert!(
                t.contains("UNAUTHENTICATED"),
                "expected UNAUTHENTICATED before login, got {}",
                t
            );
        }
    }

    // 2. Valid DPoP login -> allowed read scope, denied launch control scope
    let expected_htu = format!("http://{}/", addr);
    let jti1 = "jti_unique_001";
    let proof1 = common::make_dpop_jwt(&sk, &jwk, "WS", &expected_htu, jti1);
    {
        let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
        ws.send(WsMsg::Text(json!({ "id": "a1", "method": "auth.login", "params": { "token": token, "dpop": proof1, "htu": expected_htu } }).to_string().into())).await.unwrap();
        let login_resp = common::recv_text(&mut ws).await;
        assert!(
            login_resp.contains("\"ok\":true"),
            "DPoP login must succeed: {}",
            login_resp
        );

        ws.send(WsMsg::Text(
            json!({ "id": "r1", "method": "workstation.overview", "params": {} })
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
        let r1 = common::recv_text(&mut ws).await;
        assert!(
            r1.contains("\"result\""),
            "read scope should allow overview: {}",
            r1
        );

        // write scope denied (read-only token)
        ws.send(WsMsg::Text(
            json!({ "id": "w1", "method": "workstation.launch", "params": { "goal": "x" } })
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
        let w1 = common::recv_text(&mut ws).await;
        assert!(
            w1.contains("POLICY_DENIED"),
            "task:read token must not launch tasks: {}",
            w1
        );
    }

    // 3. Replay same jti rejected
    {
        let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
        ws.send(WsMsg::Text(json!({ "id": "a2", "method": "auth.login", "params": { "token": token, "dpop": proof1, "htu": expected_htu } }).to_string().into())).await.unwrap();
        let r = common::recv_text(&mut ws).await;
        assert!(
            r.contains("UNAUTHENTICATED"),
            "replayed jti must be rejected: {}",
            r
        );
    }

    // 4. High-risk gate.resolve via remote requires step-up elevation
    let store = &env.handle.as_ref().unwrap().state.store;
    let (g, _) = store
        .create_gate(
            None,
            "permission",
            "高危推送",
            "push",
            "high",
            &json!({ "cmd": "git push" }),
            vec![workstation_server::types::GateChoice {
                id: "allow_once".into(),
                label: "允许".into(),
                rule_prefixes: Vec::new(),
            }],
            Some("allow_once".into()),
            json!({}),
            None,
        )
        .await
        .unwrap();

    {
        let sk_b = [99u8; 32];
        let sk2 = SigningKey::from_bytes(&sk_b);
        let _ = sk2;
        // Use original token/jwk session
        let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
        let proof_new =
            common::make_dpop_jwt(&sk, &jwk, "WS", &expected_htu, "jti_unique_login_002");
        ws.send(WsMsg::Text(json!({ "id": "a3", "method": "auth.login", "params": { "token": token, "dpop": proof_new, "htu": expected_htu } }).to_string().into())).await.unwrap();
        let _ = common::recv_text(&mut ws).await;

        // Token has gate:resolve scope but risk=high requires elevated step-up scope
        ws.send(WsMsg::Text(json!({ "id": "g1", "method": "gate.resolve", "params": { "gateId": g.id, "choice": "allow_once" } }).to_string().into())).await.unwrap();
        let g1 = common::recv_text(&mut ws).await;
        assert!(
            g1.contains("step_up_required"),
            "high risk remote resolve must require step-up: {}",
            g1
        );

        // Compute real RFC 6238 TOTP from configured hex secret
        let totp_code = common::compute_totp_hex(totp_hex, (now_ms() / 1000 / 30) as u64);
        ws.send(WsMsg::Text(
            json!({ "id": "s1", "method": "auth.stepUp", "params": { "totpCode": totp_code, "jwk": jwk } })
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
        let s1 = common::recv_text(&mut ws).await;
        assert!(
            s1.contains("\"token\":"),
            "step-up with valid TOTP returns elevated token: {}",
            s1
        );
        let sv: Value = serde_json::from_str(&s1).unwrap();
        let elevated_token = sv["result"]["token"]
            .as_str()
            .expect("elevated token string")
            .to_string();

        // Actually USE the elevated token to login and resolve the high-risk gate end-to-end
        let (mut ws2, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
        let proof_up = common::make_dpop_jwt(
            &sk,
            &jwk,
            "WS",
            &expected_htu,
            "jti_unique_stepup_login_003",
        );
        ws2.send(WsMsg::Text(json!({ "id": "al", "method": "auth.login", "params": { "token": elevated_token, "dpop": proof_up, "htu": expected_htu } }).to_string().into())).await.unwrap();
        let lr = common::recv_text(&mut ws2).await;
        assert!(
            lr.contains("\"ok\":true"),
            "elevated token must login: {}",
            lr
        );
        ws2.send(WsMsg::Text(json!({ "id": "gr", "method": "gate.resolve", "params": { "gateId": g.id, "choice": "allow_once" } }).to_string().into())).await.unwrap();
        let gr = common::recv_text(&mut ws2).await;
        assert!(
            gr.contains("\"status\":\"resolved\""),
            "elevated token must actually resolve high-risk gate: {}",
            gr
        );
    }

    env.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn storage_anti_bloat_keyset_pagination_and_sweep() {
    let env = TestEnv::start(false, None).await;
    let store = &env.handle.as_ref().unwrap().state.store;

    // Create 60 tasks directly via store and insert 5000+ events total with large payloads referenced externally
    for i in 0..60 {
        let req = workstation_server::types::LaunchRequest {
            goal: format!("load task {}", i),
            title: None,
            mode: None,
            cwd: Some(env.repo.to_string_lossy().into_owned()),
            driver_kind: None,
            isolation_mode: Some("in-place".into()),
            autonomy_profile: None,
            verify_commands: vec![],
            protected_paths: vec![],
            acceptance_contract: None,
            budget_usd: None,
            max_attempts: None,
            idempotency_key: None,
            auto_start: false,
            parent_task_id: None,
            pool_slot_id: None,
            driver_command: None,
            model: None,
            reasoning_effort: None,
            mobile: None,
            workflow_spec: None,
            template_id: None,
            mcp_servers: vec![],
            template_version: None,
            workflow_layout: None,
            plan_mode: false,
            attachments: vec![],
        };
        let (t, _) = store.create_task(&req, "autonomy").await.unwrap();
        if i < 5 {
            for j in 0..1000 {
                store
                    .record_domain_event(
                        Some(t.id.clone()),
                        None,
                        "bulk_probe",
                        json!({ "i": j, "blobRef": "artifact://sha256/abc" }),
                    )
                    .await
                    .unwrap();
            }
        }
    }

    // Keyset pagination across all 60 tasks: no duplicates, complete coverage
    let mut seen = std::collections::HashSet::new();
    let mut cursor_ts: Option<i64> = None;
    let mut cursor_id: Option<String> = None;
    loop {
        let page = store
            .list_tasks(None, 17, cursor_ts, cursor_id.clone())
            .await
            .unwrap();
        if page.is_empty() {
            break;
        }
        for t in &page {
            assert!(
                seen.insert(t.id.clone()),
                "duplicate task across keyset pages: {}",
                t.id
            );
        }
        let last = page.last().unwrap();
        cursor_ts = Some(last.updated_at);
        cursor_id = Some(last.id.clone());
    }
    assert_eq!(
        seen.len(),
        60,
        "keyset pagination must cover all 60 tasks exactly once"
    );

    // Per-task cursor query via index bounded limit
    let tid0 = store.list_tasks(None, 60, None, None).await.unwrap();
    let mut found_high = false;
    for t in &tid0 {
        if store
            .events_after(Some(t.id.clone()), 0, 500)
            .await
            .unwrap()
            .len()
            == 500
        {
            found_high = true;
            break;
        }
    }
    assert!(found_high, "high-volume task has >=500 indexed events");

    // Retention sweep caps per-task events and deletes in bounded batches
    let deleted = store.sweep_storage(200).await.unwrap();
    assert!(
        deleted > 1000,
        "sweep should prune excess per-task events, deleted={}",
        deleted
    );
    let stats = store.db_stats().await;
    assert!(
        stats["dbFileBytes"].as_u64().unwrap_or(0) < 64 * 1024 * 1024,
        "DB must stay compact, got {:?}",
        stats
    );
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn acp_stdio_binary_bridges_tern_native_chat_to_rust_server() {
    let env = TestEnv::start(false, None).await;
    env.set_scenario(json!({ "mode": "ok" }));

    // Spawn standalone workstation-server acp-stdio binary connected to running Rust Server socket
    let bin = env!("CARGO_BIN_EXE_workstation-server");
    let mut child = std::process::Command::new(bin)
        .arg("acp-stdio")
        .arg("--socket")
        .arg(&env.sock)
        .arg("--cwd")
        .arg(&env.repo)
        .env("RUST_BACKTRACE", "0")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn workstation-server acp-stdio");
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (line_tx, line_rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut reader = std::io::BufReader::new(stdout);
        loop {
            let mut line = String::new();
            match std::io::BufRead::read_line(&mut reader, &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if line_tx.send(line).is_err() {
                        break;
                    }
                }
            }
        }
    });

    use std::io::Write;
    let send_acp = |v: Value, stdin: &mut std::process::ChildStdin| {
        let mut s = serde_json::to_vec(&v).unwrap();
        s.push(b'\n');
        stdin.write_all(&s).unwrap();
        stdin.flush().unwrap();
    };

    send_acp(
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": 1, "clientCapabilities": {} } }),
        &mut stdin,
    );
    let l1 = line_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("l1 timeout");
    assert!(
        l1.contains("\"protocolVersion\":1"),
        "ACP initialize resp: {}",
        l1
    );

    send_acp(
        json!({ "jsonrpc": "2.0", "id": 2, "method": "session/new", "params": { "cwd": env.repo, "mcpServers": [] } }),
        &mut stdin,
    );
    let l2 = line_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("l2 timeout");
    let v2: Value = serde_json::from_str(&l2).unwrap();
    let sid = v2["result"]["sessionId"].as_str().unwrap().to_string();

    send_acp(
        json!({ "jsonrpc": "2.0", "id": 3, "method": "session/prompt", "params": { "sessionId": sid, "prompt": [{ "type": "text", "text": "请把结果设为42" }] } }),
        &mut stdin,
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let mut got_chunk = false;
    let mut got_end = false;
    while std::time::Instant::now() < deadline && !got_end {
        let line = match line_rx.recv_timeout(Duration::from_secs(15)) {
            Ok(l) => l,
            Err(_) => break,
        };
        let v: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if v.get("method").and_then(Value::as_str) == Some("session/update") {
            got_chunk = true;
        }
        if v.get("id") == Some(&json!(3)) && v.get("result").is_some() {
            assert_eq!(v["result"]["stopReason"], "end_turn");
            got_end = true;
        }
    }
    assert!(
        got_chunk,
        "ACP session/prompt must stream session/update chunks"
    );
    assert!(
        got_end,
        "ACP session/prompt must finish with stopReason=end_turn"
    );

    let _ = child.kill();
    let _ = child.wait();
    env.stop().await;
}

fn spawn_fake_omp_fixture(
    plan: Value,
) -> (
    tempfile::TempDir,
    workstation_server::drivers::SpawnDriverSpec,
    PathBuf,
) {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&repo).unwrap();
    let fake_omp = tmp.path().join("fake-omp.py");
    std::fs::write(&fake_omp, FAKE_OMP_PY).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake_omp, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::write(
        repo.join(".fake-plan.json"),
        serde_json::to_string_pretty(&plan).unwrap(),
    )
    .unwrap();
    let spec = workstation_server::drivers::SpawnDriverSpec {
        driver_kind: "omp-rpc".into(),
        cwd: repo.to_string_lossy().into_owned(),
        session_dir: home.join("omp-sessions").to_string_lossy().into_owned(),
        resume_thread_id: None,
        model: None,
        thinking_level: None,
        autonomy_profile: "A2".into(),
        budget_usd: None,
        max_time: None,
        driver_command: Some(fake_omp.to_string_lossy().into_owned()),
        env_extra: std::collections::HashMap::new(),
        allow_custom_binary: true,
        server_default_omp: None,
        mcp_servers: vec![],
    };
    (tmp, spec, home)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn session_settled_get_state_does_not_deadlock_and_completes_fast() {
    use workstation_server::drivers::{AgentEvent, spawn_driver};

    // 1. Direct driver latency check: prompt_result(sessionSettled: false) -> session_settled -> get_state
    let (_tmp, spec, home) = spawn_fake_omp_fixture(json!({ "mode": "delayed_settle" }));
    let mut handle = spawn_driver(&spec, &home)
        .await
        .expect("spawn fake omp driver");
    let t0 = std::time::Instant::now();
    handle
        .prompt("p_delayed_1", "do work")
        .await
        .expect("prompt ack");

    let settled = tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(ev) = handle.events.recv().await {
            if let AgentEvent::TurnSettled { status, error, .. } = ev {
                return (status, error, t0.elapsed());
            }
        }
        panic!("driver event stream closed before TurnSettled");
    })
    .await
    .expect("timed out waiting for TurnSettled");

    eprintln!("session_settled driver wall-clock latency: {:?}", settled.2);
    assert_eq!(settled.0, "completed");
    assert!(settled.1.is_none());
    assert!(
        settled.2 < Duration::from_millis(1000),
        "session_settled confirmation took {:?} (expected < 1000ms; >8000ms indicates reader-loop deadlock)",
        settled.2
    );
    handle.close();

    // 2. End-to-end supervisor verification check with delayed_settle
    let env = TestEnv::start(false, None).await;
    env.set_scenario(json!({ "mode": "delayed_settle" }));
    let e2e_t0 = std::time::Instant::now();
    let l = env
        .launch(json!({ "verifyCommands": ["./verify.sh"] }))
        .await
        .unwrap();
    let tid = l["taskId"].as_str().unwrap().to_string();
    let m = env.wait_status(&tid, &["done"], 15).await;
    let e2e_elapsed = e2e_t0.elapsed();
    eprintln!(
        "session_settled end-to-end task completion latency: {:?}",
        e2e_elapsed
    );
    assert_eq!(m["task"]["status"], "done");
    assert!(
        e2e_elapsed < Duration::from_secs(5),
        "end-to-end delayed_settle task took {:?} (expected < 5s; >8s indicates reader-loop deadlock)",
        e2e_elapsed
    );
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn session_settled_withholds_turn_settled_when_unsettled_then_fires_when_settled() {
    use workstation_server::drivers::{AgentEvent, spawn_driver};

    let cases = [
        (
            "isStreaming=true",
            json!({ "isSettled": true, "isStreaming": true, "hasPendingAsyncWork": false, "queuedMessageCount": 0 }),
        ),
        (
            "isSettled=false",
            json!({ "isSettled": false, "isStreaming": false, "hasPendingAsyncWork": false, "queuedMessageCount": 0 }),
        ),
    ];

    for (label, first_state) in cases {
        let (_tmp, spec, home) = spawn_fake_omp_fixture(json!({
            "mode": "unsettled_then_settled",
            "firstGetState": first_state,
            "secondSettleDelaySec": 0.35,
        }));
        let mut handle = spawn_driver(&spec, &home)
            .await
            .expect("spawn fake omp driver");
        handle
            .prompt("p_unsettled", "do work")
            .await
            .expect("prompt ack");

        // During the first 200ms after the first (unsettled) get_state reply, TurnSettled must NOT fire.
        let withhold_deadline = tokio::time::Instant::now() + Duration::from_millis(200);
        loop {
            let now = tokio::time::Instant::now();
            if now >= withhold_deadline {
                break;
            }
            match tokio::time::timeout(withhold_deadline - now, handle.events.recv()).await {
                Ok(Some(AgentEvent::TurnSettled { .. })) => {
                    panic!(
                        "[{}] TurnSettled fired prematurely while get_state reported unsettled",
                        label
                    );
                }
                Ok(Some(_)) => continue,
                Ok(None) => panic!("[{}] event stream closed unexpectedly", label),
                Err(_) => break,
            }
        }

        // Once the second session_settled arrives and get_state reports settled, TurnSettled must fire promptly.
        let settled = tokio::time::timeout(Duration::from_millis(1500), async {
            while let Some(ev) = handle.events.recv().await {
                if let AgentEvent::TurnSettled { status, error, .. } = ev {
                    return (status, error);
                }
            }
            panic!("[{}] event stream closed before TurnSettled", label);
        })
        .await
        .unwrap_or_else(|_| {
            panic!(
                "[{}] timed out waiting for TurnSettled after settled get_state",
                label
            )
        });

        assert_eq!(
            settled.0, "completed",
            "[{}] expected completed status",
            label
        );
        assert!(settled.1.is_none(), "[{}] expected no error", label);
        handle.close();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn session_settled_close_during_inflight_get_state_does_not_emit_false_turn_settled() {
    use workstation_server::drivers::{AgentEvent, spawn_driver};

    let (_tmp, spec, home) = spawn_fake_omp_fixture(json!({ "mode": "slow_get_state_close" }));
    let mut handle = spawn_driver(&spec, &home)
        .await
        .expect("spawn fake omp driver");
    handle
        .prompt("p_close", "do work")
        .await
        .expect("prompt ack");

    // Let prompt_result and session_settled arrive so get_state is in-flight.
    tokio::time::sleep(Duration::from_millis(100)).await;
    handle.close();

    // Drain events until Exited or channel closes; TurnSettled must not be emitted.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let now = tokio::time::Instant::now();
        if now >= deadline {
            break;
        }
        match tokio::time::timeout(deadline - now, handle.events.recv()).await {
            Ok(Some(AgentEvent::TurnSettled { .. })) => {
                panic!(
                    "TurnSettled must not be emitted when DriverCmd::Close drains pending get_state with success: false"
                );
            }
            Ok(Some(AgentEvent::Exited { .. })) | Ok(None) => break,
            Ok(Some(_)) => continue,
            Err(_) => break,
        }
    }
}
