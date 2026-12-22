use sha2::{Digest, Sha256};
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tempfile::{Builder, NamedTempFile};

use crate::supervisor::Failure;

const VERSION: &str = "4.8-stable";
const LINUX_BINARY_NAME: &str = "Godot_v4.8-stable_linux.x86_64";
const LINUX_DOWNLOAD_URL: &str =
    "https://github.com/godotengine/godot/releases/download/4.8-stable/Godot_v4.8-stable_linux.x86_64.zip";
const LINUX_ARCHIVE_SHA256: &str =
    "df6cc1aa1dab73ae61bfe9607a4cbcd8e9d8312f1c2792bc7234c2c3bb3b8893";
const LINUX_BINARY_SHA256: &str =
    "282e94c68452b889e85f8ce42bc08ddc3bab8fce0633c567ddd4856c02e1942a";

const MACOS_APP_NAME: &str = "Godot.app";
#[cfg(target_os = "macos")]
const MACOS_DOWNLOAD_URL: &str =
    "https://github.com/godotengine/godot/releases/download/4.8-stable/Godot_v4.8-stable_macos.arm64.zip";
#[cfg(target_os = "macos")]
const MACOS_ARCHIVE_SHA256: &str =
    "dfeed8673bc0795672fd895cec7ec0b0a7fe11185b1bff75cfe9883af6f1868a";
#[cfg(any(target_os = "macos", all(test, unix)))]
const MACOS_BINARY_SHA256: &str =
    "c10b61184966c27232258c8d9a803a73d1baa311c246a1b31c540393f822c64b";
#[cfg(any(target_os = "macos", all(test, unix)))]
const MACOS_TREE_SHA256: &str = "55e60d5c77ca469d04b7557bdebf2bac04a2d7ee8203c14912e4acd464fefdf4";

const WINDOWS_BINARY_NAME: &str = "Godot_v4.8-stable_win64.exe";
const WINDOWS_DOWNLOAD_URL: &str =
    "https://github.com/godotengine/godot/releases/download/4.8-stable/Godot_v4.8-stable_win64.exe.zip";
const WINDOWS_ARCHIVE_SHA256: &str =
    "a7e86c1dcbf8a1846f5f26c3d35a2bdd222459b5fc74c52f13f4422941e38001";
const WINDOWS_BINARY_SHA256: &str =
    "8c7728414c31641c0ce9411dc0e00f2f06915890d7fbf94e63b6592379ee491c";

#[cfg(target_os = "linux")]
const TEMPLATE_NAME: &str = "linux_release.x86_64";
#[cfg(target_os = "linux")]
const TEMPLATE_RELATIVE: &str = "godot/export_templates/4.8.stable/linux_release.x86_64";
#[cfg(target_os = "linux")]
const TEMPLATE_MEMBER: &str = "templates/linux_release.x86_64";
#[cfg(target_os = "linux")]
const TEMPLATE_DOWNLOAD_URL: &str =
    "https://github.com/godotengine/godot/releases/download/4.8-stable/Godot_v4.8-stable_export_templates.tpz";
#[cfg(target_os = "linux")]
const TEMPLATE_ARCHIVE_SHA256: &str =
    "b8469c093e25fab3b78c8e3e12474cd962550116ba363eac7bb83adc9c730c78";
#[cfg(target_os = "linux")]
const TEMPLATE_SHA256: &str = "b82e14a8372e07ac58abf333459175bbe2c156e2c66258390dcc7adb4900a535";
#[cfg(target_os = "linux")]
const TEMPLATE_SIZE_NOTE: &str = "1.35 GB";

const DOWNLOAD_TIMEOUT_SECONDS: &str = "300";
#[cfg(target_os = "linux")]
const TEMPLATE_DOWNLOAD_TIMEOUT_SECONDS: &str = "900";
const INTERRUPTED_MESSAGE: &str = "interrupted";

struct InterruptGuard {
    flag: Arc<AtomicUsize>,
    ids: Vec<signal_hook::SigId>,
}

impl InterruptGuard {
    fn listen() -> Result<Self, String> {
        let flag = Arc::new(AtomicUsize::new(0));
        let mut ids = Vec::new();
        for signal in [libc::SIGINT, libc::SIGTERM] {
            match signal_hook::flag::register_usize(signal, Arc::clone(&flag), signal as usize) {
                Ok(id) => ids.push(id),
                Err(error) => {
                    for id in ids.drain(..) {
                        let _ = signal_hook::low_level::unregister(id);
                    }
                    return Err(format!("failed to install signal handler: {error}"));
                }
            }
        }
        Ok(Self { flag, ids })
    }

    fn signal(&self) -> Option<i32> {
        match self.flag.load(Ordering::Relaxed) {
            0 => None,
            signal => Some(signal as i32),
        }
    }

    fn check(&self) -> Result<(), String> {
        if self.signal().is_some() {
            Err(INTERRUPTED_MESSAGE.into())
        } else {
            Ok(())
        }
    }
}

impl Drop for InterruptGuard {
    fn drop(&mut self) {
        for id in self.ids.drain(..) {
            let _ = signal_hook::low_level::unregister(id);
        }
    }
}

fn finish<T>(result: Result<T, String>, guard: &InterruptGuard) -> Result<T, Failure> {
    if let Some(signal) = guard.signal() {
        return Err(Failure::Interrupted(signal));
    }
    result.map_err(Failure::Error)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Platform {
    LinuxX64,
    MacOsArm64,
    WindowsX64,
}

#[derive(Clone, Copy)]
struct FileArtifact {
    url: &'static str,
    archive_sha256: &'static str,
    member: &'static str,
    content_sha256: &'static str,
    timeout_seconds: &'static str,
}

impl Platform {
    fn from_os_arch(os: &str, arch: &str) -> Option<Self> {
        match (os, arch) {
            ("linux", "x86_64") => Some(Self::LinuxX64),
            ("macos", "aarch64") => Some(Self::MacOsArm64),
            ("windows", "x86_64") => Some(Self::WindowsX64),
            _ => None,
        }
    }

    fn current() -> Result<Self, String> {
        Self::from_os_arch(env::consts::OS, env::consts::ARCH).ok_or_else(|| {
            format!(
                "managed Godot 4.8 install supports only Linux x86-64, macOS arm64 and Windows x86-64, not {}-{}",
                env::consts::OS,
                env::consts::ARCH
            )
        })
    }

    fn file_artifact(self) -> Option<FileArtifact> {
        match self {
            Self::LinuxX64 => Some(FileArtifact {
                url: LINUX_DOWNLOAD_URL,
                archive_sha256: LINUX_ARCHIVE_SHA256,
                member: LINUX_BINARY_NAME,
                content_sha256: LINUX_BINARY_SHA256,
                timeout_seconds: DOWNLOAD_TIMEOUT_SECONDS,
            }),
            Self::WindowsX64 => Some(FileArtifact {
                url: WINDOWS_DOWNLOAD_URL,
                archive_sha256: WINDOWS_ARCHIVE_SHA256,
                member: WINDOWS_BINARY_NAME,
                content_sha256: WINDOWS_BINARY_SHA256,
                timeout_seconds: DOWNLOAD_TIMEOUT_SECONDS,
            }),
            Self::MacOsArm64 => None,
        }
    }
}

enum InstallState {
    Missing,
    Valid,
    Invalid(String),
}

/// Installs the pinned Godot 4.8 editor for this platform into the user cache and returns its executable path.
pub fn install(offline: bool, project: Option<&Path>) -> Result<PathBuf, Failure> {
    let guard = InterruptGuard::listen()?;
    let result = {
        let platform = Platform::current()?;
        let cache = cache_root()?;
        install_in(platform, &cache, offline, project, &guard)
    };
    finish(result, &guard)
}

fn install_in(
    platform: Platform,
    cache_root: &Path,
    offline: bool,
    project: Option<&Path>,
    guard: &InterruptGuard,
) -> Result<PathBuf, String> {
    guard.check()?;
    match platform {
        #[cfg(target_os = "macos")]
        Platform::MacOsArm64 => {
            let app = app_dir_in(cache_root);
            let executable = managed_path_in(cache_root, platform);
            match inspect_app(&app, MACOS_BINARY_SHA256, MACOS_TREE_SHA256)? {
                InstallState::Valid => Ok(executable),
                InstallState::Invalid(reason) => Err(format!(
                    "managed Godot app at {} is invalid ({reason}); move the entire {} aside before reinstalling",
                    app.display(),
                    MACOS_APP_NAME
                )),
                InstallState::Missing => {
                    if offline {
                        return Err(format!(
                            "managed Godot is not installed at {} and offline mode forbids downloading",
                            app.display()
                        ));
                    }
                    let resolved_app = ensure_write_location(&app, project)?;
                    download_and_publish_app(&resolved_app, guard)?;
                    Ok(executable)
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        Platform::MacOsArm64 => {
            Err("managed Godot 4.8 macOS arm64 install is only available on macOS".into())
        }
        _ => {
            let path = managed_path_in(cache_root, platform);
            let artifact = platform
                .file_artifact()
                .expect("file platform has an editor artifact");
            install_file_artifact(
                &artifact,
                &path,
                offline,
                project,
                "managed Godot",
                None,
                guard,
            )
        }
    }
}

/// Returns the managed editor path when present and valid, `None` when absent or unavailable, and an error when corrupt.
pub fn managed() -> Result<Option<PathBuf>, String> {
    let Some(platform) = Platform::from_os_arch(env::consts::OS, env::consts::ARCH) else {
        return Ok(None);
    };
    managed_for(platform, cache_root().ok())
}

fn managed_for(platform: Platform, cache_root: Option<PathBuf>) -> Result<Option<PathBuf>, String> {
    let Some(cache_root) = cache_root else {
        return Ok(None);
    };
    let path = managed_path_in(&cache_root, platform);
    let state = match platform {
        #[cfg(target_os = "macos")]
        Platform::MacOsArm64 => inspect_app(
            &app_dir_in(&cache_root),
            MACOS_BINARY_SHA256,
            MACOS_TREE_SHA256,
        )?,
        #[cfg(not(target_os = "macos"))]
        Platform::MacOsArm64 => return Ok(None),
        _ => inspect(
            &path,
            platform
                .file_artifact()
                .expect("file platform has an editor artifact")
                .content_sha256,
        )?,
    };
    match state {
        InstallState::Missing => Ok(None),
        InstallState::Valid => Ok(Some(path)),
        InstallState::Invalid(reason) => {
            #[cfg(target_os = "macos")]
            if platform == Platform::MacOsArm64 {
                return Err(format!(
                    "managed Godot app at {} is invalid: {reason}; move the entire Godot.app aside before reinstalling",
                    app_dir_in(&cache_root).display()
                ));
            }
            Err(format!(
                "managed Godot at {} is invalid: {reason}",
                path.display()
            ))
        }
    }
}

/// Returns the managed editor path for diagnostics without creating files or checking whether it exists.
pub fn managed_path() -> Result<PathBuf, String> {
    let platform = Platform::current()?;
    let cache = cache_root()?;
    Ok(managed_path_in(&cache, platform))
}

/// Returns the Linux x86-64 release export template, preferring an existing standard user template.
#[cfg(target_os = "linux")]
pub fn template(offline: bool, project: &Path) -> Result<PathBuf, Failure> {
    let guard = InterruptGuard::listen()?;
    let result = {
        let standard = standard_template_path();
        template_in(standard.as_deref(), offline, project, &guard, cache_root)
    };
    finish(result, &guard)
}

#[cfg(target_os = "linux")]
fn template_in(
    standard: Option<&Path>,
    offline: bool,
    project: &Path,
    guard: &InterruptGuard,
    cache_root: impl FnOnce() -> Result<PathBuf, String>,
) -> Result<PathBuf, String> {
    if let Some(path) = standard.filter(|path| path.is_file()) {
        return Ok(path.to_path_buf());
    }
    let cache_root = cache_root()?;
    let destination = template_path_in(&cache_root);
    let note = format!(
        "Downloading Godot 4.8 Linux x86-64 export templates ({TEMPLATE_SIZE_NOTE}) to {}",
        destination.display()
    );
    let artifact = FileArtifact {
        url: TEMPLATE_DOWNLOAD_URL,
        archive_sha256: TEMPLATE_ARCHIVE_SHA256,
        member: TEMPLATE_MEMBER,
        content_sha256: TEMPLATE_SHA256,
        timeout_seconds: TEMPLATE_DOWNLOAD_TIMEOUT_SECONDS,
    };
    install_file_artifact(
        &artifact,
        &destination,
        offline,
        Some(project),
        "Linux export template",
        Some(&note),
        guard,
    )
}

fn install_file_artifact(
    artifact: &FileArtifact,
    destination: &Path,
    offline: bool,
    project: Option<&Path>,
    label: &str,
    download_note: Option<&str>,
    guard: &InterruptGuard,
) -> Result<PathBuf, String> {
    guard.check()?;
    match inspect(destination, artifact.content_sha256)? {
        InstallState::Valid => return Ok(destination.to_path_buf()),
        InstallState::Invalid(reason) => {
            return Err(format!(
                "{label} at {} is invalid ({reason}); remove it before reinstalling",
                destination.display()
            ))
        }
        InstallState::Missing => {}
    }
    if offline {
        return Err(format!(
            "{label} is not installed at {} and offline mode forbids downloading",
            destination.display()
        ));
    }
    guard.check()?;
    let resolved_destination = ensure_write_location(destination, project)?;
    let parent = resolved_destination
        .parent()
        .ok_or_else(|| format!("invalid install path {}", destination.display()))?;
    guard.check()?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    let staging = Builder::new()
        .prefix(".scenelark-")
        .tempdir_in(parent)
        .map_err(|error| {
            format!(
                "cannot create staging directory in {}: {error}",
                parent.display()
            )
        })?;

    let archive = staging.path().join("godot.zip");
    if let Some(note) = download_note {
        eprintln!("{note}");
    }
    download(artifact.url, &archive, artifact.timeout_seconds, guard)?;
    guard.check()?;
    verify_sha256(&archive, artifact.archive_sha256)
        .map_err(|error| format!("downloaded archive failed verification: {error}"))?;
    guard.check()?;

    let binary = Builder::new()
        .prefix(".godot-")
        .tempfile_in(staging.path())
        .map_err(|error| format!("cannot create temporary binary: {error}"))?;
    extract_member(&archive, artifact.member, binary.path(), guard)?;
    guard.check()?;
    verify_sha256(binary.path(), artifact.content_sha256)
        .map_err(|error| format!("extracted {} failed verification: {error}", artifact.member))?;
    #[cfg(unix)]
    binary
        .as_file()
        .set_permissions(fs::Permissions::from_mode(0o755))
        .map_err(|error| format!("cannot set executable permissions: {error}"))?;
    binary
        .as_file()
        .sync_all()
        .map_err(|error| format!("cannot sync temporary binary: {error}"))?;
    guard.check()?;
    publish_file(binary, &resolved_destination, artifact.content_sha256)?;
    Ok(destination.to_path_buf())
}

#[cfg(target_os = "macos")]
fn download_and_publish_app(app: &Path, guard: &InterruptGuard) -> Result<(), String> {
    guard.check()?;
    let parent = app
        .parent()
        .ok_or_else(|| format!("invalid install path {}", app.display()))?;
    guard.check()?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    let staging = Builder::new()
        .prefix(".scenelark-")
        .tempdir_in(parent)
        .map_err(|error| {
            format!(
                "cannot create staging directory in {}: {error}",
                parent.display()
            )
        })?;

    let archive = staging.path().join("godot.zip");
    download(
        MACOS_DOWNLOAD_URL,
        &archive,
        DOWNLOAD_TIMEOUT_SECONDS,
        guard,
    )?;
    guard.check()?;
    verify_sha256(&archive, MACOS_ARCHIVE_SHA256)
        .map_err(|error| format!("downloaded archive failed verification: {error}"))?;
    validate_app_archive(&archive, guard)?;
    guard.check()?;

    let extract = staging.path().join("extract");
    fs::create_dir(&extract)
        .map_err(|error| format!("cannot create {}: {error}", extract.display()))?;
    extract_app_archive(&archive, &extract, guard)?;
    guard.check()?;
    let staged_app = extract.join(MACOS_APP_NAME);
    let staged_executable = staged_app.join("Contents/MacOS/Godot");
    if !staged_executable.is_file() {
        return Err(format!(
            "archive did not contain {}",
            staged_executable.display()
        ));
    }
    #[cfg(unix)]
    fs::set_permissions(&staged_executable, fs::Permissions::from_mode(0o755))
        .map_err(|error| format!("cannot set executable permissions: {error}"))?;
    File::open(&staged_executable)
        .and_then(|file| file.sync_all())
        .map_err(|error| format!("cannot sync extracted Godot app: {error}"))?;
    match inspect_app(&staged_app, MACOS_BINARY_SHA256, MACOS_TREE_SHA256)? {
        InstallState::Valid => {}
        InstallState::Invalid(reason) => {
            return Err(format!("extracted Godot app failed verification: {reason}"))
        }
        InstallState::Missing => {
            return Err("extracted Godot app is missing".into());
        }
    }
    guard.check()?;
    publish_app_dir(&staged_app, app)
}

#[cfg(any(target_os = "macos", all(test, unix)))]
fn publish_app_dir(staged_app: &Path, destination: &Path) -> Result<(), String> {
    match rename_noreplace(staged_app, destination) {
        Ok(()) => Ok(()),
        Err(error) if is_already_exists(&error) => {
            match inspect_app(destination, MACOS_BINARY_SHA256, MACOS_TREE_SHA256)? {
                InstallState::Valid => Ok(()),
                InstallState::Invalid(reason) => Err(format!(
                    "cannot install to {}: path exists and is invalid ({reason})",
                    destination.display()
                )),
                InstallState::Missing => Err(format!(
                    "cannot install to {}: path disappeared during publish",
                    destination.display()
                )),
            }
        }
        Err(error) => Err(format!("cannot publish {}: {error}", destination.display())),
    }
}

#[cfg(any(target_os = "macos", all(test, unix)))]
fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::fs::{renameat_with, RenameFlags, CWD};
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        Ok(()) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn is_already_exists(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::AlreadyExists
        || matches!(error.raw_os_error(), Some(17) | Some(80) | Some(183))
}

fn cache_root() -> Result<PathBuf, String> {
    cache_root_from_platform(
        env::var_os("XDG_CACHE_HOME").as_deref(),
        env::var_os("LOCALAPPDATA").as_deref(),
        env::var_os("HOME").as_deref(),
        cfg!(windows),
    )
}

fn cache_root_from_platform(
    xdg_cache_home: Option<&OsStr>,
    local_app_data: Option<&OsStr>,
    home: Option<&OsStr>,
    windows: bool,
) -> Result<PathBuf, String> {
    if let Some(value) = xdg_cache_home {
        let path = Path::new(value);
        if !value.is_empty() && path.is_absolute() {
            return Ok(path.to_path_buf());
        }
    }
    if windows {
        if let Some(value) = local_app_data {
            let path = Path::new(value);
            if !value.is_empty() && path.is_absolute() {
                return Ok(path.to_path_buf());
            }
        }
    }
    let Some(home) = home else {
        return Err(if windows {
            "cannot locate user cache: set absolute XDG_CACHE_HOME, LOCALAPPDATA or HOME"
        } else {
            "cannot locate user cache: set absolute XDG_CACHE_HOME or HOME"
        }
        .into());
    };
    let path = Path::new(home);
    if home.is_empty() || !path.is_absolute() {
        return Err(if windows {
            "cannot locate user cache: HOME must be an absolute path (or set LOCALAPPDATA)"
        } else {
            "cannot locate user cache: HOME must be an absolute path"
        }
        .into());
    }
    Ok(path.join(".cache"))
}

fn version_dir_in(cache_root: &Path) -> PathBuf {
    cache_root.join("scenelark").join(VERSION)
}

fn managed_path_in(cache_root: &Path, platform: Platform) -> PathBuf {
    let dir = version_dir_in(cache_root);
    match platform {
        Platform::LinuxX64 => dir.join(LINUX_BINARY_NAME),
        Platform::MacOsArm64 => dir
            .join(MACOS_APP_NAME)
            .join("Contents")
            .join("MacOS")
            .join("Godot"),
        Platform::WindowsX64 => dir.join(WINDOWS_BINARY_NAME),
    }
}

#[cfg(any(target_os = "macos", all(test, unix)))]
fn app_dir_in(cache_root: &Path) -> PathBuf {
    version_dir_in(cache_root).join(MACOS_APP_NAME)
}

#[cfg(target_os = "linux")]
fn template_path_in(cache_root: &Path) -> PathBuf {
    version_dir_in(cache_root).join(TEMPLATE_NAME)
}

#[cfg(target_os = "linux")]
fn standard_template_path() -> Option<PathBuf> {
    standard_template_path_from(
        env::var_os("XDG_DATA_HOME").as_deref(),
        env::var_os("HOME").as_deref(),
    )
}

#[cfg(target_os = "linux")]
fn standard_template_path_from(
    xdg_data_home: Option<&OsStr>,
    home: Option<&OsStr>,
) -> Option<PathBuf> {
    let user_data = match xdg_data_home
        .map(Path::new)
        .filter(|path| path.is_absolute())
    {
        Some(path) => path.to_path_buf(),
        None => Path::new(home?).join(".local/share"),
    };
    Some(user_data.join(TEMPLATE_RELATIVE))
}

#[cfg(windows)]
fn canonicalize_path(path: &Path) -> io::Result<PathBuf> {
    let path = dunce::canonicalize(path)?;
    if path.as_os_str().as_encoded_bytes().starts_with(br"\\?\") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "managed Godot cache path must be a non-verbatim Windows path",
        ));
    }
    Ok(path)
}

#[cfg(not(windows))]
fn canonicalize_path(path: &Path) -> io::Result<PathBuf> {
    fs::canonicalize(path)
}

fn ensure_write_location(target: &Path, project: Option<&Path>) -> Result<PathBuf, String> {
    let resolved = resolve_write_path(target)?;
    if let Some(project) = project {
        let project = canonicalize_path(project).unwrap_or_else(|_| project.to_path_buf());
        if resolved.starts_with(&project) {
            return Err(format!(
                "refusing to write {} because it is inside project {}",
                resolved.display(),
                project.display()
            ));
        }
    }
    Ok(resolved)
}

fn resolve_write_path(path: &Path) -> Result<PathBuf, String> {
    let mut current = PathBuf::new();
    let mut suffix: Vec<OsString> = Vec::new();
    let mut missing = false;
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => {
                if missing {
                    return Err(format!(
                        "cannot safely resolve {}: missing path contains an absolute component",
                        path.display()
                    ));
                }
                current.push(component.as_os_str());
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if missing {
                    return Err(format!(
                        "cannot safely resolve {}: missing path contains '..'",
                        path.display()
                    ));
                }
                current.pop();
            }
            Component::Normal(part) => {
                if missing {
                    suffix.push(part.to_os_string());
                    continue;
                }
                let candidate = current.join(part);
                match fs::symlink_metadata(&candidate) {
                    Ok(_) => {
                        current = canonicalize_path(&candidate).map_err(|error| {
                            format!("cannot resolve {}: {error}", candidate.display())
                        })?;
                    }
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        missing = true;
                        suffix.push(part.to_os_string());
                    }
                    Err(error) => {
                        return Err(format!(
                            "cannot inspect {} while resolving {}: {error}",
                            candidate.display(),
                            path.display()
                        ))
                    }
                }
            }
        }
    }
    let base = if current.as_os_str().is_empty() {
        Path::new(".")
    } else {
        current.as_path()
    };
    let mut resolved = canonicalize_path(base)
        .map_err(|error| format!("cannot resolve {}: {error}", base.display()))?;
    for part in suffix {
        resolved.push(part);
    }
    Ok(resolved)
}

fn inspect(path: &Path, expected_sha256: &str) -> Result<InstallState, String> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(InstallState::Missing),
        Err(error) => return Err(format!("cannot inspect {}: {error}", path.display())),
    };
    if !metadata.file_type().is_file() {
        return Ok(InstallState::Invalid("not a regular file".into()));
    }
    #[cfg(unix)]
    if metadata.permissions().mode() & 0o100 == 0 {
        return Ok(InstallState::Invalid("not executable".into()));
    }
    let actual = sha256_file(path)?;
    if actual != expected_sha256 {
        return Ok(InstallState::Invalid(format!(
            "sha256 mismatch: expected {expected_sha256}, got {actual}"
        )));
    }
    Ok(InstallState::Valid)
}

#[cfg(any(target_os = "macos", all(test, unix)))]
fn inspect_app(
    app_dir: &Path,
    expected_binary_sha256: &str,
    expected_tree_sha256: &str,
) -> Result<InstallState, String> {
    let metadata = match fs::symlink_metadata(app_dir) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(InstallState::Missing),
        Err(error) => return Err(format!("cannot inspect {}: {error}", app_dir.display())),
    };
    if !metadata.file_type().is_dir() {
        return Ok(InstallState::Invalid("not a directory".into()));
    }
    let executable = app_dir.join("Contents").join("MacOS").join("Godot");
    match inspect(&executable, expected_binary_sha256)? {
        InstallState::Valid => {}
        InstallState::Missing => return Ok(InstallState::Invalid("missing app executable".into())),
        InstallState::Invalid(reason) => {
            return Ok(InstallState::Invalid(format!(
                "app executable is invalid: {reason}"
            )))
        }
    }
    let actual = match app_tree_digest(app_dir) {
        Ok(digest) => digest,
        Err(reason) => return Ok(InstallState::Invalid(reason)),
    };
    if actual != expected_tree_sha256 {
        return Ok(InstallState::Invalid(format!(
            "app content sha256 mismatch: expected {expected_tree_sha256}, got {actual}"
        )));
    }
    Ok(InstallState::Valid)
}

#[cfg(any(target_os = "macos", all(test, unix)))]
fn app_tree_digest(root: &Path) -> Result<String, String> {
    let mut entries = Vec::new();
    collect_tree_entries(root, root, &mut entries)?;
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    let mut hasher = Sha256::new();
    for (relative, kind) in entries {
        match kind {
            TreeEntry::Directory => {
                hasher.update(b"D\0");
                hasher.update(relative.as_bytes());
                hasher.update(b"\0");
            }
            TreeEntry::File(path) => {
                hasher.update(b"F\0");
                hasher.update(relative.as_bytes());
                hasher.update(b"\0");
                hasher.update(sha256_file_digest(&path)?);
            }
        }
    }
    Ok(format!("{:x}", hasher.finalize()))
}

#[cfg(any(target_os = "macos", all(test, unix)))]
enum TreeEntry {
    Directory,
    File(PathBuf),
}

#[cfg(any(target_os = "macos", all(test, unix)))]
fn collect_tree_entries(
    root: &Path,
    directory: &Path,
    entries: &mut Vec<(String, TreeEntry)>,
) -> Result<(), String> {
    let children = fs::read_dir(directory)
        .map_err(|error| format!("cannot read {}: {error}", directory.display()))?;
    for child in children {
        let child =
            child.map_err(|error| format!("cannot read {}: {error}", directory.display()))?;
        let path = child.path();
        let file_type = child
            .file_type()
            .map_err(|error| format!("cannot inspect {}: {error}", path.display()))?;
        let relative = path
            .strip_prefix(root)
            .map_err(|_| format!("cannot relativize {}", path.display()))?
            .to_str()
            .ok_or_else(|| format!("non-UTF-8 path in app: {}", path.display()))?
            .replace(std::path::MAIN_SEPARATOR, "/");
        if file_type.is_dir() {
            entries.push((relative, TreeEntry::Directory));
            collect_tree_entries(root, &path, entries)?;
        } else if file_type.is_file() {
            entries.push((relative, TreeEntry::File(path)));
        } else if file_type.is_symlink() {
            return Err(format!("app contains symbolic link {relative}"));
        } else {
            return Err(format!("app contains unsupported file type {relative}"));
        }
    }
    Ok(())
}

fn run_command(
    mut command: Command,
    program: &str,
    guard: &InterruptGuard,
) -> Result<ExitStatus, String> {
    command.stdin(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    guard.check()?;
    let mut child = command
        .spawn()
        .map_err(|error| format!("failed to run {program}: {error}"))?;
    let pgid = child.id() as i32;
    loop {
        if guard.signal().is_some() {
            terminate_child(&mut child, pgid);
            return Err(INTERRUPTED_MESSAGE.into());
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if guard.signal().is_some() {
                    return Err(INTERRUPTED_MESSAGE.into());
                }
                return Ok(status);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(error) => {
                terminate_child(&mut child, pgid);
                return Err(format!("failed to wait for {program}: {error}"));
            }
        }
    }
}

#[cfg(unix)]
fn terminate_child(child: &mut std::process::Child, pgid: i32) {
    unsafe {
        libc::kill(-pgid, libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(not(unix))]
fn terminate_child(child: &mut std::process::Child, _pgid: i32) {
    let _ = child.kill();
    let _ = child.wait();
}

fn download(
    url: &str,
    destination: &Path,
    timeout_seconds: &str,
    guard: &InterruptGuard,
) -> Result<(), String> {
    let mut command = Command::new("curl");
    command
        .args(["-q", "--compressed", "-fsSL", "--max-time", timeout_seconds])
        .arg("-o")
        .arg(destination)
        .arg(url)
        .stdout(Stdio::null());
    let status = run_command(command, "curl", guard)?;
    if !status.success() {
        return Err(format!("curl failed to download {url}: {status}"));
    }
    Ok(())
}

fn extract_member(
    archive: &Path,
    member: &str,
    destination: &Path,
    guard: &InterruptGuard,
) -> Result<(), String> {
    #[cfg(unix)]
    {
        let output = File::create(destination)
            .map_err(|error| format!("cannot create {}: {error}", destination.display()))?;
        let mut command = Command::new("unzip");
        command
            .args(["-p"])
            .arg(archive)
            .arg(member)
            .stdout(Stdio::from(output));
        let status = run_command(command, "unzip", guard)?;
        if !status.success() {
            return Err(format!(
                "unzip failed to extract {member} from {}: {status}",
                archive.display()
            ));
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        let parent = destination
            .parent()
            .ok_or_else(|| format!("invalid destination {}", destination.display()))?;
        let extract = Builder::new()
            .prefix(".extract-")
            .tempdir_in(parent)
            .map_err(|error| {
                format!(
                    "cannot create extraction directory in {}: {error}",
                    parent.display()
                )
            })?;
        let mut command = Command::new("tar");
        command
            .arg("-xf")
            .arg(archive)
            .arg("-C")
            .arg(extract.path())
            .arg(member);
        let status = run_command(command, "tar", guard)?;
        if !status.success() {
            return Err(format!(
                "tar failed to extract {member} from {}: {status}",
                archive.display()
            ));
        }
        let extracted = extract.path().join(member);
        if !extracted.is_file() {
            return Err(format!(
                "archive did not contain {member}: missing {}",
                extracted.display()
            ));
        }
        fs::copy(&extracted, destination)
            .map_err(|error| format!("cannot write {}: {error}", destination.display()))?;
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn validate_app_archive(archive: &Path, guard: &InterruptGuard) -> Result<(), String> {
    let parent = archive
        .parent()
        .ok_or_else(|| format!("invalid archive path {}", archive.display()))?;
    let listing_file = Builder::new()
        .prefix(".listing-")
        .tempfile_in(parent)
        .map_err(|error| format!("cannot create archive listing file: {error}"))?;
    let output = listing_file
        .as_file()
        .try_clone()
        .map_err(|error| format!("cannot create archive listing file: {error}"))?;
    let mut command = Command::new("unzip");
    command.arg("-Z1").arg(archive).stdout(Stdio::from(output));
    let status = run_command(command, "unzip", guard)?;
    if !status.success() {
        return Err(format!(
            "unzip failed to list {}: {status}",
            archive.display()
        ));
    }
    let listing = fs::read_to_string(listing_file.path())
        .map_err(|_| format!("archive listing for {} is not UTF-8", archive.display()))?;
    let mut count = 0;
    for line in listing.lines() {
        let name = line.trim_end_matches('\r');
        if name.is_empty() {
            continue;
        }
        count += 1;
        if !safe_app_member(name) {
            return Err(format!("archive contains unexpected member {name:?}"));
        }
    }
    if count == 0 {
        return Err(format!("archive {} is empty", archive.display()));
    }
    Ok(())
}

#[cfg(any(target_os = "macos", all(test, unix)))]
fn safe_app_member(name: &str) -> bool {
    if !name.starts_with("Godot.app/") || name.contains('\\') {
        return false;
    }
    let trimmed = name.trim_end_matches('/');
    !trimmed.is_empty()
        && trimmed
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

#[cfg(target_os = "macos")]
fn extract_app_archive(
    archive: &Path,
    destination: &Path,
    guard: &InterruptGuard,
) -> Result<(), String> {
    let mut command = Command::new("unzip");
    command.arg("-q").arg(archive).arg("-d").arg(destination);
    let status = run_command(command, "unzip", guard)?;
    if !status.success() {
        return Err(format!(
            "unzip failed to extract {}: {status}",
            archive.display()
        ));
    }
    Ok(())
}

fn publish_file(
    binary: NamedTempFile,
    path: &Path,
    expected_sha256: &str,
) -> Result<PathBuf, String> {
    match binary.persist_noclobber(path) {
        Ok(_) => Ok(path.to_path_buf()),
        Err(error) if is_already_exists(&error.error) => match inspect(path, expected_sha256)? {
            InstallState::Valid => Ok(path.to_path_buf()),
            InstallState::Invalid(reason) => Err(format!(
                "cannot install to {}: path exists and is invalid ({reason})",
                path.display()
            )),
            InstallState::Missing => Err(format!(
                "cannot install to {}: path disappeared during publish",
                path.display()
            )),
        },
        Err(error) => Err(format!(
            "cannot publish {}: {}",
            path.display(),
            error.error
        )),
    }
}

fn verify_sha256(path: &Path, expected: &str) -> Result<(), String> {
    let actual = sha256_file(path)?;
    if actual == expected {
        Ok(())
    } else {
        Err(format!(
            "sha256 mismatch for {}: expected {expected}, got {actual}",
            path.display()
        ))
    }
}

fn sha256_file_digest(path: &Path) -> Result<[u8; 32], String> {
    let mut file =
        File::open(path).map_err(|error| format!("cannot open {}: {error}", path.display()))?;
    let mut hasher = Sha256::new();
    io::copy(&mut file, &mut hasher)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    Ok(hasher.finalize().into())
}

fn sha256_file(path: &Path) -> Result<String, String> {
    Ok(hex_encode(&sha256_file_digest(path)?))
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        encoded.push(HEX[(byte >> 4) as usize] as char);
        encoded.push(HEX[(byte & 0x0f) as usize] as char);
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn abs(path: &str) -> PathBuf {
        #[cfg(windows)]
        {
            PathBuf::from(format!(r"C:\{}", path.replace('/', "\\")))
        }
        #[cfg(not(windows))]
        {
            PathBuf::from(format!("/{path}"))
        }
    }

    fn test_guard() -> InterruptGuard {
        InterruptGuard::listen().unwrap()
    }

    fn set_executable(path: &Path) {
        #[cfg(unix)]
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        #[cfg(not(unix))]
        let _ = path;
    }

    fn test_artifact() -> FileArtifact {
        FileArtifact {
            url: "https://invalid.invalid/never.zip",
            archive_sha256: ABC_SHA256,
            member: "abc",
            content_sha256: ABC_SHA256,
            timeout_seconds: "1",
        }
    }

    fn cache_root_from(
        xdg_cache_home: Option<&OsStr>,
        home: Option<&OsStr>,
    ) -> Result<PathBuf, String> {
        cache_root_from_platform(xdg_cache_home, None, home, false)
    }

    #[test]
    fn cache_root_prefers_absolute_xdg_and_falls_back_to_home_cache() {
        let xdg = abs("xdg/cache");
        let home = abs("home/u");
        let cache = home.join(".cache");
        assert_eq!(
            cache_root_from(Some(xdg.as_os_str()), Some(home.as_os_str())).unwrap(),
            xdg
        );
        assert_eq!(
            cache_root_from(Some(OsStr::new("relative/cache")), Some(home.as_os_str())).unwrap(),
            cache
        );
        assert_eq!(
            cache_root_from(Some(OsStr::new("")), Some(home.as_os_str())).unwrap(),
            cache
        );
        assert_eq!(
            cache_root_from(None, Some(home.as_os_str())).unwrap(),
            cache
        );
        assert!(cache_root_from(None, None).is_err());
        assert!(cache_root_from(None, Some(OsStr::new("relative"))).is_err());
        assert!(cache_root_from(Some(OsStr::new("relative")), None).is_err());
    }

    #[test]
    fn cache_root_windows_order_is_xdg_localappdata_then_home() {
        let xdg = abs("xdg/cache");
        let local = abs("local/app");
        let home = abs("home/u");
        let home_cache = home.join(".cache");
        assert_eq!(
            cache_root_from_platform(
                Some(xdg.as_os_str()),
                Some(local.as_os_str()),
                Some(home.as_os_str()),
                true
            )
            .unwrap(),
            xdg
        );
        assert_eq!(
            cache_root_from_platform(
                Some(OsStr::new("relative")),
                Some(local.as_os_str()),
                Some(home.as_os_str()),
                true
            )
            .unwrap(),
            local
        );
        assert_eq!(
            cache_root_from_platform(
                None,
                Some(OsStr::new("relative")),
                Some(home.as_os_str()),
                true
            )
            .unwrap(),
            home_cache
        );
        assert!(cache_root_from_platform(None, None, None, true).is_err());
        assert_eq!(
            cache_root_from_platform(None, Some(local.as_os_str()), Some(home.as_os_str()), false)
                .unwrap(),
            home_cache
        );
    }

    #[test]
    fn managed_path_uses_scenelark_version_directory() {
        let cache = abs("cache");
        let version = cache.join("scenelark").join("4.8-stable");
        assert_eq!(
            managed_path_in(&cache, Platform::LinuxX64),
            version.join("Godot_v4.8-stable_linux.x86_64")
        );
        assert_eq!(
            managed_path_in(&cache, Platform::MacOsArm64),
            version
                .join("Godot.app")
                .join("Contents")
                .join("MacOS")
                .join("Godot")
        );
        assert_eq!(
            managed_path_in(&cache, Platform::WindowsX64),
            version.join("Godot_v4.8-stable_win64.exe")
        );
        #[cfg(unix)]
        assert_eq!(app_dir_in(&cache), version.join("Godot.app"));
        #[cfg(target_os = "linux")]
        assert_eq!(
            template_path_in(&cache),
            version.join("linux_release.x86_64")
        );
    }

    #[test]
    fn sha256_file_matches_known_digest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("abc");
        fs::write(&path, b"abc").unwrap();
        assert_eq!(sha256_file(&path).unwrap(), ABC_SHA256);
    }

    #[test]
    fn supported_platforms_are_pinned_to_three_targets() {
        assert_eq!(
            Platform::from_os_arch("linux", "x86_64"),
            Some(Platform::LinuxX64)
        );
        assert_eq!(
            Platform::from_os_arch("macos", "aarch64"),
            Some(Platform::MacOsArm64)
        );
        assert_eq!(
            Platform::from_os_arch("windows", "x86_64"),
            Some(Platform::WindowsX64)
        );
        assert_eq!(Platform::from_os_arch("linux", "aarch64"), None);
        assert_eq!(Platform::from_os_arch("macos", "x86_64"), None);
        assert_eq!(Platform::from_os_arch("windows", "aarch64"), None);
        assert_eq!(Platform::from_os_arch("freebsd", "x86_64"), None);
    }

    #[test]
    fn managed_falls_back_to_none_without_cache_or_install() {
        assert_eq!(managed_for(Platform::LinuxX64, None).unwrap(), None);

        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            managed_for(Platform::LinuxX64, Some(dir.path().to_path_buf())).unwrap(),
            None
        );

        let cache = tempfile::tempdir().unwrap();
        let path = managed_path_in(cache.path(), Platform::LinuxX64);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"corrupt").unwrap();
        set_executable(&path);
        assert!(managed_for(Platform::LinuxX64, Some(cache.path().to_path_buf())).is_err());
    }

    #[test]
    fn inspect_distinguishes_missing_valid_and_invalid() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("godot");

        assert!(matches!(
            inspect(&path, ABC_SHA256).unwrap(),
            InstallState::Missing
        ));

        fs::write(&path, b"abc").unwrap();
        #[cfg(unix)]
        assert!(matches!(
            inspect(&path, ABC_SHA256).unwrap(),
            InstallState::Invalid(_)
        ));

        set_executable(&path);
        assert!(matches!(
            inspect(&path, ABC_SHA256).unwrap(),
            InstallState::Valid
        ));

        assert!(matches!(
            inspect(&path, LINUX_BINARY_SHA256).unwrap(),
            InstallState::Invalid(_)
        ));

        fs::write(&path, b"abd").unwrap();
        assert!(matches!(
            inspect(&path, ABC_SHA256).unwrap(),
            InstallState::Invalid(_)
        ));

        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(matches!(
            inspect(&path, ABC_SHA256).unwrap(),
            InstallState::Invalid(_)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn app_tree_digest_and_inspect_verify_full_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("Godot.app");
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::write(app.join("Contents/Info.plist"), b"plist").unwrap();
        let executable = app.join("Contents/MacOS/Godot");
        fs::write(&executable, b"abc").unwrap();
        set_executable(&executable);

        let mut expected = Sha256::new();
        expected.update(b"D\0Contents\0");
        expected.update(b"F\0Contents/Info.plist\0");
        expected.update(Sha256::digest(b"plist"));
        expected.update(b"D\0Contents/MacOS\0");
        expected.update(b"F\0Contents/MacOS/Godot\0");
        expected.update(Sha256::digest(b"abc"));
        let expected = format!("{:x}", expected.finalize());
        assert_eq!(app_tree_digest(&app).unwrap(), expected);

        assert!(matches!(
            inspect_app(&app, ABC_SHA256, &expected).unwrap(),
            InstallState::Valid
        ));
        assert!(matches!(
            inspect_app(&app, ABC_SHA256, MACOS_TREE_SHA256).unwrap(),
            InstallState::Invalid(_)
        ));

        fs::write(app.join("Contents/extra"), b"extra").unwrap();
        assert!(matches!(
            inspect_app(&app, ABC_SHA256, &expected).unwrap(),
            InstallState::Invalid(_)
        ));

        fs::remove_file(app.join("Contents/extra")).unwrap();
        fs::write(app.join("Contents/Info.plist"), b"changed").unwrap();
        assert!(matches!(
            inspect_app(&app, ABC_SHA256, &expected).unwrap(),
            InstallState::Invalid(_)
        ));
    }

    #[test]
    fn publish_does_not_overwrite_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("godot");
        fs::write(&path, b"user file").unwrap();

        let staged = Builder::new()
            .prefix(".godot-")
            .tempfile_in(dir.path())
            .unwrap();
        fs::write(staged.path(), b"abc").unwrap();
        assert!(publish_file(staged, &path, ABC_SHA256).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"user file");

        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![OsString::from("godot")]);
    }

    #[test]
    fn publish_accepts_a_concurrent_valid_winner() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("godot");
        let staged = Builder::new()
            .prefix(".godot-")
            .tempfile_in(dir.path())
            .unwrap();
        fs::write(staged.path(), b"abc").unwrap();
        set_executable(staged.path());
        fs::write(&path, b"abc").unwrap();
        set_executable(&path);
        assert_eq!(publish_file(staged, &path, ABC_SHA256).unwrap(), path);
        assert_eq!(fs::read(&path).unwrap(), b"abc");
    }

    #[test]
    fn offline_install_reuses_cache_or_refuses_download() {
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("cache/scenelark/4.8-stable/godot");
        let artifact = test_artifact();
        let guard = test_guard();

        let error =
            install_file_artifact(&artifact, &destination, true, None, "test", None, &guard)
                .unwrap_err();
        assert!(error.contains("offline"), "{error}");
        assert!(!destination.parent().unwrap().exists());

        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::write(&destination, b"abc").unwrap();
        set_executable(&destination);
        assert_eq!(
            install_file_artifact(
                &artifact,
                &destination,
                true,
                Some(dir.path()),
                "test",
                None,
                &guard
            )
            .unwrap(),
            destination
        );

        fs::write(&destination, b"abd").unwrap();
        let error =
            install_file_artifact(&artifact, &destination, true, None, "test", None, &guard)
                .unwrap_err();
        assert!(error.contains("is invalid"), "{error}");
        assert_eq!(fs::read(&destination).unwrap(), b"abd");
    }

    #[test]
    fn write_path_resolves_symlinks_and_parent_components_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        let outside = dir.path().join("outside");
        fs::create_dir(&project).unwrap();
        fs::create_dir(&outside).unwrap();

        assert!(ensure_write_location(&project.join("cache/file"), Some(&project)).is_err());
        let resolved = ensure_write_location(&outside.join("cache/file"), Some(&project)).unwrap();
        #[cfg(windows)]
        assert!(
            !resolved.to_string_lossy().starts_with(r"\\?\"),
            "resolved Windows path must not be verbatim: {}",
            resolved.display()
        );
        #[cfg(not(windows))]
        assert_eq!(resolved, outside.canonicalize().unwrap().join("cache/file"));
        assert!(ensure_write_location(
            &project.join("..").join("outside").join("cache/file"),
            Some(&project)
        )
        .is_ok());
        assert!(ensure_write_location(
            &project
                .join("missing")
                .join("..")
                .join("..")
                .join("outside")
                .join("cache/file"),
            Some(&project)
        )
        .is_err());
        assert!(!project.join("missing").exists());
        assert!(!project.join("cache").exists());
        assert!(!outside.join("cache").exists());

        #[cfg(unix)]
        {
            let link = outside.join("link");
            std::os::unix::fs::symlink(&project, &link).unwrap();
            assert!(ensure_write_location(&link.join("cache/file"), Some(&project)).is_err());
            let escaped = project.join("escape");
            std::os::unix::fs::symlink(&outside, &escaped).unwrap();
            let resolved =
                ensure_write_location(&escaped.join("cache/file"), Some(&project)).unwrap();
            assert_eq!(resolved, outside.canonicalize().unwrap().join("cache/file"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn write_path_rejects_missing_parent_then_parent_dir_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        let outside = dir.path().join("outside");
        fs::create_dir(&project).unwrap();
        fs::create_dir(&outside).unwrap();
        let link = outside.join("link-to-game");
        std::os::unix::fs::symlink(&project, &link).unwrap();
        let target = outside
            .join("missing")
            .join("..")
            .join("link-to-game")
            .join("cache/file");
        assert!(ensure_write_location(&target, Some(&project)).is_err());
        let guard = test_guard();
        let error = install_file_artifact(
            &test_artifact(),
            &target,
            false,
            Some(&project),
            "test",
            None,
            &guard,
        )
        .unwrap_err();
        assert!(error.contains("missing path contains '..'"), "{error}");
        assert!(!project.join("cache").exists());
        assert!(!outside.join("missing").exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn template_prefers_standard_file_without_touching_project_cache() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        fs::create_dir(&project).unwrap();
        let standard = dir.path().join("standard_template");
        fs::write(&standard, b"template").unwrap();
        let guard = test_guard();

        assert_eq!(
            template_in(Some(&standard), false, &project, &guard, || {
                panic!("standard template must not resolve cache root")
            })
            .unwrap(),
            standard
        );
        assert!(!project.join(".cache").exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn template_offline_and_project_write_refusals_leave_no_files() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        fs::create_dir(&project).unwrap();
        let outside_cache = dir.path().join("outside-cache");
        let guard = test_guard();

        let error =
            template_in(None, true, &project, &guard, || Ok(outside_cache.clone())).unwrap_err();
        assert!(error.contains("offline"), "{error}");
        assert!(!outside_cache.exists());

        let inside_cache = project.join(".cache");
        let error =
            template_in(None, false, &project, &guard, || Ok(inside_cache.clone())).unwrap_err();
        assert!(error.contains("refusing to write"), "{error}");
        assert!(!inside_cache.exists());

        let destination = template_path_in(&outside_cache);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::write(&destination, b"corrupt").unwrap();
        set_executable(&destination);
        let error =
            template_in(None, false, &project, &guard, || Ok(outside_cache.clone())).unwrap_err();
        assert!(error.contains("is invalid"), "{error}");
        assert_eq!(fs::read(&destination).unwrap(), b"corrupt");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn standard_template_path_matches_workspace_rules() {
        let xdg = abs("xdg/data");
        let home = abs("home/u");
        let suffix = Path::new("godot")
            .join("export_templates")
            .join("4.8.stable")
            .join("linux_release.x86_64");
        assert_eq!(
            standard_template_path_from(Some(xdg.as_os_str()), Some(home.as_os_str())).unwrap(),
            xdg.join(&suffix)
        );
        assert_eq!(
            standard_template_path_from(Some(OsStr::new("relative")), Some(home.as_os_str()))
                .unwrap(),
            home.join(".local/share").join(&suffix)
        );
        assert_eq!(
            standard_template_path_from(None, Some(home.as_os_str())).unwrap(),
            home.join(".local/share").join(&suffix)
        );
        assert!(standard_template_path_from(None, None).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn app_archive_members_must_stay_under_godot_app() {
        assert!(safe_app_member("Godot.app/"));
        assert!(safe_app_member("Godot.app/Contents/MacOS/Godot"));
        assert!(!safe_app_member("Godot.app/../evil"));
        assert!(!safe_app_member("/Godot.app/Contents/MacOS/Godot"));
        assert!(!safe_app_member("Godot.app\\Contents\\MacOS\\Godot"));
        assert!(!safe_app_member("Other.app/Contents/MacOS/Godot"));
        assert!(!safe_app_member("Godot.app//Contents"));
    }

    #[cfg(unix)]
    #[test]
    fn directory_publish_is_atomic_and_never_clobbers() {
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("Godot.app");
        let staged = dir.path().join("staged");
        fs::create_dir(&staged).unwrap();
        fs::write(staged.join("marker"), b"first").unwrap();
        rename_noreplace(&staged, &destination).unwrap();
        assert_eq!(fs::read(destination.join("marker")).unwrap(), b"first");
        assert!(!staged.exists());

        let staged_second = dir.path().join("staged2");
        fs::create_dir(&staged_second).unwrap();
        fs::write(staged_second.join("marker"), b"second").unwrap();
        let error = rename_noreplace(&staged_second, &destination).unwrap_err();
        assert!(is_already_exists(&error));
        assert_eq!(fs::read(destination.join("marker")).unwrap(), b"first");
        assert_eq!(fs::read(staged_second.join("marker")).unwrap(), b"second");

        let invalid = dir.path().join("invalid_app");
        fs::write(&invalid, b"not a directory").unwrap();
        let error = publish_app_dir(&staged_second, &invalid).unwrap_err();
        assert!(error.contains("path exists and is invalid"), "{error}");
        assert_eq!(fs::read(&invalid).unwrap(), b"not a directory");
    }

    #[cfg(unix)]
    #[test]
    fn concurrent_directory_publish_has_one_complete_winner() {
        use std::sync::{Arc, Barrier};

        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("Godot.app");
        let barrier = Arc::new(Barrier::new(2));
        let mut handles = Vec::new();
        for index in 0..2 {
            let staged = dir.path().join(format!("staged{index}"));
            fs::create_dir(&staged).unwrap();
            fs::write(staged.join("marker"), format!("{index}")).unwrap();
            let barrier = Arc::clone(&barrier);
            let destination = destination.clone();
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                rename_noreplace(&staged, &destination)
            }));
        }
        let results: Vec<_> = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect();
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        assert_eq!(
            results
                .iter()
                .filter(|result| result.as_ref().is_err_and(is_already_exists))
                .count(),
            1
        );
        let winner = fs::read_to_string(destination.join("marker")).unwrap();
        assert!(winner == "0" || winner == "1");
        let loser = if winner == "0" { "staged1" } else { "staged0" };
        assert!(dir.path().join(loser).is_dir());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_invalid_app_tells_user_to_move_entire_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let app = app_dir_in(dir.path());
        fs::create_dir_all(&app).unwrap();
        let guard = test_guard();
        let error = install_in(Platform::MacOsArm64, dir.path(), true, None, &guard).unwrap_err();
        assert!(error.contains("move the entire Godot.app aside"), "{error}");
        let error = managed_for(Platform::MacOsArm64, Some(dir.path().to_path_buf())).unwrap_err();
        assert!(error.contains("move the entire Godot.app aside"), "{error}");
    }
}
