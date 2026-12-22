mod cli;
mod engine;
mod installer;
mod project;
mod protocol;
mod supervisor;
mod tree;
mod workspace;

use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use serde_json::json;
use supervisor::Failure;

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self::Error(message)
    }
}

async fn dispatch() -> Result<String, Failure> {
    use cli::{Example, Topic};
    match cli::parse()? {
        cli::Command::Guide { topic } => Ok(match topic {
            None => include_str!("../docs/start.txt"),
            Some(Topic::Eval) => include_str!("../docs/eval.txt"),
            Some(Topic::Run) => include_str!("../docs/run.txt"),
            Some(Topic::Edit) => include_str!("../docs/edit.txt"),
            Some(Topic::Play) => include_str!("../docs/play.txt"),
            Some(Topic::Export) => include_str!("../docs/export.txt"),
            Some(Topic::Sdk) => include_str!("../sdk/scenelark.gd"),
        }
        .trim_end()
        .into()),
        cli::Command::Example { name } => Ok(match name {
            Example::Create => include_str!("../examples/create.gd"),
            Example::Edit => include_str!("../examples/edit.gd"),
            Example::Playtest => include_str!("../examples/playtest.gd"),
        }
        .trim_end()
        .into()),
        cli::Command::Api { class, search } => {
            let empty = tempfile::tempdir()?;
            builtin(
                empty.path(),
                include_str!("../sdk/api.gd"),
                vec![class.unwrap_or_default(), search.unwrap_or_default()],
                false,
                Duration::from_secs(60),
            )
            .await
        }
        cli::Command::Import { project, timeout } => {
            let game = project::Project::open(&project)?;
            if !game.root.join("project.godot").is_file() {
                return Err(Failure::Error("import requires project.godot".into()));
            }
            let mut command = engine::command(false)?;
            command
                .current_dir(&game.root)
                .args(["--path", ".", "--import"]);
            supervisor::execute(command, timeout).await?;
            Ok(json!({"ok": true, "project": project}).to_string())
        }
        cli::Command::Inspect {
            project,
            scene,
            node,
        } => {
            builtin(
                &project,
                include_str!("../sdk/inspect.gd"),
                vec![scene, node],
                false,
                Duration::from_secs(60),
            )
            .await
        }
        cli::Command::Capture {
            project,
            scene,
            output,
            steps,
        } => {
            let parent = output
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
                .canonicalize()?;
            if project::inside(&parent, &project.canonicalize()?)?
                || output.extension().is_none_or(|ext| ext != "png")
                || output.symlink_metadata().is_ok()
            {
                return Err(Failure::Error(
                    "choose a new .png file outside the project".into(),
                ));
            }
            let staging = tempfile::tempdir_in(&parent)?;
            let image = staging.path().join("frame.png");
            let path = godot_path(&image)?;
            if path.contains("%20") || (!cfg!(windows) && path.contains('\\')) {
                return Err(Failure::Error("ambiguous output directory".into()));
            }
            let result = builtin(
                &project,
                include_str!("../sdk/capture.gd"),
                vec![scene, path, steps.to_string()],
                true,
                Duration::from_secs(60),
            )
            .await?;
            let mut value: serde_json::Value =
                serde_json::from_str(&result).map_err(|e| Failure::Error(e.to_string()))?;
            std::fs::hard_link(image, &output)?;
            value["output"] = json!(output);
            Ok(value.to_string())
        }
        cli::Command::Eval {
            project,
            code,
            render,
            timeout,
        } => {
            let body = match code {
                Some(code) => code,
                None => std::io::read_to_string(std::io::stdin())?,
            };
            if body.trim().is_empty() {
                return Err(Failure::Error(
                    "expected a GDScript body; see sclk guide eval".into(),
                ));
            }
            let mut script = String::from(include_str!("../sdk/eval.gd.in"));
            script.push('\n');
            for line in body.lines() {
                let rest = line.trim_start_matches('\t');
                script.push_str(&"    ".repeat(1 + line.len() - rest.len()));
                script.push_str(rest);
                script.push('\n');
            }
            builtin(&project, &script, vec![], render, timeout).await
        }
        cli::Command::Engine(action) => {
            let path = match action {
                cli::Engine::Install => installer::install()?,
                cli::Engine::Status => engine::editor()?,
            };
            let path = path
                .to_str()
                .ok_or_else(|| Failure::Error("editor path is not UTF-8".into()))?;
            Ok(json!({"ok":true, "path":path}).to_string())
        }
        cli::Command::Init { project } => workspace::init(&project),
        cli::Command::Snapshot {
            project,
            destination,
        }
        | cli::Command::Restore {
            snapshot: project,
            destination,
        } => workspace::duplicate(&project, &destination),
        cli::Command::Export {
            project,
            preset,
            output,
        } => workspace::export(&project, &preset, &output).await,
        cli::Command::Play(run) => run_script(run, true).await,
        cli::Command::Run(run) => {
            let render = run.render;
            run_script(run, render).await
        }
    }
}

fn godot_path(path: &Path) -> Result<String, Failure> {
    let path = path
        .to_str()
        .ok_or_else(|| Failure::Error("expected a UTF-8 path".into()))?;
    #[cfg(windows)]
    return Ok(path.trim_start_matches(r"\\?\").replace('\\', "/"));
    #[cfg(not(windows))]
    Ok(path.into())
}

async fn builtin(
    project: &Path,
    source: &str,
    args: Vec<String>,
    render: bool,
    timeout: Duration,
) -> Result<String, Failure> {
    let game = project::Project::open(project)?;
    let scratch = game.scratch()?;
    let script = scratch.path().join("task.gd");
    std::fs::write(&script, source)?;
    execute(
        &game,
        &scratch,
        cli::Run {
            project: project.into(),
            entry: script,
            args: args.into_iter().map(Into::into).collect(),
            render,
            timeout,
        },
    )
    .await
}

async fn run_script(mut run: cli::Run, render: bool) -> Result<String, Failure> {
    let project = project::Project::open(&run.project)?;
    let scratch = project.scratch()?;
    run.render = render;
    execute(&project, &scratch, run).await
}

async fn execute(
    project: &project::Project,
    scratch: &tempfile::TempDir,
    run: cli::Run,
) -> Result<String, Failure> {
    let entry = project.entry(&run.entry)?;
    let result = scratch.path().join("result.json");
    let sdk = scratch.path().join("scenelark.gd");
    std::fs::write(&sdk, include_str!("../sdk/scenelark.gd"))?;
    let mut command = engine::command(run.render)?;
    command
        .current_dir(&project.root)
        .args(["--path", ".", "--script"])
        .arg(godot_path(&entry)?)
        .env("SCLK_SDK", godot_path(&sdk)?)
        .env("SCLK_RESULT", godot_path(&result)?);
    if run.render {
        command.env("TMPDIR", scratch.path());
    }
    if !run.args.is_empty() {
        command.arg("--").args(run.args);
    }
    supervisor::execute(command, run.timeout).await?;
    Ok(protocol::read_result(&result)?)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let (code, error) = match dispatch().await {
        Ok(result) => {
            println!("{result}");
            return ExitCode::SUCCESS;
        }
        Err(Failure::Interrupted(signal)) => (
            128 + signal as u8,
            format!("interrupted by signal {signal}"),
        ),
        Err(Failure::Error(message)) => (1, message),
    };
    println!("{}", json!({"ok": false, "error": error}));
    ExitCode::from(code)
}
