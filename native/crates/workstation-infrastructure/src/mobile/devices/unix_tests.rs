use super::super::tests::FakeMobileStore;
use super::*;
use std::path::Path;
use std::time::Instant;

fn write_exec_script(path: &Path, content: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, content).unwrap();
    let mut perms = std::fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(path, perms).unwrap();
}

async fn test_store(dir: &Path) -> FakeMobileStore {
    FakeMobileStore::with_artifacts_dir(dir.join("artifacts"))
}

#[tokio::test]
async fn list_mobile_devices_runs_probes_and_store_concurrently() {
    let dir = tempfile::tempdir().unwrap();
    let store = test_store(dir.path()).await;

    let fake_xcrun = dir.path().join("fake-xcrun");
    write_exec_script(
        &fake_xcrun,
        r#"#!/bin/sh
sleep 0.3
cat <<'JSON'
{
  "devices": {
    "com.apple.CoreSimulator.SimRuntime.iOS-18-0": [
      { "udid": "IOS-1", "name": "iPhone 16", "state": "Booted" }
    ]
  }
}
JSON
"#,
    );

    let fake_adb = dir.path().join("fake-adb");
    write_exec_script(
        &fake_adb,
        "#!/bin/sh\nsleep 0.3\nprintf 'List of devices attached\\nemulator-5554\\tdevice product:sdk\\n'\n",
    );

    let fake_emulator = dir.path().join("fake-emulator");
    write_exec_script(
        &fake_emulator,
        "#!/bin/sh\nsleep 0.3\nprintf 'Pixel_9_API_35\\n'\n",
    );

    let tools = MobileToolBins {
        baguette: Some("/fake/baguette".into()),
        xcrun: Some(fake_xcrun.to_string_lossy().into_owned()),
        adb: Some(fake_adb.to_string_lossy().into_owned()),
        emulator: Some(fake_emulator.to_string_lossy().into_owned()),
    };

    let started = Instant::now();
    let resp = list_mobile_devices(&store, None, &tools, true).await;
    let elapsed = started.elapsed();

    let devices = resp["devices"].as_array().unwrap();
    assert_eq!(devices.len(), 3);
    assert!(
        elapsed < Duration::from_millis(700),
        "expected concurrent 300ms probes to finish well under 900ms sequential sum, took {elapsed:?}"
    );
}

#[tokio::test]
async fn list_mobile_devices_platform_filter_skips_unrelated_probes() {
    let dir = tempfile::tempdir().unwrap();
    let store = test_store(dir.path()).await;

    let xcrun_marker = dir.path().join("xcrun.ran");
    let adb_marker = dir.path().join("adb.ran");
    let emu_marker = dir.path().join("emu.ran");

    let fake_xcrun = dir.path().join("fake-xcrun");
    write_exec_script(
        &fake_xcrun,
        &format!(
            r#"#!/bin/sh
touch "{}"
printf '{{"devices":{{"com.apple.CoreSimulator.SimRuntime.iOS-18-0":[{{"udid":"IOS-1","name":"iPhone 16","state":"Shutdown"}}]}}}}\n'
"#,
            xcrun_marker.display()
        ),
    );

    let fake_adb = dir.path().join("fake-adb");
    write_exec_script(
        &fake_adb,
        &format!(
            "#!/bin/sh\ntouch \"{}\"\nprintf 'List of devices attached\\nemulator-5554\\tdevice\\n'\n",
            adb_marker.display()
        ),
    );

    let fake_emulator = dir.path().join("fake-emulator");
    write_exec_script(
        &fake_emulator,
        &format!(
            "#!/bin/sh\ntouch \"{}\"\nprintf 'Pixel_9\\n'\n",
            emu_marker.display()
        ),
    );

    let tools = MobileToolBins {
        baguette: None,
        xcrun: Some(fake_xcrun.to_string_lossy().into_owned()),
        adb: Some(fake_adb.to_string_lossy().into_owned()),
        emulator: Some(fake_emulator.to_string_lossy().into_owned()),
    };

    let ios_resp = list_mobile_devices(&store, Some("ios"), &tools, true).await;
    assert_eq!(ios_resp["devices"].as_array().unwrap().len(), 1);
    assert_eq!(ios_resp["devices"][0]["platform"], "ios");
    assert!(xcrun_marker.exists(), "xcrun should run for platform=ios");
    assert!(!adb_marker.exists(), "adb must not run for platform=ios");
    assert!(
        !emu_marker.exists(),
        "emulator must not run for platform=ios"
    );

    std::fs::remove_file(&xcrun_marker).unwrap();

    let android_resp = list_mobile_devices(&store, Some("android"), &tools, true).await;
    assert_eq!(android_resp["devices"].as_array().unwrap().len(), 2);
    assert!(
        !xcrun_marker.exists(),
        "xcrun must not run for platform=android"
    );
    assert!(adb_marker.exists(), "adb should run for platform=android");
    assert!(
        emu_marker.exists(),
        "emulator should run for platform=android"
    );
}

#[tokio::test]
async fn list_mobile_devices_preserves_json_contract_order_and_lease_annotations() {
    let dir = tempfile::tempdir().unwrap();
    let store = test_store(dir.path()).await;

    store
        .acquire_device("ios:IOS-ACTIVE", "task-active", 60_000)
        .await
        .unwrap();
    store
        .acquire_device("android:emulator-5554", "task-expired", -1_000)
        .await
        .unwrap();
    store
        .acquire_device("android-avd:Pixel_9", "task-avd", 60_000)
        .await
        .unwrap();

    let fake_xcrun = dir.path().join("fake-xcrun");
    write_exec_script(
        &fake_xcrun,
        r#"#!/bin/sh
cat <<'JSON'
{
  "devices": {
    "com.apple.CoreSimulator.SimRuntime.iOS-18-0": [
      { "udid": "IOS-ACTIVE", "name": "iPhone Active", "state": "Booted" }
    ],
    "com.apple.CoreSimulator.SimRuntime.iOS-17-5": [
      { "udid": "IOS-FREE", "name": "iPhone Free", "state": "Shutdown" }
    ]
  }
}
JSON
"#,
    );

    let fake_adb = dir.path().join("fake-adb");
    write_exec_script(
        &fake_adb,
        "#!/bin/sh\nprintf 'List of devices attached\\nemulator-5554\\tdevice\\noffline-dev\\toffline\\n'\n",
    );

    let fake_emulator = dir.path().join("fake-emulator");
    write_exec_script(
        &fake_emulator,
        "#!/bin/sh\nprintf 'INFO | ignore me\\nPixel_9\\nPixel_10\\n'\n",
    );

    let tools = MobileToolBins {
        baguette: Some("/bin/fake-baguette".into()),
        xcrun: Some(fake_xcrun.to_string_lossy().into_owned()),
        adb: Some(fake_adb.to_string_lossy().into_owned()),
        emulator: Some(fake_emulator.to_string_lossy().into_owned()),
    };

    let resp = list_mobile_devices(&store, None, &tools, true).await;
    let devices = resp["devices"].as_array().unwrap();
    assert_eq!(devices.len(), 5);

    // iOS runtimes sorted (17-5 before 18-0), then ADB running devices, then AVDs in order
    assert_eq!(devices[0]["id"], "IOS-FREE");
    assert_eq!(devices[0]["platform"], "ios");
    assert_eq!(devices[0]["leaseKey"], "ios:IOS-FREE");
    assert_eq!(devices[0]["leaseState"], "free");
    assert!(devices[0].get("holderTaskId").is_none());

    assert_eq!(devices[1]["id"], "IOS-ACTIVE");
    assert_eq!(devices[1]["platform"], "ios");
    assert_eq!(devices[1]["leaseKey"], "ios:IOS-ACTIVE");
    assert_eq!(devices[1]["leaseState"], "leased");
    assert_eq!(devices[1]["holderTaskId"], "task-active");

    assert_eq!(devices[2]["id"], "android:emulator-5554");
    assert_eq!(devices[2]["platform"], "android");
    assert_eq!(devices[2]["leaseKey"], "android:emulator-5554");
    assert_eq!(devices[2]["leaseState"], "free");
    assert!(devices[2].get("holderTaskId").is_none());

    assert_eq!(devices[3]["id"], "avd:Pixel_9");
    assert_eq!(devices[3]["avdName"], "Pixel_9");
    assert_eq!(devices[3]["leaseKey"], "android-avd:Pixel_9");
    assert_eq!(devices[3]["leaseState"], "leased");
    assert_eq!(devices[3]["holderTaskId"], "task-avd");

    assert_eq!(devices[4]["id"], "avd:Pixel_10");
    assert_eq!(devices[4]["avdName"], "Pixel_10");
    assert_eq!(devices[4]["leaseKey"], "android-avd:Pixel_10");
    assert_eq!(devices[4]["leaseState"], "free");
    assert!(devices[4].get("holderTaskId").is_none());

    assert_eq!(resp["tools"]["baguette"], "/bin/fake-baguette");
    assert_eq!(
        resp["tools"]["xcrun"],
        fake_xcrun.to_string_lossy().as_ref()
    );
    assert_eq!(resp["tools"]["adb"], fake_adb.to_string_lossy().as_ref());
    assert_eq!(
        resp["tools"]["emulator"],
        fake_emulator.to_string_lossy().as_ref()
    );
}

#[tokio::test]
async fn free_emulator_port_single_pass_scan_and_fallbacks() {
    let dir = tempfile::tempdir().unwrap();

    let run_case = |case_id: &str, output_lines: &str, exit_code: i32| {
        let count_file = dir.path().join(format!("adb-{case_id}.count"));
        let fake_adb = dir.path().join(format!("fake-adb-{case_id}"));
        let output_lines = output_lines.to_string();
        async move {
            write_exec_script(
                &fake_adb,
                &format!(
                    "#!/bin/sh\necho 1 >> \"{}\"\ncat <<'EOF'\n{}\nEOF\nexit {}\n",
                    count_file.display(),
                    output_lines,
                    exit_code
                ),
            );
            let tools = MobileToolBins {
                adb: Some(fake_adb.to_string_lossy().into_owned()),
                ..Default::default()
            };
            let port = free_emulator_port(&tools, &MobileContext::system_tools_only()).await;
            let calls = std::fs::read_to_string(&count_file)
                .unwrap_or_default()
                .lines()
                .count();
            (port, calls)
        }
    };

    // K = 0 occupied ports -> 5560, 1 adb call
    let (port, calls) = run_case("k0", "List of devices attached", 0).await;
    assert_eq!(port, 5560);
    assert_eq!(calls, 1);

    // K = 10 occupied ports (5560..=5578, including offline and non-matching prefix 55800) -> 5580, 1 adb call
    let mut k10 = String::from("List of devices attached\n* daemon started successfully");
    for p in (5560..5580).step_by(2) {
        let state = if p == 5560 { "offline" } else { "device" };
        k10.push_str(&format!("\nemulator-{p}\t{state}"));
    }
    k10.push_str("\nemulator-55800\tdevice");
    let (port, calls) = run_case("k10", &k10, 0).await;
    assert_eq!(port, 5580);
    assert_eq!(calls, 1);

    // K = 50 occupied ports (all even ports in 5560..5660) -> 5680, 1 adb call
    let mut k50 = String::from("List of devices attached");
    for p in (5560..5660).step_by(2) {
        k50.push_str(&format!("\nemulator-{p}\tdevice"));
    }
    let (port, calls) = run_case("k50", &k50, 0).await;
    assert_eq!(port, 5680);
    assert_eq!(calls, 1);

    // Non-zero adb exit -> fallback to 5560, 1 adb call
    let (port, calls) = run_case("err", "adb server error", 1).await;
    assert_eq!(port, 5560);
    assert_eq!(calls, 1);
}
