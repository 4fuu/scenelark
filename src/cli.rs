use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use clap::builder::{OsStringValueParser, TypedValueParser};
use clap::error::ErrorKind;
use clap::{Args, Parser, Subcommand};

const DEFAULT_TIMEOUT: &str = "60";
const MAX_TIMEOUT_SECONDS: u64 = 86_400;

#[derive(Debug, Parser)]
#[command(
    name = "sclk",
    version,
    about = "Inspect, edit and playtest Godot 4.8 projects from the terminal",
    after_help = include_str!("../docs/start.txt"),
    propagate_version = true,
    color = clap::ColorChoice::Never
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Read the offline workflow, or a focused recipe (plain text)
    Guide {
        #[arg(value_enum)]
        topic: Option<Topic>,
    },
    /// Print a complete external GDScript to stdout, e.g. sclk example create > create.gd
    Example {
        #[arg(value_enum)]
        name: Example,
    },
    /// Search installed Godot classes or inspect a class's members, without loading your game
    #[command(
        after_help = "sclk api --search camera\nsclk api Camera3D\nsclk api Camera3D --search position   (includes inherited members)"
    )]
    Api {
        #[arg(required_unless_present = "search")]
        class: Option<String>,
        #[arg(long)]
        search: Option<String>,
    },
    /// Import assets and global classes in place (writes caches and sidecars)
    Import {
        project: PathBuf,
        #[arg(long, default_value = "300", value_parser = parse_timeout)]
        timeout: Duration,
    },
    /// Inspect a saved scene's hierarchy or one node's properties without running gameplay
    Inspect {
        project: PathBuf,
        /// res:// path (default: project main scene)
        #[arg(long, default_value = "")]
        scene: String,
        /// Path relative to the root, e.g. Player/Sprite2D or .
        #[arg(long, default_value = "")]
        node: String,
    },
    /// Run a scene and save a new PNG outside the project
    Capture {
        project: PathBuf,
        output: PathBuf,
        /// res:// path (default: project main scene)
        #[arg(long, default_value = "")]
        scene: String,
        /// Physics steps before capture
        #[arg(long, default_value_t = 5)]
        steps: u32,
    },
    /// Run a GDScript function body; return a JSON-compatible value (see sclk guide eval)
    #[command(after_help = include_str!("../docs/eval.txt"))]
    Eval {
        project: PathBuf,
        /// GDScript body, or omit to read from stdin
        code: Option<String>,
        #[arg(long)]
        render: bool,
        #[arg(long, default_value = DEFAULT_TIMEOUT, value_parser = parse_timeout)]
        timeout: Duration,
    },
    /// Inspect the selected editor or install the pinned editor
    #[command(subcommand)]
    Engine(Engine),
    /// Create a standard project in a new or empty directory
    Init { project: PathBuf },
    /// Copy project files to a new directory without caches or Git data
    Snapshot {
        project: PathBuf,
        destination: PathBuf,
    },
    /// Restore a snapshot to a new project directory
    Restore {
        snapshot: PathBuf,
        destination: PathBuf,
    },
    /// Export a disposable copy using a Linux x86-64 preset
    Export {
        project: PathBuf,
        #[arg(long)]
        preset: String,
        #[arg(long)]
        output: PathBuf,
    },
    /// Run one external SceneTree script against a Godot project
    #[command(after_help = include_str!("../docs/run.txt"))]
    Run(Run),
    /// Run an external SceneTree script with rendering enabled
    #[command(after_help = include_str!("../docs/run.txt"))]
    Play(Run),
}

#[derive(Debug, Clone, clap::ValueEnum)]
pub enum Topic {
    Eval,
    Run,
    Edit,
    Play,
    Export,
    Sdk,
}

#[derive(Debug, Clone, clap::ValueEnum)]
pub enum Example {
    Create,
    Edit,
    Playtest,
}

#[derive(Debug, Subcommand)]
pub enum Engine {
    /// Show the editor path selected for runs without downloading anything
    Status,
    /// Download and verify Godot 4.8 for Linux x86-64
    Install,
}

fn path_value() -> impl TypedValueParser<Value = PathBuf> {
    OsStringValueParser::new().try_map(|value| {
        if value.is_empty() {
            Err("path must not be empty")
        } else {
            Ok(PathBuf::from(value))
        }
    })
}

#[derive(Debug, Args)]
pub struct Run {
    /// Existing empty directory or directory containing project.godot
    #[arg(value_parser = path_value())]
    pub project: PathBuf,
    /// External GDScript entry point outside the project
    #[arg(value_name = "EXTERNAL.gd", value_parser = path_value())]
    pub entry: PathBuf,
    /// Enable rendering (Xvfb with Mesa software OpenGL on Linux)
    #[arg(long, overrides_with = "render")]
    pub render: bool,
    /// Timeout in seconds (default 60, max 86400)
    #[arg(
        long,
        value_name = "SECONDS",
        default_value = DEFAULT_TIMEOUT,
        value_parser = parse_timeout,
        allow_hyphen_values = true,
        overrides_with = "timeout"
    )]
    pub timeout: Duration,
    /// Arguments forwarded to Godot after --
    #[arg(last = true, value_name = "ARGS", allow_hyphen_values = true)]
    pub args: Vec<OsString>,
}

pub fn parse() -> Result<Command, String> {
    parse_from(std::env::args_os())
}

fn parse_from<I, T>(iter: I) -> Result<Command, String>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let cli = match Cli::try_parse_from(iter) {
        Ok(cli) => cli,
        Err(err) => match err.kind() {
            ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => err.exit(),
            _ => return Err(err.to_string()),
        },
    };

    Ok(cli.command)
}

fn parse_timeout(value: &str) -> Result<Duration, String> {
    let seconds = value
        .parse::<f64>()
        .map_err(|_| format!("invalid timeout: {value:?}"))?;
    if !seconds.is_finite() || seconds <= 0.0 {
        return Err(format!(
            "timeout must be a positive number of seconds: {value:?}"
        ));
    }
    if seconds > MAX_TIMEOUT_SECONDS as f64 {
        return Err(format!(
            "timeout must not exceed {MAX_TIMEOUT_SECONDS} seconds: {value:?}"
        ));
    }
    Ok(Duration::from_secs_f64(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(args: &[&str]) -> Result<Command, String> {
        let mut argv = vec!["sclk"];
        argv.extend_from_slice(args);
        parse_from(argv)
    }

    fn run_from(command: Command) -> Run {
        match command {
            Command::Run(run) => run,
            _ => panic!("expected run"),
        }
    }

    #[test]
    fn parses_run_with_defaults() {
        let run = run_from(parse_args(&["run", "project", "script.gd"]).unwrap());
        assert_eq!(run.project, PathBuf::from("project"));
        assert_eq!(run.entry, PathBuf::from("script.gd"));
        assert!(!run.render);
        assert_eq!(run.timeout, Duration::from_secs(60));
        assert!(run.args.is_empty());
    }

    #[test]
    fn parses_options_and_preserves_user_args() {
        let run = run_from(
            parse_args(&[
                "run",
                "proj %20 dir",
                "a b.gd",
                "--render",
                "--timeout",
                "2.5",
                "--",
                "alpha",
                "--render",
                "",
                "x y",
            ])
            .unwrap(),
        );
        assert_eq!(run.project, PathBuf::from("proj %20 dir"));
        assert_eq!(run.entry, PathBuf::from("a b.gd"));
        assert!(run.render);
        assert_eq!(run.timeout, Duration::from_millis(2500));
        assert_eq!(
            run.args,
            vec![
                OsString::from("alpha"),
                OsString::from("--render"),
                OsString::from(""),
                OsString::from("x y"),
            ]
        );
    }

    #[test]
    fn accepts_timeout_forms_and_maximum() {
        let run = run_from(parse_args(&["run", "p", "e", "--timeout=86400"]).unwrap());
        assert_eq!(run.timeout, Duration::from_secs(86_400));

        let run = run_from(parse_args(&["run", "p", "e", "--timeout", "0.5"]).unwrap());
        assert_eq!(run.timeout, Duration::from_millis(500));
    }

    #[test]
    fn repeated_options_use_last_value() {
        let run = run_from(
            parse_args(&[
                "run",
                "p",
                "e",
                "--timeout",
                "1",
                "--timeout",
                "2",
                "--render",
                "--render",
            ])
            .unwrap(),
        );
        assert!(run.render);
        assert_eq!(run.timeout, Duration::from_secs(2));
    }

    #[test]
    fn rejects_invalid_timeouts() {
        for value in ["0", "-1", "abc", "1e30", "1e100", "86401", "NaN", "inf"] {
            let error = parse_args(&["run", "p", "e", "--timeout", value]).unwrap_err();
            assert!(error.contains("timeout"), "{value}: {error}");
        }
    }

    #[test]
    fn rejects_usage_errors() {
        let cases: &[&[&str]] = &[
            &[],
            &["nope"],
            &["run"],
            &["run", "project"],
            &["run", "project", "entry.gd", "--bogus"],
            &["run", "project", "entry.gd", "--timeout"],
            &["run", "project", "entry.gd", "extra"],
        ];
        for args in cases {
            let error = parse_args(args).unwrap_err();
            assert!(!error.trim().is_empty(), "{args:?}");
        }
    }

    #[test]
    fn rejects_empty_project_and_entry() {
        let error = parse_args(&["run", "", "entry.gd"]).unwrap_err();
        assert!(error.contains("empty"), "{error}");

        let error = parse_args(&["run", "project", ""]).unwrap_err();
        assert!(error.contains("empty"), "{error}");
    }
}
