use super::{
    download, finish, resolve_write_path, run_command, verify_sha256, Failure, InterruptGuard,
};
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

const URL: &str = "https://github.com/godotengine/godot/releases/download/4.8-stable/Godot_v4.8-stable_export_templates.tpz";
const PACK_SHA: &str = "b8469c093e25fab3b78c8e3e12474cd962550116ba363eac7bb83adc9c730c78";
const WEB: &str = "web_nothreads_release.zip";
// Raw DEFLATE payload of templates/web_nothreads_release.zip in the pinned TPZ.
const WEB_RANGE: &str = "1123487587-1133176437";
const WEB_RANGE_SHA: &str = "e6cd2139e0957639c4c173b858ec4a02b11da182778628b41f45df3814969e04";

fn directory() -> Result<PathBuf, String> {
    let absolute = |key: &str| {
        env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    #[cfg(windows)]
    let data = absolute("APPDATA").map(|p| p.join("Godot"));
    #[cfg(target_os = "macos")]
    let data = absolute("HOME").map(|p| p.join("Library/Application Support/Godot"));
    #[cfg(not(any(windows, target_os = "macos")))]
    let data = absolute("XDG_DATA_HOME")
        .or_else(|| absolute("HOME").map(|p| p.join(".local/share")))
        .map(|p| p.join("godot"));
    let root = data.ok_or("cannot locate the Godot user data directory")?;
    resolve_write_path(&root.join("export_templates/4.8.stable"))
}

pub fn install(all: bool, offline: bool) -> Result<PathBuf, Failure> {
    let guard = InterruptGuard::listen()?;
    let dir = directory()?;
    finish(install_in(&dir, all, offline, &guard), &guard)?;
    Ok(dir)
}

fn installed(path: &Path, hash: &str) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("cannot inspect {}: {e}", path.display())),
        Ok(m) if !m.is_file() => {
            return Err(format!("expected a regular file at {}", path.display()))
        }
        Ok(_) => {}
    }
    verify_sha256(path, hash)
        .map_err(|e| format!("refusing to replace {}: {e}", path.display()))?;
    Ok(true)
}

fn install_in(dir: &Path, all: bool, offline: bool, guard: &InterruptGuard) -> Result<(), String> {
    let mut missing = Vec::new();
    for line in include_str!("templates.sha256").lines() {
        let (hash, name) = line.split_once("  ").expect("embedded SHA-256 manifest");
        guard.check()?;
        if (all || name == WEB) && !installed(&dir.join(name), hash)? {
            missing.push((name, hash));
        }
    }
    if missing.is_empty() {
        return Ok(());
    }
    if offline {
        return Err(format!(
            "missing {} in {}; offline mode forbids downloading",
            missing[0].0,
            dir.display()
        ));
    }
    fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let stage = tempfile::tempdir_in(dir).map_err(|e| format!("cannot stage templates: {e}"))?;
    let files = stage.path().join("templates");
    if all {
        fetch_pack(stage.path(), guard)?;
    } else {
        fetch_web(stage.path(), guard)?;
    }
    for (name, hash) in &missing {
        guard.check()?;
        verify_sha256(&files.join(name), hash)?;
    }
    for (name, hash) in missing {
        guard.check()?;
        let target = dir.join(name);
        if let Err(e) = fs::hard_link(files.join(name), &target) {
            if e.kind() != io::ErrorKind::AlreadyExists || !installed(&target, hash)? {
                return Err(format!("cannot install {}: {e}", target.display()));
            }
        }
    }
    Ok(())
}

fn fetch_web(stage: &Path, guard: &InterruptGuard) -> Result<(), String> {
    let payload = stage.join("web.deflate");
    let mut curl = Command::new("curl");
    curl.args([
        "-q",
        "-fsSL",
        "--range",
        WEB_RANGE,
        "--max-filesize",
        "9688851",
        "--max-time",
        "300",
        "-o",
    ])
    .arg(&payload)
    .arg(URL);
    if !run_command(curl, "curl", guard)?.success() {
        return Err("Web template download failed; HTTP range support required. Use --all for the 1.35 GB pack".into());
    }
    verify_sha256(&payload, WEB_RANGE_SHA)?;
    let bytes = fs::read(payload).map_err(|e| e.to_string())?;
    let zip = miniz_oxide::inflate::decompress_to_vec_with_limit(&bytes, 9_705_503)
        .map_err(|_| "cannot inflate the Web export template")?;
    let files = stage.join("templates");
    fs::create_dir(&files)
        .and_then(|_| fs::write(files.join(WEB), zip))
        .map_err(|e| e.to_string())
}

fn fetch_pack(stage: &Path, guard: &InterruptGuard) -> Result<(), String> {
    eprintln!("Downloading the Godot 4.8 standard export templates (1.35 GB)");
    let archive = stage.join("templates.zip");
    download(URL, &archive, "900", guard)?;
    verify_sha256(&archive, PACK_SHA)?;
    #[cfg(windows)]
    let (tool, flags) = ("tar", "-xf");
    #[cfg(unix)]
    let (tool, flags) = ("unzip", "-q");
    let mut cmd = Command::new(tool);
    cmd.current_dir(stage).arg(flags).arg(&archive);
    if !run_command(cmd, tool, guard)?.success() {
        return Err(format!("{tool} failed to extract the Godot templates"));
    }
    Ok(())
}
