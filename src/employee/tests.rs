use super::*;
use serde_json::json;

#[test]
fn explicit_consent_reuses_only_local_v5_session_namespace() {
    let root = std::env::temp_dir().join(crate::random_event_id());
    fs::create_dir(&root).unwrap();
    let old = json!({"schemaVersion":"2.0.0","device":crate::device::fingerprint().unwrap(),"binding":"a".repeat(32),"workingDirectory":"old","enabled":true,"authorizedWorkspaceIds":[1]});
    fs::write(root.join("employee.json"), old.to_string()).unwrap();
    assert!(require(&root).is_err());
    let mut access = confirm(&root).unwrap();
    assert_eq!(access.session_namespace, "a".repeat(32));
    access.enabled = false;
    save(&root, &access).unwrap();
    assert!(!require(&root).unwrap().enabled);
    assert_eq!(
        fs::read_to_string(root.join("employee.json")).unwrap(),
        old.to_string()
    );
    let state = fs::read_to_string(root.join(FILE)).unwrap();
    assert!(!state.contains("authorizedWorkspaceIds") && !state.contains("workingDirectory"));
    access.environment = "0".repeat(64);
    save(&root, &access).unwrap();
    assert!(require(&root).is_err());
    assert_ne!(
        confirm(&root).unwrap().session_namespace,
        access.session_namespace
    );
    fs::write(root.join(FILE), "broken").unwrap();
    assert!(load(&root).is_err());
    fs::remove_dir_all(root).unwrap();
}
