# Scenelark architecture

Scenelark runs native GDScript against a standard Godot project. Rust owns the command line, files outside the project and process lifetime. Godot owns scenes, resources, input, physics and rendering. The game never needs Scenelark to run. The implementation is one Cargo package and one `sclk` binary, with no resident service, network listener, project plugin, language interpreter or engine fork. Start with the official Linux x86-64 Godot 4.8 editor; an export template can run a game but cannot replace the editor for automation.

The CLI is designed to be self-contained for agents. `sclk --help` embeds the offline start guide, each subcommand embeds its own usage and available guidance, and `sclk guide` and `sclk example` serve the remaining recipes and complete external scripts from the binary.

## One command owns one run

| Boundary | Owns | Does not own |
| --- | --- | --- |
| CLI (`clap`, `src/cli.rs`) | Parse arguments, route commands, choose the exit status and serialize one JSON response; embed the start guide and per-command help | Godot command construction, scene logic or script execution |
| Built-in tasks (`src/main.rs`, `sdk/*.gd`) | Materialize a private task script for `api`, `inspect`, `capture` and `eval`, then run it through the same supervisor; print `guide` and `example` text | Adding scripts or SDK files to `res://`; interpreting gameplay results |
| Project (`src/project.rs`) | Canonicalize paths, acquire an exclusive project lock, allocate private external scratch space, validate entry scripts | Engine discovery, automatic recovery or rollback |
| Engine (`src/engine.rs`) | Resolve an executable, build argument vectors and set child-only environment variables | Shell interpolation or parsing script results |
| Supervisor (`src/supervisor.rs`) | Spawn, drain both pipes concurrently, bound diagnostics, enforce deadlines, stop and reap the process group or job object | Interpreting game state |
| Protocol (`src/protocol.rs`) | Validate the result file and preserve its original JSON text | Deciding whether a gameplay assertion is true |
| SDK (`sdk/scenelark.gd`) | Scene operations, frame-aware input, capture and explicit result reporting | Running Rust, installing anything or entering the game project |
| Workspace (`src/workspace.rs`, `src/tree.rs`) | `init`, snapshot, restore and export; staging and no-replace publication; signal cancellation | Engine behavior or export correctness |
| Installer (`src/installer.rs`) | Explicit pinned editor download, SHA-256 verification and atomic installation | Selecting a different editor or updating automatically |

Keep CLI routing, the Cargo manifest and the lockfile under one owner. Pass owned paths and argument vectors across module boundaries. Keep Godot-specific behavior out of the generic supervisor so the same cancellation and deadline code works for an import, export, capture or rendered playtest.

## Agent-facing commands

`sclk --help` prints the start guide from `docs/start.txt`, and `sclk guide` prints the same text. `sclk guide eval`, `run`, `edit`, `play`, `export` and `sdk` serve focused recipes or the exact SDK source. `sclk example create`, `edit` and `playtest` serve the complete scripts from `examples/`. All of these are embedded in the binary, so they work without network access or a repository checkout.

`api`, `inspect`, `capture` and `eval` are built-in tasks: Rust writes a task script from `sdk/` into the private scratch directory and executes it through the normal runner. The project never receives automation files. Each built-in still follows the same lock, scratch, timeout, diagnostic and JSON rules as `run`.

Two boundaries matter for callers. `sclk inspect` loads and instantiates a saved scene off-tree, so `_ready`, physics and gameplay do not run and the result describes saved scene state. Instantiation and property reads can still execute `_init`, property getters and project autoloads, so `inspect` is not guaranteed to be side-effect free. `sclk api` queries the installed engine's class metadata in an empty temporary project without loading the game; it lists engine classes, members and constants, not a guarantee that every member is callable from a game `SceneTree`, and it does not include project scripts or autoloads. Runtime state belongs to `eval`, `run` or `play`.

## Preserve the runner contract

`sclk run PROJECT EXTERNAL.gd [--render] [--timeout SECONDS] [-- args...]` stays compatible. Accept an existing empty directory or a Godot project. Resolve existing paths strictly before launch. Reject an entry inside the project and any path Godot would reinterpret. Use the canonical project as the child working directory and `--path .`. Forward arguments after `--` without shell evaluation; Godot's own whitespace and `%20` transformations still apply.

1. Validate arguments, including a finite timeout greater than zero and at most 86,400 seconds (default 60). Acquire the project lock before inspecting mutable project contents. A competing writer fails immediately.
2. Allocate a private temporary directory outside the project. Set `SCLK_RESULT` to a new file path there and materialize the optional SDK as `SCLK_SDK`. Clear inherited `SCLK_*` variables from the child environment and keep the rest of the parent environment unchanged. Do not auto-import resources.
3. Launch `--headless` by default. For `--render` on Linux use `xvfb-run -a`, Mesa software OpenGL, GL Compatibility and dummy audio. On macOS and Windows use the native editor window with GL Compatibility and dummy audio. Put the wrapper and its descendants in the same process group, or in a Windows job object created before the child resumes.
4. Forward both log streams to stderr. Scan engine stderr for diagnostics even after the script writes its result. Terminate remaining group members on normal exit as well as cancellation, reap the child and bound the final pipe drain before releasing the lock. `run` does not support background jobs. Bound diagnostics retained in memory. Never retry a partially completed write.
5. Require an exit status of zero, no detected engine error and a UTF-8 JSON object with boolean `ok:true`. Validate with Serde, then forward the trimmed original text plus one newline to preserve number formatting and key order. For failure emit `{"ok":false,"error":"..."}` and exit nonzero. An explicit script failure must survive a zero engine exit. A printed success line cannot substitute for the result file. Open the result without blocking and require a regular file, rejecting symlinks and special files.
6. Remove per-run scratch files and release the lock on every handled exit. A failed script can leave edits behind. A lock coordinates cooperating CLI processes, not the editor or arbitrary filesystem writers.

## Keep automation outside the game

The caller owns the external `SceneTree` script. Plain scripts keep working without the SDK. Bundle the optional SDK as GDScript source in the executable and materialize it under the run directory. Pass its absolute path in `SCLK_SDK`; load it at runtime without `class_name`, an autoload, an import pass or additions to `res://`. Verify absolute loading on a cold project before expanding the SDK. Never attach an SDK script to a saved node or serialize an SDK resource reference.

Keep helpers small: load a scene without stale cache, find a node, pack and save with explicit ownership, inject and flush input, wait for physics steps, capture after drawing, report a failed check and finish. Require scripts to release held inputs. Keep example-specific node paths, expected coordinates and colors in examples and tests. A screenshot needs a real renderer and a fresh external directory. Reject ambiguous destinations before creating anything.

The SDK preserves existing scene UIDs on save and rejects compressed binary scenes on overwrite. Use `PackedScene.GEN_EDIT_STATE_MAIN` when editing so inherited scripts are not pinned by an ordinary runtime instance. New nodes that must be packed need an explicit `owner`.

## Command effects and failure boundaries

| Command | Effect and failure boundary |
| --- | --- |
| `guide [TOPIC]` / `example NAME` | Print embedded text to stdout. No JSON object and no engine launch. |
| `api [CLASS] [--search QUERY]` | Query installed engine class metadata in an empty temporary project. Does not load the game or include project scripts; metadata is not a runtime callability guarantee. |
| `import PROJECT` | Run Godot's import pass in place. Writes caches and sidecars; refuses a directory without `project.godot`; default timeout 300 seconds. |
| `inspect PROJECT [--scene PATH] [--node PATH]` | Instantiate a saved scene off-tree and report the hierarchy or one node's editor-visible properties. Does not run `_ready` or gameplay, but `_init`, getters and autoloads can still run; output is capped and sets `truncated`. |
| `capture PROJECT OUTPUT.png` | Run the scene normally, wait physics steps and save a new PNG outside the project through a private staging file and no-replace hard link. Requires rendering; refuses an existing or in-project output. |
| `eval PROJECT [CODE]` | Run a GDScript function body with `self` as a fresh `SceneTree` and `sdk` preloaded. Returns `{"ok":true,"value":...}`; detected engine errors fail the command. Reads code from stdin when omitted. |
| `init PROJECT` | Create a minimal standard project in a new or empty directory. Refuse existing content. |
| `run PROJECT SCRIPT` | Run an external script against the project with the existing protocol. |
| `play PROJECT SCRIPT` | Use the same runner with rendering enabled. The script controls loading the main scene and the frame sequence. |
| `snapshot PROJECT DIR` / `restore SNAPSHOT NEW_PROJECT` | Copy the working tree, including untracked and hidden files, to a new independent directory. Restore never overwrites a working project. Preserve source assets, scripts, settings and UID sidecars; exclude `.git` metadata and generated `.godot` caches. |
| `export PROJECT --preset NAME --output DIR` | Linux x86-64 only. Import and export a disposable copy using an existing preset, clear inherited `SCLK_*` variables and publish completed files only to a fresh external directory. Requires a separate PCK and matching 4.8 template. No edits to the source project. |
| `engine install` / `engine status` | Explicitly install or inspect a pinned Linux x86-64 editor. Normal commands never silently download or update it. |

## Isolation and distribution

Use a nonblocking OS lock on the canonical project directory, not a file in `res://`. Keep it alive across the entire operation. Unix locks the directory with `flock`; Windows creates a named mutex from the directory's volume and file identity so case aliases, junctions and short names share one lock. Processes on unrelated projects must run in parallel. A session is a single command with its own child, lock and scratch directory. Persistent state consists of explicit user snapshots and a versioned engine cache. Do not promise rollback or a sandbox. Run trusted projects and scripts only; autoloads and external scripts have the user's permissions.

For snapshots and export staging, reject nested destinations, symlink traversal and special files. Never hard-link writable source files. Stage on the destination filesystem and publish without replacing an existing target. Remove only staging directories created by the command. Do not infer export cleanliness from the entry path: a user-created link inside a project can still be packaged.

Resolve `GODOT_BIN` first, then a managed pinned editor, then `godot` on `PATH`. A bad explicit override is an error. For managed installs, check the platform, verify pinned SHA-256 before installation, extract only the expected member and atomically install in the user cache. A valid install works offline, and a corrupt managed binary fails rather than triggering a silent replacement. Keep export templates separate from the editor. Package the Rust executable without Python. Build and test per target in CI; distinguish build-only artifacts from platforms verified with real Godot.

## Release and installation channels

Before the first release, the repository has only source builds and the `.in` templates in `Formula/` and `bucket/`. There is no published release metadata to fetch, and the README and installation guide distinguish this state from post-release installs.

Publishing is a manual, explicitly authorized release flow modeled on `4fuu/uri-agent`. Versions use `YYYY.MDD.REVISION` in Asia/Hong_Kong. The release workflow validates the version and date, runs the same CI jobs, stages the tested archives without rebuilding, computes hashes, updates `Formula/sclk.rb` and `bucket/sclk.json` on `main` with the real release URLs and hashes, creates tag `v<version>` and publishes the release. It then runs installer smoke checks for the Linux script, Homebrew formula and Scoop manifest payload. A published tag and its assets are never replaced; a bad release is fixed with a new revision. The [release guide](release.md) owns the exact procedure.

After publication, users install through the Linux shell script, the Apple Silicon Homebrew tap, or the Windows x64 Scoop bucket. Archives contain only `sclk` (Unix) or `sclk.exe` (Windows); Godot is still installed separately, and managed `sclk engine install` remains Linux x86-64 only. The [installation guide](installation.md) owns the channel commands and verification details.

## What is verified

CI runs the full Linux workflow on Debian 13: install build and rendering dependencies, check formatting and Clippy, run Rust tests, run `python3 tests/verify.py` against the binary reported by Cargo, build the release binary, exercise the installer and run the packaged CLI check outside the checkout. The acceptance suites require the official Godot 4.8 editor, Python, Pillow and rendering dependencies; Python is not needed to run `sclk`. An independent export audit checks exported copies, launches the executable and rejects unexpected scripts in the pack.

macOS and Windows jobs build the executable and run the available native tests and install smoke checks. The real-engine game workflow, managed editor install and Linux export target Linux x86-64. macOS and Windows rendering requires a graphical session. Known limits stay explicit: no sandbox, no rollback, no background jobs, a lock that covers only cooperating Scenelark commands, `inspect` describes saved scene state, and `api` reports engine metadata rather than runtime availability.
