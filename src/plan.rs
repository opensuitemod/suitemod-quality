mod project;
use clap::ValueEnum;
pub use project::configured;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Mode {
    /// Write a starter suitemod-quality.toml without executing project code.
    Init,
    Install,
    Fast,
    Full,
    Preview,
    Audit,
    Artifacts,
    Release,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Target {
    All,
    Quality,
    Platform,
    Core,
    Administration,
    Ui,
    Admin,
    Guidance,
}

impl Target {
    fn includes(self, part: Self) -> bool {
        use Target::*;
        self == All
            || self == part
            || matches!(
                (self, part),
                (Ui, Admin | Guidance) | (Platform, Core | Administration)
            )
    }
}

#[derive(Debug)]
pub enum Output {
    Log,
    Audit,
    Candidate { capture: bool },
    Coverage(crate::coverage::Gate),
    Policy(crate::policy::Policy),
}

#[derive(Debug)]
pub struct Step {
    pub group: &'static str,
    pub label: String,
    pub dir: PathBuf,
    pub args: Vec<String>,
    pub output: Output,
}

struct Suite<'a> {
    group: &'static str,
    dir: &'a Path,
    steps: &'a mut Vec<Step>,
}

impl Suite<'_> {
    fn add(&mut self, label: &str, args: &[&str]) {
        self.task(label, args, Output::Log);
    }
    fn task(&mut self, label: &str, args: &[&str], output: Output) {
        self.steps.push(Step {
            group: self.group,
            label: label.into(),
            output,
            dir: self.dir.to_owned(),
            args: args.iter().map(|s| s.to_string()).collect(),
        });
    }

    fn candidate(&mut self, ui: &Path, label: &str, action: Option<&str>) {
        let mut args = vec!["python3", "-IB", "-", self.group];
        args.extend(action);
        Suite {
            group: self.group,
            dir: ui,
            steps: self.steps,
        }
        .task(
            label,
            &args,
            Output::Candidate {
                capture: action.is_none(),
            },
        );
    }

    fn rust_audit(&mut self) {
        self.task(
            "Rust advisories",
            &["cargo", "audit", "--json"],
            Output::Audit,
        );
    }

    fn npm_audit(&mut self) {
        self.task(
            "npm advisories",
            &["npm", "audit", "--audit-level=moderate", "--json"],
            Output::Audit,
        );
    }

    fn install(&mut self) {
        self.add(
            "install dependencies",
            &["npm", "ci", "--no-fund", "--no-audit"],
        );
    }

    fn fast_host(&mut self) {
        self.add("frontend", &["npm", "run", "check"]);
        self.add("format", &["cargo", "fmt", "--all", "--", "--check"]);
        for variant in ["--no-default-features", "--all-features"] {
            self.rust_variant(Some(variant));
        }
    }

    fn rust_variant(&mut self, variant: Option<&str>) {
        let label = variant.unwrap_or("default");
        let mut clippy = vec![
            "cargo",
            "clippy",
            "--locked",
            "--workspace",
            "--all-targets",
        ];
        clippy.extend(variant);
        clippy.extend(["--", "-D", "warnings"]);
        self.add(&format!("Clippy {label}"), &clippy);
        let mut tests = vec!["cargo", "test", "--locked", "--workspace"];
        tests.extend(variant);
        self.add(&format!("tests {label}"), &tests);
    }
}

pub fn build(root: &Path, quality: &Path, mode: Mode, target: Target) -> Vec<Step> {
    use Mode::*;
    use Target::*;
    let mut steps = Vec::new();
    let platform = root.join("suitemod-platform");
    let host = platform.join("applications/administration");
    let ui = root.join("suitemod-ui");
    let code = matches!(mode, Fast | Full | Release);
    let audit = matches!(mode, Audit | Release);
    let admin = target.includes(Admin);
    let guidance = target.includes(Guidance);
    let web = target.includes(Administration);
    if target.includes(Quality) {
        let mut q = Suite {
            group: "quality",
            dir: quality,
            steps: &mut steps,
        };
        if code {
            q.add("format", &["cargo", "fmt", "--all", "--", "--check"]);
            q.add(
                "Clippy",
                &[
                    "cargo",
                    "clippy",
                    "--locked",
                    "--all-targets",
                    "--",
                    "-D",
                    "warnings",
                ],
            );
            q.add("runner tests", &["cargo", "test", "--locked"]);
            q.add(
                "helper lint",
                &["ruff", "check", "--no-cache", "scripts", "tests"],
            );
            q.add(
                "helper format",
                &[
                    "ruff",
                    "format",
                    "--no-cache",
                    "--check",
                    "scripts",
                    "tests",
                ],
            );
            q.add(
                "artifact tests",
                &["python3", "-B", "-m", "unittest", "discover", "-s", "tests"],
            );
        }
        if audit {
            q.rust_audit();
        }
    }
    if target.includes(Core) {
        let mut suite = Suite {
            group: "core",
            dir: &platform,
            steps: &mut steps,
        };
        if code {
            suite.add("workspace, features, boundaries and docs", &["./verify.sh"]);
        }
        if audit {
            suite.rust_audit();
            Suite {
                group: "core",
                dir: &platform.join("applications/lending"),
                steps: &mut steps,
            }
            .task(
                "lending Rust advisories",
                &["cargo", "audit", "--json"],
                Output::Audit,
            );
        }
    }
    for (name, selected) in [("admin", admin), ("guidance", guidance)] {
        let dir = ui.join("packages").join(name);
        let mut suite = Suite {
            group: name,
            dir: &dir,
            steps: &mut steps,
        };
        if mode == Install && (selected || web) {
            suite.install();
        }
        if mode == Install && !web && selected && (name == "guidance" || !guidance) {
            suite.add(
                "Chromium",
                &["./node_modules/.bin/playwright", "install", "chromium"],
            );
        }
        if mode == Fast && web && !selected {
            suite.add("build linked UI", &["npm", "run", "build"]);
        }
        if !selected {
            continue;
        }
        // The full Administration workflow already runs both linked UI checks.
        if code && !(web && mode != Fast) {
            suite.add("lint, types, tests and build", &["npm", "run", "check"]);
        }
        if matches!(mode, Artifacts | Release) {
            suite.candidate(&ui, "candidate integrity", None);
        }
        if matches!(mode, Full | Release) {
            let action = if mode == Release {
                "--rebuild"
            } else {
                "--package"
            };
            suite.candidate(&ui, "isolated package and browser", Some(action));
        }
        if audit {
            suite.npm_audit();
        }
    }
    if admin && guidance && matches!(mode, Artifacts | Full | Release) {
        let mut suite = Suite {
            group: "ui",
            dir: &ui,
            steps: &mut steps,
        };
        if mode != Full {
            suite.candidate(&ui, "combined consumer locks", None);
        }
        if mode != Artifacts {
            let action = if mode == Release {
                "--rebuild"
            } else {
                "--package"
            };
            suite.candidate(&ui, "Admin with Guidance", Some(action));
        }
    }
    if web {
        let mut suite = Suite {
            group: "administration",
            dir: &host,
            steps: &mut steps,
        };
        if code {
            suite.add(
                "launcher lint",
                &[
                    "ruff",
                    "check",
                    "--no-cache",
                    "--config",
                    "include=['*.py']",
                    ".",
                ],
            );
            suite.add(
                "launcher format",
                &[
                    "ruff",
                    "format",
                    "--no-cache",
                    "--check",
                    "--config",
                    "include=['*.py']",
                    ".",
                ],
            );
        }
        match mode {
            Install => {
                suite.install();
                suite.add(
                    "Chromium",
                    &["./node_modules/.bin/playwright", "install", "chromium"],
                );
            }
            Fast => suite.fast_host(),
            Full | Release => {
                suite.add("Staff", &["./run.sh", "--test"]);
                suite.add("clean installation", &["./run.sh", "--test-install"]);
                suite.add("external registration", &["./run.sh", "--test-lending"]);
                suite.add("Administration and browser", &["./run.sh", "--test-admin"]);
            }
            Preview => suite.add("Docker preview", &["./run.sh", "--test-bundle"]),
            _ => {}
        }
        if audit {
            suite.rust_audit();
            suite.npm_audit();
        }
    }
    steps
}
