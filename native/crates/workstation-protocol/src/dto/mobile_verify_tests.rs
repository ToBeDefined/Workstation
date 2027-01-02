use super::*;
use serde::Serialize;
use serde_json::{Value, json};

fn assert_roundtrip<T>(value: &Value)
where
    T: serde::de::DeserializeOwned + Serialize,
{
    let decoded: T = serde_json::from_value(value.clone()).expect("sample must deserialize");
    let encoded = serde_json::to_value(decoded).expect("decoded must serialize");
    assert_eq!(&encoded, value);
}

#[test]
fn device_list_roundtrips_free_leased_and_avd_devices_with_and_without_tools() {
    assert_roundtrip::<MobileDeviceListResponse>(&json!({
        "devices": []
    }));
    assert_roundtrip::<MobileDeviceListResponse>(&json!({
        "devices": [
            {
                "id": "IOS-1", "udid": "IOS-1", "name": "iPhone 16", "platform": "ios",
                "runtime": "iOS 18.0", "state": "shutdown",
                "leaseKey": "ios:IOS-1", "leaseState": "free"
            },
            {
                "id": "IOS-2", "udid": "IOS-2", "name": "iPhone 16 Pro", "platform": "ios",
                "runtime": "iOS 18.0", "state": "booted",
                "leaseKey": "ios:IOS-2", "leaseState": "leased", "holderTaskId": "t-1"
            },
            {
                "id": "android:emulator-5554", "serial": "emulator-5554", "name": "emulator-5554",
                "platform": "android", "runtime": "ADB device", "state": "booted",
                "leaseKey": "android:emulator-5554", "leaseState": "free"
            },
            {
                "id": "avd:Pixel_9", "avdName": "Pixel_9", "name": "Pixel_9",
                "platform": "android", "runtime": "AVD", "state": "shutdown",
                "leaseKey": "android-avd:Pixel_9", "leaseState": "leased", "holderTaskId": "t-2"
            }
        ],
        "tools": {
            "baguette": "/usr/local/bin/baguette",
            "adb": "/usr/local/bin/adb",
            "xcrun": "/usr/bin/xcrun",
            "emulator": "/sdk/emulator"
        }
    }));
}

#[test]
fn run_evidence_and_list_roundtrip_full_and_partial_rows() {
    assert_roundtrip::<MobileRunListResponse>(&json!({
        "runs": [
            {
                "id": "mob_1", "taskId": "t-1", "platform": "ios", "deviceId": "IOS-1",
                "status": "passed", "passed": true, "summary": "ok",
                "steps": [{
                    "index": 0, "action": "tap", "label": "Tap button", "status": "passed",
                    "detail": "tapped", "screenshotPath": "/tmp/a.png", "durationMs": 12
                }],
                "screenshots": ["/tmp/a.png"], "durationMs": 120, "createdAt": 1700000000000i64
            },
            {
                "id": "mob_2", "taskId": "t-1", "platform": "android", "deviceId": "emulator-5554",
                "status": "failed", "passed": false, "summary": "fail",
                "steps": [{
                    "index": 1, "action": "swipe", "label": "Swipe", "status": "skipped",
                    "detail": "skip", "durationMs": 0
                }],
                "screenshots": [], "durationMs": 30, "createdAt": 1700000000100i64
            }
        ]
    }));
    assert_roundtrip::<MobileRunListResponse>(&json!({
        "runs": [{ "id": "mr-1", "screenshots": [] }]
    }));
}

#[test]
fn run_evidence_from_result_matches_result_json() {
    let r = MobileRunResult {
        id: "mob_1".into(),
        task_id: "t-1".into(),
        platform: "ios".into(),
        device_id: "IOS-1".into(),
        status: "passed".into(),
        passed: true,
        summary: "ok".into(),
        steps: vec![MobileStepResult {
            index: 0,
            action: "tap".into(),
            label: "Tap".into(),
            status: "passed".into(),
            detail: "ok".into(),
            screenshot_path: None,
            duration_ms: 5,
        }],
        screenshots: Vec::new(),
        duration_ms: 42,
        created_at: 1000,
    };
    let direct = serde_json::to_value(&r).unwrap();
    let via_evidence = serde_json::to_value(MobileRunEvidence::from(&r)).unwrap();
    let via_payload = serde_json::to_value(MobileVerifyPayload::from(&r)).unwrap();
    assert_eq!(direct, via_evidence);
    assert_eq!(direct, via_payload);
}

#[test]
fn artifact_payload_and_event_roundtrip() {
    assert_roundtrip::<MobileArtifactResponse>(&json!({
        "path": "/artifacts/t-1/shot.png", "bytes": 1024, "base64": "aGVsbG8="
    }));
    assert_roundtrip::<MobileVerifyPayload>(&json!({
        "id": "mob_9", "taskId": "adhoc_1", "platform": "ios", "deviceId": "IOS-1",
        "status": "infra_busy", "passed": false, "summary": "busy", "steps": [],
        "screenshots": [], "durationMs": 0, "createdAt": 99
    }));
    assert_roundtrip::<MobileVerifyCompletedEvent>(&json!({
        "runId": "mob_9", "platform": "ios", "deviceId": "IOS-1", "passed": false,
        "status": "failed", "summary": "boom", "screenshots": ["/tmp/s.png"], "stepCount": 3
    }));
}
