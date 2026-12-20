//! Preserve tool findings while distinguishing an unavailable advisory service.
use serde_json::Value;
use std::{path::Path, process::Command};

// Cargo.lock can include optional dependencies with no active edge. This
// context never overrides cargo-audit's findings or its exit status.
pub fn dependency_tree(dir: &Path) -> Option<String> {
    let output = Command::new("cargo")
        .current_dir(dir)
        .args([
            "tree",
            "--locked",
            "--workspace",
            "--all-features",
            "--target",
            "all",
            "--color",
            "never",
            "--prefix",
            "none",
            "--format",
            "{p}",
        ])
        .output()
        .ok()?;
    if !output.status.success() || output.stdout.is_empty() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

pub fn findings(
    tool: &str,
    data: &[u8],
    load_tree: impl FnOnce() -> Option<String>,
) -> Option<Vec<String>> {
    let report: Value = serde_json::from_slice(data).ok()?;
    let mut results = Vec::new();
    if tool == "cargo" {
        let issues = report["vulnerabilities"]["list"].as_array()?;
        let warnings = report["warnings"].as_object()?;
        if issues.is_empty() && warnings.is_empty() {
            return Some(results);
        }
        let tree = load_tree();
        for issue in issues {
            results.push(describe("vulnerability", issue, tree.as_deref())?);
        }
        for (kind, warnings) in warnings {
            for entry in warnings.as_array()? {
                results.push(describe(kind, entry, tree.as_deref())?);
            }
        }
    } else {
        report["metadata"]["vulnerabilities"]["total"].as_u64()?;
        for (name, issue) in report["vulnerabilities"].as_object()? {
            results.push(format!("{} ({})", name, issue["severity"].as_str()?));
        }
    }
    Some(results)
}

fn describe(kind: &str, item: &Value, tree: Option<&str>) -> Option<String> {
    let name = item["package"]["name"].as_str()?;
    let version = item["package"]["version"].as_str()?;
    let id = item["advisory"]["id"].as_str()?;
    let context = match tree {
        None => "dependency tree unavailable",
        Some(lines) => {
            let package = format!("{name} v{version}");
            if lines.lines().any(|line| {
                line == package
                    || line
                        .strip_prefix(&package)
                        .is_some_and(|tail| tail.starts_with(' '))
            }) {
                "in all-features tree"
            } else {
                "absent from all-features tree"
            }
        }
    };
    Some(format!("{kind}: {name} {version} ({id}) [{context}]"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lookup_errors_are_distinct_from_clean_reports() {
        assert_eq!(
            findings("npm", br#"{"error":"offline"}"#, || panic!()),
            None
        );
        assert_eq!(findings("cargo", b"invalid", || panic!()), None);
        assert_eq!(
            findings(
                "cargo",
                br#"{"vulnerabilities":{"list":[]},"warnings":{}}"#,
                || panic!()
            ),
            Some(vec![])
        );
    }

    #[test]
    fn include_affected_dependency_and_warning() {
        let data = br#"{"vulnerabilities":{"list":[{"package":{"name":"lib","version":"1"},"advisory":{"id":"issue"}}]},"warnings":{"unmaintained":[{"package":{"name":"old","version":"2"},"advisory":{"id":"notice"}}]}}"#;
        assert_eq!(
            findings("cargo", data, || Some("lib v1 (*)\nold v20".into())).unwrap(),
            [
                "vulnerability: lib 1 (issue) [in all-features tree]",
                "unmaintained: old 2 (notice) [absent from all-features tree]"
            ]
        );
        let unknown = findings("cargo", data, || None).unwrap();
        assert_eq!(unknown.len(), 2);
        assert!(
            unknown
                .iter()
                .all(|line| line.ends_with("[dependency tree unavailable]"))
        );
    }
}
