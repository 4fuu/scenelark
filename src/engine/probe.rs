use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::process::Command;

use crate::supervisor::{self, Failure};

const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_OUTPUT: usize = 64 * 1024;

pub(super) struct VersionCheck {
    pub version: Option<String>,
    pub compatible: bool,
    pub reason: Option<String>,
}

impl VersionCheck {
    fn compatible(version: String) -> Self {
        Self {
            version: Some(version),
            compatible: true,
            reason: None,
        }
    }

    fn incompatible(version: Option<String>, reason: String) -> Self {
        Self {
            version,
            compatible: false,
            reason: Some(reason),
        }
    }

    fn failed(reason: String) -> Self {
        Self {
            version: None,
            compatible: false,
            reason: Some(reason),
        }
    }
}

pub(super) async fn version(
    editor: &Path,
    project: Option<&Path>,
) -> Result<VersionCheck, Failure> {
    let temp = match probe_tempdir(project) {
        Ok(temp) => temp,
        Err(error) => {
            return Ok(VersionCheck::failed(format!(
                "cannot create version probe directory: {error}"
            )))
        }
    };
    let dirs = match prepare_dirs(temp.path()) {
        Ok(dirs) => dirs,
        Err(error) => return Ok(VersionCheck::failed(error)),
    };

    let mut cmd = Command::new(editor);
    cmd.arg("--version")
        .current_dir(temp.path())
        .env("TMPDIR", &dirs.tmp)
        .env("TMP", &dirs.tmp)
        .env("TEMP", &dirs.tmp)
        .env("HOME", &dirs.home)
        .env("USERPROFILE", &dirs.home)
        .env("XDG_CONFIG_HOME", &dirs.config)
        .env("XDG_CACHE_HOME", &dirs.cache)
        .env("XDG_DATA_HOME", &dirs.data);
    #[cfg(windows)]
    cmd.env("APPDATA", &dirs.config)
        .env("LOCALAPPDATA", &dirs.cache);
    super::clear_sclk_env(&mut cmd);

    match supervisor::capture_stdout(cmd, PROBE_TIMEOUT, MAX_OUTPUT).await {
        Ok(stdout) => Ok(interpret(&stdout)),
        Err(Failure::Interrupted(signal)) => Err(Failure::Interrupted(signal)),
        Err(Failure::Error(message)) => Ok(VersionCheck::failed(format!(
            "Godot version probe failed: {message}"
        ))),
    }
}

fn probe_tempdir(project: Option<&Path>) -> Result<tempfile::TempDir, String> {
    match project {
        Some(root) => crate::project::Project::scratch_for(root, "sclk-engine-probe-"),
        None => tempfile::Builder::new()
            .prefix("sclk-engine-probe-")
            .tempdir()
            .map_err(|error| error.to_string()),
    }
}

struct Dirs {
    tmp: PathBuf,
    home: PathBuf,
    config: PathBuf,
    cache: PathBuf,
    data: PathBuf,
}

fn prepare_dirs(root: &Path) -> Result<Dirs, String> {
    let dirs = Dirs {
        tmp: root.join("tmp"),
        home: root.join("home"),
        config: root.join("config"),
        cache: root.join("cache"),
        data: root.join("data"),
    };
    for dir in [&dirs.tmp, &dirs.home, &dirs.config, &dirs.cache, &dirs.data] {
        fs::create_dir_all(dir).map_err(|error| {
            format!(
                "cannot prepare version probe directory {}: {error}",
                dir.display()
            )
        })?;
    }
    Ok(dirs)
}

fn interpret(bytes: &[u8]) -> VersionCheck {
    let text = String::from_utf8_lossy(bytes);
    let Some(line) = text.lines().map(str::trim).find(|line| !line.is_empty()) else {
        return VersionCheck::failed("Godot version probe produced no output".into());
    };
    let Some(token) = version_token(line) else {
        return VersionCheck::failed(format!(
            "Godot version probe output is not a version string: {}",
            preview(line)
        ));
    };
    if compatible_version(&token) {
        VersionCheck::compatible(token)
    } else {
        VersionCheck::incompatible(
            Some(token),
            format!("Godot 4.8 stable is required, found {}", preview(line)),
        )
    }
}

fn version_token(line: &str) -> Option<String> {
    line.split_whitespace().find_map(|raw| {
        let token = raw
            .strip_prefix('v')
            .or_else(|| raw.strip_prefix('V'))
            .unwrap_or(raw);
        looks_like_version(token).then(|| token.to_string())
    })
}

fn looks_like_version(token: &str) -> bool {
    let mut parts = token.split('.');
    let Some(major) = parts.next() else {
        return false;
    };
    let Some(minor) = parts.next() else {
        return false;
    };
    parts.next().is_some()
        && !major.is_empty()
        && major.chars().all(|ch| ch.is_ascii_digit())
        && !minor.is_empty()
        && minor.chars().all(|ch| ch.is_ascii_digit())
}

fn compatible_version(token: &str) -> bool {
    token == "4.8.stable" || token.starts_with("4.8.stable.")
}

fn preview(line: &str) -> String {
    let mut text: String = line
        .chars()
        .take(160)
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    if line.chars().count() > 160 {
        text.push_str("...");
    }
    text
}
