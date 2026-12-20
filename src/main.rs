mod audit;
mod coverage;
mod init;
mod plan;
mod policy;
mod report;
use clap::{Parser, ValueEnum};
use plan::{Mode, Output, Step, Target};
use serde_json::json;
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    time::Instant,
};

#[derive(Parser)]
#[command(
    version,
    about = "Evaluate Suitemod packages locally. Nothing is published."
)]
struct Options {
    #[arg(value_enum, default_value = "full")]
    mode: Mode,
    #[arg(long, value_enum, default_value = "all")]
    target: Target,
    /// Check a standalone project described by a TOML file.
    #[arg(long, conflicts_with = "target")]
    config: Option<std::path::PathBuf>,
    /// Folder containing the Suitemod checkouts for built-in targets.
    #[arg(long, conflicts_with = "config")]
    workspace: Option<PathBuf>,
    /// Project type for init. By default inspect the project manifests.
    #[arg(long, value_enum)]
    preset: Option<init::Preset>,
    /// Write a self-contained HTML report, including on failed checks.
    #[arg(long, value_name = "FILE")]
    html: Option<PathBuf>,
    /// Print a machine-readable summary to stdout. Tool logs go to stderr.
    #[arg(long)]
    json: bool,
    /// Show selected commands without running them.
    #[arg(long)]
    list: bool,
}

fn name<T: ValueEnum>(value: T) -> String {
    value.to_possible_value().unwrap().get_name().to_owned()
}

struct Outcome {
    state: &'static str,
    details: Vec<String>,
}

fn run(step: &Step) -> io::Result<Outcome> {
    if !step.dir.is_dir() {
        return Err(io::Error::other(format!(
            "missing checkout {}",
            step.dir.display()
        )));
    }
    let mut command = Command::new(&step.args[0]);
    command
        .args(&step.args[1..])
        .current_dir(&step.dir)
        .stderr(Stdio::inherit());
    let (status, details) = match &step.output {
        Output::Coverage(gate) => return gate.run(command, &step.dir),
        Output::Policy(policy) => return policy.run(command, &step.dir, step.group),
        Output::Candidate { capture } => {
            if *capture {
                command.stdout(Stdio::piped()).stderr(Stdio::piped());
            } else {
                command.stdout(Stdio::from(io::stderr()));
            }
            let mut child = command.stdin(Stdio::piped()).spawn()?;
            let sent = child
                .stdin
                .take()
                .expect("piped stdin")
                .write_all(include_bytes!("../scripts/candidate.py"));
            let output = child.wait_with_output()?;
            sent?;
            let message = if output.status.success() {
                output.stdout
            } else {
                output.stderr
            };
            let notes = String::from_utf8_lossy(&message)
                .lines()
                .map(str::to_owned)
                .collect();
            (output.status, notes)
        }
        Output::Audit => {
            let output = command.output()?;
            let notes = audit::findings(&step.args[0], &output.stdout, || {
                audit::dependency_tree(&step.dir)
            })
            .ok_or_else(|| {
                io::Error::other("audit incomplete, check the tool and advisory service")
            })?;
            (output.status, notes)
        }
        Output::Log => (command.stdout(Stdio::from(io::stderr())).status()?, vec![]),
    };
    Ok(Outcome {
        state: if status.success() { "pass" } else { "fail" },
        details,
    })
}

fn main() -> ExitCode {
    let options = Options::parse();
    if options.mode == Mode::Init {
        if options.workspace.is_some()
            || options.list
            || options.html.is_some()
            || options.target != Target::All
        {
            eprintln!("init accepts --config, --preset and --json");
            return ExitCode::from(2);
        }
        let path = options
            .config
            .unwrap_or_else(|| "suitemod-quality.toml".into());
        return match init::write(&path, options.preset) {
            Ok(()) => {
                if options.json {
                    println!("{}", json!({"schema":1,"status":"created","config":path}));
                } else {
                    println!(
                        "Created {}. Review the plan with suitemod-quality full --config {} --list",
                        path.display(),
                        path.display()
                    );
                }
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("Cannot initialize {}: {err}", path.display());
                ExitCode::from(2)
            }
        };
    }
    if options.preset.is_some() {
        eprintln!("Use --preset with init");
        return ExitCode::from(2);
    }
    let (root, target, steps) = if let Some(file) = &options.config {
        match plan::configured(file, options.mode) {
            Ok(plan) => plan,
            Err(error) => {
                eprintln!("Invalid project configuration: {error}");
                return ExitCode::from(2);
            }
        }
    } else {
        let (root, quality) = match workspace(options.workspace) {
            Ok(paths) => paths,
            Err(e) => {
                eprintln!("Cannot find workspace: {e}");
                return ExitCode::from(2);
            }
        };
        let steps = plan::build(&root, &quality, options.mode, options.target);
        (root, name(options.target), steps)
    };
    if steps.is_empty() {
        eprintln!("No checks for this target and mode. See ./check --help and README.md.");
        return ExitCode::from(2);
    }
    let mut checks = Vec::new();
    let mut summary = Vec::new();
    let mut failed = false;
    for step in steps {
        let started = Instant::now();
        let outcome = if options.list {
            Outcome {
                state: "planned",
                details: vec![],
            }
        } else {
            eprintln!("\n== {} / {} ==", step.group, step.label);
            run(&step).unwrap_or_else(|e| Outcome {
                state: "error",
                details: vec![format!("{}: {e}", step.args[0])],
            })
        };
        failed |= matches!(outcome.state, "fail" | "error");
        let elapsed = started.elapsed();
        let directory = step.dir.strip_prefix(&root).unwrap_or(&step.dir);
        let directory = if directory.as_os_str().is_empty() {
            Path::new(".")
        } else {
            directory
        };
        if options.json || options.html.is_some() {
            checks.push(json!({
                "target":step.group,"check":step.label,"status":outcome.state,
                "duration_ms":elapsed.as_millis(),"directory":directory,
                "command":step.args,"details":outcome.details
            }));
        }
        if !options.json {
            let duration = if options.list {
                String::new()
            } else {
                format!(" ({:.1}s)", elapsed.as_secs_f32())
            };
            summary.push(format!(
                "{:8} {:16} {}{}",
                outcome.state, step.group, step.label, duration
            ));
            if options.list {
                summary.push(format!(
                    "  {}  {}",
                    directory.display(),
                    step.args.join(" ")
                ));
            }
            summary.extend(outcome.details.iter().map(|note| format!("  {note}")));
        }
    }
    let status = if options.list {
        "planned"
    } else if failed {
        "failed"
    } else {
        "passed"
    };
    let mode = name(options.mode);
    let mut result =
        json!({"schema":1,"mode":mode,"target":target,"status":status,"checks":checks});
    if let Some(path) = options.html
        && let Err(err) = report::write(&path, &result)
    {
        eprintln!("Cannot write {}: {err}", path.display());
        result["status"] = json!("failed");
        result["report_error"] = json!(err.to_string());
        failed = true;
    }
    if options.json {
        println!("{result}");
    } else {
        let status = result["status"].as_str().unwrap();
        println!("\nSuitemod Quality · {mode} · {target} · {status}");
        println!("{}", summary.join("\n"));
    }
    ExitCode::from(u8::from(failed))
}

// The source launcher can run from any directory. Installed binaries never
// refer back to a build machine, even when run from a different workspace.
fn workspace(explicit: Option<PathBuf>) -> io::Result<(PathBuf, PathBuf)> {
    if let Some(path) = explicit {
        let root = path.canonicalize()?;
        if !root.is_dir() {
            return Err(io::Error::other("expected a workspace directory"));
        }
        let quality = root.join("suitemod-quality");
        return Ok((root, quality));
    }
    let dir = std::env::var_os("SUITEMOD_QUALITY_DIR")
        .map(PathBuf::from)
        .unwrap_or(std::env::current_dir()?)
        .canonicalize()?;
    if dir.join("scripts/candidate.py").is_file() && dir.join("Cargo.toml").is_file() {
        return Ok((
            dir.parent()
                .ok_or_else(|| io::Error::other("missing workspace parent"))?
                .to_owned(),
            dir,
        ));
    }
    let quality = dir.join("suitemod-quality");
    Ok((dir, quality))
}
