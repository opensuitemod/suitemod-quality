//! Evaluate line counts from a fresh producer. Never accept a previous run's report.
use crate::Outcome;
use serde::Deserialize;
use serde_json::Value;
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rust {
    pub min_lines: u8,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frontend {
    pub min_lines: u8,
    pub script: String,
    #[serde(default = "summary")]
    pub report: PathBuf,
}

fn summary() -> PathBuf {
    "coverage/coverage-summary.json".into()
}

#[derive(Debug)]
pub enum Gate {
    Rust(Rust),
    Frontend(Frontend),
}

fn counts(data: &[u8], rust: bool) -> io::Result<(u64, u64)> {
    let value: Value = serde_json::from_slice(data)?;
    let (lines, key) = if rust {
        (&value["data"][0]["totals"]["lines"], "count")
    } else {
        (&value["total"]["lines"], "total")
    };
    match (lines["covered"].as_u64(), lines[key].as_u64()) {
        (Some(hit), Some(total)) if total > 0 && hit <= total => Ok((hit, total)),
        _ => Err(io::Error::other(
            "missing, empty or invalid line coverage counts",
        )),
    }
}

fn evaluate(hit: u64, total: u64, min: u8) -> Outcome {
    let ok = u128::from(hit) * 100 >= u128::from(total) * u128::from(min);
    Outcome {
        state: if ok { "pass" } else { "fail" },
        details: vec![format!(
            "{:.2}% lines ({hit}/{total}), minimum {min}%",
            hit as f64 * 100.0 / total as f64
        )],
    }
}

fn stamp(path: &Path) -> io::Result<Option<std::time::SystemTime>> {
    match fs::metadata(path) {
        Ok(meta) => meta.modified().map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

impl Gate {
    pub fn validate(&self) -> Result<(), String> {
        let min = match self {
            Self::Rust(g) => g.min_lines,
            Self::Frontend(g) => {
                if g.report.as_os_str().is_empty()
                    || g.report.components().any(|c| {
                        !matches!(
                            c,
                            std::path::Component::Normal(_) | std::path::Component::CurDir
                        )
                    })
                {
                    return Err(
                        "coverage report must be a relative file inside the frontend".into(),
                    );
                }
                g.min_lines
            }
        };
        if min > 100 {
            return Err("min_lines must be between 0 and 100".into());
        }
        Ok(())
    }

    pub fn run(&self, mut command: Command, dir: &Path) -> io::Result<Outcome> {
        let failed = || {
            Ok(Outcome {
                state: "fail",
                details: vec!["Coverage command failed. See the tool log.".into()],
            })
        };
        let (bytes, min) = match self {
            Self::Rust(g) => {
                let output = command.output()?;
                if !output.status.success() {
                    return failed();
                }
                (output.stdout, g.min_lines)
            }
            Self::Frontend(g) => {
                let path = dir.join(&g.report);
                let previous = stamp(&path)?;
                if !command
                    .stdout(Stdio::from(io::stderr()))
                    .status()?
                    .success()
                {
                    return failed();
                }
                if !path.is_file()
                    || !path.canonicalize()?.starts_with(dir)
                    || stamp(&path)? == previous
                {
                    return Err(io::Error::other(format!(
                        "{} was not freshly written inside the frontend",
                        g.report.display()
                    )));
                }
                (fs::read(path)?, g.min_lines)
            }
        };
        let (hit, total) = counts(&bytes, matches!(self, Self::Rust(_)))?;
        Ok(evaluate(hit, total, min))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn count_real_lines_and_reject_empty_reports() {
        assert_eq!(
            counts(
                br#"{"data":[{"totals":{"lines":{"count":8,"covered":6}}}]}"#,
                true
            )
            .unwrap(),
            (6, 8)
        );
        assert_eq!(
            counts(br#"{"total":{"lines":{"total":8,"covered":6}}}"#, false).unwrap(),
            (6, 8)
        );
        for invalid in [
            r#"{"total":{"lines":{"total":0,"covered":0}}}"#,
            r#"{"total":{"lines":{"total":3,"covered":4}}}"#,
            "{}",
        ] {
            assert!(counts(invalid.as_bytes(), false).is_err());
        }
        assert_eq!(evaluate(6, 8, 75).state, "pass");
        assert_eq!(evaluate(79999, 100000, 80).state, "fail");
    }
}
