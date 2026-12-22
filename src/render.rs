use std::env;
use std::path::Path;
use std::time::Duration;

use clap::ValueEnum;
use serde_json::{json, Value};
use tokio::process::Command;

use crate::supervisor::Failure;

const RENDER_ARGS: [&str; 6] = [
    "--rendering-method",
    "gl_compatibility",
    "--rendering-driver",
    "opengl3",
    "--audio-driver",
    "Dummy",
];

const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const PROBE_RESULT_ENV: &str = "SCENELARK_RENDER_PROBE_RESULT";
const PROBE_PREFIX: &str = "scenelark-render-probe-";

const PROBE_PROJECT: &str = r#"config_version=5

[application]
config/name="Scenelark Render Probe"

[rendering]
renderer/rendering_method="gl_compatibility"
"#;

const PROBE_FONTCONFIG: &str = r#"<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<fontconfig>
  <cachedir>/nonexistent</cachedir>
</fontconfig>
"#;

const PROBE_SCRIPT: &str = r#"extends SceneTree

func _initialize() -> void:
	var result_path := OS.get_environment("SCENELARK_RENDER_PROBE_RESULT")
	var data := {
		"ok": false,
		"error": "",
		"adapter": RenderingServer.get_video_adapter_name(),
		"vendor": RenderingServer.get_video_adapter_vendor(),
		"adapter_type": RenderingServer.get_video_adapter_type(),
		"version": RenderingServer.get_video_adapter_api_version(),
		"driver": RenderingServer.get_current_rendering_driver_name(),
		"method": RenderingServer.get_current_rendering_method(),
		"display_server": DisplayServer.get_name(),
		"display": OS.get_environment("DISPLAY"),
		"frame": [],
	}
	var frame_ok := false
	for _attempt in range(10):
		await process_frame
		await RenderingServer.frame_post_draw
		var texture := get_root().get_texture()
		if texture != null:
			var image := texture.get_image()
			if image != null and image.get_width() > 0 and image.get_height() > 0:
				var pixel := image.get_pixel(0, 0)
				data["frame"] = [image.get_width(), image.get_height()]
				data["pixel"] = [pixel.r, pixel.g, pixel.b, pixel.a]
				frame_ok = true
				break
	if frame_ok:
		data["ok"] = true
	else:
		data["error"] = "could not read a rendered frame from the OpenGL window"
	if result_path != "":
		var file := FileAccess.open(result_path, FileAccess.WRITE)
		if file != null:
			file.store_string(JSON.stringify(data))
			file.close()
		else:
			push_error("cannot write render probe result")
	quit(0 if data["ok"] else 1)
"#;

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
pub enum Renderer {
    #[default]
    Auto,
    Gpu,
    Software,
}

impl Renderer {
    fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Gpu => "gpu",
            Self::Software => "software",
        }
    }
}

pub async fn select(
    editor: &Path,
    requested: Renderer,
    project: Option<&Path>,
) -> Result<(Option<Command>, Value), Failure> {
    if matches!(requested, Renderer::Software) {
        #[cfg(target_os = "linux")]
        {
            return select_linux_software(
                editor,
                requested,
                project,
                NativeProbe::default(),
                false,
                None,
            )
            .await;
        }
        #[cfg(not(target_os = "linux"))]
        {
            return Err(Failure::Error(
                "software rendering is not available on this platform: Xvfb and Mesa software OpenGL are Linux-only; use --renderer auto or gpu with a graphical session".into(),
            ));
        }
    }
    #[cfg(target_os = "linux")]
    if !has_display() {
        return match requested {
            Renderer::Gpu => Err(Failure::Error(
                "GPU rendering requires an available display (DISPLAY or WAYLAND_DISPLAY is not set); use --renderer software or auto".into(),
            )),
            Renderer::Auto => {
                select_linux_software(
                    editor,
                    requested,
                    project,
                    NativeProbe::default(),
                    true,
                    Some("no display available (DISPLAY and WAYLAND_DISPLAY are unset); using Xvfb with Mesa software OpenGL"),
                )
                .await
            }
            Renderer::Software => unreachable!(),
        };
    }
    match probe(editor, PROBE_TIMEOUT, None, project).await {
        Ok(report) => {
            let native = NativeProbe {
                attempted: true,
                ok: true,
                error: None,
                adapter: nonempty_adapter(&report.adapter),
            };
            let kind = classify_adapter(&report);
            match requested {
                Renderer::Gpu => {
                    if kind == AdapterKind::Hardware {
                        let command = native_command(editor);
                        let diagnostics = diagnostics_for(
                            requested,
                            &report,
                            "native",
                            &native,
                            false,
                            None,
                            platform_limitations(),
                        );
                        Ok((Some(command), diagnostics))
                    } else {
                        let reason = probe_hardware_ok(&report).err().unwrap_or_default();
                        let diagnostics = diagnostics_rejected(
                            requested,
                            &report,
                            "native",
                            &native,
                            &format!("GPU rendering rejected: {reason}"),
                            platform_limitations(),
                        );
                        Ok((None, diagnostics))
                    }
                }
                Renderer::Auto => {
                    let mut extra = platform_limitations().to_vec();
                    let mut fallback_used = false;
                    let mut fallback_reason = None;
                    match kind {
                        AdapterKind::Hardware => {}
                        AdapterKind::Software => {
                            fallback_used = true;
                            fallback_reason = Some(format!(
                                "software renderer detected: {}; reusing the native software OpenGL window",
                                describe_adapter(&report)
                            ));
                            if cfg!(not(target_os = "linux")) {
                                extra.push(
                                    "software rendering on the native window is not forced and depends on the system OpenGL driver",
                                );
                            }
                        }
                        AdapterKind::Unknown => {
                            fallback_used = true;
                            fallback_reason = Some(format!(
                                "unknown OpenGL adapter: {}; using the native window without claiming GPU acceleration",
                                describe_adapter(&report)
                            ));
                            if cfg!(not(target_os = "linux")) {
                                extra.push(
                                    "software rendering on the native window is not forced and depends on the system OpenGL driver",
                                );
                            }
                        }
                    }
                    let command = native_command(editor);
                    let diagnostics = diagnostics_for(
                        requested,
                        &report,
                        "native",
                        &native,
                        fallback_used,
                        fallback_reason.as_deref(),
                        &extra,
                    );
                    Ok((Some(command), diagnostics))
                }
                Renderer::Software => unreachable!(),
            }
        }
        Err(ProbeFailure::Interrupted(signum)) => Err(Failure::Interrupted(signum)),
        Err(ProbeFailure::Failed(message)) => {
            if matches!(requested, Renderer::Gpu) {
                return Err(Failure::Error(gpu_probe_failure_message(
                    cfg!(target_os = "linux"),
                    &message,
                )));
            }
            let native = NativeProbe {
                attempted: true,
                ok: false,
                error: Some(message.clone()),
                adapter: None,
            };
            #[cfg(target_os = "linux")]
            {
                select_linux_software(
                    editor,
                    requested,
                    project,
                    native,
                    true,
                    Some(&format!(
                        "hardware OpenGL probe failed: {message}; using Xvfb with Mesa software OpenGL"
                    )),
                )
                .await
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = native;
                Err(Failure::Error(nonlinux_auto_probe_failure_message(
                    &message,
                )))
            }
        }
    }
}

#[cfg(target_os = "linux")]
async fn select_linux_software(
    editor: &Path,
    requested: Renderer,
    project: Option<&Path>,
    native: NativeProbe,
    fallback_used: bool,
    fallback_reason: Option<&str>,
) -> Result<(Option<Command>, Value), Failure> {
    let xvfb = match xvfb_run() {
        Ok(xvfb) => xvfb,
        Err(Failure::Error(message)) => {
            return Err(Failure::Error(match fallback_reason {
                Some(reason) => format!("{reason}; software fallback unavailable: {message}"),
                None => message,
            }));
        }
        Err(other) => return Err(other),
    };
    let report = match probe(editor, PROBE_TIMEOUT, Some(&xvfb), project).await {
        Ok(report) => report,
        Err(ProbeFailure::Interrupted(signum)) => return Err(Failure::Interrupted(signum)),
        Err(ProbeFailure::Failed(message)) => {
            return Err(Failure::Error(match fallback_reason {
                Some(reason) => format!("{reason}; software rendering probe failed: {message}"),
                None => format!("software rendering probe failed: {message}"),
            }));
        }
    };
    let command = software_command_with_xvfb(&xvfb, editor);
    if matches!(requested, Renderer::Software) && classify_adapter(&report) != AdapterKind::Software
    {
        let reason = software_probe_ok(&report).err().unwrap_or_default();
        let diagnostics = diagnostics_rejected(
            requested,
            &report,
            "xvfb",
            &native,
            &format!("software rendering rejected: {reason}"),
            &[],
        );
        return Ok((None, diagnostics));
    }
    let diagnostics = diagnostics_for(
        requested,
        &report,
        "xvfb",
        &native,
        fallback_used,
        fallback_reason,
        &[],
    );
    Ok((Some(command), diagnostics))
}

#[cfg(target_os = "linux")]
fn xvfb_run() -> Result<std::path::PathBuf, Failure> {
    which::which("xvfb-run")
        .map_err(|_| Failure::Error("--render requires xvfb-run in PATH".into()))
}

#[cfg(target_os = "linux")]
fn has_display() -> bool {
    ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .any(|name| env::var_os(name).is_some_and(|value| !value.is_empty()))
}

fn native_command(editor: &Path) -> Command {
    let mut command = Command::new(editor);
    command.args(RENDER_ARGS);
    crate::engine::clear_sclk_env(&mut command);
    command
}

fn software_command_with_xvfb(xvfb: &Path, editor: &Path) -> Command {
    let mut command = Command::new(xvfb);
    command
        .arg("-a")
        .arg(editor)
        .args(["--display-driver", "x11"])
        .args(RENDER_ARGS);
    command.env("LIBGL_ALWAYS_SOFTWARE", "1");
    crate::engine::clear_sclk_env(&mut command);
    command
}

fn gpu_probe_failure_message(linux: bool, message: &str) -> String {
    if linux {
        format!("GPU rendering probe failed: {message}; use --renderer software or auto")
    } else {
        format!(
            "GPU rendering probe failed: {message}; run in a graphical session with working OpenGL drivers"
        )
    }
}

#[cfg(any(not(target_os = "linux"), test))]
fn nonlinux_auto_probe_failure_message(message: &str) -> String {
    format!(
        "rendering is unavailable on this platform: native OpenGL probe failed: {message}; a graphical session with working OpenGL support is required"
    )
}

fn platform_limitations() -> &'static [&'static str] {
    #[cfg(target_os = "linux")]
    {
        &[]
    }
    #[cfg(not(target_os = "linux"))]
    {
        &[
            "native window requires a graphical session",
            "Xvfb/Mesa software fallback is Linux-only; --renderer software is unavailable on this platform",
        ]
    }
}

fn base_diag(requested: Renderer, mode: &str, backend: &str) -> Value {
    json!({
        "requested": requested.as_str(),
        "mode": mode,
        "backend": backend,
        "display": null,
        "adapter": null,
        "adapter_vendor": null,
        "adapter_version": null,
        "adapter_api": null,
        "adapter_type": null,
        "software": null,
        "probe_attempted": false,
        "probe_ok": false,
        "probe_error": null,
        "native_probe_attempted": false,
        "native_probe_ok": false,
        "native_probe_error": null,
        "native_adapter": null,
        "fallback_used": false,
        "fallback_reason": null,
        "rendering_method": "gl_compatibility",
        "rendering_driver": "opengl3",
        "audio_driver": "Dummy",
        "frame": null,
        "display_server": null,
        "limitations": [],
    })
}

#[derive(Debug, Clone)]
struct ProbeReport {
    adapter: String,
    vendor: String,
    version: String,
    adapter_type: Option<i64>,
    driver: String,
    display_server: String,
    display: Option<String>,
    frame: (u64, u64),
}

#[derive(Debug, Clone, Default)]
struct NativeProbe {
    attempted: bool,
    ok: bool,
    error: Option<String>,
    adapter: Option<String>,
}

#[derive(Debug)]
enum ProbeFailure {
    Interrupted(i32),
    Failed(String),
}

fn nonempty_adapter(adapter: &str) -> Option<String> {
    let trimmed = adapter.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AdapterKind {
    Hardware,
    Software,
    Unknown,
}

fn is_software_adapter(name: &str, vendor: &str, adapter_type: Option<i64>) -> bool {
    const PATTERNS: &[&str] = &[
        "llvmpipe",
        "softpipe",
        "swrast",
        "lavapipe",
        "swiftshader",
        "software",
        "microsoft basic render driver",
        "warp",
        "gdi generic",
    ];
    if adapter_type == Some(4) {
        return true;
    }
    let combined = format!("{name}\n{vendor}").to_ascii_lowercase();
    PATTERNS.iter().any(|pattern| combined.contains(pattern))
}

fn contains_word(haystack: &str, word: &str) -> bool {
    haystack.match_indices(word).any(|(start, matched)| {
        let before_ok = haystack[..start]
            .chars()
            .next_back()
            .is_none_or(|character| !character.is_ascii_alphanumeric());
        let end = start + matched.len();
        let after_ok = haystack[end..]
            .chars()
            .next()
            .is_none_or(|character| !character.is_ascii_alphanumeric());
        before_ok && after_ok
    })
}

fn is_virtual_adapter(name: &str, vendor: &str) -> bool {
    const VIRTUAL: &[&str] = &[
        "vmware",
        "virgl",
        "virtio",
        "svga",
        "virtualbox",
        "vbox",
        "qemu",
        "bochs",
        "hyper-v",
        "paravirtual",
    ];
    let combined = format!("{name}\n{vendor}").to_ascii_lowercase();
    VIRTUAL.iter().any(|token| contains_word(&combined, token))
}

fn has_hardware_evidence(name: &str, vendor: &str) -> bool {
    const NAMES: &[&str] = &[
        "nvidia",
        "geforce",
        "quadro",
        "tesla",
        "rtx",
        "gtx",
        "radeon",
        "firepro",
        "firegl",
        "instinct",
        "amd",
        "intel",
        "iris",
        "arc",
        "apple",
        "qualcomm",
        "adreno",
        "mali",
        "powervr",
        "imagination",
        "videocore",
        "vivante",
        "xclipse",
    ];
    let name = name.trim().to_ascii_lowercase();
    if name.is_empty() || is_virtual_adapter(&name, vendor) {
        return false;
    }
    NAMES.iter().any(|token| contains_word(&name, token))
}

fn classify_adapter(report: &ProbeReport) -> AdapterKind {
    let name = report.adapter.trim();
    let vendor = report.vendor.trim();
    if is_software_adapter(name, vendor, report.adapter_type) {
        return AdapterKind::Software;
    }
    match report.adapter_type {
        Some(0..=3) if has_hardware_evidence(name, vendor) => AdapterKind::Hardware,
        _ => AdapterKind::Unknown,
    }
}

fn describe_adapter(report: &ProbeReport) -> String {
    let name = report.adapter.trim();
    let vendor = report.vendor.trim();
    match (name.is_empty(), vendor.is_empty()) {
        (false, false) => format!("{name} ({vendor})"),
        (false, true) => name.to_string(),
        (true, false) => format!("unknown adapter ({vendor})"),
        (true, true) => "unknown adapter".to_string(),
    }
}

fn probe_hardware_ok(report: &ProbeReport) -> Result<(), String> {
    match classify_adapter(report) {
        AdapterKind::Hardware => Ok(()),
        AdapterKind::Software => Err(format!(
            "software renderer detected: {}",
            describe_adapter(report)
        )),
        AdapterKind::Unknown => {
            if report.adapter.trim().is_empty() {
                Err("OpenGL probe reported no adapter name".into())
            } else {
                Err(format!(
                    "unknown OpenGL adapter: {}",
                    describe_adapter(report)
                ))
            }
        }
    }
}

#[cfg(any(target_os = "linux", test))]
fn software_probe_ok(report: &ProbeReport) -> Result<(), String> {
    match classify_adapter(report) {
        AdapterKind::Software => Ok(()),
        AdapterKind::Hardware => Err(format!(
            "software OpenGL probe reported a non-software adapter: {}",
            describe_adapter(report)
        )),
        AdapterKind::Unknown => {
            if report.adapter.trim().is_empty() {
                Err("software OpenGL probe reported no adapter name".into())
            } else {
                Err(format!(
                    "software OpenGL probe reported an unknown adapter: {}",
                    describe_adapter(report)
                ))
            }
        }
    }
}

fn fill_probe(diagnostics: &mut Value, report: &ProbeReport) {
    diagnostics["adapter"] = json!(report.adapter.as_str());
    diagnostics["adapter_vendor"] = json!(report.vendor.as_str());
    diagnostics["adapter_version"] = json!(report.version.as_str());
    diagnostics["adapter_api"] = json!(report.driver.as_str());
    diagnostics["adapter_type"] = json!(report.adapter_type);
    diagnostics["software"] = match classify_adapter(report) {
        AdapterKind::Hardware => json!(false),
        AdapterKind::Software => json!(true),
        AdapterKind::Unknown => Value::Null,
    };
    diagnostics["frame"] = json!([report.frame.0, report.frame.1]);
    diagnostics["display_server"] = json!(report.display_server.as_str());
}

fn fill_native_probe(diagnostics: &mut Value, native: &NativeProbe) {
    diagnostics["native_probe_attempted"] = json!(native.attempted);
    diagnostics["native_probe_ok"] = json!(native.ok);
    diagnostics["native_probe_error"] = json!(native.error.as_deref());
    diagnostics["native_adapter"] = json!(native.adapter.as_deref());
}

fn diagnostics_for(
    requested: Renderer,
    report: &ProbeReport,
    backend: &str,
    native: &NativeProbe,
    fallback_used: bool,
    fallback_reason: Option<&str>,
    extra_limitations: &[&str],
) -> Value {
    let kind = classify_adapter(report);
    let mode = match kind {
        AdapterKind::Hardware => "gpu",
        AdapterKind::Software => "software",
        AdapterKind::Unknown => "unknown",
    };
    let mut diagnostics = base_diag(requested, mode, backend);
    diagnostics["probe_attempted"] = json!(true);
    diagnostics["probe_ok"] = json!(true);
    diagnostics["probe_error"] = Value::Null;
    diagnostics["fallback_used"] = json!(fallback_used);
    diagnostics["fallback_reason"] = json!(fallback_reason);
    let mut limitations: Vec<&str> = Vec::new();
    match kind {
        AdapterKind::Hardware => {}
        AdapterKind::Software => {
            if backend == "native" {
                limitations
                    .push("software renderer detected on the native display; GPU acceleration is unavailable");
            } else {
                limitations.push(
                    "software rendering uses Xvfb with Mesa software OpenGL (llvmpipe/softpipe); GPU acceleration is unavailable",
                );
            }
        }
        AdapterKind::Unknown => limitations.push(
            "OpenGL adapter could not be identified as hardware or software; GPU acceleration is not promised",
        ),
    }
    for limitation in extra_limitations {
        if !limitations.contains(limitation) {
            limitations.push(limitation);
        }
    }
    diagnostics["limitations"] = json!(limitations);
    fill_probe(&mut diagnostics, report);
    if backend == "native" {
        diagnostics["display"] = json!(report.display.as_deref());
    }
    fill_native_probe(&mut diagnostics, native);
    diagnostics
}

fn diagnostics_rejected(
    requested: Renderer,
    report: &ProbeReport,
    backend: &str,
    native: &NativeProbe,
    probe_error: &str,
    extra_limitations: &[&str],
) -> Value {
    let mut diagnostics = base_diag(requested, "none", backend);
    diagnostics["probe_attempted"] = json!(true);
    diagnostics["probe_ok"] = json!(true);
    diagnostics["probe_error"] = json!(probe_error);
    diagnostics["limitations"] = json!(extra_limitations);
    fill_probe(&mut diagnostics, report);
    if backend == "native" {
        diagnostics["display"] = json!(report.display.as_deref());
    }
    fill_native_probe(&mut diagnostics, native);
    diagnostics
}

fn parse_probe_report(value: &Value) -> Result<ProbeReport, String> {
    let ok = value.get("ok").and_then(Value::as_bool).unwrap_or(false);
    if !ok {
        let error = value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        return Err(if error.is_empty() {
            "probe did not report success".to_string()
        } else {
            error.to_string()
        });
    }
    let method = required_text(value, "method")?;
    let driver = required_text(value, "driver")?;
    let display_server = required_text(value, "display_server")?;
    if !method.eq_ignore_ascii_case("gl_compatibility") {
        return Err(format!(
            "probe used rendering method {method:?}, expected gl_compatibility"
        ));
    }
    if !driver.to_ascii_lowercase().starts_with("opengl3") {
        return Err(format!(
            "probe used rendering driver {driver:?}, expected opengl3"
        ));
    }
    if display_server.eq_ignore_ascii_case("headless") {
        return Err("probe ran with the headless display server".into());
    }
    let frame = value
        .get("frame")
        .and_then(Value::as_array)
        .ok_or_else(|| "probe did not report a rendered frame".to_string())?;
    if frame.len() != 2 {
        return Err("probe reported a malformed rendered frame".into());
    }
    let width = frame[0]
        .as_u64()
        .ok_or_else(|| "probe reported a malformed rendered frame".to_string())?;
    let height = frame[1]
        .as_u64()
        .ok_or_else(|| "probe reported a malformed rendered frame".to_string())?;
    if width == 0 || height == 0 {
        return Err("probe reported an empty rendered frame".into());
    }
    let display = text(value, "display");
    Ok(ProbeReport {
        adapter: text(value, "adapter"),
        vendor: text(value, "vendor"),
        version: text(value, "version"),
        adapter_type: value.get("adapter_type").and_then(Value::as_i64),
        driver,
        display_server,
        display: if display.trim().is_empty() {
            None
        } else {
            Some(display)
        },
        frame: (width, height),
    })
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn required_text(value: &Value, key: &str) -> Result<String, String> {
    let text = text(value, key);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        Err(format!("probe result is missing {key}"))
    } else {
        Ok(trimmed.to_string())
    }
}

fn read_probe_error(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let error = value.get("error").and_then(Value::as_str)?.trim();
    if error.is_empty() {
        None
    } else {
        Some(error.to_string())
    }
}

fn godot_path(path: &Path) -> Result<String, String> {
    let path = path
        .to_str()
        .ok_or_else(|| "render probe path is not UTF-8".to_string())?;
    #[cfg(windows)]
    return Ok(path.trim_start_matches(r"\\?\").replace('\\', "/"));
    #[cfg(not(windows))]
    Ok(path.to_string())
}

fn preserve_xauthority(command: &mut Command) {
    if env::var_os("XAUTHORITY").is_some_and(|value| !value.is_empty()) {
        return;
    }
    if let Some(home) = env::var_os("HOME").filter(|value| !value.is_empty()) {
        let authority = Path::new(&home).join(".Xauthority");
        if authority.is_file() {
            command.env("XAUTHORITY", authority);
        }
    }
}

async fn probe(
    editor: &Path,
    timeout: Duration,
    software: Option<&Path>,
    project: Option<&Path>,
) -> Result<ProbeReport, ProbeFailure> {
    let temp = match project {
        Some(root) => {
            crate::project::Project::scratch_for(root, PROBE_PREFIX).map_err(|error| {
                ProbeFailure::Failed(format!("cannot create render probe directory: {error}"))
            })?
        }
        None => tempfile::Builder::new()
            .prefix(PROBE_PREFIX)
            .tempdir()
            .map_err(|error| {
                ProbeFailure::Failed(format!("cannot create render probe directory: {error}"))
            })?,
    };
    let root = temp.path();
    let project = root.join("project");
    let home = root.join("home");
    let data = home.join("data");
    let config = home.join("config");
    let cache = home.join("cache");
    let state = home.join("state");
    let tmp = root.join("tmp");
    for directory in [&project, &home, &data, &config, &cache, &state, &tmp] {
        std::fs::create_dir_all(directory).map_err(|error| {
            ProbeFailure::Failed(format!(
                "cannot prepare render probe directory {}: {error}",
                directory.display()
            ))
        })?;
    }
    std::fs::write(project.join("project.godot"), PROBE_PROJECT).map_err(|error| {
        ProbeFailure::Failed(format!("cannot write render probe project: {error}"))
    })?;
    let script_path = root.join("probe.gd");
    std::fs::write(&script_path, PROBE_SCRIPT).map_err(|error| {
        ProbeFailure::Failed(format!("cannot write render probe script: {error}"))
    })?;
    let fontconfig_path = root.join("fonts.conf");
    std::fs::write(&fontconfig_path, PROBE_FONTCONFIG).map_err(|error| {
        ProbeFailure::Failed(format!("cannot write render probe fontconfig: {error}"))
    })?;
    let fontconfig_arg = godot_path(&fontconfig_path).map_err(ProbeFailure::Failed)?;
    let result_path = root.join("result.json");
    let script_arg = godot_path(&script_path).map_err(ProbeFailure::Failed)?;
    let result_arg = godot_path(&result_path).map_err(ProbeFailure::Failed)?;

    let mut command = if let Some(xvfb) = software {
        software_command_with_xvfb(xvfb, editor)
    } else {
        native_command(editor)
    };
    command
        .current_dir(&project)
        .args(["--path", ".", "--script"])
        .arg(&script_arg);
    // HOME is isolated below; keep the default X11 authority file reachable.
    preserve_xauthority(&mut command);
    command
        .env(PROBE_RESULT_ENV, &result_arg)
        .env("HOME", &home)
        .env("XDG_DATA_HOME", &data)
        .env("XDG_CONFIG_HOME", &config)
        .env("XDG_CACHE_HOME", &cache)
        .env("XDG_STATE_HOME", &state)
        .env("TMPDIR", &tmp)
        .env("MESA_SHADER_CACHE_DISABLE", "true")
        .env("FONTCONFIG_FILE", &fontconfig_arg);
    #[cfg(windows)]
    command
        .env("TEMP", &tmp)
        .env("TMP", &tmp)
        .env("APPDATA", &home)
        .env("LOCALAPPDATA", &home);

    match crate::supervisor::execute(command, timeout).await {
        Ok(()) => {}
        Err(Failure::Interrupted(signum)) => return Err(ProbeFailure::Interrupted(signum)),
        Err(Failure::Error(message)) => {
            let detail = read_probe_error(&result_path);
            return Err(ProbeFailure::Failed(match detail {
                Some(detail) if !detail.is_empty() && !message.contains(&detail) => {
                    format!("{message}: {detail}")
                }
                _ => message,
            }));
        }
    }
    let text = std::fs::read_to_string(&result_path).map_err(|error| {
        ProbeFailure::Failed(format!("render probe did not write a result: {error}"))
    })?;
    let value: Value = serde_json::from_str(&text).map_err(|error| {
        ProbeFailure::Failed(format!("render probe returned invalid JSON: {error}"))
    })?;
    parse_probe_report(&value).map_err(ProbeFailure::Failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renderer_defaults_to_auto_and_uses_clap_names() {
        assert!(matches!(Renderer::default(), Renderer::Auto));
        assert_eq!(Renderer::Auto.as_str(), "auto");
        assert_eq!(Renderer::Gpu.as_str(), "gpu");
        assert_eq!(Renderer::Software.as_str(), "software");
        for (renderer, expected) in [
            (Renderer::Auto, "auto"),
            (Renderer::Gpu, "gpu"),
            (Renderer::Software, "software"),
        ] {
            let value = renderer
                .to_possible_value()
                .expect("renderer has a clap value");
            assert_eq!(value.get_name(), expected);
        }
    }

    #[test]
    fn detects_software_renderers_by_adapter_name_vendor_type_and_warp() {
        for (name, vendor, adapter_type) in [
            ("llvmpipe (LLVM 19.1.7, 256 bits)", "Mesa", Some(0)),
            ("softpipe", "Mesa", Some(0)),
            ("swrast", "Mesa", Some(0)),
            ("lavapipe (LLVM 19.1.7)", "Mesa", Some(0)),
            ("Google SwiftShader", "Google", Some(2)),
            ("Microsoft Basic Render Driver", "Microsoft", Some(2)),
            ("D3D11 WARP", "Microsoft", Some(2)),
            ("Software Rasterizer", "", Some(1)),
            ("GDI Generic", "Microsoft Corporation", Some(0)),
            ("NVIDIA GeForce RTX 4090", "NVIDIA Corporation", Some(4)),
        ] {
            assert!(
                is_software_adapter(name, vendor, adapter_type),
                "expected software adapter: {name} / {vendor} / {adapter_type:?}"
            );
        }
        for (name, vendor, adapter_type) in [
            ("NVIDIA GeForce RTX 4090", "NVIDIA Corporation", Some(2)),
            ("AMD Radeon RX 7900 XTX", "AMD", Some(2)),
            ("Intel(R) UHD Graphics 770", "Intel", Some(1)),
            ("Apple M3 Max", "Apple", Some(1)),
            ("Mesa Intel(R) Iris(R) Xe Graphics", "Intel", Some(0)),
        ] {
            assert!(
                !is_software_adapter(name, vendor, adapter_type),
                "expected hardware adapter: {name} / {vendor} / {adapter_type:?}"
            );
        }
    }

    fn report_with(adapter: &str, vendor: &str, adapter_type: Option<i64>) -> ProbeReport {
        ProbeReport {
            adapter: adapter.into(),
            vendor: vendor.into(),
            version: "4.6".into(),
            adapter_type,
            driver: "opengl3".into(),
            display_server: "X11".into(),
            display: Some(":0".into()),
            frame: (640, 360),
        }
    }

    #[test]
    fn classifies_cpu_warp_and_known_software_first_then_hardware_evidence() {
        assert_eq!(
            classify_adapter(&report_with(
                "NVIDIA GeForce RTX 4090",
                "NVIDIA Corporation",
                Some(4)
            )),
            AdapterKind::Software
        );
        assert_eq!(
            classify_adapter(&report_with("D3D11 WARP", "Microsoft", Some(2))),
            AdapterKind::Software
        );
        assert_eq!(
            classify_adapter(&report_with(
                "GDI Generic",
                "Microsoft Corporation",
                Some(0)
            )),
            AdapterKind::Software
        );
        assert_eq!(
            classify_adapter(&report_with(
                "llvmpipe (LLVM 19.1.7, 256 bits)",
                "Mesa",
                Some(0)
            )),
            AdapterKind::Software
        );
        assert_eq!(
            classify_adapter(&report_with(
                "NVIDIA GeForce RTX 4090",
                "NVIDIA Corporation",
                Some(0)
            )),
            AdapterKind::Hardware
        );
        assert_eq!(
            classify_adapter(&report_with(
                "NVIDIA GeForce RTX 4090",
                "NVIDIA Corporation",
                Some(2)
            )),
            AdapterKind::Hardware
        );
        for name in ["Unknown", "Mystery"] {
            assert_eq!(
                classify_adapter(&report_with(name, "", Some(0))),
                AdapterKind::Unknown,
                "{name}"
            );
        }
        assert_eq!(
            classify_adapter(&report_with("Unknown", "Unknown", Some(0))),
            AdapterKind::Unknown
        );
        assert_eq!(
            classify_adapter(&report_with("Mystery", "Mystery", Some(0))),
            AdapterKind::Unknown
        );
        assert_eq!(
            classify_adapter(&report_with("", "Mesa", Some(0))),
            AdapterKind::Unknown
        );
        for (name, vendor) in [
            ("", "NVIDIA Corporation"),
            ("Unknown", "NVIDIA Corporation"),
            ("Mystery", "NVIDIA Corporation"),
            ("Unknown", "Microsoft Corporation"),
            ("Mystery", "Virtualization"),
            ("Unknown", "Virtualization"),
            ("VMware SVGA II", "VMware, Inc."),
            ("NVIDIA GeForce RTX 4090", "VMware, Inc."),
            (
                "ANGLE (Apple, ANGLE Metal Renderer: Apple Paravirtual device, Version 27.3 (Build 26C62))",
                "Google Inc. (Apple)",
            ),
            ("virgl", ""),
            ("virtio_gpu", ""),
            ("SVGA3D", ""),
        ] {
            assert_eq!(
                classify_adapter(&report_with(name, vendor, Some(0))),
                AdapterKind::Unknown,
                "{name} / {vendor}"
            );
        }
        assert_eq!(
            classify_adapter(&report_with(
                "NVIDIA GeForce RTX 4090",
                "NVIDIA Corporation",
                None
            )),
            AdapterKind::Unknown
        );
        for (name, vendor) in [
            ("NVIDIA GeForce RTX 4090", ""),
            ("AMD Radeon RX 7900 XTX", "AMD"),
            ("ATI Radeon HD 5870", "ATI Technologies Inc."),
            ("Mesa Intel(R) Iris(R) Xe Graphics", "Intel"),
            ("Apple M3 Max", "Apple"),
            ("Qualcomm Adreno (TM) 740", "Qualcomm"),
            ("Mali-G78", "ARM"),
            ("PowerVR Rogue GE8320", "Imagination Technologies"),
        ] {
            assert_eq!(
                classify_adapter(&report_with(name, vendor, Some(0))),
                AdapterKind::Hardware,
                "{name} / {vendor}"
            );
        }
    }

    #[test]
    fn contains_word_requires_ascii_word_boundaries() {
        assert!(contains_word("nvidia geforce rtx 4090", "rtx"));
        assert!(contains_word("mali-g78", "mali"));
        assert!(contains_word("virtio_gpu", "virtio"));
        assert!(!contains_word("microsoft corporation", "ati"));
        assert!(!contains_word("virtualization", "ati"));
        assert!(!contains_word("unknown", "nvidia"));
    }

    #[test]
    fn non_linux_messages_do_not_suggest_software_or_require_hardware() {
        let gpu = gpu_probe_failure_message(false, "no context");
        assert!(!gpu.contains("--renderer software"), "{gpu}");
        assert!(!gpu.contains("--renderer auto"), "{gpu}");
        assert!(gpu.contains("graphical session"), "{gpu}");
        let linux_gpu = gpu_probe_failure_message(true, "no context");
        assert!(linux_gpu.contains("--renderer software"), "{linux_gpu}");

        let auto = nonlinux_auto_probe_failure_message("no context");
        assert!(!auto.contains("hardware OpenGL adapter"), "{auto}");
        assert!(auto.contains("working OpenGL support"), "{auto}");
    }

    #[test]
    fn parses_real_probe_sample_and_requires_opengl_frame() {
        let sample = json!({
            "ok": true,
            "error": "",
            "adapter": "llvmpipe (LLVM 19.1.7, 256 bits)",
            "vendor": "Mesa",
            "adapter_type": 0,
            "version": "4.5 (Core Profile) Mesa 25.0.7-2+deb13u1",
            "driver": "opengl3",
            "method": "gl_compatibility",
            "display_server": "X11",
            "display": ":99",
            "frame": [1152, 648],
            "pixel": [0.3, 0.3, 0.3, 1.0]
        });
        let report = parse_probe_report(&sample).expect("sample probe parses");
        assert_eq!(report.adapter, "llvmpipe (LLVM 19.1.7, 256 bits)");
        assert_eq!(report.vendor, "Mesa");
        assert_eq!(report.adapter_type, Some(0));
        assert_eq!(report.driver, "opengl3");
        assert_eq!(report.display_server, "X11");
        assert_eq!(report.display.as_deref(), Some(":99"));
        assert_eq!(report.frame, (1152, 648));
        assert!(is_software_adapter(
            &report.adapter,
            &report.vendor,
            report.adapter_type
        ));
        assert!(probe_hardware_ok(&report).is_err());

        let mut wrong_method = sample.clone();
        wrong_method["method"] = json!("forward_plus");
        assert!(parse_probe_report(&wrong_method)
            .unwrap_err()
            .contains("gl_compatibility"));

        let mut wrong_driver = sample.clone();
        wrong_driver["driver"] = json!("vulkan");
        assert!(parse_probe_report(&wrong_driver)
            .unwrap_err()
            .contains("opengl3"));

        let mut headless = sample.clone();
        headless["display_server"] = json!("headless");
        assert!(parse_probe_report(&headless)
            .unwrap_err()
            .contains("headless"));

        let mut no_frame = sample.clone();
        no_frame["frame"] = json!([]);
        assert!(parse_probe_report(&no_frame).is_err());

        let mut empty_frame = sample.clone();
        empty_frame["frame"] = json!([0, 648]);
        assert!(parse_probe_report(&empty_frame)
            .unwrap_err()
            .contains("empty"));

        let failed = json!({"ok": false, "error": "no OpenGL context"});
        assert_eq!(
            parse_probe_report(&failed).unwrap_err(),
            "no OpenGL context"
        );
    }

    #[test]
    fn hardware_probe_rejects_software_and_unknown_adapters() {
        let report = ProbeReport {
            adapter: "NVIDIA GeForce RTX 4090".into(),
            vendor: "NVIDIA Corporation".into(),
            version: "4.6".into(),
            adapter_type: Some(2),
            driver: "opengl3".into(),
            display_server: "X11".into(),
            display: Some(":0".into()),
            frame: (640, 360),
        };
        assert!(probe_hardware_ok(&report).is_ok());

        let software = ProbeReport {
            adapter: "llvmpipe (LLVM 19.1.7, 256 bits)".into(),
            vendor: "Mesa".into(),
            ..report.clone()
        };
        assert!(probe_hardware_ok(&software)
            .unwrap_err()
            .contains("software renderer detected: llvmpipe"));

        let cpu_type = report_with("NVIDIA GeForce RTX 4090", "NVIDIA Corporation", Some(4));
        assert!(probe_hardware_ok(&cpu_type)
            .unwrap_err()
            .contains("software renderer detected"));
        let warp = report_with("D3D11 WARP", "Microsoft", Some(2));
        assert!(probe_hardware_ok(&warp)
            .unwrap_err()
            .contains("software renderer detected"));
        let gdi = report_with("GDI Generic", "Microsoft Corporation", Some(0));
        assert!(probe_hardware_ok(&gdi)
            .unwrap_err()
            .contains("software renderer detected"));
        for name in ["Unknown", "Mystery"] {
            let unknown = report_with(name, "", Some(0));
            assert!(probe_hardware_ok(&unknown)
                .unwrap_err()
                .contains("unknown OpenGL adapter"));
        }
        let missing_type = report_with("NVIDIA GeForce RTX 4090", "NVIDIA Corporation", None);
        assert!(probe_hardware_ok(&missing_type)
            .unwrap_err()
            .contains("unknown OpenGL adapter"));

        let empty = ProbeReport {
            adapter: "".into(),
            vendor: "".into(),
            ..report.clone()
        };
        assert!(probe_hardware_ok(&empty)
            .unwrap_err()
            .contains("no adapter name"));

        let software = ProbeReport {
            adapter: "llvmpipe (LLVM 19.1.7, 256 bits)".into(),
            vendor: "Mesa".into(),
            ..report.clone()
        };
        assert!(software_probe_ok(&software).is_ok());
        assert!(software_probe_ok(&report)
            .unwrap_err()
            .contains("non-software adapter"));
        let empty = ProbeReport {
            adapter: "".into(),
            vendor: "".into(),
            ..report.clone()
        };
        assert!(software_probe_ok(&empty)
            .unwrap_err()
            .contains("no adapter name"));
    }

    #[test]
    fn diagnostics_for_reports_gpu_software_and_unknown_honestly() {
        let report = report_with("NVIDIA GeForce RTX 4090", "NVIDIA Corporation", Some(2));
        let native = NativeProbe {
            attempted: true,
            ok: true,
            error: None,
            adapter: Some("NVIDIA GeForce RTX 4090".into()),
        };
        let hardware = diagnostics_for(Renderer::Gpu, &report, "native", &native, false, None, &[]);
        assert_eq!(hardware["requested"], "gpu");
        assert_eq!(hardware["mode"], "gpu");
        assert_eq!(hardware["backend"], "native");
        assert_eq!(hardware["adapter"], "NVIDIA GeForce RTX 4090");
        assert_eq!(hardware["adapter_vendor"], "NVIDIA Corporation");
        assert_eq!(hardware["adapter_api"], "opengl3");
        assert_eq!(hardware["software"], false);
        assert_eq!(hardware["probe_attempted"], true);
        assert_eq!(hardware["probe_ok"], true);
        assert_eq!(hardware["native_probe_attempted"], true);
        assert_eq!(hardware["native_probe_ok"], true);
        assert!(hardware["native_probe_error"].is_null());
        assert_eq!(hardware["native_adapter"], "NVIDIA GeForce RTX 4090");
        assert_eq!(hardware["fallback_used"], false);
        assert_eq!(hardware["display"], ":0");
        assert_eq!(hardware["frame"], json!([640, 360]));
        assert_eq!(hardware["limitations"], json!([]));

        let software_report = report_with("llvmpipe (LLVM 19.1.7, 256 bits)", "Mesa", Some(0));
        let software_native = NativeProbe {
            attempted: true,
            ok: true,
            error: None,
            adapter: Some("llvmpipe (LLVM 19.1.7, 256 bits)".into()),
        };
        let fallback = diagnostics_for(
            Renderer::Auto,
            &software_report,
            "xvfb",
            &software_native,
            true,
            Some("software renderer detected: llvmpipe"),
            &[],
        );
        assert_eq!(fallback["requested"], "auto");
        assert_eq!(fallback["mode"], "software");
        assert_eq!(fallback["backend"], "xvfb");
        assert_eq!(fallback["software"], true);
        assert_eq!(fallback["probe_attempted"], true);
        assert_eq!(fallback["probe_ok"], true);
        assert_eq!(fallback["native_probe_attempted"], true);
        assert_eq!(fallback["native_probe_ok"], true);
        assert_eq!(
            fallback["native_adapter"],
            "llvmpipe (LLVM 19.1.7, 256 bits)"
        );
        assert_eq!(fallback["fallback_used"], true);
        assert_eq!(
            fallback["fallback_reason"],
            "software renderer detected: llvmpipe"
        );
        assert_eq!(fallback["adapter"], "llvmpipe (LLVM 19.1.7, 256 bits)");
        assert_eq!(fallback["frame"], json!([640, 360]));
        assert!(fallback["display"].is_null());
        assert!(fallback["limitations"][0]
            .as_str()
            .is_some_and(|value| value.contains("Xvfb")));

        let native_software = diagnostics_for(
            Renderer::Auto,
            &software_report,
            "native",
            &software_native,
            true,
            Some("software renderer detected: llvmpipe; reusing the native software OpenGL window"),
            &[],
        );
        assert_eq!(native_software["mode"], "software");
        assert_eq!(native_software["backend"], "native");
        assert_eq!(native_software["software"], true);
        assert_eq!(native_software["display"], ":0");
        assert!(native_software["limitations"][0]
            .as_str()
            .is_some_and(|value| value.contains("native display")));

        let native_failed = diagnostics_for(
            Renderer::Auto,
            &software_report,
            "xvfb",
            &NativeProbe {
                attempted: true,
                ok: false,
                error: Some("X11 Display is not available".into()),
                adapter: None,
            },
            true,
            Some("hardware OpenGL probe failed: X11 Display is not available"),
            &[],
        );
        assert_eq!(native_failed["native_probe_attempted"], true);
        assert_eq!(native_failed["native_probe_ok"], false);
        assert_eq!(
            native_failed["native_probe_error"],
            "X11 Display is not available"
        );
        assert!(native_failed["native_adapter"].is_null());
        assert_eq!(native_failed["probe_ok"], true);
        assert_eq!(native_failed["adapter"], "llvmpipe (LLVM 19.1.7, 256 bits)");

        let forced = diagnostics_for(
            Renderer::Software,
            &software_report,
            "xvfb",
            &NativeProbe::default(),
            false,
            None,
            &[],
        );
        assert_eq!(forced["requested"], "software");
        assert_eq!(forced["mode"], "software");
        assert_eq!(forced["fallback_used"], false);
        assert_eq!(forced["probe_attempted"], true);
        assert_eq!(forced["adapter"], "llvmpipe (LLVM 19.1.7, 256 bits)");
        assert_eq!(forced["native_probe_attempted"], false);
        assert!(forced["native_adapter"].is_null());

        let unknown_report = report_with("Unknown", "", Some(0));
        let unknown_native = NativeProbe {
            attempted: true,
            ok: true,
            error: None,
            adapter: Some("Unknown".into()),
        };
        let unknown = diagnostics_for(
            Renderer::Auto,
            &unknown_report,
            "native",
            &unknown_native,
            true,
            Some("unknown OpenGL adapter: Unknown; using the native window without claiming GPU acceleration"),
            &[],
        );
        assert_eq!(unknown["requested"], "auto");
        assert_eq!(unknown["mode"], "unknown");
        assert_eq!(unknown["backend"], "native");
        assert!(unknown["software"].is_null());
        assert_eq!(unknown["adapter"], "Unknown");
        assert_eq!(unknown["frame"], json!([640, 360]));
        assert_eq!(unknown["probe_ok"], true);
        assert_eq!(unknown["fallback_used"], true);
        assert!(unknown["limitations"][0]
            .as_str()
            .is_some_and(|value| value.contains("not promised")));

        let rejected = diagnostics_rejected(
            Renderer::Gpu,
            &software_report,
            "native",
            &software_native,
            "GPU rendering rejected: software renderer detected: llvmpipe",
            &[],
        );
        assert_eq!(rejected["requested"], "gpu");
        assert_eq!(rejected["mode"], "none");
        assert_eq!(rejected["backend"], "native");
        assert_eq!(rejected["adapter"], "llvmpipe (LLVM 19.1.7, 256 bits)");
        assert_eq!(rejected["software"], true);
        assert_eq!(rejected["frame"], json!([640, 360]));
        assert_eq!(rejected["probe_ok"], true);
        assert_eq!(rejected["display"], ":0");
        assert!(rejected["probe_error"]
            .as_str()
            .is_some_and(|error| !error.is_empty()));

        let rejected_unknown = diagnostics_rejected(
            Renderer::Gpu,
            &unknown_report,
            "native",
            &unknown_native,
            "GPU rendering rejected: unknown OpenGL adapter: Unknown",
            &[],
        );
        assert_eq!(rejected_unknown["mode"], "none");
        assert!(rejected_unknown["software"].is_null());
        assert_eq!(rejected_unknown["adapter"], "Unknown");
        assert_eq!(rejected_unknown["frame"], json!([640, 360]));
        assert_eq!(rejected_unknown["probe_ok"], true);
        assert!(rejected_unknown["probe_error"]
            .as_str()
            .is_some_and(|error| !error.is_empty()));
    }

    #[cfg(any(target_os = "linux", test))]
    #[test]
    fn commands_contain_only_render_arguments() {
        let editor = Path::new("/opt/godot");
        let xvfb = Path::new("/usr/bin/xvfb-run");
        let software = software_command_with_xvfb(xvfb, editor);
        let std_software = software.as_std();
        let args: Vec<&str> = std_software
            .get_args()
            .map(|arg| arg.to_str().expect("utf-8 arg"))
            .collect();
        assert_eq!(
            args,
            vec![
                "-a",
                "/opt/godot",
                "--display-driver",
                "x11",
                "--rendering-method",
                "gl_compatibility",
                "--rendering-driver",
                "opengl3",
                "--audio-driver",
                "Dummy",
            ]
        );
        assert!(std_software
            .get_envs()
            .any(|(key, value)| key == "LIBGL_ALWAYS_SOFTWARE" && value == Some("1".as_ref())));
        for forbidden in ["--path", "--script", "--headless"] {
            assert!(!args.contains(&forbidden));
        }

        let native = native_command(editor);
        let std_native = native.as_std();
        let args: Vec<&str> = std_native
            .get_args()
            .map(|arg| arg.to_str().expect("utf-8 arg"))
            .collect();
        assert_eq!(
            args,
            vec![
                "--rendering-method",
                "gl_compatibility",
                "--rendering-driver",
                "opengl3",
                "--audio-driver",
                "Dummy",
            ]
        );
        assert!(!std_native
            .get_envs()
            .any(|(key, _)| { key == "LIBGL_ALWAYS_SOFTWARE" || key == "GALLIUM_DRIVER" }));
        for forbidden in ["--path", "--script", "--headless", "--display-driver"] {
            assert!(!args.contains(&forbidden));
        }
    }

    #[cfg(unix)]
    fn write_executable(path: &Path, text: &str) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(path, text).expect("write fake editor");
        let mut permissions = std::fs::metadata(path).expect("metadata").permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(path, permissions).expect("chmod fake editor");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn probe_timeout_kills_process_and_removes_isolated_project() {
        let temp = tempfile::tempdir().expect("tempdir");
        let marker = temp.path().join("cwd.txt");
        let editor = temp.path().join("fake-godot");
        write_executable(
            &editor,
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$PWD\" > '{}'\nsleep 30\n",
                marker.display()
            ),
        );
        let started = std::time::Instant::now();
        let result = probe(&editor, Duration::from_millis(250), None, None).await;
        assert!(started.elapsed() < Duration::from_secs(3));
        match result {
            Err(ProbeFailure::Failed(message)) => {
                assert!(message.contains("timed out"), "{message}");
            }
            other => panic!("expected timeout failure, got {other:?}"),
        }
        let cwd =
            std::fs::read_to_string(&marker).expect("fake editor recorded its working directory");
        let project = Path::new(cwd.trim());
        assert!(
            !project.exists(),
            "isolated probe project was not removed: {}",
            project.display()
        );
        assert!(
            !project.parent().expect("probe root").exists(),
            "isolated probe root was not removed"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn software_probe_uses_xvfb_wrapper_and_cleans_up() {
        let temp = tempfile::tempdir().expect("tempdir");
        let dump = temp.path().join("xvfb.txt");
        let xvfb = temp.path().join("fake-xvfb-run");
        write_executable(
            &xvfb,
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" > '{}'\nprintf 'LIBGL=%s\\n' \"$LIBGL_ALWAYS_SOFTWARE\" >> '{}'\nprintf 'CWD=%s\\n' \"$PWD\" >> '{}'\nexit 1\n",
                dump.display(),
                dump.display(),
                dump.display()
            ),
        );
        let editor = temp.path().join("godot-editor");
        let result = probe(&editor, Duration::from_secs(5), Some(&xvfb), None).await;
        assert!(matches!(result, Err(ProbeFailure::Failed(_))));
        let text = std::fs::read_to_string(&dump).expect("xvfb dump");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].starts_with("-a "), "{}", lines[0]);
        assert!(lines[0].contains("--display-driver x11"), "{}", lines[0]);
        assert!(
            lines[0].contains("--rendering-method gl_compatibility"),
            "{}",
            lines[0]
        );
        assert!(
            lines[0].contains("--rendering-driver opengl3"),
            "{}",
            lines[0]
        );
        assert!(lines[0].contains("--audio-driver Dummy"), "{}", lines[0]);
        assert!(lines[0].contains("--script "), "{}", lines[0]);
        assert!(lines[0].contains("probe.gd"), "{}", lines[0]);
        assert_eq!(lines[1], "LIBGL=1");
        let cwd = lines[2].strip_prefix("CWD=").expect("cwd");
        let project = Path::new(cwd);
        assert!(!project.exists(), "software probe project left behind");
        assert!(!project.parent().expect("probe root").exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn probe_isolates_environment_and_cleans_up_after_failure() {
        let temp = tempfile::tempdir().expect("tempdir");
        let dump = temp.path().join("env.txt");
        let editor = temp.path().join("fake-godot");
        write_executable(
            &editor,
            &format!(
                "#!/bin/sh\nenv > '{}'\nprintf 'PROBE_CWD=%s\\n' \"$PWD\" >> '{}'\nexit 1\n",
                dump.display(),
                dump.display()
            ),
        );
        let result = probe(&editor, Duration::from_secs(5), None, None).await;
        assert!(matches!(result, Err(ProbeFailure::Failed(_))));
        let dump = std::fs::read_to_string(&dump).expect("env dump");
        let env: std::collections::HashMap<&str, &str> = dump
            .lines()
            .filter_map(|line| line.split_once('='))
            .collect();
        let cwd = env.get("PROBE_CWD").expect("cwd line");
        let project = Path::new(cwd);
        assert!(!project.exists(), "probe project left behind");
        let root = project.parent().expect("probe root");
        assert!(!root.exists(), "probe root left behind");
        let root_text = root.to_string_lossy();
        for key in [
            "HOME",
            "XDG_DATA_HOME",
            "XDG_CONFIG_HOME",
            "XDG_CACHE_HOME",
            "XDG_STATE_HOME",
            "TMPDIR",
            "SCENELARK_RENDER_PROBE_RESULT",
        ] {
            let value = env.get(key).unwrap_or_else(|| panic!("missing {key}"));
            assert!(
                value.starts_with(&*root_text),
                "{key}={value} is outside {root_text}"
            );
        }
        assert!(!env.keys().any(|key| key.starts_with("SCLK_")));
        for key in [
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "XDG_RUNTIME_DIR",
            "LIBGL_ALWAYS_SOFTWARE",
            "GALLIUM_DRIVER",
        ] {
            if let Some(expected) = std::env::var(key).ok().filter(|value| !value.is_empty()) {
                assert_eq!(
                    env.get(key).copied(),
                    Some(expected.as_str()),
                    "{key} changed"
                );
            }
        }
    }
}
