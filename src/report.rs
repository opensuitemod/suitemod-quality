//! Render the same check records as JSON. No tool logs, scripts or network assets.
use serde_json::Value;
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
};

const HEADER: &str = "<!doctype html>\n<!-- Suitemod Quality report -->";
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
fn text(v: &Value) -> String {
    escape(v.as_str().unwrap_or_default())
}
fn display(status: &str) -> &'static str {
    match status {
        "pass" | "passed" => "Passed",
        "fail" | "failed" => "Failed",
        "error" => "Incomplete",
        _ => "Planned",
    }
}

fn render(report: &Value) -> String {
    let title = text(&report["target"]);
    let mode = text(&report["mode"]);
    let status = report["status"].as_str().unwrap();
    let checks = report["checks"].as_array().unwrap();
    let elapsed = checks
        .iter()
        .filter_map(|r| r["duration_ms"].as_u64())
        .sum::<u64>() as f64
        / 1000.0;
    let mut html = format!(
        r#"{HEADER}
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<title>{title} · Suitemod Quality</title>
<style>{}</style>
<main><header><strong><i aria-hidden="true"></i>Suitemod Quality</strong><span>{mode} · {elapsed:.2} s</span></header>
<div class="title"><h1>{title}</h1><b class="{status}">{}</b></div>"#,
        include_str!("report.css"),
        display(status)
    );
    let mut problems = String::new();
    let mut rows = String::new();
    let mut passed = 0;
    for (n, row) in checks.iter().enumerate() {
        let state = row["status"].as_str().unwrap();
        let group = text(&row["target"]);
        let name = text(&row["check"]);
        let time = row["duration_ms"].as_u64().unwrap();
        let folder = text(&row["directory"]);
        let command = row["command"]
            .as_array()
            .unwrap()
            .iter()
            .map(text)
            .collect::<Vec<_>>()
            .join(" ");
        let bad = matches!(state, "fail" | "error");
        if bad {
            problems += &format!(r##"<li><a href="#c{n}">{group} / {name}</a></li>"##);
        }
        if state == "pass" {
            passed += 1;
        }
        let label = display(state);
        let open = if bad { " open" } else { "" };
        rows += &format!(
            r#"<li id="c{n}"><div class="row"><span class="state {state}">{label}</span><details{open}><summary><span>{group}</span>{name}</summary><code>{command}</code><small>Directory · {folder}</small></details><time>{time} ms</time></div>"#
        );
        for note in row["details"].as_array().unwrap() {
            rows += &format!("<p>{}</p>", text(note));
        }
        rows += "</li>";
    }
    let stats = if status == "planned" {
        format!("{} planned", checks.len())
    } else {
        format!("{passed} of {} passed", checks.len())
    };
    if !problems.is_empty() {
        html += &format!("<nav><h2>Needs attention</h2><ul>{problems}</ul></nav>");
    }
    html += &format!(
        r#"<section><div class="caption"><h2>Checks</h2><span>{stats}</span></div><ol>{rows}</ol></section><footer>Expand a check for its command and working directory. Tool logs are kept separately.</footer></main></html>"#
    );
    html
}

pub fn write(path: &Path, report: &Value) -> io::Result<()> {
    if path.extension().is_none_or(|ext| ext != "html") {
        return Err(io::Error::other("choose an .html filename"));
    }
    if path.try_exists()? {
        let mut buf = vec![0; HEADER.len()];
        if !path.symlink_metadata()?.is_file()
            || fs::File::open(path)?.read_exact(&mut buf).is_err()
            || buf != HEADER.as_bytes()
        {
            return Err(io::Error::other("refusing to replace an unrelated file"));
        }
    }
    let tmp = path.with_extension(format!("html.{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&tmp)?;
    let result = file.write_all(render(report).as_bytes()).and_then(|_| {
        drop(file);
        fs::rename(&tmp, path)
    });
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}
