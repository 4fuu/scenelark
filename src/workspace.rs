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
