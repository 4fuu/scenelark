use sha2::{Digest, Sha256};
use std::env;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tempfile::{Builder, NamedTempFile};

const VERSION: &str = "4.8-stable";
const BINARY_NAME: &str = "Godot_v4.8-stable_linux.x86_64";
const DOWNLOAD_URL: &str =
    "https://github.com/godotengine/godot/releases/download/4.8-stable/Godot_v4.8-stable_linux.x86_64.zip";
const ARCHIVE_SHA256: &str = "df6cc1aa1dab73ae61bfe9607a4cbcd8e9d8312f1c2792bc7234c2c3bb3b8893";
const BINARY_SHA256: &str = "282e94c68452b889e85f8ce42bc08ddc3bab8fce0633c567ddd4856c02e1942a";
const DOWNLOAD_TIMEOUT_SECONDS: &str = "300";

enum InstallState {
    Missing,
    Valid,
    Invalid(String),
}

/// Installs the pinned Linux x86-64 Godot 4.8 editor into the user cache and returns its path.
pub fn install() -> Result<PathBuf, String> {
    ensure_supported_platform()?;
    let cache = cache_root()?;
    let path = managed_path_in(&cache);
    match inspect(&path, BINARY_SHA256)? {
        InstallState::Valid => return Ok(path),
        InstallState::Invalid(reason) => {
            return Err(format!(
                "managed Godot at {} is invalid ({reason}); remove it before reinstalling",
                path.display()
            ))
        }
        InstallState::Missing => {}
    }

    download_and_publish(&path)
}

/// Returns the managed editor path when present and valid, `None` when absent or unavailable, and an error when corrupt.
pub fn managed() -> Result<Option<PathBuf>, String> {
    if !supported_platform(env::consts::OS, env::consts::ARCH) {
        return Ok(None);
    }
    managed_in(cache_root().ok())
}

fn managed_in(cache_root: Option<PathBuf>) -> Result<Option<PathBuf>, String> {
    let Some(cache_root) = cache_root else {
        return Ok(None);
    };
    let path = managed_path_in(&cache_root);
    match inspect(&path, BINARY_SHA256)? {
        InstallState::Missing => Ok(None),
        InstallState::Valid => Ok(Some(path)),
        InstallState::Invalid(reason) => Err(format!(
            "managed Godot at {} is invalid: {reason}",
            path.display()
        )),
    }
}

fn supported_platform(os: &str, arch: &str) -> bool {
    os == "linux" && arch == "x86_64"
}

fn ensure_supported_platform() -> Result<(), String> {
    if supported_platform(env::consts::OS, env::consts::ARCH) {
        Ok(())
    } else {
        Err(format!(
            "managed Godot 4.8 install supports only Linux x86-64, not {}-{}",
            env::consts::OS,
            env::consts::ARCH
        ))
    }
}

fn cache_root() -> Result<PathBuf, String> {
    cache_root_from(
        env::var_os("XDG_CACHE_HOME").as_deref(),
        env::var_os("HOME").as_deref(),
    )
}

fn cache_root_from(
    xdg_cache_home: Option<&OsStr>,
    home: Option<&OsStr>,
) -> Result<PathBuf, String> {
    if let Some(value) = xdg_cache_home {
        let path = Path::new(value);
        if !value.is_empty() && path.is_absolute() {
            return Ok(path.to_path_buf());
        }
    }
    let Some(home) = home else {
        return Err("cannot locate user cache: set absolute XDG_CACHE_HOME or HOME".into());
    };
    let path = Path::new(home);
    if home.is_empty() || !path.is_absolute() {
        return Err("cannot locate user cache: HOME must be an absolute path".into());
    }
    Ok(path.join(".cache"))
}

fn managed_path_in(cache_root: &Path) -> PathBuf {
    cache_root.join("scenelark").join(VERSION).join(BINARY_NAME)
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

fn download_and_publish(path: &Path) -> Result<PathBuf, String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("invalid install path {}", path.display()))?;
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
    download(&archive)?;
    verify_sha256(&archive, ARCHIVE_SHA256)
        .map_err(|error| format!("downloaded archive failed verification: {error}"))?;

    let binary = Builder::new()
        .prefix(".godot-")
        .tempfile_in(staging.path())
        .map_err(|error| format!("cannot create temporary binary: {error}"))?;
    extract(&archive, binary.path())?;
    verify_sha256(binary.path(), BINARY_SHA256)
        .map_err(|error| format!("extracted Godot binary failed verification: {error}"))?;
    #[cfg(unix)]
    binary
        .as_file()
        .set_permissions(fs::Permissions::from_mode(0o755))
        .map_err(|error| format!("cannot set executable permissions: {error}"))?;
    binary
        .as_file()
        .sync_all()
        .map_err(|error| format!("cannot sync temporary binary: {error}"))?;
    publish(binary, path)
}

fn download(destination: &Path) -> Result<(), String> {
    let status = Command::new("curl")
        .args([
            "-q",
            "--compressed",
            "-fsSL",
            "--max-time",
            DOWNLOAD_TIMEOUT_SECONDS,
        ])
        .arg("-o")
        .arg(destination)
        .arg(DOWNLOAD_URL)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .map_err(|error| format!("failed to run curl: {error}"))?;
    if !status.success() {
        return Err(format!("curl failed to download Godot 4.8: {status}"));
    }
    Ok(())
}

fn extract(archive: &Path, destination: &Path) -> Result<(), String> {
    let output = File::create(destination)
        .map_err(|error| format!("cannot create {}: {error}", destination.display()))?;
    let status = Command::new("unzip")
        .arg("-p")
        .arg(archive)
        .arg(BINARY_NAME)
        .stdin(Stdio::null())
        .stdout(Stdio::from(output))
        .status()
        .map_err(|error| format!("failed to run unzip: {error}"))?;
    if !status.success() {
        return Err(format!("unzip failed to extract {BINARY_NAME}: {status}"));
    }
    Ok(())
}

fn publish(binary: NamedTempFile, path: &Path) -> Result<PathBuf, String> {
    match binary.persist_noclobber(path) {
        Ok(_) => Ok(path.to_path_buf()),
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
            match inspect(path, BINARY_SHA256)? {
                InstallState::Valid => Ok(path.to_path_buf()),
                InstallState::Invalid(reason) => Err(format!(
                    "cannot install to {}: path exists and is invalid ({reason})",
                    path.display()
                )),
                InstallState::Missing => Err(format!(
                    "cannot install to {}: path disappeared during publish",
                    path.display()
                )),
            }
        }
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

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|error| format!("cannot open {}: {error}", path.display()))?;
    let mut hasher = Sha256::new();
    io::copy(&mut file, &mut hasher)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    Ok(format!("{:x}", hasher.finalize()))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::ffi::OsString;

    const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn cache_root_prefers_absolute_xdg_and_falls_back_to_home_cache() {
        assert_eq!(
            cache_root_from(Some(OsStr::new("/xdg/cache")), Some(OsStr::new("/home/u"))).unwrap(),
            PathBuf::from("/xdg/cache")
        );
        assert_eq!(
            cache_root_from(
                Some(OsStr::new("relative/cache")),
                Some(OsStr::new("/home/u"))
            )
            .unwrap(),
            PathBuf::from("/home/u/.cache")
        );
        assert_eq!(
            cache_root_from(Some(OsStr::new("")), Some(OsStr::new("/home/u"))).unwrap(),
            PathBuf::from("/home/u/.cache")
        );
        assert_eq!(
            cache_root_from(None, Some(OsStr::new("/home/u"))).unwrap(),
            PathBuf::from("/home/u/.cache")
        );
        assert!(cache_root_from(None, None).is_err());
        assert!(cache_root_from(None, Some(OsStr::new("relative"))).is_err());
        assert!(cache_root_from(Some(OsStr::new("relative")), None).is_err());
    }

    #[test]
    fn managed_path_uses_scenelark_version_directory() {
        let path = managed_path_in(Path::new("/cache"));
        assert_eq!(
            path,
            PathBuf::from("/cache/scenelark/4.8-stable/Godot_v4.8-stable_linux.x86_64")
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
    fn supported_platform_only_accepts_linux_x86_64() {
        assert!(supported_platform("linux", "x86_64"));
        assert!(!supported_platform("linux", "aarch64"));
        assert!(!supported_platform("macos", "x86_64"));
    }

    #[test]
    fn managed_falls_back_to_none_without_cache_or_install() {
        assert_eq!(managed_in(None).unwrap(), None);

        let dir = tempfile::tempdir().unwrap();
        assert_eq!(managed_in(Some(dir.path().to_path_buf())).unwrap(), None);

        let cache = tempfile::tempdir().unwrap();
        let path = managed_path_in(cache.path());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"corrupt").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(managed_in(Some(cache.path().to_path_buf())).is_err());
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
        assert!(matches!(
            inspect(&path, ABC_SHA256).unwrap(),
            InstallState::Invalid(_)
        ));

        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(
            inspect(&path, ABC_SHA256).unwrap(),
            InstallState::Valid
        ));

        assert!(matches!(
            inspect(&path, BINARY_SHA256).unwrap(),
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

    #[test]
    fn publish_does_not_overwrite_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("godot");
        fs::write(&path, b"user file").unwrap();

        let staged = Builder::new()
            .prefix(".godot-")
            .tempfile_in(dir.path())
            .unwrap();
        fs::write(staged.path(), b"new binary").unwrap();
        assert!(publish(staged, &path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"user file");

        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![OsString::from("godot")]);
    }
}
