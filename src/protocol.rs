use std::fs::OpenOptions;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use serde_json::Value;

pub fn read_result(path: &Path) -> Result<String, String> {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    options.custom_flags(libc::O_NONBLOCK);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(
            windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT
                | windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS,
        );
    }
    let mut file = options.read(true).open(path).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            "result file was not written".to_owned()
        } else {
            format!("cannot read result file: {err}")
        }
    })?;

    let metadata = file
        .metadata()
        .map_err(|err| format!("cannot read result file: {err}"))?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes()
            & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
            != 0
        {
            return Err("result file is not a regular file".to_owned());
        }
    }
    if !metadata.is_file() {
        return Err("result file is not a regular file".to_owned());
    }

    let mut raw = Vec::new();
    file.read_to_end(&mut raw)
        .map_err(|err| format!("cannot read result file: {err}"))?;

    let text =
        String::from_utf8(raw).map_err(|err| format!("result file is not valid UTF-8: {err}"))?;

    let value: Value = serde_json::from_str(&text)
        .map_err(|err| format!("result file is not valid JSON: {err}"))?;
    let object = value
        .as_object()
        .ok_or_else(|| "result must be a JSON object".to_owned())?;

    match object.get("ok") {
        Some(Value::Bool(true)) => Ok(text.trim().to_owned()),
        Some(Value::Bool(false)) => match object.get("error") {
            Some(Value::String(detail)) if !detail.is_empty() => Err(detail.clone()),
            _ => Err("script reported ok:false".to_owned()),
        },
        _ => Err("result must have boolean ok:true".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    use tempfile::tempdir;

    fn write_result(dir: &Path, name: &str, content: &[u8]) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn returns_trimmed_original_json() {
        let dir = tempdir().unwrap();
        let payload =
            "{\n  \"z\": 1.00,\n  \"ok\": true,\n  \"a\": 1e400,\n  \"text\": \"héllo 世界\"\n}";
        let path = write_result(
            dir.path(),
            "result.json",
            format!("\n\t {payload} \r\n").as_bytes(),
        );
        assert_eq!(read_result(&path).unwrap(), payload);
    }

    #[test]
    fn rejects_invalid_result_files() {
        let dir = tempdir().unwrap();
        let cases: &[(&str, &[u8], &str)] = &[
            ("empty", b"", "JSON"),
            ("malformed", b"{\"ok\":true", "JSON"),
            ("array", b"[]", "object"),
            ("string", b"\"ok\"", "object"),
            ("null", b"null", "object"),
            ("missing_ok", b"{}", "ok:true"),
            ("truthy_ok", b"{\"ok\":1}", "ok:true"),
            ("string_ok", b"{\"ok\":\"true\"}", "ok:true"),
            (
                "ok_false",
                b"{\"ok\":false,\"error\":\"script refused\"}",
                "script refused",
            ),
            ("ok_false_without_error", b"{\"ok\":false}", "ok:false"),
            (
                "ok_false_empty_error",
                b"{\"ok\":false,\"error\":\"\"}",
                "ok:false",
            ),
            ("trailing", b"{\"ok\":true} trailing", "JSON"),
            ("nan", b"{\"ok\":true,\"n\":NaN}", "JSON"),
            ("bad_utf8", &[0xff, 0xfe, 0x7b, 0x7d], "UTF-8"),
        ];
        for (name, content, needle) in cases {
            let path = write_result(dir.path(), name, content);
            let error = read_result(&path).unwrap_err();
            assert!(error.contains(needle), "{name}: {error}");
        }
    }

    #[test]
    fn reports_missing_result_file() {
        let dir = tempdir().unwrap();
        let error = read_result(&dir.path().join("missing.json")).unwrap_err();
        assert!(error.contains("result"), "{error}");
    }

    #[test]
    fn rejects_directory_result_file() {
        let dir = tempdir().unwrap();
        let error = read_result(dir.path()).unwrap_err();
        assert!(error.contains("regular file"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn rejects_special_files_without_blocking() {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let dir = tempdir().unwrap();
        let fifo = dir.path().join("result.fifo");
        let path = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        let created = unsafe { libc::mkfifo(path.as_ptr(), 0o600) };
        assert_eq!(created, 0);

        let error = read_result(&fifo).unwrap_err();
        assert!(error.contains("regular file"), "{error}");

        let link = dir.path().join("link.fifo");
        std::os::unix::fs::symlink(&fifo, &link).unwrap();
        let error = read_result(&link).unwrap_err();
        assert!(error.contains("regular file"), "{error}");

        let error = read_result(dir.path()).unwrap_err();
        assert!(error.contains("result"), "{error}");
    }
}
