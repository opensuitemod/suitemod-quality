use serde_json::Value;
use std::process::Command;

fn plan(args: &[&str]) -> Vec<Value> {
    let result = Command::new(env!("CARGO_BIN_EXE_suitemod-quality"))
        .args(args)
        .args(["--list", "--json"])
        .output()
        .unwrap();
    assert!(result.status.success());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["status"], "planned");
    assert!(
        report["checks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["status"] == "planned")
    );
    report["checks"].as_array().unwrap().clone()
}

#[test]
fn ui_release_needs_no_host_and_checks_both_packages() {
    let checks = plan(&["release", "--target", "ui"]);
    assert!(
        checks
            .iter()
            .all(|row| !row["directory"].as_str().unwrap().contains("platform"))
    );
    for name in ["admin", "guidance", "ui"] {
        assert!(
            checks
                .iter()
                .any(|r| r["target"] == name && r["command"][4] == "--rebuild")
        );
    }
}

#[test]
fn standalone_and_portable_targets_are_independent() {
    for target in ["admin", "guidance", "core", "quality"] {
        let checks = plan(&["release", "--target", target]);
        assert!(checks.iter().all(|r| r["target"] == target));
        assert!(checks.iter().any(|r| r["command"][1] == "audit"));
    }
}

#[test]
fn default_runs_each_disposable_workflow_without_an_online_audit() {
    let checks = plan(&[]);
    let modes: Vec<_> = checks
        .iter()
        .filter(|r| r["command"][0] == "./run.sh")
        .map(|r| r["command"][1].as_str().unwrap())
        .collect();
    assert_eq!(
        modes,
        ["--test", "--test-install", "--test-lending", "--test-admin"]
    );
    assert!(!checks.iter().any(|r| r["command"][1] == "audit"));
}

#[test]
fn no_empty_success_for_an_inapplicable_command() {
    let output = Command::new(env!("CARGO_BIN_EXE_suitemod-quality"))
        .args(["preview", "--target", "admin", "--list"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
}
