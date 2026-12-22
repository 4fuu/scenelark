use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use clap::builder::{OsStringValueParser, TypedValueParser};
use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{Args, Parser, Subcommand};

use crate::render::Renderer;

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
    /// Disable all network downloads by sclk (also via SCLK_OFFLINE=1)
    #[arg(long, global = true)]
    offline: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug)]
pub struct Invocation {
    pub command: Command,
    pub offline: bool,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Read the offline workflow, or a focused recipe (plain text)
    #[command(
        after_help = "Topics: start (default), api, inspect, capture, import, eval, run, edit, play, export, sdk\nAll guides are built into sclk; no repository or network access is needed."
    )]
    Guide {
        /// Topic name (default: start)
        #[arg(value_enum)]
        topic: Option<Topic>,
    },
    /// Print a complete external GDScript to stdout, e.g. sclk example create > create.gd
    #[command(
        after_help = "Redirect to a file outside the project:\n  sclk example create > create.gd\n  sclk example edit > edit.gd\n  sclk example playtest > playtest.gd"
    )]
    Example {
        /// Embedded example script to print
        #[arg(value_enum)]
        name: Example,
    },
    /// Search installed Godot classes or inspect project scripts and scenes
    #[command(after_help = include_str!("../docs/api.txt"))]
    Api {
        /// ClassDB class name, or project script path/class with --project
        #[arg(required_unless_present_any = ["search", "project"])]
        class: Option<String>,
        /// Case-insensitive substring; ClassDB search includes inherited members
        #[arg(long)]
        search: Option<String>,
        /// Inspect project scripts, scenes, autoloads and main scene instead of ClassDB
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Import assets and global classes in place (writes caches and sidecars)
    #[command(after_help = include_str!("../docs/import.txt"))]
    Import {
        /// Godot project directory containing project.godot
        project: PathBuf,
        /// Timeout in seconds (default 300, max 86400)
        #[arg(long, default_value = "300", value_parser = parse_timeout)]
        timeout: Duration,
    },
    /// Inspect a saved or runtime scene's hierarchy, node properties or matches
    #[command(after_help = include_str!("../docs/inspect.txt"))]
    Inspect {
        /// Godot project directory
        project: PathBuf,
        /// res:// path to a scene (default: project main scene)
        #[arg(long, default_value = "")]
        scene: String,
        /// Path from scene root; '.' means root; root name prefix is optional
        #[arg(long, default_value = "")]
        node: String,
        /// Search nodes by name, path, type or script instead of listing all
        #[arg(long)]
        search: Option<String>,
        /// Load the scene with change_scene_to_packed and inspect after scene_changed
        #[arg(long)]
        runtime: bool,
    },
    /// Run a scene and save a new PNG outside the project
    #[command(after_help = include_str!("../docs/capture.txt"))]
    Capture {
        /// Godot project directory
        project: PathBuf,
        /// New .png file outside the project
        output: PathBuf,
        /// res:// path to a scene (default: project main scene)
        #[arg(long, default_value = "")]
        scene: String,
        /// Physics steps before capture (default: 5)
        #[arg(long, default_value_t = 5)]
        steps: u32,
        /// Rendering mode: auto, gpu or software (default: auto)
        #[arg(long, value_enum, value_name = "MODE", overrides_with = "renderer")]
        renderer: Option<Renderer>,
    },
    /// Run a GDScript function body; return a JSON-compatible value (see sclk guide eval)
    #[command(after_help = include_str!("../docs/eval.txt"))]
    Eval {
        /// Godot project directory
        project: PathBuf,
        /// GDScript body, or omit to read from stdin
        code: Option<String>,
        /// Enable rendering for GPU resources (uses the automatic renderer)
        #[arg(long)]
        render: bool,
        /// Rendering mode: auto, gpu or software; specifying it enables rendering
        #[arg(long, value_enum, value_name = "MODE", overrides_with = "renderer")]
        renderer: Option<Renderer>,
        /// Timeout in seconds (default 60, max 86400)
        #[arg(long, default_value = DEFAULT_TIMEOUT, value_parser = parse_timeout)]
        timeout: Duration,
    },
    /// Locate Godot or install the editor or export templates
    #[command(subcommand)]
    Engine(Engine),
    /// Diagnose the engine, rendering and cache without installing or downloading
    #[command(
        after_help = "Rendering modes:\n  auto      use native rendering to read frames (default); on Linux fall back\n            to Xvfb + Mesa when no usable native renderer is available\n  software  force Xvfb + Mesa on Linux only\n  gpu       require confirmed hardware rendering; refuse software or\n            unconfirmed hardware\n\nmacOS and Windows need an available graphical session."
    )]
    Doctor {
        /// Rendering mode to diagnose: auto, gpu or software (default: auto)
        #[arg(long, value_enum, value_name = "MODE", overrides_with = "renderer")]
        renderer: Option<Renderer>,
    },
    /// Create a standard project in a new or empty directory
    #[command(
        after_help = "Writes project.godot only. See sclk guide edit to create the first scene.\nFor the complete demo, skip init: sclk example create requires an empty directory."
    )]
    Init {
        /// New or empty directory for project.godot
        project: PathBuf,
    },
    /// Copy project files to a new directory without caches or Git data
    #[command(
        after_help = "Copies hidden and untracked files, omits .git and .godot, rejects links\nand special files, and never overwrites the destination."
    )]
    Snapshot {
        /// Existing project directory
        project: PathBuf,
        /// New destination directory outside the project
        destination: PathBuf,
    },
    /// Restore a snapshot to a new project directory
    Restore {
        /// Existing snapshot directory
        snapshot: PathBuf,
        /// New destination directory; never overwritten
        destination: PathBuf,
    },
    /// Run one external SceneTree script against a Godot project
    #[command(after_help = include_str!("../docs/run.txt"))]
    Run(Run),
    /// Run an external SceneTree script with rendering enabled
    #[command(after_help = include_str!("../docs/play.txt"))]
    Play(Run),
}

#[derive(Debug, Clone, clap::ValueEnum)]
pub enum Topic {
    Start,
    Api,
    Inspect,
    Capture,
    Import,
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
    /// Show the selected editor path without launching, downloading or checking the PATH version; managed cache entries are verified
    Status,
    /// Download and verify the pinned Godot 4.8 editor for this platform (with --offline, use the cache only)
    Install,
    /// Install the Godot 4.8 single-threaded Web release template (9.7 MB; see sclk guide export)
    InstallTemplates {
        /// Install the complete standard template pack instead (1.35 GB download, 2.11 GB installed)
        #[arg(long)]
        all: bool,
    },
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
    /// Enable rendering (uses the automatic renderer)
    #[arg(long, overrides_with = "render")]
    pub render: bool,
    /// Rendering mode: auto, gpu or software; specifying it enables rendering
    #[arg(long, value_enum, value_name = "MODE", overrides_with = "renderer")]
    pub renderer: Option<Renderer>,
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

pub fn parse() -> Result<Invocation, String> {
    let env_offline = std::env::var_os("SCLK_OFFLINE").is_some_and(|value| value == "1");
    parse_from(std::env::args_os(), env_offline)
}

fn parse_from<I, T>(iter: I, env_offline: bool) -> Result<Invocation, String>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let cli = match Cli::try_parse_from(iter) {
        Ok(cli) => cli,
        Err(err) => match err.kind() {
            ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => err.exit(),
            ErrorKind::InvalidSubcommand if matches!(err.get(ContextKind::InvalidSubcommand), Some(ContextValue::String(name)) if name == "export") =>
            {
                return Err("Use Godot directly to export; see sclk guide export for templates and commands".into());
            }
            _ => return Err(err.to_string()),
        },
    };

    Ok(Invocation {
        command: cli.command,
        offline: cli.offline || env_offline,
    })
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

    fn parse_invocation(args: &[&str], env_offline: bool) -> Result<Invocation, String> {
        let mut argv = vec!["sclk"];
        argv.extend_from_slice(args);
        parse_from(argv, env_offline)
    }

    fn parse_args(args: &[&str]) -> Result<Command, String> {
        parse_invocation(args, false).map(|invocation| invocation.command)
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
        assert!(run.renderer.is_none());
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
                "--renderer",
                "software",
                "--timeout",
                "2.5",
                "--",
                "alpha",
                "--render",
                "--offline",
                "--renderer",
                "gpu",
                "",
                "x y",
            ])
            .unwrap(),
        );
        assert_eq!(run.project, PathBuf::from("proj %20 dir"));
        assert_eq!(run.entry, PathBuf::from("a b.gd"));
        assert!(run.render);
        assert!(matches!(run.renderer, Some(Renderer::Software)));
        assert_eq!(run.timeout, Duration::from_millis(2500));
        assert_eq!(
            run.args,
            vec![
                OsString::from("alpha"),
                OsString::from("--render"),
                OsString::from("--offline"),
                OsString::from("--renderer"),
                OsString::from("gpu"),
                OsString::from(""),
                OsString::from("x y"),
            ]
        );
    }

    #[test]
    fn parses_offline_in_any_position_and_from_env() {
        for args in [
            &["--offline", "run", "p", "e"][..],
            &["run", "--offline", "p", "e"][..],
            &["run", "p", "e", "--offline"][..],
            &["engine", "install", "--offline"][..],
            &["engine", "--offline", "install"][..],
            &["doctor", "--offline"][..],
        ] {
            let invocation = parse_invocation(args, false).unwrap();
            assert!(invocation.offline, "{args:?}");
        }
        let invocation = parse_invocation(&["run", "p", "e"], true).unwrap();
        assert!(invocation.offline);
        let invocation = parse_invocation(&["run", "p", "e", "--", "--offline"], false).unwrap();
        assert!(!invocation.offline);
        assert_eq!(
            run_from(invocation.command).args,
            vec![OsString::from("--offline")]
        );
    }

    #[test]
    fn retired_export_points_to_native_instructions() {
        let error =
            parse_args(&["export", "game", "--preset", "Linux", "--output", "build"]).unwrap_err();
        assert!(error.contains("sclk guide export"), "{error}");
        assert!(matches!(
            parse_args(&["guide", "export"]),
            Ok(Command::Guide {
                topic: Some(Topic::Export)
            })
        ));
    }

    #[test]
    fn parses_renderer_only_on_rendering_commands() {
        for args in [
            &["run", "p", "e", "--renderer", "software"][..],
            &["play", "p", "e", "--renderer", "gpu"][..],
            &["eval", "p", "code", "--renderer", "auto"][..],
            &["capture", "p", "out.png", "--renderer", "software"][..],
            &["doctor", "--renderer", "gpu"][..],
        ] {
            parse_args(args).unwrap();
        }
        for args in [
            &["init", "p", "--renderer", "gpu"][..],
            &["engine", "status", "--renderer", "gpu"][..],
            &["engine", "install-templates", "--renderer", "gpu"][..],
        ] {
            assert!(parse_args(args).is_err(), "{args:?}");
        }
        let run = run_from(
            parse_args(&[
                "run",
                "p",
                "e",
                "--renderer",
                "gpu",
                "--renderer",
                "software",
            ])
            .unwrap(),
        );
        assert!(matches!(run.renderer, Some(Renderer::Software)));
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

    #[test]
    fn parses_inspect_search_and_runtime() {
        match parse_args(&[
            "inspect",
            "game",
            "--scene",
            "res://main.tscn",
            "--node",
            "Player",
            "--search",
            "Box",
            "--runtime",
        ])
        .unwrap()
        {
            Command::Inspect {
                project,
                scene,
                node,
                search,
                runtime,
            } => {
                assert_eq!(project, PathBuf::from("game"));
                assert_eq!(scene, "res://main.tscn");
                assert_eq!(node, "Player");
                assert_eq!(search.as_deref(), Some("Box"));
                assert!(runtime);
            }
            _ => panic!("expected inspect"),
        }
    }

    #[test]
    fn parses_api_project_without_class_or_search() {
        match parse_args(&["api", "--project", "game"]).unwrap() {
            Command::Api {
                class,
                search,
                project,
            } => {
                assert!(class.is_none());
                assert!(search.is_none());
                assert_eq!(project, Some(PathBuf::from("game")));
            }
            _ => panic!("expected api"),
        }
    }
}
