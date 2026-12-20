//! Evaluate package boundaries against resolved edges, including transitive dependencies.
use crate::Outcome;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs, io,
    path::Path,
    process::Command,
};

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    ban: BTreeSet<String>,
    allow_licenses: Option<BTreeSet<String>>,
    deny_duplicates: bool,
    allow_duplicates: BTreeSet<String>,
    boundaries: Vec<Boundary>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Boundary {
    from: String,
    forbid: BTreeSet<String>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    version: Option<String>,
    license: Option<String>,
    #[serde(default)]
    to: Vec<String>,
}
type Graph = BTreeMap<String, Package>;

fn cargo(bytes: &[u8]) -> io::Result<Graph> {
    #[derive(Deserialize)]
    struct Metadata {
        packages: Vec<Row>,
        resolve: Resolve,
    }
    #[derive(Deserialize)]
    struct Row {
        id: String,
        #[serde(flatten)]
        package: Package,
    }
    #[derive(Deserialize)]
    struct Resolve {
        nodes: Vec<Node>,
    }
    #[derive(Deserialize)]
    struct Node {
        id: String,
        dependencies: Vec<String>,
    }
    let data: Metadata = serde_json::from_slice(bytes)?;
    let mut graph: Graph = data
        .packages
        .into_iter()
        .map(|r| (r.id, r.package))
        .collect();
    let mut seen = BTreeSet::new();
    for node in data.resolve.nodes {
        if !seen.insert(node.id.clone()) {
            return Err(io::Error::other("duplicate Cargo graph entry"));
        }
        graph
            .get_mut(&node.id)
            .ok_or_else(|| io::Error::other("unknown Cargo package"))?
            .to = node.dependencies;
    }
    if seen.len() != graph.len() {
        return Err(io::Error::other("incomplete Cargo graph"));
    }
    Ok(graph)
}

fn npm(bytes: &[u8], lock: &[u8]) -> io::Result<Graph> {
    #[derive(Deserialize)]
    struct Row {
        location: String,
        to: Vec<String>,
        #[serde(flatten)]
        package: Package,
    }
    let rows: Vec<Row> = serde_json::from_slice(bytes)?;
    let lock: serde_json::Value = serde_json::from_slice(lock)?;
    let packages = lock["packages"]
        .as_object()
        .ok_or_else(|| io::Error::other("expected a v2 or v3 npm lockfile"))?;
    let mut graph = Graph::new();
    for mut row in rows {
        row.package.to = row.to;
        // npm query lists the target of a workspace link but edges name the link.
        for edge in &mut row.package.to {
            if let Some(link) = packages.get(edge)
                && link["link"] == true
            {
                *edge = link["resolved"]
                    .as_str()
                    .ok_or_else(|| io::Error::other("unresolved npm link"))?
                    .to_owned();
            }
        }
        graph.insert(row.location, row.package);
    }
    if !graph.contains_key("") {
        return Err(io::Error::other("missing npm project root"));
    }
    Ok(graph)
}

impl Boundary {
    fn paths(&self, graph: &Graph, issues: &mut Vec<String>) {
        let mut queue = VecDeque::new();
        let mut seen = BTreeSet::new();
        for (id, p) in graph {
            if p.name == self.from {
                queue.push_back((id, self.from.clone()));
                seen.insert(id);
            }
        }
        if queue.is_empty() {
            issues.push(format!("Boundary source not found: {}", self.from));
        }
        while let Some((id, path)) = queue.pop_front() {
            for dest in &graph[id].to {
                if seen.insert(dest) {
                    let name = &graph[dest].name;
                    let trace = format!("{path} → {name}");
                    if self.forbid.contains(name) {
                        issues.push(format!("Forbidden dependency path: {trace}"));
                    }
                    queue.push_back((dest, trace));
                }
            }
        }
    }
}

impl Policy {
    pub fn validate(&self) -> Result<(), String> {
        if self.allow_licenses.as_ref().is_some_and(BTreeSet::is_empty)
            || (!self.deny_duplicates && !self.allow_duplicates.is_empty())
            || self
                .ban
                .iter()
                .chain(&self.allow_duplicates)
                .chain(self.allow_licenses.iter().flatten())
                .any(|v| v.trim().is_empty())
            || self.boundaries.iter().any(|b| {
                b.from.trim().is_empty()
                    || b.forbid.is_empty()
                    || b.forbid.contains(&b.from)
                    || b.forbid.iter().any(|k| k.trim().is_empty())
            })
        {
            return Err("invalid license, duplicate exception or dependency boundary rule".into());
        }
        if self.ban.is_empty()
            && self.allow_licenses.is_none()
            && !self.deny_duplicates
            && self.boundaries.is_empty()
        {
            return Err("provide at least one dependency policy".into());
        }
        Ok(())
    }

    fn evaluate(&self, graph: &Graph) -> io::Result<Outcome> {
        if graph.is_empty()
            || graph
                .values()
                .flat_map(|n| &n.to)
                .any(|id| !graph.contains_key(id))
        {
            return Err(io::Error::other("incomplete dependency graph"));
        }
        let mut issues = Vec::new();
        let mut versions: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (id, p) in graph {
            // The application root of an npm project is not a dependency.
            if id.is_empty() {
                continue;
            }
            let version = p.version.as_deref().unwrap_or("unversioned");
            versions.entry(&p.name).or_default().insert(version);
            if self.ban.contains(&p.name) {
                issues.push(format!("Banned package: {} {version}", p.name));
            }
            if let Some(allowed) = &self.allow_licenses
                && !p.license.as_ref().is_some_and(|v| allowed.contains(v))
            {
                issues.push(format!(
                    "License outside policy: {} {version} ({})",
                    p.name,
                    p.license.as_deref().unwrap_or("undeclared")
                ));
            }
        }
        if self.deny_duplicates {
            for (name, items) in versions {
                if items.len() > 1 && !self.allow_duplicates.contains(name) {
                    issues.push(format!(
                        "Multiple versions: {name} ({})",
                        items.into_iter().collect::<Vec<_>>().join(", ")
                    ));
                }
            }
        }
        for rule in &self.boundaries {
            rule.paths(graph, &mut issues);
        }
        issues.sort();
        issues.dedup();
        let state = if issues.is_empty() { "pass" } else { "fail" };
        issues.insert(
            0,
            format!(
                "{} resolved packages, {} boundary rules",
                graph.len(),
                self.boundaries.len()
            ),
        );
        Ok(Outcome {
            state,
            details: issues,
        })
    }

    pub fn run(&self, mut command: Command, dir: &Path, group: &str) -> io::Result<Outcome> {
        let lock = if group == "frontend" {
            Some(fs::read(dir.join("package-lock.json"))?)
        } else {
            None
        };
        let output = command.output()?;
        if !output.status.success() {
            return Err(io::Error::other(
                "dependency graph unavailable, see the tool log",
            ));
        }
        let graph = match lock {
            Some(file) => npm(&output.stdout, &file)?,
            None => cargo(&output.stdout)?,
        };
        self.evaluate(&graph)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_transitive_edges_aliases_cycles_and_exceptions() {
        let data = br#"[
        {"name":"app","location":"","to":["node_modules/ui"]},
        {"name":"ui","version":"1","location":"packages/ui","license":"MIT","to":["vendor"]},
        {"name":"a","version":"1","location":"vendor","license":"MIT","to":["packages/ui"]},
        {"name":"a","version":"2","location":"other","to":[]}
        ]"#;
        let lock = br#"{"packages":{"node_modules/ui":{"link":true,"resolved":"packages/ui"}}}"#;
        let graph = npm(data, lock).unwrap();
        let rules: Policy = toml::from_str(
            r#"
            allow_licenses=["MIT"]
            deny_duplicates=true
            ban=["ui"]
            [[boundaries]]
            from="app"
            forbid=["a"]
        "#,
        )
        .unwrap();
        let result = rules.evaluate(&graph).unwrap();
        assert_eq!(result.state, "fail");
        let details = result.details.join(" ");
        for phrase in [
            "app → ui → a",
            "Multiple versions: a",
            "Banned package: ui",
            "undeclared",
        ] {
            assert!(details.contains(phrase), "{details}");
        }
        let allow: Policy = toml::from_str("deny_duplicates=true\nallow_duplicates=['a']").unwrap();
        assert_eq!(allow.evaluate(&graph).unwrap().state, "pass");
        let typo: Policy = toml::from_str("[[boundaries]]\nfrom='unknown'\nforbid=['a']").unwrap();
        assert_eq!(typo.evaluate(&graph).unwrap().state, "fail");
    }

    #[test]
    fn cargo_uses_ids_and_fails_closed_on_partial_graphs() {
        let bytes=br#"{"packages":[{"id":"main","name":"frontend","version":"1"},{"id":"v1","name":"api","version":"1"}],"resolve":{"nodes":[{"id":"main","dependencies":["v1"]},{"id":"v1","dependencies":[]}]}}"#;
        let mut graph = cargo(bytes).unwrap();
        let rules: Policy =
            toml::from_str("[[boundaries]]\nfrom='frontend'\nforbid=['api']").unwrap();
        assert!(rules.evaluate(&graph).unwrap().details[1].contains("frontend → api"));
        graph.remove("v1");
        assert!(rules.evaluate(&graph).is_err());
        assert!(cargo(br#"{"packages":[{"id":"a","name":"a"}],"resolve":{"nodes":[]}}"#).is_err());
        assert!(npm(br#"[{"name":"app","location":""}]"#, br#"{"packages":{}}"#).is_err());
    }
}
