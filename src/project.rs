use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use tempfile::{Builder, TempDir};

pub struct Project {
    pub root: PathBuf,
    _lock: File,
}

impl Project {
    pub fn open(path: &Path) -> Result<Self, String> {
        if path.as_os_str().is_empty() {
            return Err("project path must not be empty".to_string());
        }
        let root = fs::canonicalize(path).map_err(|err| {
            format!(
                "project path cannot be resolved: {} ({err})",
                path.display()
            )
        })?;
        if has_backslash(&root) {
            return Err("project path must not contain a backslash".to_string());
        }
        if !root.is_dir() {
            return Err(format!("project is not a directory: {}", path.display()));
        }

        let lock = File::open(&root)
            .map_err(|err| format!("cannot open project directory: {} ({err})", root.display()))?;
        lock_directory(&lock, &root)?;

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
        let entry = fs::canonicalize(path).map_err(|err| {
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
        if entry.starts_with(&self.root) {
            return Err("entry script must be outside the project".to_string());
        }
        if godot_would_change(path) || godot_would_change(&entry) {
            return Err("entry script path would be changed by Godot".to_string());
        }
        Ok(entry)
    }

    pub fn scratch(&self) -> Result<TempDir, String> {
        let mut bases = vec![std::env::temp_dir(), PathBuf::from("/var/tmp")];
        if let Some(home) = std::env::var_os("HOME") {
            if !home.is_empty() {
                bases.push(PathBuf::from(home));
            }
        }

        for base in bases {
            if base.as_os_str().is_empty() {
                continue;
            }
            let Ok(real_base) = fs::canonicalize(&base) else {
                continue;
            };
            if !real_base.is_dir() || real_base.starts_with(&self.root) {
                continue;
            }
            if has_backslash(&real_base) {
                return Err("result directory path must not contain a backslash".to_string());
            }
            let dir = match Builder::new()
                .prefix("sclk-result-")
                .permissions(fs::Permissions::from_mode(0o700))
                .tempdir_in(&real_base)
            {
                Ok(dir) => dir,
                Err(_) => continue,
            };
            if has_backslash(dir.path()) {
                drop(dir);
                return Err("result directory path must not contain a backslash".to_string());
            }
            return Ok(dir);
        }
        Err("cannot create a result directory outside the project".to_string())
    }
}

fn lock_directory(file: &File, root: &Path) -> Result<(), String> {
    loop {
        let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if result == 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        if err.kind() == io::ErrorKind::WouldBlock {
            return Err(format!(
                "project is locked by another process: {}",
                root.display()
            ));
        }
        return Err(format!(
            "cannot lock project directory: {} ({err})",
            root.display()
        ));
    }
}

fn has_backslash(path: &Path) -> bool {
    path.as_os_str().as_bytes().contains(&b'\\')
}

fn godot_would_change(path: &Path) -> bool {
    let bytes = path.as_os_str().as_bytes();
    let leading = bytes.iter().take_while(|&&byte| byte <= 32).count();
    let trailing = bytes.iter().rev().take_while(|&&byte| byte <= 32).count();
    if leading != 0 || trailing != 0 {
        return true;
    }
    if bytes.windows(3).any(|window| window == b"%20".as_slice()) {
        return true;
    }
    std::str::from_utf8(bytes).is_err()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::{OsStr, OsString};
    use std::os::unix::ffi::OsStringExt;
    use std::os::unix::fs::symlink;
    use std::sync::{Mutex, MutexGuard};

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn lock_env() -> MutexGuard<'static, ()> {
        ENV_LOCK.lock().unwrap_or_else(|err| err.into_inner())
    }

    struct VarGuard {
        key: &'static str,
        old: Option<OsString>,
    }

    impl VarGuard {
        fn set(key: &'static str, value: impl AsRef<OsStr>) -> Self {
            let old = std::env::var_os(key);
            std::env::set_var(key, value);
            Self { key, old }
        }
    }

    impl Drop for VarGuard {
        fn drop(&mut self) {
            match &self.old {
                Some(value) => std::env::set_var(self.key, value),
                None => std::env::remove_var(self.key),
            }
        }
    }

    struct CwdGuard {
        old: PathBuf,
    }

    impl CwdGuard {
        fn enter(path: &Path) -> Self {
            let old = std::env::current_dir().expect("current dir");
            std::env::set_current_dir(path).expect("set current dir");
            Self { old }
        }
    }

    impl Drop for CwdGuard {
        fn drop(&mut self) {
            let _ = std::env::set_current_dir(&self.old);
        }
    }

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

    fn entry_error(project: &Project, path: &Path) -> String {
        match project.entry(path) {
            Ok(resolved) => panic!(
                "expected entry({}) to fail, got {}",
                path.display(),
                resolved.display()
            ),
            Err(err) => err,
        }
    }

    #[test]
    fn lock_rejects_aliases_until_holder_drops() {
        let _guard = lock_env();
        let root = test_root();
        let project_dir = root.path().join("project");
        manifest_project(&project_dir);
        let alias = root.path().join("alias");
        symlink(&project_dir, &alias).unwrap();
        let dotted = root.path().join("project").join("..").join("project");

        let held = Project::open(&project_dir).unwrap();
        for contender in [&alias, &dotted, &project_dir] {
            let err = open_error(contender);
            assert!(err.contains("locked"), "{err}");
        }

        drop(held);
        let reopened = Project::open(&alias).unwrap();
        assert_eq!(reopened.root, fs::canonicalize(&project_dir).unwrap());
    }

    #[test]
    fn unrelated_projects_can_hold_locks_concurrently() {
        let _guard = lock_env();
        let root = test_root();
        let first_dir = root.path().join("first");
        let second_dir = root.path().join("second");
        manifest_project(&first_dir);
        manifest_project(&second_dir);

        let first = Project::open(&first_dir).unwrap();
        let second = Project::open(&second_dir).unwrap();
        assert_ne!(first.root, second.root);
        assert_eq!(first.root, fs::canonicalize(&first_dir).unwrap());
        assert_eq!(second.root, fs::canonicalize(&second_dir).unwrap());
    }

    #[test]
    fn failed_open_releases_lock() {
        let _guard = lock_env();
        let root = test_root();
        let project_dir = root.path().join("project");
        fs::create_dir_all(&project_dir).unwrap();
        fs::write(project_dir.join("notes.txt"), "x").unwrap();

        let err = open_error(&project_dir);
        assert!(err.contains("project"), "{err}");

        fs::remove_file(project_dir.join("notes.txt")).unwrap();
        let project = Project::open(&project_dir).unwrap();
        assert_eq!(project.root, fs::canonicalize(&project_dir).unwrap());
    }

    #[test]
    fn empty_project_gets_no_hidden_files_and_scratch_is_private_and_cleaned() {
        let _guard = lock_env();
        let root = test_root();
        let project_dir = root.path().join("project");
        fs::create_dir_all(&project_dir).unwrap();
        let tmp = root.path().join("tmp");
        fs::create_dir_all(&tmp).unwrap();
        let tmp_real = fs::canonicalize(&tmp).unwrap();
        let _tmp_guard = VarGuard::set("TMPDIR", &tmp);

        let project = Project::open(&project_dir).unwrap();
        assert!(project_dir.read_dir().unwrap().next().is_none());

        let first = project.scratch().unwrap();
        let second = project.scratch().unwrap();
        let first_path = first.path().to_path_buf();
        let second_path = second.path().to_path_buf();
        assert_ne!(first_path, second_path);
        assert!(first_path.is_absolute());
        assert!(first_path.is_dir());
        assert_eq!(
            fs::metadata(&first_path).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert!(!fs::canonicalize(&first_path)
            .unwrap()
            .starts_with(&project.root));
        assert!(!fs::canonicalize(&second_path)
            .unwrap()
            .starts_with(&project.root));
        assert_eq!(first_path.parent(), Some(tmp_real.as_path()));
        assert!(project_dir.read_dir().unwrap().next().is_none());

        drop(first);
        assert!(!first_path.exists());
        assert!(second_path.exists());
        drop(second);
        assert!(!second_path.exists());
        assert!(project_dir.read_dir().unwrap().next().is_none());
        drop(project);
        assert!(project_dir.read_dir().unwrap().next().is_none());
    }

    #[test]
    fn scratch_skips_tmpdir_inside_project() {
        let _guard = lock_env();
        let root = test_root();
        let project_dir = root.path().join("project");
        manifest_project(&project_dir);
        let project = Project::open(&project_dir).unwrap();

        {
            let _tmp_guard = VarGuard::set("TMPDIR", &project_dir);
            let dir = project.scratch().unwrap();
            let real = fs::canonicalize(dir.path()).unwrap();
            assert!(!real.starts_with(&project.root));
            drop(dir);
        }

        let link = root.path().join("project-link");
        symlink(&project_dir, &link).unwrap();
        {
            let _tmp_guard = VarGuard::set("TMPDIR", &link);
            let dir = project.scratch().unwrap();
            let real = fs::canonicalize(dir.path()).unwrap();
            assert!(!real.starts_with(&project.root));
            drop(dir);
        }

        let entries: Vec<_> = project_dir
            .read_dir()
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries, vec![OsString::from("project.godot")]);
    }

    #[test]
    fn scratch_rejects_backslash_tmpdir() {
        let _guard = lock_env();
        let root = test_root();
        let project_dir = root.path().join("project");
        manifest_project(&project_dir);
        let project = Project::open(&project_dir).unwrap();
        let bad = root.path().join("tmp\\dir");
        fs::create_dir_all(&bad).unwrap();
        let _tmp_guard = VarGuard::set("TMPDIR", &bad);

        let err = match project.scratch() {
            Ok(_) => panic!("expected backslash scratch error"),
            Err(err) => err,
        };
        assert!(err.contains("backslash"), "{err}");
        assert!(bad.read_dir().unwrap().next().is_none());
        assert!(!root.path().join("tmp").exists());
    }

    #[test]
    fn project_path_validation() {
        let _guard = lock_env();
        let root = test_root();

        let err = open_error(Path::new(""));
        assert!(err.contains("empty"), "{err}");

        let missing = root.path().join("missing");
        let err = open_error(&missing);
        assert!(err.contains("project"), "{err}");

        let untouched = root.path().join("untouched");
        fs::create_dir_all(&untouched).unwrap();
        let missing_parent = root.path().join("nonexistent").join("..").join("untouched");
        let err = open_error(&missing_parent);
        assert!(err.contains("project"), "{err}");
        assert!(untouched.read_dir().unwrap().next().is_none());

        let file = root.path().join("file.txt");
        fs::write(&file, "x").unwrap();
        let err = open_error(&file);
        assert!(err.contains("project"), "{err}");

        let nonempty = root.path().join("nonempty");
        fs::create_dir_all(&nonempty).unwrap();
        fs::write(nonempty.join("notes.txt"), "x").unwrap();
        let err = open_error(&nonempty);
        assert!(err.contains("project"), "{err}");

        let hidden = root.path().join("hidden");
        fs::create_dir_all(&hidden).unwrap();
        fs::write(hidden.join(".keep"), "").unwrap();
        let err = open_error(&hidden);
        assert!(err.contains("project"), "{err}");

        let literal = root.path().join("c\\d");
        fs::create_dir_all(&literal).unwrap();
        let err = open_error(&literal);
        assert!(err.contains("backslash"), "{err}");

        let spaced = root.path().join("proj %20 dir");
        manifest_project(&spaced);
        let decoy = root.path().join("proj   dir");
        manifest_project(&decoy);
        let project = Project::open(&spaced).unwrap();
        assert_eq!(project.root, fs::canonicalize(&spaced).unwrap());
        assert_ne!(project.root, fs::canonicalize(&decoy).unwrap());
    }

    #[test]
    fn entry_path_validation_and_canonicalization() {
        let _guard = lock_env();
        let root = test_root();
        let project_dir = root.path().join("entryproj");
        manifest_project(&project_dir);
        let project = Project::open(&project_dir).unwrap();

        let inside = project_dir.join("inside.gd");
        fs::write(&inside, "extends SceneTree\n").unwrap();
        let err = entry_error(&project, &inside);
        assert!(err.contains("outside"), "{err}");

        let outside_link = root.path().join("link_to_inside.gd");
        symlink(&inside, &outside_link).unwrap();
        let err = entry_error(&project, &outside_link);
        assert!(err.contains("outside"), "{err}");

        let external = root.path().join("external.gd");
        fs::write(&external, "extends SceneTree\n").unwrap();
        let in_project_link = project_dir.join("link.gd");
        symlink(&external, &in_project_link).unwrap();
        let resolved = project.entry(&in_project_link).unwrap();
        assert_eq!(resolved, fs::canonicalize(&external).unwrap());

        let err = entry_error(&project, Path::new(""));
        assert!(err.contains("empty"), "{err}");
        let err = entry_error(&project, &root.path().join("missing.gd"));
        assert!(err.contains("entry"), "{err}");
        let err = entry_error(&project, root.path());
        assert!(err.contains("entry"), "{err}");
        let err = entry_error(
            &project,
            &root
                .path()
                .join("nonexistent")
                .join("..")
                .join("external.gd"),
        );
        assert!(err.contains("entry"), "{err}");

        let literal = root.path().join("entries\\task.gd");
        fs::write(&literal, "extends SceneTree\n").unwrap();
        let err = entry_error(&project, &literal);
        assert!(err.contains("backslash"), "{err}");

        let percent = root.path().join("a%20b.gd");
        fs::write(&percent, "extends SceneTree\n").unwrap();
        let err = entry_error(&project, &percent);
        assert!(err.contains("changed"), "{err}");

        let space = root.path().join("a b.gd");
        fs::write(&space, "extends SceneTree\n").unwrap();
        assert_eq!(
            project.entry(&space).unwrap(),
            fs::canonicalize(&space).unwrap()
        );

        let trailing = root.path().join("trail.gd ");
        fs::write(&trailing, "extends SceneTree\n").unwrap();
        let err = entry_error(&project, &trailing);
        assert!(err.contains("changed"), "{err}");

        let leading = root.path().join(" lead.gd");
        fs::write(&leading, "extends SceneTree\n").unwrap();
        {
            let _cwd = CwdGuard::enter(root.path());
            let err = entry_error(&project, Path::new(" lead.gd"));
            assert!(err.contains("changed"), "{err}");
        }

        let non_utf8 = root
            .path()
            .join(OsString::from_vec(vec![b'b', 0xff, b'.', b'g', b'd']));
        fs::write(&non_utf8, "extends SceneTree\n").unwrap();
        let err = entry_error(&project, &non_utf8);
        assert!(err.contains("changed"), "{err}");
    }
}
