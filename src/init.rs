//! Inspect manifests only. Initialization never installs tools or edits a project manifest.
use clap::ValueEnum;
use serde_json::Value;
use std::{fs, io::Write, path::Path};

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Preset {
    Rust,
    Typescript,
    React,
    Mixed,
}

fn frontend(root: &Path) -> Result<Option<&'static str>, String> {
    let paths: Vec<_> = [".", "client", "frontend", "web"]
        .into_iter()
        .filter(|path| root.join(path).join("package.json").is_file())
        .collect();
    match paths.as_slice() {
        [dir] => Ok(Some(dir)),
        [] => Ok(None),
        _ => Err("multiple npm projects detected, specify a [frontend] path manually".into()),
    }
}

pub fn write(path: &Path, preset: Option<Preset>) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let root = parent.canonicalize().map_err(|e| e.to_string())?;
    let name = root
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
        .ok_or("expected a named project folder")?;
    let has_rust = root.join("Cargo.toml").is_file();
    let rust =
        matches!(preset, Some(Preset::Rust | Preset::Mixed)) || (preset.is_none() && has_rust);
    let mut config = format!("name = {}\n", serde_json::json!(name));
    if rust {
        if !has_rust {
            return Err("missing Cargo.toml".into());
        }
        config.push_str("\n[rust]\npath = \".\"\n# coverage = { min_lines = 80 }\n");
    }
    let selected = if preset == Some(Preset::Rust) {
        None
    } else {
        frontend(&root)?
    };
    if selected.is_none()
        && (!rust
            || matches!(
                preset,
                Some(Preset::React | Preset::Typescript | Preset::Mixed)
            ))
    {
        return Err("expected package.json at the root or in client, frontend or web".into());
    }
    if let Some(dir) = selected {
        let project = root.join(dir).canonicalize().map_err(|e| e.to_string())?;
        if !project.starts_with(&root) {
            return Err("frontend must stay in the project".into());
        }
        let manifest: Value = serde_json::from_slice(
            &fs::read(project.join("package.json")).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let has = |name: &str| {
            ["dependencies", "devDependencies", "peerDependencies"]
                .iter()
                .any(|k| manifest[*k][name].is_string())
        };
        let script = |s: &str| {
            manifest["scripts"][s]
                .as_str()
                .is_some_and(|v| !v.trim().is_empty())
        };
        let react =
            preset == Some(Preset::React) || (preset != Some(Preset::Typescript) && has("react"));
        let ts = preset == Some(Preset::Typescript)
            || has("typescript")
            || project.join("tsconfig.json").is_file();
        let mut checks = vec![];
        let mut tools = vec![];
        if script("check") {
            checks.push("check");
        } else {
            if script("lint") {
                checks.push("lint");
            } else if has("oxlint") {
                tools.push(if react { "react" } else { "oxlint" });
            } else if has("eslint") {
                tools.push("eslint");
            } else if react {
                return Err(
                    "React needs a check or lint script, or a local oxlint or eslint dependency"
                        .into(),
                );
            }
            if let Some(s) = ["typecheck", "type-check", "check:types"]
                .into_iter()
                .find(|s| script(s))
            {
                checks.push(s);
            } else if ts {
                tools.push("typescript");
            }
            if script("format:check") {
                checks.push("format:check");
            } else if has("prettier") {
                tools.push("prettier");
            }
        }
        if checks.is_empty() && tools.is_empty() {
            return Err("add an npm check or lint script before initializing".into());
        }
        config += &format!("\n[frontend]\npath = \"{dir}\"\n");
        if !checks.is_empty() {
            config += &format!("check = {}\n", serde_json::json!(checks));
        }
        if !tools.is_empty() {
            config += &format!("tools = {}\n", serde_json::json!(tools));
        }
        if let Some(s) = ["test:ci", "test"].into_iter().find(|s| script(s)) {
            config += &format!("test = \"{s}\"\n");
        }
        config.push_str("# coverage = { script = \"coverage\", min_lines = 80 }\n");
    }
    let mut out = fs::File::create_new(path).map_err(|e| e.to_string())?;
    out.write_all(config.as_bytes()).map_err(|e| e.to_string())
}
