use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::fs::{canonicalize, File as Lock};
#[cfg(windows)]
#[path = "windows_project.rs"]
mod windows;
use tempfile::{Builder, TempDir};
#[cfg(windows)]
pub(crate) use windows::inside;
#[cfg(windows)]
use windows::{canonicalize, lock_directory, Lock};

pub struct Project {
    pub root: PathBuf,
    _lock: Lock,
}

impl Project {
    pub fn open(path: &Path) -> Result<Self, String> {
        if path.as_os_str().is_empty() {
            return Err("project path must not be empty".to_string());
        }
        if path.to_str().is_none() {
            return Err("project path must be valid UTF-8".to_string());
        }
        let root = canonicalize(path).map_err(|err| {
            format!(
                "project path cannot be resolved: {} ({err})",
                path.display()
            )
        })?;
        if root.to_str().is_none() {
            return Err("project path must be valid UTF-8".to_string());
        }
        if has_backslash(&root) {
            return Err("project path must not contain a backslash".to_string());
        }
        if !root.is_dir() {
            return Err(format!("project is not a directory: {}", path.display()));
        }

        let lock = lock_directory(&root)?;

        if root.join("project.godot").is_file() {
            return Ok(Self { root, _lock: lock });
        }

        let mut entries =
            fs::read_dir(&root).map_err(|err| format!("cannot read project directory: {err}"))?;
        match entries.next() {
            None => Ok(Self { root, _lock: lock }),
            Some(Ok(_)) => {
                Err("project directory must be empty or contain project.godot".to_string())
            }
            Some(Err(err)) => Err(format!("cannot read project directory: {err}")),
        }
    }

    pub fn entry(&self, path: &Path) -> Result<PathBuf, String> {
        if path.as_os_str().is_empty() {
            return Err("entry script path must not be empty".to_string());
        }
        let entry = canonicalize(path).map_err(|err| {
            format!(
                "entry script cannot be resolved: {} ({err})",
                path.display()
            )
        })?;
        if has_backslash(&entry) {
            return Err("entry script path must not contain a backslash".to_string());
        }
        if !entry.is_file() {
            return Err(format!("entry script is not a file: {}", path.display()));
        }
        if inside(&entry, &self.root).map_err(|err| err.to_string())? {
            return Err("entry script must be outside the project".to_string());
        }
        if godot_would_change(path) || godot_would_change(&entry) {
            return Err("entry script path would be changed by Godot".to_string());
        }
        Ok(entry)
    }

    pub fn scratch(&self) -> Result<TempDir, String> {
        scratch_in(&self.root, "sclk-result-", "result")
    }

    pub(crate) fn scratch_for(root: &Path, prefix: &str) -> Result<TempDir, String> {
        scratch_in(root, prefix, "temporary")
    }
}

fn scratch_in(project_root: &Path, prefix: &str, label: &str) -> Result<TempDir, String> {
    let project_root = canonicalize(project_root).map_err(|err| {
        format!(
            "project path cannot be resolved: {} ({err})",
            project_root.display()
        )
    })?;
    let mut bases = vec![std::env::temp_dir()];
    #[cfg(unix)]
    bases.push(PathBuf::from("/var/tmp"));
    if let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        if !home.is_empty() {
            bases.push(PathBuf::from(home));
        }
    }

    for base in bases {
        if base.as_os_str().is_empty() {
            continue;
        }
        let Ok(real_base) = canonicalize(&base) else {
            continue;
        };
        if real_base.to_str().is_none()
            || !real_base.is_dir()
            || inside(&real_base, &project_root).unwrap_or(true)
        {
            continue;
        }
        if has_backslash(&real_base) {
            return Err(format!(
                "{label} directory path must not contain a backslash"
            ));
        }
        let mut builder = Builder::new();
        #[cfg(unix)]
        builder.permissions(fs::Permissions::from_mode(0o700));
        match builder.prefix(prefix).tempdir_in(&real_base) {
            Ok(dir) => return Ok(dir),
            Err(_) => continue,
        }
    }
    Err(format!(
        "cannot create a {label} directory outside the project"
    ))
}

#[cfg(unix)]
pub(crate) fn inside(path: &Path, root: &Path) -> std::io::Result<bool> {
    Ok(path.starts_with(root))
}

#[cfg(unix)]
fn lock_directory(root: &Path) -> Result<Lock, String> {
    use rustix::fs::{flock, FlockOperation};
    use std::io;
    let file = Lock::open(root)
        .map_err(|err| format!("cannot open project directory: {} ({err})", root.display()))?;
    loop {
        match flock(&file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => return Ok(file),
            Err(err) if err == rustix::io::Errno::INTR => continue,
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                return Err(format!(
                    "project is locked by another process: {}",
                    root.display()
                ))
            }
            Err(err) => {
                return Err(format!(
                    "cannot lock project directory: {} ({err})",
                    root.display()
                ))
            }
        }
    }
}

fn has_backslash(path: &Path) -> bool {
    cfg!(unix) && path.as_os_str().as_encoded_bytes().contains(&b'\\')
}

fn godot_would_change(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    let leading = bytes.iter().take_while(|&&byte| byte <= 32).count();
    let trailing = bytes.iter().rev().take_while(|&&byte| byte <= 32).count();
    if leading != 0 || trailing != 0 {
        return true;
    }
    if bytes.contains(&b'\r')
        || bytes.contains(&b'\n')
        || bytes.windows(3).any(|window| window == b"%20".as_slice())
    {
        return true;
    }
    std::str::from_utf8(bytes).is_err()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_root() -> TempDir {
        tempfile::tempdir().expect("temp dir")
    }

    fn manifest_project(path: &Path) {
        fs::create_dir_all(path).unwrap();
        fs::write(path.join("project.godot"), "config_version=5\n").unwrap();
    }

    fn open_error(path: &Path) -> String {
        match Project::open(path) {
            Ok(_) => panic!("expected Project::open({}) to fail", path.display()),
            Err(err) => err,
        }
    }

    #[test]
    fn lock_rejects_aliases_until_holder_drops() {
        let root = test_root();
        let project_dir = root.path().join("project");
        manifest_project(&project_dir);
        #[cfg(unix)]
        let alias = root.path().join("alias");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&project_dir, &alias).unwrap();
        #[cfg(windows)]
        let alias = root.path().join("PROJECT");
        let dotted = root.path().join("project").join("..").join("project");

        let held = Project::open(&project_dir).unwrap();
        for contender in [&alias, &dotted, &project_dir] {
            let err = open_error(contender);
            assert!(err.contains("locked"), "{err}");
        }

        drop(held);
        let reopened = Project::open(&alias).unwrap();
        assert!(inside(&reopened.root, &project_dir).unwrap());
    }

    #[test]
    fn unrelated_projects_lock_independently() {
        let root = test_root();
        let first_dir = root.path().join("first");
        let second_dir = root.path().join("second");
        manifest_project(&first_dir);
        manifest_project(&second_dir);

        let first = Project::open(&first_dir).unwrap();
        let second = Project::open(&second_dir).unwrap();
        assert_ne!(first.root, second.root);
    }

    #[test]
    fn failed_open_releases_lock() {
        let root = test_root();
        let project_dir = root.path().join("project");
        fs::create_dir_all(&project_dir).unwrap();
        fs::write(project_dir.join("notes.txt"), "x").unwrap();

        let err = open_error(&project_dir);
        assert!(err.contains("project"), "{err}");

        fs::remove_file(project_dir.join("notes.txt")).unwrap();
        let project = Project::open(&project_dir).unwrap();
        assert_eq!(project.root, canonicalize(&project_dir).unwrap());
    }

    #[test]
    fn empty_project_has_no_lock_file_and_scratch_is_private() {
        let root = test_root();
        let project_dir = root.path().join("project");
        fs::create_dir_all(&project_dir).unwrap();

        let project = Project::open(&project_dir).unwrap();
        let scratch = project.scratch().unwrap();
        let scratch_path = scratch.path().to_path_buf();
        assert!(scratch_path.is_dir());
        assert!(!inside(&canonicalize(&scratch_path).unwrap(), &project.root).unwrap());
        #[cfg(unix)]
        assert_eq!(
            fs::metadata(&scratch_path).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert!(project_dir.read_dir().unwrap().next().is_none());

        drop(scratch);
        assert!(!scratch_path.exists());
        assert!(project_dir.read_dir().unwrap().next().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_non_utf8_project_root() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;
        let root = test_root();
        let bad = root
            .path()
            .join(OsString::from_vec(vec![b'p', 0xff, b'r', b'o', b'j']));
        let err = open_error(&bad);
        assert!(err.contains("UTF-8"), "{err}");
        assert!(root.path().read_dir().unwrap().next().is_none());
    }
}
