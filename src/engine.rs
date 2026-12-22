use std::env;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};
use tokio::process::Command;

use crate::render::Renderer;
use crate::supervisor::Failure;

mod probe;

const GODOT_BIN_ENV: &str = "GODOT_BIN";
const GODOT_NAME: &str = "godot";

pub fn editor() -> Result<PathBuf, String> {
    if let Some(name) = explicit_bin() {
        return resolve_editor(&name);
    }
    if let Some(path) = crate::installer::managed()? {
        return Ok(path);
    }
    resolve_editor(OsStr::new(GODOT_NAME))
}

pub async fn command(
    render: bool,
    renderer: Renderer,
    offline: bool,
    project: &Path,
) -> Result<Command, Failure> {
    let editor = select_for_run(offline, project).await?;
    let mut command = if render {
        selected_command(crate::render::select(&editor, renderer, Some(project)).await)?
    } else {
        let mut command = Command::new(editor);
        command.arg("--headless");
        command
    };
    clear_sclk_env(&mut command);
    Ok(command)
}

pub async fn doctor(renderer: Renderer) -> Result<String, Failure> {
    let lookup = lookup(true, None).await?;
    let Lookup {
        outcome,
        cache_path,
        cache_status,
    } = lookup;
    let mut failures: Vec<(&'static str, String)> = Vec::new();
    let mut next_steps: Vec<String> = Vec::new();
    let mut editor: Option<PathBuf> = None;

    let (source, path, version, compatible, reason) = match outcome {
        Outcome::Ready {
            source,
            path,
            version,
            reason,
        } => {
            editor = Some(path.clone());
            if cache_status == "corrupt" {
                push_step(&mut next_steps, corrupt_cache_step(cache_path.as_deref()));
            }
            (
                source,
                Some(path),
                version,
                Some(true),
                Some(reason.to_string()),
            )
        }
        Outcome::ExplicitMissing { path, error } => {
            failures.push(("engine", error.clone()));
            push_step(
                &mut next_steps,
                "Fix GODOT_BIN or unset it to use the managed cache or a local Godot 4.8 stable on PATH",
            );
            if cache_status == "corrupt" {
                push_step(&mut next_steps, corrupt_cache_step(cache_path.as_deref()));
            }
            ("godot_bin", path, None, Some(false), Some(error))
        }
        Outcome::ExplicitIncompatible {
            path,
            version,
            error,
        } => {
            failures.push(("engine", error.clone()));
            push_step(
                &mut next_steps,
                "Point GODOT_BIN at a local Godot 4.8 stable or unset it to use the managed cache or PATH",
            );
            if cache_status == "corrupt" {
                push_step(&mut next_steps, corrupt_cache_step(cache_path.as_deref()));
            }
            (
                "godot_bin",
                Some(path),
                Some(version),
                Some(false),
                Some(error),
            )
        }
        Outcome::ExplicitUnverified { path, error } => {
            let reason = format!(
                "explicit GODOT_BIN version could not be verified ({error}); runs trust this explicit path"
            );
            failures.push(("engine", reason.clone()));
            push_step(
                &mut next_steps,
                "Verify the explicit wrapper supports --version, or point GODOT_BIN at a local Godot 4.8 stable; runs trust the explicit path",
            );
            if cache_status == "corrupt" {
                push_step(&mut next_steps, corrupt_cache_step(cache_path.as_deref()));
            }
            ("godot_bin", Some(path), None, None, Some(reason))
        }
        Outcome::ManagedCorrupt { path, error } => {
            failures.push(("engine", error.clone()));
            push_step(&mut next_steps, corrupt_cache_step(cache_path.as_deref()));
            (
                "managed",
                path.map(|path| removal_path(&path)),
                None,
                Some(false),
                Some(error),
            )
        }
        Outcome::PathIncompatible {
            path,
            version,
            error,
        } => {
            failures.push(("engine", error.clone()));
            push_step(
                &mut next_steps,
                "Point GODOT_BIN at a local Godot 4.8 stable or add Godot 4.8 stable to PATH; alternatively run sclk engine install with network access and offline mode disabled",
            );
            ("path", Some(path), version, Some(false), Some(error))
        }
        Outcome::Missing { reason } => {
            failures.push(("engine", reason.clone()));
            push_step(
                &mut next_steps,
                "Set GODOT_BIN or add a local Godot 4.8 stable to PATH; alternatively run sclk engine install with network access and offline mode disabled",
            );
            if cache_status == "unavailable" {
                push_step(
                    &mut next_steps,
                    "Set an absolute XDG_CACHE_HOME or HOME so the managed cache can be located",
                );
            }
            ("missing", None, None, Some(false), Some(reason))
        }
    };

    let dependencies = dependencies();
    if failures.iter().any(|(stage, _)| *stage == "engine") {
        if let Some(missing) = missing_install_tools(&dependencies) {
            push_step(
                &mut next_steps,
                format!(
                    "Install {} before running sclk engine install, which requires network access and offline mode disabled",
                    missing.join(" and ")
                ),
            );
        }
    }

    let renderer_name = renderer_name(renderer);
    let renderer_value = if let Some(editor) = &editor {
        render_diagnostic(
            crate::render::select(editor, renderer, None).await,
            renderer,
            &mut failures,
            &mut next_steps,
        )?
    } else {
        render_unavailable(
            renderer_name,
            "no compatible Godot 4.8 stable editor available".into(),
        )
    };

    let ok = failures.is_empty();
    let mut root = Map::new();
    root.insert("ok".into(), json!(ok));
    if !ok {
        let error = failures
            .iter()
            .map(|(_, reason)| reason.as_str())
            .collect::<Vec<_>>()
            .join("; ");
        root.insert("error".into(), json!(error));
    }
    root.insert(
        "engine".into(),
        json!({
            "source": source,
            "path": path,
            "version": version,
            "compatible": compatible,
            "cache_path": cache_path,
            "cache_status": cache_status,
            "reason": reason,
        }),
    );
    root.insert("dependencies".into(), dependencies);
    root.insert("renderer".into(), renderer_value);
    root.insert(
        "failures".into(),
        json!(failures
            .iter()
            .map(|(stage, reason)| json!({"stage": stage, "reason": reason}))
            .collect::<Vec<_>>()),
    );
    root.insert("next_steps".into(), json!(next_steps));
    serde_json::to_string(&Value::Object(root))
        .map_err(|error| Failure::Error(format!("cannot serialize doctor diagnostics: {error}")))
}

fn explicit_bin() -> Option<OsString> {
    env::var_os(GODOT_BIN_ENV).filter(|value| !value.is_empty())
}

fn resolve_editor(name: &OsStr) -> Result<PathBuf, String> {
    let path = which::which(name).map_err(|_| {
        format!(
            "Godot binary not found: {} (set GODOT_BIN or add it to PATH)",
            name.to_string_lossy()
        )
    })?;
    validate_windows(&path)?;
    Ok(path)
}

#[cfg(windows)]
fn validate_windows(path: &Path) -> Result<(), String> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return Err("set GODOT_BIN to the native Windows Godot editor .exe".into());
    }
    Ok(())
}

#[cfg(not(windows))]
fn validate_windows(_: &Path) -> Result<(), String> {
    Ok(())
}

struct Lookup {
    outcome: Outcome,
    cache_path: Option<PathBuf>,
    cache_status: &'static str,
}

enum Outcome {
    Ready {
        source: &'static str,
        path: PathBuf,
        version: Option<String>,
        reason: &'static str,
    },
    ExplicitMissing {
        path: Option<PathBuf>,
        error: String,
    },
    ExplicitIncompatible {
        path: PathBuf,
        version: String,
        error: String,
    },
    ExplicitUnverified {
        path: PathBuf,
        error: String,
    },
    ManagedCorrupt {
        path: Option<PathBuf>,
        error: String,
    },
    PathIncompatible {
        path: PathBuf,
        version: Option<String>,
        error: String,
    },
    Missing {
        reason: String,
    },
}

async fn lookup(probe_explicit: bool, project: Option<&Path>) -> Result<Lookup, Failure> {
    let explicit = explicit_bin();
    let (cache_path, cache_status, managed_result): (
        Option<PathBuf>,
        &'static str,
        Result<Option<PathBuf>, String>,
    ) = if explicit.is_none() || probe_explicit {
        let cache_path_result = crate::installer::managed_path();
        let managed_result = crate::installer::managed();
        let (cache_path, cache_status) = inspect_cache(&cache_path_result, &managed_result);
        (cache_path, cache_status, managed_result)
    } else {
        (None, "unchecked", Ok(None))
    };

    let outcome = if let Some(name) = explicit {
        let raw_path = PathBuf::from(&name);
        match resolve_editor(&name) {
            Err(error) => Outcome::ExplicitMissing {
                path: Some(raw_path),
                error,
            },
            Ok(resolved) => {
                if probe_explicit {
                    let check = probe::version(&resolved, project).await?;
                    if check.compatible {
                        Outcome::Ready {
                            source: "godot_bin",
                            path: resolved,
                            version: check.version,
                            reason: "explicit GODOT_BIN is trusted for runs",
                        }
                    } else if let Some(version) = check.version {
                        let error = check
                            .reason
                            .unwrap_or_else(|| "Godot 4.8 stable is required".into());
                        Outcome::ExplicitIncompatible {
                            path: resolved,
                            version,
                            error,
                        }
                    } else {
                        let error = check
                            .reason
                            .unwrap_or_else(|| "Godot version probe failed".into());
                        Outcome::ExplicitUnverified {
                            path: resolved,
                            error,
                        }
                    }
                } else {
                    Outcome::Ready {
                        source: "godot_bin",
                        path: resolved,
                        version: None,
                        reason: "explicit GODOT_BIN is trusted for runs",
                    }
                }
            }
        }
    } else {
        match managed_result {
            Err(error) => Outcome::ManagedCorrupt {
                path: cache_path.clone(),
                error,
            },
            Ok(Some(path)) => Outcome::Ready {
                source: "managed",
                path,
                version: Some("4.8-stable".into()),
                reason: "verified managed cache",
            },
            Ok(None) => match which::which(GODOT_NAME) {
                Err(_) => Outcome::Missing {
                    reason: "Godot binary not found: godot (set GODOT_BIN, add Godot 4.8 stable to PATH, or run sclk engine install)".into(),
                },
                Ok(found) => match validate_windows(&found) {
                    Err(error) => Outcome::PathIncompatible {
                        path: found,
                        version: None,
                        error,
                    },
                    Ok(()) => {
                        let check = probe::version(&found, project).await?;
                        let version = check.version;
                        if check.compatible {
                            Outcome::Ready {
                                source: "path",
                                path: found,
                                version,
                                reason: "Godot 4.8 stable found on PATH",
                            }
                        } else {
                            let error = check
                                .reason
                                .unwrap_or_else(|| "Godot 4.8 stable is required".into());
                            Outcome::PathIncompatible {
                                path: found,
                                version,
                                error,
                            }
                        }
                    }
                },
            },
        }
    };
    Ok(Lookup {
        outcome,
        cache_path,
        cache_status,
    })
}

async fn select_for_run(offline: bool, project: &Path) -> Result<PathBuf, Failure> {
    let reason = match lookup(false, Some(project)).await?.outcome {
        Outcome::Ready { path, .. } => return Ok(path),
        Outcome::ExplicitMissing { error, .. }
        | Outcome::ExplicitIncompatible { error, .. }
        | Outcome::ExplicitUnverified { error, .. }
        | Outcome::ManagedCorrupt { error, .. } => return Err(Failure::Error(error)),
        Outcome::PathIncompatible { error, .. } => error,
        Outcome::Missing { reason } => reason,
    };
    match crate::installer::install(offline, Some(project)) {
        Ok(path) => Ok(path),
        Err(Failure::Interrupted(signal)) => Err(Failure::Interrupted(signal)),
        Err(Failure::Error(error)) => Err(Failure::Error(format!("{reason}; {error}"))),
    }
}

fn inspect_cache(
    cache_path: &Result<PathBuf, String>,
    managed: &Result<Option<PathBuf>, String>,
) -> (Option<PathBuf>, &'static str) {
    match (cache_path, managed) {
        (Ok(path), Ok(Some(_))) => (Some(path.clone()), "valid"),
        (Ok(path), Ok(None)) => (Some(path.clone()), "missing"),
        (Ok(path), Err(_)) => (Some(path.clone()), "corrupt"),
        (Err(_), Ok(Some(path))) => (Some(path.clone()), "valid"),
        (Err(_), Ok(None)) => (None, "unavailable"),
        (Err(_), Err(_)) => (None, "corrupt"),
    }
}

fn removal_path(path: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        return macos_removal_path(path);
    }
    #[cfg(not(target_os = "macos"))]
    {
        path.to_path_buf()
    }
}

#[cfg(any(target_os = "macos", test))]
fn macos_removal_path(path: &Path) -> PathBuf {
    let mut components = path.components().rev();
    let exact = components
        .next()
        .is_some_and(|component| component.as_os_str() == OsStr::new("Godot"))
        && components
            .next()
            .is_some_and(|component| component.as_os_str() == OsStr::new("MacOS"))
        && components
            .next()
            .is_some_and(|component| component.as_os_str() == OsStr::new("Contents"))
        && components
            .next()
            .is_some_and(|component| component.as_os_str() == OsStr::new("Godot.app"));
    if exact {
        path.ancestors().nth(3).unwrap_or(path).to_path_buf()
    } else {
        path.to_path_buf()
    }
}

fn corrupt_cache_step(path: Option<&Path>) -> String {
    match path {
        Some(path) => format!(
            "Move aside or remove corrupt managed Godot at {}, then restore a local Godot 4.8 stable install or run sclk engine install with network access and offline mode disabled",
            removal_path(path).display()
        ),
        None => "Move aside the corrupt managed Godot cache, then restore a local Godot 4.8 stable install or run sclk engine install with network access and offline mode disabled".into(),
    }
}

fn dependencies() -> Value {
    let mut map = Map::new();
    map.insert(
        "platform".into(),
        json!({
            "os": env::consts::OS,
            "arch": env::consts::ARCH,
            "supported": platform_supported(),
        }),
    );
    #[cfg(target_os = "linux")]
    {
        map.insert("xvfb_run".into(), dependency("xvfb-run"));
        map.insert("xvfb".into(), dependency("Xvfb"));
        map.insert("xauth".into(), dependency("xauth"));
    }
    map.insert("curl".into(), dependency("curl"));
    #[cfg(windows)]
    map.insert("tar".into(), dependency("tar"));
    #[cfg(not(windows))]
    map.insert("unzip".into(), dependency("unzip"));
    Value::Object(map)
}

fn dependency(name: &str) -> Value {
    match which::which(name) {
        Ok(path) => json!({"available": true, "path": path}),
        Err(_) => json!({"available": false, "path": null}),
    }
}

fn platform_supported() -> bool {
    matches!(
        (env::consts::OS, env::consts::ARCH),
        ("linux", "x86_64") | ("macos", "aarch64") | ("windows", "x86_64")
    )
}

fn missing_install_tools(dependencies: &Value) -> Option<Vec<&'static str>> {
    let tools: &[(&str, &str)] = if cfg!(windows) {
        &[("curl", "curl.exe"), ("tar", "tar.exe")]
    } else {
        &[("curl", "curl"), ("unzip", "unzip")]
    };
    let mut missing = Vec::new();
    for (key, name) in tools {
        if dependencies
            .get(*key)
            .and_then(|entry| entry.get("available"))
            .and_then(Value::as_bool)
            == Some(false)
        {
            missing.push(*name);
        }
    }
    (!missing.is_empty()).then_some(missing)
}

fn renderer_name(renderer: Renderer) -> &'static str {
    match renderer {
        Renderer::Auto => "auto",
        Renderer::Gpu => "gpu",
        Renderer::Software => "software",
    }
}

fn render_unavailable(requested: &str, error: String) -> Value {
    json!({
        "requested": requested,
        "mode": null,
        "backend": null,
        "adapter": null,
        "software": null,
        "probe_ok": false,
        "probe_error": error,
        "fallback_used": false,
        "fallback_reason": null,
        "frame": null,
    })
}

fn selected_command(result: Result<(Option<Command>, Value), Failure>) -> Result<Command, Failure> {
    let (command, diagnostic) = result?;
    command.ok_or_else(|| Failure::Error(render_probe_error(&diagnostic)))
}

fn render_diagnostic(
    result: Result<(Option<Command>, Value), Failure>,
    renderer: Renderer,
    failures: &mut Vec<(&'static str, String)>,
    next_steps: &mut Vec<String>,
) -> Result<Value, Failure> {
    match result {
        Ok((Some(_), value)) => Ok(value),
        Ok((None, value)) => {
            let message = render_probe_error(&value);
            failures.push(("render", message));
            push_step(next_steps, render_step(renderer));
            Ok(value)
        }
        Err(Failure::Interrupted(signal)) => Err(Failure::Interrupted(signal)),
        Err(Failure::Error(message)) => {
            failures.push(("render", message.clone()));
            push_step(next_steps, render_step(renderer));
            Ok(render_unavailable(renderer_name(renderer), message))
        }
    }
}

fn render_probe_error(diagnostic: &Value) -> String {
    diagnostic
        .get("probe_error")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|message| !message.is_empty())
        .unwrap_or("renderer selection failed")
        .to_string()
}

fn render_step(renderer: Renderer) -> String {
    render_step_for(cfg!(target_os = "linux"), renderer)
}

fn render_step_for(linux: bool, renderer: Renderer) -> String {
    if linux {
        match renderer {
            Renderer::Gpu => "Fix GPU/display drivers, or retry with --renderer software".into(),
            Renderer::Auto | Renderer::Software => {
                "Install xvfb-run, Xvfb, xauth and Mesa OpenGL (libgl1-mesa-dri, libglx-mesa0)"
                    .into()
            }
        }
    } else {
        match renderer {
            Renderer::Gpu => "Run in a graphical session with working OpenGL drivers".into(),
            Renderer::Auto | Renderer::Software => {
                "Run in a graphical session and verify native OpenGL support".into()
            }
        }
    }
}

fn push_step(steps: &mut Vec<String>, step: impl Into<String>) {
    let step = step.into();
    if !steps.iter().any(|existing| existing == &step) {
        steps.push(step);
    }
}

pub(super) fn clear_sclk_env(command: &mut Command) {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removal_path_only_rewrites_the_macos_managed_layout() {
        let managed = Path::new("/cache/scenelark/4.8-stable/Godot.app/Contents/MacOS/Godot");
        assert_eq!(
            macos_removal_path(managed),
            PathBuf::from("/cache/scenelark/4.8-stable/Godot.app")
        );
        for other in [
            "/cache/Other.app/Contents/MacOS/Godot",
            "/cache/Godot.app/Contents/MacOS/Other",
            "/cache/Godot.app/Contents/Resources/Godot",
            "/cache/Godot.app/Contents/MacOS/Godot/extra",
            "/cache/Godot.app",
            "/cache/Godot_v4.8",
        ] {
            let path = Path::new(other);
            assert_eq!(macos_removal_path(path), path, "{other}");
        }
    }

    #[test]
    fn removal_path_is_file_level_off_macos() {
        let app = Path::new("/cache/Other.app/Contents/MacOS/Godot");
        let managed = Path::new("/cache/Godot.app/Contents/MacOS/Godot");
        if cfg!(target_os = "macos") {
            assert_eq!(removal_path(app), app);
            assert_eq!(removal_path(managed), PathBuf::from("/cache/Godot.app"));
        } else {
            assert_eq!(removal_path(app), app);
            assert_eq!(removal_path(managed), managed);
        }
    }

    #[test]
    fn render_steps_avoid_unsupported_or_repeated_software() {
        for renderer in [Renderer::Auto, Renderer::Gpu, Renderer::Software] {
            assert!(!render_step_for(false, renderer).contains("software"));
        }
        assert!(!render_step_for(true, Renderer::Software).contains("--renderer software"));
        assert!(!render_step_for(true, Renderer::Auto).contains("--renderer software"));
        assert!(render_step_for(true, Renderer::Gpu).contains("--renderer software"));
    }

    #[test]
    fn render_none_fails_with_probe_error_and_keeps_diagnostic() {
        let diagnostic = json!({
            "requested": "auto",
            "adapter": "llvmpipe",
            "software": true,
            "probe_ok": false,
            "probe_error": "selected renderer rejected",
            "frame": 4,
        });
        let error = match selected_command(Ok((None, diagnostic.clone()))) {
            Err(Failure::Error(message)) => message,
            _ => panic!("expected render error"),
        };
        assert_eq!(error, "selected renderer rejected");
        let mut failures = Vec::new();
        let mut next_steps = Vec::new();
        let kept = render_diagnostic(
            Ok((None, diagnostic.clone())),
            Renderer::Auto,
            &mut failures,
            &mut next_steps,
        )
        .unwrap();
        assert_eq!(kept, diagnostic);
        assert_eq!(
            failures,
            vec![("render", "selected renderer rejected".to_string())]
        );
        assert!(!next_steps.is_empty());
        assert!(!render_probe_error(&json!({"probe_error": " "}))
            .trim()
            .is_empty());
    }
}
