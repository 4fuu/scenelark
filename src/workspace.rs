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

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
pub async fn export(
    _source: &Path,
    _preset: &str,
    _destination: &Path,
    _offline: bool,
) -> Result<String, Failure> {
    Err(Failure::Error(
        "export is only supported on Linux x86-64".into(),
    ))
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub async fn export(
    source: &Path,
    preset: &str,
    destination: &Path,
    offline: bool,
) -> Result<String, Failure> {
    use crate::render::Renderer;
    use crate::{engine, installer, supervisor};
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
    let cancel = Cancellation::listen()?;
    let output = Output::new(&game.root, destination)?;
    let scratch = game.scratch()?;
    let copy = scratch.path().join("project");
    let build = scratch.path().join("build");
    fs::create_dir(&copy)?;
    fs::create_dir(&build)?;
    copy_project(&game.root, &copy, &cancel)?;
    let presets = match fs::read_to_string(copy.join("export_presets.cfg")) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(Failure::Error("missing export_presets.cfg".into()))
        }
        Err(error) => return Err(error.into()),
    };
    let preset_config = find_preset(&presets, preset).ok_or_else(|| {
        Failure::Error(format!(
            "missing export preset in export_presets.cfg: {preset}"
        ))
    })?;
    if preset_config.platform.as_deref() != Some("Linux") {
        return Err(Failure::Error(format!(
            "export preset {preset} is not a Linux preset"
        )));
    }
    if let Some(architecture) = preset_config.architecture.as_deref() {
        if !architecture.is_empty() && architecture != "x86_64" {
            return Err(Failure::Error(format!(
                "export preset {preset} architecture is not x86_64: {architecture}"
            )));
        }
    }
    let custom_template = match preset_config
        .custom_release
        .as_deref()
        .filter(|path| !path.is_empty())
    {
        Some(path) => Some(resolve_custom_template(&copy, path)?),
        None => None,
    };
    let mut cmd = engine::command(false, Renderer::Auto, offline, &game.root).await?;
    let template = match custom_template {
        Some(_) => None,
        None => Some(installer::template(offline, &game.root)?),
    };
    let data = scratch.path().join("data");
    fs::create_dir_all(&data)?;
    if let Some(template) = template {
        let templates = Path::new("godot/export_templates/4.8.stable/linux_release.x86_64");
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

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[derive(Default)]
struct PresetSection {
    id: String,
    options: bool,
    fields: Vec<(String, String)>,
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
impl PresetSection {
    fn field(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .rev()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
struct ExportPreset {
    platform: Option<String>,
    architecture: Option<String>,
    custom_release: Option<String>,
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn find_preset(contents: &str, preset: &str) -> Option<ExportPreset> {
    let mut sections: Vec<PresetSection> = Vec::new();
    let mut active: Option<usize> = None;
    for raw in contents.lines() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            active = None;
            if let Some((id, options)) = parse_section_header(line) {
                sections.push(PresetSection {
                    id: id.to_string(),
                    options,
                    fields: Vec::new(),
                });
                active = Some(sections.len() - 1);
            }
            continue;
        }
        let Some(index) = active else {
            continue;
        };
        let Some((key, value)) = parse_assignment(line) else {
            continue;
        };
        sections[index].fields.push((key, value));
    }
    let base = sections
        .iter()
        .find(|section| !section.options && section.field("name") == Some(preset))?;
    let options = sections
        .iter()
        .find(|section| section.options && section.id == base.id);
    Some(ExportPreset {
        platform: base.field("platform").map(str::to_string),
        architecture: options
            .and_then(|section| section.field("binary_format/architecture"))
            .map(str::to_string),
        custom_release: options
            .and_then(|section| section.field("custom_template/release"))
            .map(str::to_string),
    })
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn parse_section_header(line: &str) -> Option<(&str, bool)> {
    let inner = line.strip_prefix('[')?.split_once(']')?.0.trim();
    let rest = inner.strip_prefix("preset.")?;
    if let Some(id) = rest.strip_suffix(".options") {
        if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) {
            return Some((id, true));
        }
    } else if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
        return Some((rest, false));
    }
    None
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn strip_comment(line: &str) -> &str {
    let mut quote = false;
    let mut escape = false;
    for (index, character) in line.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        if quote {
            if character == '\\' {
                escape = true;
            } else if character == '"' {
                quote = false;
            }
        } else if character == '"' {
            quote = true;
        } else if character == ';' || character == '#' {
            return &line[..index];
        }
    }
    line
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn parse_assignment(line: &str) -> Option<(String, String)> {
    let (key, value) = line.split_once('=')?;
    Some((key.trim().to_string(), parse_value(value.trim())))
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn parse_value(value: &str) -> String {
    let Some(quoted) = value.strip_prefix('"') else {
        return value.to_string();
    };
    let mut parsed = String::new();
    let mut escape = false;
    for character in quoted.chars() {
        if escape {
            match character {
                'n' => parsed.push('\n'),
                'r' => parsed.push('\r'),
                't' => parsed.push('\t'),
                'b' => parsed.push('\u{0008}'),
                'f' => parsed.push('\u{000C}'),
                other => parsed.push(other),
            }
            escape = false;
        } else if character == '\\' {
            escape = true;
        } else if character == '"' {
            break;
        } else {
            parsed.push(character);
        }
    }
    parsed
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn resolve_custom_template(
    project_root: &Path,
    value: &str,
) -> Result<std::path::PathBuf, Failure> {
    if let Some(relative) = value.strip_prefix("res://") {
        let candidate = project_root.join(relative);
        return confined_template(project_root, &candidate, value);
    }
    let path = std::path::PathBuf::from(value);
    if path.is_absolute() {
        return if path.is_file() {
            Ok(path)
        } else {
            Err(Failure::Error(format!(
                "custom export template not found: {value}"
            )))
        };
    }
    let candidate = project_root.join(path);
    confined_template(project_root, &candidate, value)
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn confined_template(
    project_root: &Path,
    candidate: &Path,
    value: &str,
) -> Result<std::path::PathBuf, Failure> {
    let not_found = || Failure::Error(format!("custom export template not found: {value}"));
    let root = project_root.canonicalize().map_err(|_| not_found())?;
    let resolved = candidate.canonicalize().map_err(|_| not_found())?;
    if !resolved.starts_with(&root) {
        return Err(Failure::Error(format!(
            "custom export template must be inside the project: {value}"
        )));
    }
    if !resolved.is_file() {
        return Err(not_found());
    }
    Ok(resolved)
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod tests {
    use super::*;

    #[test]
    fn preset_parser_handles_quoted_semicolons_comments_and_escapes() {
        let contents = r#"
; leading comment
[preset.0] ; release preset
name="Linux; Desktop" ; release preset
platform="Linux" ; native

[preset.0.options] ; native options
binary_format/architecture="x86_64" ; native
custom_template/release="/tmp/Linux \"Desktop\"; template" ; escaped quotes and semicolon
"#;
        let preset = find_preset(contents, "Linux; Desktop").unwrap();
        assert_eq!(preset.platform.as_deref(), Some("Linux"));
        assert_eq!(preset.architecture.as_deref(), Some("x86_64"));
        assert_eq!(
            preset.custom_release.as_deref(),
            Some(r#"/tmp/Linux "Desktop"; template"#)
        );
        assert!(find_preset(contents, "Linux").is_none());
    }

    #[test]
    fn preset_parser_handles_unquoted_values_and_escaped_backslashes() {
        let contents = r#"[preset.0]
name="Linux\\Desktop"
platform=Linux
[preset.0.options]
binary_format/architecture=arm64
custom_template/release="C:\\templates\\linux.x86_64"
"#;
        let preset = find_preset(contents, r"Linux\Desktop").unwrap();
        assert_eq!(preset.platform.as_deref(), Some("Linux"));
        assert_eq!(preset.architecture.as_deref(), Some("arm64"));
        assert_eq!(
            preset.custom_release.as_deref(),
            Some(r"C:\templates\linux.x86_64")
        );
    }

    #[test]
    fn custom_template_paths_stay_inside_copy_unless_explicit_absolute() {
        let temp = tempfile::tempdir().unwrap();
        let copy = temp.path().join("copy");
        let outside = temp.path().join("outside");
        fs::create_dir_all(copy.join("templates")).unwrap();
        fs::write(copy.join("templates/inside.bin"), b"inside").unwrap();
        fs::write(&outside, b"outside").unwrap();
        let inside = copy.join("templates/inside.bin").canonicalize().unwrap();
        assert_eq!(
            resolve_custom_template(&copy, "templates/inside.bin").unwrap(),
            inside
        );
        assert_eq!(
            resolve_custom_template(&copy, "res://templates/inside.bin").unwrap(),
            inside
        );
        let res_absolute = format!("res://{}", outside.display());
        for value in ["../outside", "res://../outside", res_absolute.as_str()] {
            let error = resolve_custom_template(&copy, value).unwrap_err();
            assert!(
                matches!(&error, Failure::Error(message) if message.contains("inside the project")),
                "{value}: {error:?}"
            );
        }
        assert!(resolve_custom_template(&copy, "res:///no/such/template").is_err());
        assert_eq!(
            resolve_custom_template(&copy, outside.to_str().unwrap()).unwrap(),
            outside
        );
    }
}
