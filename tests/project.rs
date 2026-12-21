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

#[test]
fn init_refuses_ambiguous_manifests_and_prefers_project_scripts() {
    let example = Example::new("ambiguous");
    let config = example.0.join("suitemod-quality.toml");
    let manifest = example.0.join("package.json");
    fs::write(&manifest, "{}").unwrap();
    let init = || {
        example
            .cli()
            .args(["init", "--preset", "react"])
            .output()
            .unwrap()
    };
    assert_eq!(init().status.code(), Some(2));
    assert!(!config.exists());
    fs::remove_file(manifest).unwrap();
    assert_eq!(init().status.code(), Some(2)); // no linter
    assert!(!config.exists());
    let client = example.0.join("client/package.json");
    for (scripts, expected) in [
        (json!({}), vec!["eslint.js", "prettier.cjs"]),
        (
            json!({"lint":"lint", "typecheck":"types", "format:check":"fmt"}),
            vec!["npm run lint", "npm run typecheck", "npm run format:check"],
        ),
    ] {
        let package = json!({"devDependencies":{"eslint":"9","prettier":"3"},"scripts":scripts});
        fs::write(&client, package.to_string()).unwrap();
        assert!(init().status.success());
        let plan = example
            .cli()
            .args(["fast", "--config", "suitemod-quality.toml", "--list"])
            .output()
            .unwrap();
        assert!(plan.status.success());
        let text = String::from_utf8(plan.stdout).unwrap();
        assert!(expected.iter().all(|cmd| text.contains(cmd)), "{text}");
        assert_eq!(text.contains("eslint.js"), scripts == json!({}));
        fs::remove_file(&config).unwrap();
    }
}

#[test]
fn artifact_check_distinguishes_missing_checkout_from_missing_archive() {
    let project = Example::new("artifacts");
    let inspect = || {
        let run = project
            .cli()
            .args([
                "artifacts",
                "--target",
                "admin",
                "--workspace",
                ".",
                "--json",
            ])
            .output()
            .unwrap();
        assert_eq!(run.status.code(), Some(1));
        serde_json::from_slice::<Value>(&run.stdout).unwrap()["checks"][0].clone()
    };
    assert_eq!(inspect()["status"], "error");
    let dir = project.0.join("suitemod-ui/packages/admin");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("package.json"),
        r#"{"name":"@suitemod/admin","version":"1.0.0"}"#,
    )
    .unwrap();
    let result = inspect();
    assert_eq!(result["status"], "fail");
    assert!(
        result["details"].to_string().contains("SHA256SUMS"),
        "{result}"
    );
}

#[cfg(unix)]
#[test]
fn release_reports_independent_failures_even_when_a_tool_is_offline() {
    use std::os::unix::fs::PermissionsExt;
    let project = Example::new("release");
    // Keep the process boundary and exit codes, without a registry or an advisory database.
    let cargo = project.0.join("cargo");
    fs::write(&cargo, r#"#!/bin/sh
case "$1" in
  tree) echo 'adapter v1.0.0' ;;
  audit) echo '{"vulnerabilities":{"list":[{"package":{"name":"adapter","version":"1.0.0"},"advisory":{"id":"test-advisory"}}]},"warnings":{}}'; exit 1 ;;
  llvm-cov) echo '{"data":[{"totals":{"lines":{"covered":89,"count":100}}}]}'; exit "${FAIL_COVERAGE:-0}" ;;
  metadata) echo '{"packages":[{"id":"a","name":"adapter","version":"1.0.0","license":"MIT"}],"resolve":{"nodes":[{"id":"a","dependencies":[]}]}}' ;;
esac
"#).unwrap();
    let npm = project.0.join("npm");
    fs::write(
        &npm,
        r#"#!/bin/sh
case "$1" in
  query) echo '[{"name":"client","location":"","to":[]}]' ;;
  audit) echo "${NPM_REPORT:-offline}"; exit 1 ;;
esac
"#,
    )
    .unwrap();
    for tool in [cargo, npm] {
        fs::set_permissions(tool, fs::Permissions::from_mode(0o700)).unwrap();
    }
    fs::write(
        project.0.join("client/package-lock.json"),
        r#"{"packages":{"":{}}}"#,
    )
    .unwrap();
    fs::write(
        project.0.join("quality.toml"),
        r#"name="sample"
[rust]
coverage={min_lines=90}
policy={ban=["adapter"]}
[frontend]
path="client"
check="lint"
policy={deny_duplicates=true}
"#,
    )
    .unwrap();
    let run = || {
        let mut cmd = project.cli();
        cmd.env("PATH", &project.0)
            .env_remove("FAIL_COVERAGE")
            .env_remove("NPM_REPORT")
            .args(["release", "--config", "quality.toml"]);
        cmd
    };
    let output = run().output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8(output.stdout).unwrap();
    for expected in [
        "Banned package: adapter",
        "89.00%",
        "test-advisory",
        "in all-features tree",
        "audit incomplete",
        "1 resolved packages",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    let output=run().env("FAIL_COVERAGE","1").env("NPM_REPORT",r#"{"metadata":{"vulnerabilities":{"total":1}},"vulnerabilities":{"widget":{"severity":"high"}}}"#).output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("Coverage command failed") && text.contains("widget (high)"),
        "{text}"
    );
}
