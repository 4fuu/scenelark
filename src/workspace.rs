use crate::engine;
use crate::project::Project;
use crate::supervisor::{self, Failure};
use crate::tree::{copy_project, Output};
use serde_json::json;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Error(error.to_string())
    }
}

pub fn init(path: &Path) -> Result<String, Failure> {
    if !path.try_exists()? {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let name = path
            .file_name()
            .ok_or_else(|| Failure::Error("missing directory name".into()))?;
        if parent
            .canonicalize()?
            .join(name)
            .to_str()
            .is_none_or(|s| s.contains('\\'))
        {
            return Err(Failure::Error(
                "expected a UTF-8 project path without backslashes".into(),
            ));
        }
        fs::create_dir(path)?;
    }
    let project = Project::open(path)?;
    if project.root.read_dir()?.next().is_some() {
        return Err(Failure::Error("init requires an empty directory".into()));
    }
    let mut config = File::create_new(project.root.join("project.godot"))?;
    config.write_all(b"config_version=5\n\n[application]\nconfig/name=\"Untitled\"\n\n[rendering]\nrenderer/rendering_method=\"gl_compatibility\"\n")?;
    Ok(json!({"ok": true, "project": project.root}).to_string())
}

fn open_game(path: &Path) -> Result<Project, Failure> {
    let game = Project::open(path)?;
    if !game.root.join("project.godot").is_file() {
        return Err(Failure::Error("missing project.godot".into()));
    }
    Ok(game)
}

pub fn duplicate(source: &Path, destination: &Path) -> Result<String, Failure> {
    let game = open_game(source)?;
    let output = Output::new(&game.root, destination)?;
    copy_project(&game.root, output.path())?;
    let path = output.publish()?;
    Ok(json!({"ok": true, "output": path}).to_string())
}

pub async fn export(source: &Path, preset: &str, destination: &Path) -> Result<String, Failure> {
    if preset.is_empty()
        || preset.starts_with('-')
        || preset.trim() != preset
        || preset.contains("%20")
    {
        return Err(Failure::Error("invalid export preset name".into()));
    }
    let game = open_game(source)?;
    if !game.root.join("export_presets.cfg").is_file() {
        return Err(Failure::Error("missing export_presets.cfg".into()));
    }
    let output = Output::new(&game.root, destination)?;
    let scratch = game.scratch()?;
    let copy = scratch.path().join("project");
    let build = scratch.path().join("build");
    fs::create_dir(&copy)?;
    fs::create_dir(&build)?;
    copy_project(&game.root, &copy)?;
    let mut cmd = engine::command(false)?;
    cmd.current_dir(copy).args([
        "--path",
        ".",
        "--export-release",
        preset,
        "../build/game.x86_64",
    ]);
    supervisor::execute(cmd, Duration::from_secs(120)).await?;
    let exe = build.join("game.x86_64");
    let pck = build.join("game.pck");
    if !exe.is_file() || exe.metadata()?.permissions().mode() & 0o111 == 0 || !pck.is_file() {
        return Err(Failure::Error(
            "expected a Linux executable with a separate game.pck".into(),
        ));
    }
    let mut magic = [0; 4];
    File::open(pck)?.read_exact(&mut magic)?;
    if &magic != b"GDPC" {
        return Err(Failure::Error("invalid game.pck header".into()));
    }
    copy_project(&build, output.path())?;
    let path = output.publish()?;
    Ok(
        json!({"ok": true, "executable": path.join("game.x86_64"), "pck": path.join("game.pck")})
            .to_string(),
    )
}
