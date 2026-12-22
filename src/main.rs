mod cli;
mod engine;
mod installer;
mod project;
mod protocol;
mod render;
mod supervisor;
mod tree;
mod workspace;

use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use render::Renderer;
use serde_json::json;
use supervisor::Failure;

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self::Error(message)
    }
}

struct Output {
    text: String,
    ok: bool,
}

impl Output {
    fn success(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ok: true,
        }
    }

    fn doctor(text: String) -> Self {
        let ok = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|value| value.get("ok").and_then(|value| value.as_bool()))
            .unwrap_or(false);
        Self { text, ok }
    }
}

async fn dispatch() -> Result<Output, Failure> {
    use cli::{Example, Topic};
    let cli::Invocation { command, offline } = cli::parse()?;
    match command {
        cli::Command::Guide { topic } => Ok(Output::success(
            match topic {
                None | Some(Topic::Start) => include_str!("../docs/start.txt"),
                Some(Topic::Api) => include_str!("../docs/api.txt"),
                Some(Topic::Inspect) => include_str!("../docs/inspect.txt"),
                Some(Topic::Capture) => include_str!("../docs/capture.txt"),
                Some(Topic::Import) => include_str!("../docs/import.txt"),
                Some(Topic::Eval) => include_str!("../docs/eval.txt"),
                Some(Topic::Run) => include_str!("../docs/run.txt"),
                Some(Topic::Edit) => include_str!("../docs/edit.txt"),
                Some(Topic::Play) => include_str!("../docs/play.txt"),
                Some(Topic::Export) => include_str!("../docs/export.txt"),
                Some(Topic::Sdk) => include_str!("../sdk/scenelark.gd"),
            }
            .trim_end(),
        )),
        cli::Command::Example { name } => Ok(Output::success(
            match name {
                Example::Create => include_str!("../examples/create.gd"),
                Example::Edit => include_str!("../examples/edit.gd"),
                Example::Playtest => include_str!("../examples/playtest.gd"),
            }
            .trim_end(),
        )),
        cli::Command::Api {
            class,
            search,
            project,
        } => {
            if let Some(value) = search.as_deref() {
                if value.trim().is_empty() {
                    return Err(Failure::Error("search text must not be empty".into()));
                }
            }
            match project {
                Some(project) => {
                    let game = project::Project::open(&project)?;
                    if !game.root.join("project.godot").is_file() {
                        return Err(Failure::Error(
                            "api --project requires project.godot".into(),
                        ));
                    }
                    builtin(
                        &game,
                        include_str!("../sdk/api.gd"),
                        vec![
                            class.unwrap_or_default(),
                            search.unwrap_or_default(),
                            "project".into(),
                        ],
                        false,
                        Renderer::Auto,
                        offline,
                        Duration::from_secs(60),
                    )
                    .await
                }
                None => {
                    let empty = tempfile::tempdir()?;
                    let game = project::Project::open(empty.path())?;
                    builtin(
                        &game,
                        include_str!("../sdk/api.gd"),
                        vec![
                            class.unwrap_or_default(),
                            search.unwrap_or_default(),
                            "engine".into(),
                        ],
                        false,
                        Renderer::Auto,
                        offline,
                        Duration::from_secs(60),
                    )
                    .await
                }
            }
            .map(Output::success)
        }
        cli::Command::Import { project, timeout } => {
            let game = project::Project::open(&project)?;
            if !game.root.join("project.godot").is_file() {
                return Err(Failure::Error("import requires project.godot".into()));
            }
            let mut command = engine::command(false, Renderer::Auto, offline, &game.root).await?;
            command
                .current_dir(&game.root)
                .args(["--path", ".", "--import"]);
            supervisor::execute(command, timeout).await?;
            Ok(Output::success(
                json!({"ok": true, "project": game.root}).to_string(),
            ))
        }
        cli::Command::Inspect {
            project,
            scene,
            node,
            search,
            runtime,
        } => {
            if let Some(value) = search.as_deref() {
                if value.trim().is_empty() {
                    return Err(Failure::Error("search text must not be empty".into()));
                }
            }
            let game = project::Project::open(&project)?;
            let mode = if runtime { "runtime" } else { "saved" };
            builtin(
                &game,
                include_str!("../sdk/inspect.gd"),
                vec![scene, node, mode.into(), search.unwrap_or_default()],
                false,
                Renderer::Auto,
                offline,
                Duration::from_secs(60),
            )
            .await
            .map(Output::success)
        }
        cli::Command::Capture {
            project,
            output,
            scene,
            steps,
            renderer,
        } => {
            let game = project::Project::open(&project)?;
            let resolved = resolve_capture_output(&game.root, &output)?;
            let parent = resolved
                .parent()
                .ok_or_else(|| Failure::Error("output must have a parent directory".into()))?;
            let staging = tempfile::tempdir_in(parent).map_err(|err| {
                Failure::Error(format!(
                    "cannot create staging directory in {}: {err}",
                    parent.display()
                ))
            })?;
            let image = staging.path().join("frame.png");
            let image_path = godot_path(&image)?;
            check_godot_arg(&image_path, "output directory")?;
            let renderer = renderer.unwrap_or_default();
            let result = builtin(
                &game,
                include_str!("../sdk/capture.gd"),
                vec![scene, image_path, steps.to_string()],
                true,
                renderer,
                offline,
                Duration::from_secs(60),
            )
            .await?;
            let mut value: serde_json::Value = serde_json::from_str(&result)
                .map_err(|err| Failure::Error(format!("capture returned invalid JSON: {err}")))?;
            std::fs::hard_link(&image, &resolved).map_err(|err| {
                if err.kind() == std::io::ErrorKind::AlreadyExists {
                    Failure::Error(format!("output already exists: {}", output.display()))
                } else {
                    Failure::Error(format!("cannot publish output {}: {err}", output.display()))
                }
            })?;
            value["output"] = json!(resolved);
            Ok(Output::success(value.to_string()))
        }
        cli::Command::Eval {
            project,
            code,
            render,
            renderer,
            timeout,
        } => {
            let game = project::Project::open(&project)?;
            let body = match code {
                Some(code) => code,
                None => std::io::read_to_string(std::io::stdin())?,
            };
            if body.trim().is_empty() {
                return Err(Failure::Error(
                    "expected a GDScript body; see sclk guide eval".into(),
                ));
            }
            let render = render || renderer.is_some();
            let renderer = renderer.unwrap_or_default();
            let script = build_eval_script(&body);
            match builtin(
                &game,
                &script,
                vec![],
                render,
                renderer,
                offline,
                timeout,
            )
            .await
            {
                Ok(value) => Ok(Output::success(value)),
                Err(Failure::Error(message)) => Err(Failure::Error(format!(
                    "{message}; eval body starts at task.gd line 3 (subtract 2 from task.gd line numbers)"
                ))),
                Err(other) => Err(other),
            }
        }
        cli::Command::Engine(action) => {
            let path = match action {
                cli::Engine::Install => installer::install(offline, None)?,
                cli::Engine::Status => engine::editor()?,
            };
            let path = path
                .to_str()
                .ok_or_else(|| Failure::Error("editor path is not UTF-8".into()))?;
            Ok(Output::success(json!({"ok":true, "path":path}).to_string()))
        }
        cli::Command::Doctor { renderer } => {
            let renderer = renderer.unwrap_or_default();
            engine::doctor(renderer).await.map(Output::doctor)
        }
        cli::Command::Init { project } => workspace::init(&project).map(Output::success),
        cli::Command::Snapshot {
            project,
            destination,
        }
        | cli::Command::Restore {
            snapshot: project,
            destination,
        } => workspace::duplicate(&project, &destination).map(Output::success),
        cli::Command::Export {
            project,
            preset,
            output,
        } => workspace::export(&project, &preset, &output, offline)
            .await
            .map(Output::success),
        cli::Command::Play(run) => run_script(run, true, offline).await.map(Output::success),
        cli::Command::Run(run) => {
            let render = run.render || run.renderer.is_some();
            run_script(run, render, offline).await.map(Output::success)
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

fn check_godot_arg(path: &str, label: &str) -> Result<(), Failure> {
    let bytes = path.as_bytes();
    let leading = bytes.iter().take_while(|&&byte| byte <= 32).count();
    let trailing = bytes.iter().rev().take_while(|&&byte| byte <= 32).count();
    if leading != 0
        || trailing != 0
        || path.contains("%20")
        || path.contains('\r')
        || path.contains('\n')
        || (cfg!(unix) && path.contains('\\'))
    {
        return Err(Failure::Error(format!(
            "{label} path would be changed by Godot: {path}"
        )));
    }
    Ok(())
}

fn resolve_capture_output(project_root: &Path, output: &Path) -> Result<PathBuf, Failure> {
    if output.as_os_str().is_empty() {
        return Err(Failure::Error(
            "capture requires an output .png path".into(),
        ));
    }
    let text = output
        .to_str()
        .ok_or_else(|| Failure::Error("output path must be valid UTF-8".into()))?;
    if text.ends_with('/') || (cfg!(unix) && text.contains('\\')) {
        return Err(Failure::Error(format!(
            "output must name a new .png file: {text}"
        )));
    }
    if text
        .split(['/', '\\'])
        .any(|part| part == "." || part == "..")
        || output
            .components()
            .any(|component| matches!(component, Component::CurDir | Component::ParentDir))
    {
        return Err(Failure::Error(format!(
            "output path must not contain '.' or '..' components: {text}"
        )));
    }
    let extension = output.extension().and_then(|value| value.to_str());
    if extension.is_none_or(|value| !value.eq_ignore_ascii_case("png")) {
        return Err(Failure::Error(format!("output must end with .png: {text}")));
    }
    let file_name = output
        .file_name()
        .ok_or_else(|| Failure::Error(format!("output must name a file: {text}")))?;
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let canonical_parent = parent.canonicalize().map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            Failure::Error(format!(
                "output directory does not exist: {}",
                parent.display()
            ))
        } else {
            Failure::Error(format!(
                "cannot resolve output directory {}: {err}",
                parent.display()
            ))
        }
    })?;
    if !canonical_parent.is_dir() {
        return Err(Failure::Error(format!(
            "output parent is not a directory: {}",
            parent.display()
        )));
    }
    if project::inside(&canonical_parent, project_root)? {
        return Err(Failure::Error(format!(
            "output must be outside the project: {text}"
        )));
    }
    let resolved = canonical_parent.join(file_name);
    if let Ok(metadata) = resolved.symlink_metadata() {
        if metadata.file_type().is_symlink() {
            return Err(Failure::Error(format!(
                "output must not be a symlink: {text}"
            )));
        }
        return Err(Failure::Error(format!("output already exists: {text}")));
    }
    Ok(resolved)
}

fn build_eval_script(body: &str) -> String {
    let mut script = String::from(include_str!("../sdk/eval.gd.in"));
    if !script.ends_with('\n') {
        script.push('\n');
    }
    let mut triple: Option<char> = None;
    for line in body.lines() {
        let inside_triple = triple.is_some();
        if inside_triple {
            script.push_str(line);
            script.push('\n');
        } else if line.trim().is_empty() {
            script.push('\n');
        } else {
            let rest = line.trim_start_matches('\t');
            let tabs = line.len() - rest.len();
            script.push_str(&"    ".repeat(1 + tabs));
            script.push_str(rest);
            script.push('\n');
        }
        scan_triple(line, &mut triple);
    }
    script
}

fn scan_triple(line: &str, triple: &mut Option<char>) {
    let chars: Vec<char> = line.chars().collect();
    let mut index = 0;
    let mut quote: Option<char> = None;
    while index < chars.len() {
        let character = chars[index];
        if let Some(delimiter) = *triple {
            if character == '\\' {
                index += 2;
                continue;
            }
            if character == delimiter
                && index + 2 < chars.len()
                && chars[index + 1] == delimiter
                && chars[index + 2] == delimiter
            {
                *triple = None;
                index += 3;
                continue;
            }
            index += 1;
            continue;
        }
        if let Some(mark) = quote {
            if character == '\\' {
                index += 2;
                continue;
            }
            if character == mark {
                quote = None;
            }
            index += 1;
            continue;
        }
        if character == '#' {
            break;
        }
        if character == '"' || character == '\'' {
            if index + 2 < chars.len()
                && chars[index + 1] == character
                && chars[index + 2] == character
            {
                *triple = Some(character);
                index += 3;
                continue;
            }
            quote = Some(character);
            index += 1;
            continue;
        }
        index += 1;
    }
}

async fn builtin(
    game: &project::Project,
    source: &str,
    args: Vec<String>,
    render: bool,
    renderer: Renderer,
    offline: bool,
    timeout: Duration,
) -> Result<String, Failure> {
    let scratch = game.scratch()?;
    let script = scratch.path().join("task.gd");
    std::fs::write(&script, source)?;
    execute(
        game,
        &scratch,
        cli::Run {
            project: game.root.clone(),
            entry: script,
            args: args.into_iter().map(Into::into).collect(),
            render,
            renderer: Some(renderer),
            timeout,
        },
        offline,
    )
    .await
}

async fn run_script(mut run: cli::Run, render: bool, offline: bool) -> Result<String, Failure> {
    let project = project::Project::open(&run.project)?;
    let scratch = project.scratch()?;
    run.render = render;
    execute(&project, &scratch, run, offline).await
}

async fn execute(
    project: &project::Project,
    scratch: &tempfile::TempDir,
    run: cli::Run,
    offline: bool,
) -> Result<String, Failure> {
    let entry = project.entry(&run.entry)?;
    let result = scratch.path().join("result.json");
    let sdk = scratch.path().join("scenelark.gd");
    let scan = scratch.path().join("scan.gd");
    std::fs::write(&sdk, include_str!("../sdk/scenelark.gd"))?;
    std::fs::write(&scan, include_str!("../sdk/scan.gd"))?;
    let renderer = run.renderer.unwrap_or_default();
    let mut command = engine::command(run.render, renderer, offline, &project.root).await?;
    command
        .current_dir(&project.root)
        .args(["--path", ".", "--script"])
        .arg(godot_path(&entry)?)
        .env("SCLK_SDK", godot_path(&sdk)?)
        .env("SCLK_SCAN", godot_path(&scan)?)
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
    match dispatch().await {
        Ok(output) => {
            println!("{}", output.text);
            if output.ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(Failure::Interrupted(signal)) => {
            println!(
                "{}",
                json!({"ok": false, "error": format!("interrupted by signal {signal}")})
            );
            ExitCode::from(128 + signal as u8)
        }
        Err(Failure::Error(message)) => {
            println!("{}", json!({"ok": false, "error": message}));
            ExitCode::from(1)
        }
    }
}
