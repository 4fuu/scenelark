use std::env;
use std::path::PathBuf;
use tokio::process::Command;

pub fn editor() -> Result<PathBuf, String> {
    let name = match env::var_os("GODOT_BIN").filter(|value| !value.is_empty()) {
        Some(name) => name,
        None => match crate::installer::managed()? {
            Some(path) => return Ok(path),
            None => "godot".into(),
        },
    };
    let path = which::which(&name).map_err(|_| {
        format!(
            "Godot binary not found: {} (set GODOT_BIN or add it to PATH)",
            name.to_string_lossy()
        )
    })?;
    #[cfg(windows)]
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return Err("set GODOT_BIN to the native Windows Godot editor .exe".into());
    }
    Ok(path)
}

pub fn command(render: bool) -> Result<Command, String> {
    let godot = editor()?;
    let mut command = if render && cfg!(target_os = "linux") {
        let xvfb = which::which("xvfb-run").map_err(|_| "--render requires xvfb-run in PATH")?;
        let mut wrapper = Command::new(xvfb);
        wrapper
            .arg("-a")
            .arg(godot)
            .args([
                "--display-driver",
                "x11",
                "--rendering-method",
                "gl_compatibility",
                "--rendering-driver",
                "opengl3",
                "--audio-driver",
                "Dummy",
            ])
            .env("LIBGL_ALWAYS_SOFTWARE", "1");
        wrapper
    } else if render {
        let mut window = Command::new(godot);
        window.args([
            "--rendering-method",
            "gl_compatibility",
            "--audio-driver",
            "Dummy",
        ]);
        window
    } else {
        let mut headless = Command::new(godot);
        headless.arg("--headless");
        headless
    };
    for (name, _) in env::vars_os() {
        let bytes = name.as_encoded_bytes();
        if bytes.starts_with(b"SCLK_")
            || (cfg!(windows)
                && bytes
                    .get(..5)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"SCLK_")))
        {
            command.env_remove(name);
        }
    }
    Ok(command)
}
