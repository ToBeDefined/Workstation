use super::*;

#[tokio::test]
async fn boot_and_shutdown_reject_leading_dash_device_keys() {
    let tools = MobileToolBins {
        baguette: Some("/nonexistent/baguette".into()),
        xcrun: Some("/nonexistent/xcrun".into()),
        adb: Some("/nonexistent/adb".into()),
        emulator: None,
    };

    for bad in [
        "ios:-H",
        "ios:--help",
        "ios:",
        "ios:UDID;id",
        "android:-H",
        "android:--help",
        "android:",
        "android:emulator-5554;id",
        "android-avd:-H",
        "android-avd:--help",
    ] {
        let err = shutdown_mobile_device(bad, &tools)
            .await
            .expect_err(&format!("shutdown must reject {}", bad));
        assert!(
            matches!(err, AppError::Infra { ref code, .. } if code == "INVALID_INPUT"),
            "bad={}: {:?}",
            bad,
            err
        );
    }

    for bad in ["ios:-H", "ios:--help", "ios:", "ios:UDID;id"] {
        let err = boot_mobile_device(bad, &tools)
            .await
            .expect_err(&format!("boot must reject {}", bad));
        assert!(
            matches!(err, AppError::Infra { ref code, .. } if code == "INVALID_INPUT"),
            "bad={}: {:?}",
            bad,
            err
        );
    }
}
