mod cli;
mod engine;
mod installer;
mod project;
mod protocol;
mod supervisor;
mod tree;
mod workspace;

use std::process::ExitCode;

use serde_json::json;
use supervisor::Failure;

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self::Error(message)
    }
}

async fn dispatch() -> Result<String, Failure> {
    match cli::parse()? {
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

async fn run_script(run: cli::Run, render: bool) -> Result<String, Failure> {
    let project = project::Project::open(&run.project)?;
    let entry = project.entry(&run.entry)?;
    let scratch = project.scratch()?;
    let result = scratch.path().join("result.json");
    let sdk = scratch.path().join("scenelark.gd");
    std::fs::write(&sdk, include_str!("../sdk/scenelark.gd"))?;
    let mut command = engine::command(render)?;
    command
        .current_dir(&project.root)
        .args(["--path", ".", "--script"])
        .arg(entry)
        .env("SCLK_SDK", sdk)
        .env("SCLK_RESULT", &result);
    if render {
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
