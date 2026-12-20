//! Opt-in plans for standalone projects. The config selects checks, never shell fragments.
use super::{Mode, Output, Step, Suite};
use crate::{coverage, policy::Policy};
use serde::Deserialize;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    name: String,
    rust: Option<Rust>,
    frontend: Option<Frontend>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rust {
    coverage: Option<coverage::Rust>,
    policy: Option<Policy>,
    #[serde(default)]
    path: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frontend {
    #[serde(default)]
    path: PathBuf,
    #[serde(default)]
    check: Option<Checks>,
    #[serde(default)]
    tools: Vec<Tool>,
    policy: Option<Policy>,
    coverage: Option<coverage::Frontend>,
    test: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Checks {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Tool {
    Typescript,
    React,
    Oxlint,
    Eslint,
    Prettier,
}
impl Tool {
    fn add(&self, suite: &mut Suite<'_>) {
        let (label, args): (&str, &[&str]) = match self {
            Self::Typescript => (
                "TypeScript",
                &["node", "node_modules/typescript/bin/tsc", "--noEmit"],
            ),
            Self::React => (
                "React and accessibility lint",
                &[
                    "node",
                    "node_modules/oxlint/bin/oxlint",
                    "--deny-warnings",
                    "--react-plugin",
                    "--jsx-a11y-plugin",
                    "--ignore-pattern",
                    "**/node_modules/**",
                    "--ignore-pattern",
                    "**/{dist,build,coverage,target}/**",
                    ".",
                ],
            ),
            Self::Oxlint => (
                "Oxlint",
                &[
                    "node",
                    "node_modules/oxlint/bin/oxlint",
                    "--deny-warnings",
                    "--ignore-pattern",
                    "**/node_modules/**",
                    "--ignore-pattern",
                    "**/{dist,build,coverage,target}/**",
                    ".",
                ],
            ),
            Self::Eslint => (
                "ESLint",
                &[
                    "node",
                    "node_modules/eslint/bin/eslint.js",
                    "--max-warnings=0",
                    ".",
                ],
            ),
            Self::Prettier => (
                "Prettier",
                &[
                    "node",
                    "node_modules/prettier/bin/prettier.cjs",
                    "--check",
                    ".",
                ],
            ),
        };
        suite.add(label, args);
    }
}

fn gates(
    suite: &mut Suite<'_>,
    mode: Mode,
    coverage: Option<coverage::Gate>,
    policy: Option<Policy>,
) -> Result<(), String> {
    if let Some(policy) = policy {
        policy.validate()?;
        if matches!(mode, Mode::Fast | Mode::Full | Mode::Release | Mode::Audit) {
            let args: &[&str] = if suite.group == "rust" {
                &[
                    "cargo",
                    "metadata",
                    "--locked",
                    "--all-features",
                    "--format-version",
                    "1",
                ]
            } else {
                &["npm", "query", "*", "--package-lock-only", "--json"]
            };
            suite.task("dependency policy", args, Output::Policy(policy));
        }
    }
    if let Some(gate) = coverage {
        gate.validate()?;
        let script_name;
        let args = match &gate {
            coverage::Gate::Rust(_) => vec![
                "cargo",
                "llvm-cov",
                "--locked",
                "--workspace",
                "--all-features",
                "--json",
                "--summary-only",
            ],
            coverage::Gate::Frontend(g) => {
                script_name = script(&g.script)?.to_owned();
                vec!["npm", "run", &script_name]
            }
        };
        if matches!(mode, Mode::Full | Mode::Release) {
            let label = format!(
                "line coverage (minimum {}%)",
                match &gate {
                    coverage::Gate::Rust(r) => r.min_lines,
                    coverage::Gate::Frontend(f) => f.min_lines,
                }
            );
            suite.task(&label, &args, Output::Coverage(gate));
        }
    }
    Ok(())
}

fn directory(root: &Path, relative: &Path, manifest: &str) -> Result<PathBuf, String> {
    let dir = root
        .join(relative)
        .canonicalize()
        .map_err(|err| format!("{}: {err}", relative.display()))?;
    if relative.is_absolute() || !dir.starts_with(root) || !dir.join(manifest).is_file() {
        return Err(format!(
            "expected {manifest} inside the project at {}",
            relative.display()
        ));
    }
    Ok(dir)
}

fn script(name: &str) -> Result<&str, String> {
    if name.is_empty()
        || name.starts_with('-')
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_:.".contains(&b))
    {
        return Err("use an npm script name, without arguments".into());
    }
    Ok(name)
}

pub fn configured(file: &Path, mode: Mode) -> Result<(PathBuf, String, Vec<Step>), String> {
    if matches!(mode, Mode::Preview | Mode::Artifacts) {
        return Err("preview and artifacts require the built-in Suitemod targets".into());
    }
    let file = file
        .canonicalize()
        .map_err(|err| format!("{}: {err}", file.display()))?;
    let text = fs::read_to_string(&file).map_err(|err| err.to_string())?;
    let project: Project = toml::from_str(&text).map_err(|err| err.to_string())?;
    let root = file.parent().ok_or("missing project directory")?;
    if project.name.trim().is_empty()
        || project.name.chars().any(char::is_control)
        || (project.rust.is_none() && project.frontend.is_none())
    {
        return Err("provide a project name and at least one [rust] or [frontend] section".into());
    }
    let mut steps = Vec::new();
    let code = matches!(mode, Mode::Fast | Mode::Full | Mode::Release);
    let audit = matches!(mode, Mode::Audit | Mode::Release);
    if let Some(rust) = project.rust {
        let dir = directory(root, &rust.path, "Cargo.toml")?;
        let mut suite = Suite {
            group: "rust",
            dir: &dir,
            steps: &mut steps,
        };
        if mode == Mode::Install {
            suite.add("fetch dependencies", &["cargo", "fetch", "--locked"]);
        }
        if code {
            suite.add("format", &["cargo", "fmt", "--all", "--", "--check"]);
            suite.rust_variant(None);
            if mode != Mode::Fast {
                suite.rust_variant(Some("--no-default-features"));
                suite.rust_variant(Some("--all-features"));
            }
        }
        gates(
            &mut suite,
            mode,
            rust.coverage.map(coverage::Gate::Rust),
            rust.policy,
        )?;
        if audit {
            suite.rust_audit();
        }
    }
    if let Some(frontend) = project.frontend {
        let dir = directory(root, &frontend.path, "package.json")?;
        let mut suite = Suite {
            group: "frontend",
            dir: &dir,
            steps: &mut steps,
        };
        let checks = match frontend.check {
            Some(Checks::One(s)) => vec![s],
            Some(Checks::Many(ss)) => ss,
            None => vec![],
        };
        if checks.is_empty() && frontend.tools.is_empty() {
            return Err("frontend needs a check script or tools".into());
        }
        for s in &checks {
            script(s)?;
        }
        let test = frontend.test.as_deref().map(script).transpose()?;
        if mode == Mode::Install {
            suite.install();
        }
        if code {
            for check in &checks {
                let label = if checks.len() == 1 {
                    "frontend check".to_owned()
                } else {
                    format!("npm run {check}")
                };
                suite.add(&label, &["npm", "run", check]);
            }
            for tool in &frontend.tools {
                tool.add(&mut suite);
            }
            if mode != Mode::Fast
                && let Some(test) = test
            {
                suite.add("frontend tests", &["npm", "run", test]);
            }
        }
        gates(
            &mut suite,
            mode,
            frontend.coverage.map(coverage::Gate::Frontend),
            frontend.policy,
        )?;
        if audit {
            suite.npm_audit();
        }
    }
    Ok((root.to_owned(), project.name, steps))
}
