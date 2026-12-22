use crate::project::Project;
use crate::supervisor::Failure;
use crate::tree::{copy_project, Cancellation, Output};
use serde_json::json;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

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
            .is_none_or(|s| cfg!(unix) && s.contains('\\'))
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
    let cancel = Cancellation::listen()?;
    let output = Output::new(&game.root, destination)?;
    copy_project(&game.root, output.path(), &cancel)?;
    let path = output.publish()?;
    Ok(json!({"ok": true, "output": path}).to_string())
}

#[cfg(windows)]
pub async fn export(_: &Path, _: &str, _: &Path) -> Result<String, Failure> {
    Err(Failure::Error("export is only supported on Linux".into()))
}

#[cfg(unix)]
pub async fn export(source: &Path, preset: &str, destination: &Path) -> Result<String, Failure> {
    use crate::{engine, supervisor};
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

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
    let cancel = Cancellation::listen()?;
    let output = Output::new(&game.root, destination)?;
    let scratch = game.scratch()?;
    let copy = scratch.path().join("project");
    let build = scratch.path().join("build");
    fs::create_dir(&copy)?;
    fs::create_dir(&build)?;
    copy_project(&game.root, &copy, &cancel)?;
    let mut cmd = engine::command(false)?;
    let data = scratch.path().join("data");
    let templates = Path::new("godot/export_templates/4.8.stable/linux_release.x86_64");
    let user_data = std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".local/share")));
    if let Some(template) = user_data
        .map(|dir| dir.join(templates))
        .filter(|p| p.is_file())
    {
        let target = data.join(templates);
        fs::create_dir_all(target.parent().unwrap())?;
        std::os::unix::fs::symlink(template.canonicalize()?, target)?;
    }
    cmd.env("XDG_DATA_HOME", data)
        .env("XDG_CONFIG_HOME", scratch.path().join("config"))
        .env("XDG_CACHE_HOME", scratch.path().join("cache"))
        .env("HOME", scratch.path())
        .env("TMPDIR", scratch.path());
    cancel.check()?;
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
    copy_project(&build, output.path(), &cancel)?;
    let path = output.publish()?;
    Ok(
        json!({"ok": true, "executable": path.join("game.x86_64"), "pck": path.join("game.pck")})
            .to_string(),
    )
}
