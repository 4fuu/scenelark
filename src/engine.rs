use std::env;
use std::path::PathBuf;
use tokio::process::Command;

fn editor() -> Result<PathBuf, String> {
    let name = env::var_os("GODOT_BIN")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "godot".into());
    which::which(&name).map_err(|_| {
        format!(
            "Godot binary not found: {} (set GODOT_BIN or add it to PATH)",
            name.to_string_lossy()
        )
    })
}

pub fn command(render: bool) -> Result<Command, String> {
    let godot = editor()?;
    let mut command = if render {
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
    } else {
        let mut headless = Command::new(godot);
        headless.arg("--headless");
        headless
    };
    for (name, _) in env::vars_os() {
        if name.as_encoded_bytes().starts_with(b"SCLK_") {
            command.env_remove(name);
        }
    }
    Ok(command)
}
