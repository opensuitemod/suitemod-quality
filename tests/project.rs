use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

struct Example(PathBuf);
impl Example {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("quality-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(dir.join("client")).unwrap();
        fs::write(dir.join("Cargo.toml"), "[workspace]").unwrap();
        fs::write(dir.join("client/package.json"), "{}").unwrap();
        Self(dir)
    }

    fn command(&self, config: &str, args: &[&str]) -> Output {
        fs::write(self.0.join("quality.toml"), config).unwrap();
        Command::new(env!("CARGO_BIN_EXE_suitemod-quality"))
            .current_dir(&self.0)
            .args(args)
            .args(["--config", "quality.toml", "--list", "--json"])
            .output()
            .unwrap()
    }
}
impl Drop for Example {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn standalone_plan_is_relative_to_config_and_covers_both_stacks() {
    let project = Example::new("mixed");
    let config = r#"name = "workshop"
[rust]
[frontend]
path = "client"
check = "check:types"
test = "test"
"#;
    let result = project.command(config, &["release"]);
    assert!(result.status.success(), "{:?}", result.stderr);
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["target"], "workshop");
    let steps = report["checks"].as_array().unwrap();
    assert!(
        steps
            .iter()
            .all(|s| matches!(s["target"].as_str(), Some("frontend" | "rust")))
    );
    for variant in ["--no-default-features", "--all-features"] {
        assert!(
            steps
                .iter()
                .any(|s| s["command"]
                    == json!(["cargo", "test", "--locked", "--workspace", variant]))
        );
    }
    for script in ["check:types", "test"] {
        assert!(
            steps.iter().any(
                |s| s["command"] == json!(["npm", "run", script]) && s["directory"] == "client"
            )
        );
    }
    assert_eq!(
        steps.iter().filter(|s| s["command"][1] == "audit").count(),
        2
    );
}

#[test]
fn reject_mistakes_and_incompatible_modes_before_running_commands() {
    let project = Example::new("invalid");
    for invalid in [
        "",
        "[rust]\ntests=false",
        "[frontend]\npath='client'\ncheck='--help'",
        "[rust]\npath='..'",
        "[frontend]\npath='client'\ncheck='test && echo'",
    ] {
        let config = format!("name='sample'\n{invalid}");
        assert_eq!(project.command(&config, &["full"]).status.code(), Some(2));
    }
    for args in [
        &["preview"][..],
        &["artifacts"],
        &["fast", "--target", "core"],
    ] {
        assert_eq!(
            project.command("name='sample'\n[rust]", args).status.code(),
            Some(2)
        );
    }
}

impl Example {
    fn cli(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_suitemod-quality"));
        command
            .current_dir(&self.0)
            .env_remove("SUITEMOD_QUALITY_DIR");
        command
    }
}

#[test]
fn init_detects_mixed_project_preserves_existing_file_and_runs_no_scripts() {
    let project = Example::new("initialize");
    fs::write(project.0.join("client/package.json"),r#"{"scripts":{"test:ci":"exit 1"},"dependencies":{"react":"19","typescript":"5","oxlint":"1"}}"#).unwrap();
    let init = project.cli().args(["init", "--json"]).output().unwrap();
    assert!(init.status.success(), "{:?}", init.stderr);
    let path = project.0.join("suitemod-quality.toml");
    let original = fs::read_to_string(&path).unwrap();
    assert!(original.contains("[rust]") && original.contains("test:ci"));
    let plan = project.command(&original, &["full"]);
    let list = String::from_utf8(plan.stdout).unwrap();
    for key in [
        "--react-plugin",
        "--jsx-a11y-plugin",
        "**/node_modules/**",
        "--noEmit",
        "test:ci",
        "--all-features",
    ] {
        assert!(list.contains(key), "{list}");
    }
    assert_eq!(
        project
            .cli()
            .args(["init", "--preset", "rust"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(2)
    );
    assert_eq!(fs::read_to_string(path).unwrap(), original);
    assert_eq!(
        project
            .cli()
            .args(["fast", "--preset", "rust"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(2)
    );
}

#[test]
fn rejects_invalid_gates_even_in_list_mode() {
    let example = Example::new("gates");
    for input in [
        "[rust.coverage]\nmin_lines=101",
        "[rust.policy]\nallow_licenses=[]",
        "[rust.policy]\nallow_duplicates=['a']",
        "[[rust.policy.boundaries]]\nfrom='ui'\nforbid=[]",
        "[frontend]\npath='client'\ncheck=['ok','--help']",
        "[frontend]\npath='client'\ncheck='ok'\ncoverage={script='check',min_lines=75,report='../outside'}",
    ] {
        let result = example.command(&format!("name='probe'\n{input}"), &["fast"]);
        assert_eq!(result.status.code(), Some(2), "{input}");
    }
}
#[test]
fn planned_html_escapes_names_and_preserves_user_files() {
    let example = Example::new("html");
    let file = example.0.join("out.html");
    let config = "name='<script>hi & bye</script>'\n[rust.coverage]\nmin_lines=80";
    for _ in 0..2 {
        let result = example.command(config, &["full", "--html", "out.html"]);
        assert!(result.status.success());
        let html = fs::read_to_string(&file).unwrap();
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;hi &amp; bye") && html.contains("Planned"));
        assert!(html.contains("llvm-cov"));
    }
    fs::write(&file, "unrelated").unwrap();
    let result = example.command(config, &["full", "--html", "out.html"]);
    assert_eq!(result.status.code(), Some(1));
    assert_eq!(
        serde_json::from_slice::<Value>(&result.stdout).unwrap()["status"],
        "failed"
    );
    assert_eq!(fs::read_to_string(file).unwrap(), "unrelated");
}

#[test]
fn portable_builtins_use_the_selected_workspace() {
    let example = Example::new("workspace");
    let result = example
        .cli()
        .args([
            "artifacts",
            "--target",
            "ui",
            "--workspace",
            ".",
            "--list",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(result.status.success());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert!(
        report["checks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|step| step["directory"] == "suitemod-ui")
    );
}

#[cfg(unix)]
#[test]
fn fresh_coverage_and_failures_are_reported_without_changing_the_exit_code() {
    use std::os::unix::fs::PermissionsExt;
    let example = Example::new("producer");
    let program = example.0.join("npm");
    fs::write(
        &program,
        r#"#!/bin/sh
if [ "$2" = "coverage" ] && [ "$WRITE" = "yes" ]; then
  echo '{"total":{"lines":{"covered":3,"total":4}}}' > lines.json
fi
"#,
    )
    .unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    let run = |min, write| {
        fs::write(example.0.join("quality.toml"),format!("name='probe'\n[frontend]\npath='client'\ncheck='lint'\ncoverage={{script='coverage',min_lines={min},report='lines.json'}}")).unwrap();
        let output = example
            .cli()
            .args([
                "full",
                "--config",
                "quality.toml",
                "--json",
                "--html",
                "result.html",
            ])
            .env("PATH", &example.0)
            .env("WRITE", write)
            .output()
            .unwrap();
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        (output.status.code(), report["checks"][1]["status"].clone())
    };
    assert_eq!(run(76, "yes"), (Some(1), json!("fail")));
    assert!(
        fs::read_to_string(example.0.join("result.html"))
            .unwrap()
            .contains("75.00%")
    );
    assert_eq!(run(75, "no"), (Some(1), json!("error")));
    fs::remove_file(example.0.join("client/lines.json")).unwrap();
    assert_eq!(run(75, "yes"), (Some(0), json!("pass")));
}

#[test]
fn forced_presets_only_plan_the_chosen_stack() {
    let project = Example::new("forced-presets");
    fs::write(
        project.0.join("client/package.json"),
        r#"{"devDependencies":{"typescript":"5","oxlint":"1"}}"#,
    )
    .unwrap();
    for preset in ["typescript", "react", "rust", "mixed"] {
        let config = format!("{preset}.toml");
        let init = project
            .cli()
            .args(["init", "--config", &config, "--preset", preset])
            .output()
            .unwrap();
        assert!(init.status.success());
        let contents = fs::read_to_string(project.0.join(config)).unwrap();
        assert_eq!(
            contents.contains("[rust]"),
            matches!(preset, "rust" | "mixed")
        );
        assert_eq!(contents.contains("[frontend]"), preset != "rust");
        assert_eq!(contents.contains("\"react\""), preset == "react");
        assert!(project.command(&contents, &["fast"]).status.success());
    }
}
