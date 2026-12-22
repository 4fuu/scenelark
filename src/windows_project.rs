use std::fs::OpenOptions;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{GetLastError, SetLastError, ERROR_ALREADY_EXISTS};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS,
};
use windows_sys::Win32::System::Threading::CreateMutexW;

pub(super) type Lock = OwnedHandle;

pub(super) fn canonicalize(path: &Path) -> io::Result<PathBuf> {
    let path = dunce::canonicalize(path)?;
    if path.as_os_str().as_encoded_bytes().starts_with(br"\\?\") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Godot requires a non-verbatim Windows path",
        ));
    }
    Ok(path)
}

// Compare filesystem identities instead of spelling: Windows permits case aliases,
// junctions, short names and several drive letters for the same directory.
fn identity(path: &Path) -> io::Result<(u32, u64)> {
    let file = OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((
        info.dwVolumeSerialNumber,
        (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    ))
}

pub(crate) fn inside(path: &Path, root: &Path) -> io::Result<bool> {
    let root = identity(root)?;
    for ancestor in path.ancestors() {
        if identity(ancestor)? == root {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn lock_directory(root: &Path) -> Result<Lock, String> {
    let (volume, index) =
        identity(root).map_err(|err| format!("cannot identify project: {err}"))?;
    // The object's lifetime is the lock. Do not acquire a recursive, thread-owned mutex.
    let name: Vec<u16> = format!("Global\\sclk-{volume:x}-{index:x}\0")
        .encode_utf16()
        .collect();
    // CreateMutexW only reports ERROR_ALREADY_EXISTS for an existing object; it
    // does not clear a stale last-error value when it creates a new one.
    unsafe { SetLastError(0) };
    let raw = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if raw.is_null() {
        return Err(format!(
            "cannot lock project directory: {}",
            io::Error::last_os_error()
        ));
    }
    let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let lock = unsafe { OwnedHandle::from_raw_handle(raw) };
    if exists {
        return Err(format!(
            "project is locked by another process: {}",
            root.display()
        ));
    }
    Ok(lock)
}
