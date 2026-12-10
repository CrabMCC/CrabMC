use crab_launcher::core::config::JavaSettings;

#[test]
fn pinned_installations_round_trip_and_are_optional_in_existing_settings() {
    let mut settings: JavaSettings =
        serde_json::from_str(r#"{"auto_select":false,"manual_path":"/existing/java"}"#).unwrap();
    assert!(settings.pinned_installations.is_empty());

    settings
        .pinned_installations
        .insert(21, "/java21/bin/java".into());
    let encoded = serde_json::to_string(&settings).unwrap();
    let decoded: JavaSettings = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded.pinned_installations, settings.pinned_installations);
    assert_eq!(decoded.manual_path.as_deref(), Some("/existing/java"));
    assert!(!decoded.auto_select);
}

#[cfg(unix)]
#[tokio::test]
async fn executable_must_report_the_pinned_major_and_exit_successfully() {
    use crab_launcher::core::java::runtime::probe_java_for_major;
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    let java = root.path().join("java");
    let write_executable = |code| {
        std::fs::write(
            &java,
            format!("#!/bin/sh\nprintf '%s\\n' 'java.version = 17.0.12' 'os.arch = amd64' >&2\nexit {code}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&java, std::fs::Permissions::from_mode(0o700)).unwrap();
    };

    write_executable(0);
    assert_eq!(
        probe_java_for_major(&java, 17).await.unwrap().major_version,
        17
    );
    assert!(
        probe_java_for_major(&java, 21)
            .await
            .unwrap_err()
            .to_string()
            .contains("Expected Java 21")
    );
    write_executable(1);
    assert!(probe_java_for_major(&java, 17).await.is_err());
}
