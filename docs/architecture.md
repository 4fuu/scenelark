# Scenelark architecture

Scenelark runs native GDScript against a standard Godot project. Rust owns the command line, files outside the project and process lifetime. Godot owns scenes, resources, input, physics and rendering. The game never needs Scenelark to run. This document describes the phase three design; the README describes commands available today.

## One command owns one run

Use one Cargo package and one `sclk` binary. No resident service, network listener, project plugin, language interpreter or engine fork is required. Start with the official Linux x86-64 Godot 4.8 editor. An export template can run the game but cannot replace the editor for automation.

| Boundary | Owns | Does not own |
| --- | --- | --- |
| CLI (`clap`) | Parse arguments, route commands, choose the exit status and serialize one JSON response | Godot command construction or scene logic |
| Project | Resolve paths, acquire an exclusive project lock, allocate external scratch space | Engine discovery or automatic recovery |
| Engine | Resolve an executable, build argument vectors and set child-only environment variables | Shell interpolation or parsing script results |
| Supervisor (`tokio`) | Spawn, drain both pipes concurrently, enforce deadlines, stop and reap the process group | Interpreting game state |
| Protocol (`serde_json`) | Validate the result file and recognize Godot diagnostics | Deciding whether a gameplay assertion is true |
| SDK (GDScript) | Scene operations, frame-aware input, capture and explicit assertions | Running Rust or installing anything into the game |

Keep CLI routing, the Cargo manifest and the lockfile under one owner. Pass owned paths and argument vectors across module boundaries. Keep Godot-specific behavior out of the generic supervisor so the same cancellation code works for an editor import, export or rendered playtest.

## Preserve the existing runner contract

`sclk run PROJECT EXTERNAL.gd [--render] [--timeout SECONDS] [-- args...]` stays compatible. Accept an existing empty directory or a Godot project. Resolve existing paths strictly before launch. Reject an entry inside the project and any path Godot would reinterpret. Use the canonical project as the child working directory and `--path .`. Forward arguments after `--` without shell evaluation; Godot's own whitespace and `%20` transformations still apply.

1. Validate arguments, including a finite timeout greater than zero and at most 86,400 seconds (default 60). Acquire the project lock before inspecting mutable project contents. A competing writer fails immediately.
2. Allocate a private temporary directory outside the project. Set `SCLK_RESULT` to a new file path there. Keep the parent environment unchanged. Do not auto-import resources.
3. Launch `--headless` by default. For `--render` on Linux use `xvfb-run -a`, Mesa software OpenGL, GL Compatibility and dummy audio. Put the wrapper and its descendants in the same process group.
4. Forward both log streams to stderr. Scan engine stderr for diagnostics even after the script writes its result. Terminate remaining group members on normal exit as well as cancellation, reap the child and bound the final pipe drain before releasing the lock. `run` does not support background jobs. Bound diagnostics retained in memory. Never retry a partially completed write.
5. Require an exit status of zero, no detected engine error and a UTF-8 JSON object with boolean `ok:true`. Validate with Serde, then forward the trimmed original text plus one newline to preserve number formatting and key order. For failure emit `{"ok":false,"error":"..."}` and exit nonzero. An explicit script failure must survive a zero engine exit. A printed success line cannot substitute for the result file.
6. Remove per-run scratch files and release the lock on every handled exit. A failed script can leave edits behind. A lock coordinates cooperating CLI processes, not the editor or arbitrary filesystem writers.

## Keep automation outside the game

The caller owns the external `SceneTree` script. Plain scripts keep working without the SDK. Bundle the optional SDK as GDScript source in the executable and materialize it under the run directory. Pass its absolute path in `SCLK_SDK`; load it at runtime without `class_name`, an autoload, an import pass or additions to `res://`. Verify absolute loading on a cold project before expanding the SDK. Never attach an SDK script to a saved node or serialize an SDK resource reference.

Keep helpers small: load a scene without stale cache, find a node, pack and save with explicit ownership, inject and flush input, wait for physics steps, capture after drawing, report a failed check and finish. Require scripts to release held inputs. Keep example-specific node paths, expected coordinates and colors in examples and tests. A screenshot needs a real renderer and a fresh external directory. Reject ambiguous destinations before creating anything.

| Proposed command | Effect and failure boundary |
| --- | --- |
| `init PROJECT` | Create a minimal standard project in a new or empty directory. Refuse existing content. The sample game remains a separate example. |
| `run PROJECT SCRIPT` | Run an external script against the project, preserving the existing protocol. |
| `play PROJECT SCRIPT` | Use the same runner with rendering enabled. The script controls loading the main scene and the frame sequence. |
| `export PROJECT --preset NAME --output DIR` | Import and export a disposable copy using an existing preset. Clear inherited `SCLK_*` variables. Publish completed files only to a fresh external directory. No edits to the source project. |
| `snapshot PROJECT DIR` / `restore SNAPSHOT NEW_PROJECT` | Copy the working tree, including untracked and hidden files, to a new independent directory. Restore never overwrites a working project. Preserve source assets, scripts, settings and UID sidecars; exclude `.git` metadata and generated `.godot` caches. |
| `engine install` / `engine status` | Explicitly install or inspect a pinned editor. Normal commands never silently download or update it. |

## Isolation and distribution

Use a nonblocking OS lock on the canonical Linux project directory, not a file in `res://`. Keep it alive across the entire operation. Processes on unrelated projects must run in parallel. A session is a single command with its own child, lock and scratch directory. Persistent state consists of explicit user snapshots and a versioned engine cache. Do not promise rollback or a sandbox. Run trusted projects and scripts only; autoloads and external scripts have the user's permissions.

For snapshots and export staging, reject nested destinations, symlink traversal and special files. Never hard-link writable source files. Stage on the destination filesystem and publish without replacing an existing target. Remove only staging directories created by the command. Do not infer export cleanliness from the entry path: a user-created link inside a project can still be packaged.

Resolve `GODOT_BIN` first, then a managed pinned editor, then `godot` on `PATH`. A bad explicit override is an error. For managed installs, check the platform, verify pinned SHA-256 before installation, extract only the expected member and atomically install in the user cache. Keep export templates separate from the editor. Package the Rust executable without Python. Build and test per target in CI; distinguish build-only artifacts from platforms verified with real Godot. No automatic release on a branch push.

## Acceptance gates

1. Replace the Python executable with Rust. Build once, run all 33 existing tests (23 runner, 1 edit, 9 playtest) against that compiled binary without weakening assertions, and rerun the independent Linux export audit. Fail on missing prerequisites, skipped tests or a stale executable. Keep Python only for verification. Check interrupts, late writes after normal exit, long diagnostics, ambiguous paths and stdout forgery.
2. Demonstrate a cold external SDK script on a second project with different node names. Save and reload in a fresh process. Compare right input, released input and idle pixel positions. Check that neither the source tree nor the exported pack gains automation code.
3. Race two commands through different aliases of one project, then through two unrelated projects. Interrupt the lock holder, verify recovery, and prove snapshot restoration preserves original bytes without overwriting the source. Exercise failed exports and partial copies. Audit and launch the actual CLI export independently of the three-file fixture check, including a project with two legitimate game scripts.
4. Install into an empty cache, rerun offline, reject corrupt downloads and exercise the packaged CLI outside the repository. Run formatting, linting, Rust tests, real-engine tests and the release export audit. Record untested platforms and obtain explicit approval before publishing binaries.
