use std::fs;
use std::io::{self, Error, ErrorKind};
#[cfg(unix)]
use std::path::Component;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use crate::supervisor::Failure;
#[cfg(unix)]
use rustix::fs::{renameat_with, RenameFlags, CWD};
use tempfile::TempDir;

pub struct Cancellation(Arc<AtomicUsize>);

impl Cancellation {
    pub fn listen() -> io::Result<Self> {
        let flag = Arc::new(AtomicUsize::new(0));
        for signal in [libc::SIGINT, libc::SIGTERM] {
            signal_hook::flag::register_usize(signal, flag.clone(), signal as usize)?;
        }
        Ok(Self(flag))
    }

    pub fn check(&self) -> Result<(), Failure> {
        match self.0.load(Ordering::Relaxed) {
            0 => Ok(()),
            signal => Err(Failure::Interrupted(signal as i32)),
        }
    }
}

#[cfg(windows)]
fn reparse_point(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes()
        & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
        != 0
}

pub fn copy_project(
    source: &Path,
    destination: &Path,
    cancel: &Cancellation,
) -> Result<(), Failure> {
    for entry in fs::read_dir(source)? {
        cancel.check()?;
        let entry = entry?;
        let name = entry.file_name();
        if [".git", ".godot"].iter().any(|skip| {
            if cfg!(windows) {
                name.eq_ignore_ascii_case(std::ffi::OsStr::new(skip))
            } else {
                name == *skip
            }
        }) {
            continue;
        }
        #[cfg(windows)]
        if reparse_point(&entry.metadata()?) {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                format!(
                    "cannot copy link or special file: {}",
                    entry.path().display()
                ),
            )
            .into());
        }
        let kind = entry.file_type()?;
        let target = destination.join(name);
        if kind.is_dir() {
            fs::create_dir(&target)?;
            copy_project(&entry.path(), &target, cancel)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), target)?;
        } else {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                format!(
                    "cannot copy link or special file: {}",
                    entry.path().display()
                ),
            )
            .into());
        }
    }
    cancel.check()
}

pub struct Output {
    stage: TempDir,
    destination: PathBuf,
}

impl Output {
    pub fn new(source: &Path, destination: &Path) -> io::Result<Self> {
        let invalid = |message| Error::new(ErrorKind::InvalidInput, message);
        let name = destination
            .file_name()
            .ok_or_else(|| invalid("expected a new directory name"))?;
        #[cfg(windows)]
        let parent = {
            let absolute = std::path::absolute(destination)?;
            let parent = absolute
                .parent()
                .ok_or_else(|| invalid("missing output parent"))?;
            for directory in parent.ancestors() {
                let metadata = directory.symlink_metadata()?;
                if !metadata.is_dir() || reparse_point(&metadata) {
                    return Err(invalid(
                        "output parent must be a real directory without symlinks",
                    ));
                }
            }
            dunce::canonicalize(parent)?
        };
        #[cfg(unix)]
        let mut parent = std::env::current_dir()?;
        #[cfg(unix)]
        for component in destination.parent().unwrap().components() {
            match component {
                Component::CurDir => continue,
                Component::ParentDir => {
                    parent.pop();
                }
                _ => {
                    parent.push(component);
                    if !parent.symlink_metadata()?.is_dir() {
                        return Err(invalid(
                            "output parent must be a real directory without symlinks",
                        ));
                    }
                }
            }
        }
        if crate::project::inside(&parent, source)? {
            return Err(invalid("output must be outside the source project"));
        }
        let destination = parent.join(name);
        if destination
            .to_str()
            .is_none_or(|s| cfg!(unix) && s.contains('\\'))
        {
            return Err(invalid("expected a UTF-8 output path without backslashes"));
        }
        match destination.symlink_metadata() {
            Ok(_) => {
                return Err(Error::new(
                    ErrorKind::AlreadyExists,
                    "output already exists",
                ))
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let stage = tempfile::Builder::new()
            .prefix(".sclk-")
            .tempdir_in(parent)?;
        Ok(Self { stage, destination })
    }

    pub fn path(&self) -> &Path {
        self.stage.path()
    }

    pub fn publish(self) -> io::Result<PathBuf> {
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::Storage::FileSystem::MoveFileW;
            let wide = |path: &Path| {
                path.as_os_str()
                    .encode_wide()
                    .chain([0])
                    .collect::<Vec<_>>()
            };
            let stage = wide(self.path());
            let target = wide(&self.destination);
            // Unlike std::fs::rename, MoveFileW never replaces an existing destination.
            if unsafe { MoveFileW(stage.as_ptr(), target.as_ptr()) } == 0 {
                return Err(Error::last_os_error());
            }
        }
        #[cfg(unix)]
        renameat_with(
            CWD,
            self.path(),
            CWD,
            &self.destination,
            RenameFlags::NOREPLACE,
        )?;
        let _ = self.stage.keep();
        Ok(self.destination)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    #[test]
    fn publication_never_replaces_a_concurrent_destination() {
        let root = tempfile::tempdir().unwrap();
        let dest = root.path().canonicalize().unwrap().join("copy");
        fs::create_dir(root.path().join("source")).unwrap();
        let output = Output::new(&root.path().join("source"), &dest).unwrap();
        let stage = output.path().to_owned();
        fs::write(stage.join("project.godot"), "").unwrap();
        fs::create_dir(&dest).unwrap();
        assert_eq!(
            output.publish().unwrap_err().kind(),
            ErrorKind::AlreadyExists
        );
        assert!(!stage.exists());
        assert!(dest.read_dir().unwrap().next().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn windows_snapshot_rejects_case_alias_and_omits_caches() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("Game 世界");
        let dest = root.path().join("backup");
        crate::workspace::init(&source).unwrap();
        fs::create_dir(source.join(".GODOT")).unwrap();
        fs::write(source.join("main.gd.uid"), b"uid").unwrap();
        let nested = root.path().join(r"GAME 世界\copy");
        assert!(Output::new(&source, &nested).is_err());
        crate::workspace::duplicate(&source, &dest).unwrap();
        assert!(!dest.join(".godot").exists());
        assert_eq!(fs::read(dest.join("main.gd.uid")).unwrap(), b"uid");
    }

    #[cfg(unix)]
    #[test]
    fn symlink_parent_cannot_redirect_output_into_source() {
        let root = tempfile::tempdir().unwrap();
        let alias = root.path().join("alias");
        symlink(root.path(), &alias).unwrap();
        assert!(Output::new(root.path(), &alias.join("copy")).is_err());
        assert!(!root.path().join("copy").exists());
    }
}
