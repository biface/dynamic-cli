//! Integration test — `CliApp::run()` at binary level (#118)
//!
//! `CliApp::run()` reads `std::env::args()` to choose the mode, so it is
//! tested on a real binary: the `task_runner` example, built once by
//! escargot. It declares two global options, `--quiet` / `-q` and
//! `--style` (`emoji` by default, or `ascii`).
//!
//! The three launch modes:
//!
//! - no argument: REPL;
//! - global options only: REPL, those values applying to every line;
//! - anything else: CLI, the arguments being one command line.
//!
//! REPL lines are piped on stdin. Each run gets its own `HOME` and
//! `XDG_DATA_HOME`, so the history the REPL reads and writes stays in a
//! temporary directory, never in the real data directory.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// Path of the `task_runner` example, built on first use
///
/// The example is built the way the outer build was: in the same target
/// directory (the parent of `CARGO_TARGET_TMPDIR`, `target/` or
/// `target/llvm-cov-target/` under `cargo llvm-cov`) and with the same
/// features. The nested build then reuses every artifact of the outer
/// one and only adds the example. Built with other features, it would
/// put a second variant of the crate next to the outer build's, which
/// IDE test runners can pick up by mistake, and under `cargo llvm-cov`
/// its runs would not count: the instrumentation flags reach the nested
/// build through the environment, but its symbols would differ from the
/// ones in the report.
fn task_runner() -> &'static Path {
    static BINARY: OnceLock<PathBuf> = OnceLock::new();
    BINARY.get_or_init(|| {
        let target_dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .parent()
            .expect("CARGO_TARGET_TMPDIR lies inside the target directory");
        escargot::CargoBuild::new()
            .example("task_runner")
            .manifest_path(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
            .target_dir(target_dir)
            .features(enabled_features().join(" "))
            .run()
            .expect("building the task_runner example")
            .path()
            .to_path_buf()
    })
}

/// Features of this crate enabled for the current test build
fn enabled_features() -> Vec<&'static str> {
    [
        ("wasm-plugins", cfg!(feature = "wasm-plugins")),
        ("sysinfo-plugin", cfg!(feature = "sysinfo-plugin")),
        ("env-plugin", cfg!(feature = "env-plugin")),
        ("config-plugin", cfg!(feature = "config-plugin")),
    ]
    .into_iter()
    .filter_map(|(name, enabled)| enabled.then_some(name))
    .collect()
}

/// Outcome of one launch
struct Launch {
    success: bool,
    stdout: String,
    stderr: String,
    /// Stands for the user's data directory; dropped with the launch
    data: tempfile::TempDir,
}

impl Launch {
    /// History file of the session, under the temporary data directory
    fn history(&self) -> PathBuf {
        self.data.path().join("tasks").join("history")
    }

    fn output(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }
}

/// Launch `task_runner` with `args`, `stdin` piped to it
///
/// Runs from the crate root, where the example finds its configuration
/// (`examples/configs/task_runner.yaml`).
fn launch(args: &[&str], stdin: &str) -> Launch {
    launch_in(tempfile::tempdir().unwrap(), args, stdin)
}

/// Launch `task_runner` like [`launch`], with `data` as the data directory
///
/// Passing the `data` of a previous launch replays a later session of the
/// same user.
fn launch_in(data: tempfile::TempDir, args: &[&str], stdin: &str) -> Launch {
    let mut child = Command::new(task_runner())
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env("HOME", data.path())
        .env("XDG_DATA_HOME", data.path())
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("launching task_runner");

    // A CLI launch may exit without reading stdin: ignore a broken pipe.
    let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());

    let output = child.wait_with_output().unwrap();
    Launch {
        success: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        data,
    }
}

// ============================================================================
// No argument: REPL
// ============================================================================

#[test]
fn no_argument_opens_the_repl() {
    let run = launch(&[], "add docs -p high\nlist\n:quit\n");

    assert!(run.success, "{}", run.output());
    assert!(
        run.stdout.contains("Task added with ID 0: docs"),
        "{}",
        run.output()
    );
    assert!(run.stdout.contains("🔴 docs - High"), "{}", run.output());

    // `:quit` wrote the history in the temporary data directory.
    let history = std::fs::read_to_string(run.history()).unwrap();
    assert!(history.contains("add docs -p high"), "{history}");
}

#[test]
fn exit_leaves_without_writing_the_history() {
    let run = launch(&[], "add docs\n:exit\n");

    assert!(run.success, "{}", run.output());
    assert!(
        run.stdout.contains("Task added with ID 0: docs"),
        "{}",
        run.output()
    );
    assert!(!run.history().exists());
}

#[test]
fn the_next_session_reads_the_history_back() {
    let first = launch(&[], "list\n:quit\n");
    assert!(first.success, "{}", first.output());

    // Same data directory: the REPL reads the history when the session
    // starts, so `:quit` writes back the previous lines with the new one.
    let second = launch_in(first.data, &[], "add docs\n:quit\n");
    assert!(second.success, "{}", second.output());

    let history = std::fs::read_to_string(second.history()).unwrap();
    let lines: Vec<&str> = history.lines().collect();
    let list = lines.iter().position(|l| *l == "list");
    let add = lines.iter().position(|l| *l == "add docs");
    assert!(
        matches!((list, add), (Some(l), Some(a)) if l < a),
        "{history}"
    );
}

// ============================================================================
// Global options only: REPL with launch values
// ============================================================================

#[test]
fn global_options_alone_open_the_repl_with_their_values() {
    let run = launch(
        &["--style", "ascii"],
        "add docs -p low\nadd more -q\nlist\nlist --style emoji\n:quit\n",
    );

    assert!(run.success, "{}", run.output());
    // The launch value applies to every line.
    assert!(run.stdout.contains("[L] docs - Low"), "{}", run.output());
    // A global option not set at launch is accepted on a line, for that
    // line only: `-q` silenced the second `add`, not the `list`.
    assert!(
        !run.stdout.contains("Task added with ID 1"),
        "{}",
        run.output()
    );
    assert!(run.stdout.contains("[M] more - Medium"), "{}", run.output());
    // A line cannot give a launch value again; the session goes on.
    assert!(run.output().contains("set at launch"), "{}", run.output());
    assert!(!run.stdout.contains("🟢"), "{}", run.output());
    assert!(run.history().exists());
}

#[test]
fn short_global_flag_alone_opens_the_repl() {
    let run = launch(&["-q"], "add docs\nlist\n:quit\n");

    assert!(run.success, "{}", run.output());
    assert!(!run.stdout.contains("Task added"), "{}", run.output());
    assert!(run.stdout.contains("docs - Medium"), "{}", run.output());
}

// ============================================================================
// Anything else: CLI
// ============================================================================

#[test]
fn a_command_runs_in_cli_mode() {
    let run = launch(&["add", "docs", "-p", "high"], ":quit\n");

    assert!(run.success, "{}", run.output());
    assert!(
        run.stdout.contains("Task added with ID 0: docs"),
        "{}",
        run.output()
    );
    assert!(run.stdout.contains("Priority: High"), "{}", run.output());
    // No REPL: stdin was not read, the data directory was not touched.
    assert!(!run.stdout.contains("Goodbye"), "{}", run.output());
    assert!(!run.data.path().join("tasks").exists());
}

#[test]
fn global_options_before_a_chain_run_in_cli_mode() {
    let run = launch(&["--style", "ascii", "add", "docs", "list"], "");

    assert!(run.success, "{}", run.output());
    assert!(run.stdout.contains("[M] docs - Medium"), "{}", run.output());
}

#[test]
fn quiet_global_option_in_cli_mode() {
    let run = launch(&["-q", "add", "docs"], "");

    assert!(run.success, "{}", run.output());
    assert_eq!(run.stdout, "");
}

#[test]
fn a_global_value_outside_choices_fails_in_cli_mode() {
    let run = launch(&["--style", "bogus"], ":quit\n");

    assert!(!run.success, "{}", run.output());
    assert!(run.stderr.contains("bogus"), "{}", run.output());
    assert!(!run.data.path().join("tasks").exists());
}

#[test]
fn a_launch_global_option_given_twice_fails_in_cli_mode() {
    let run = launch(&["-q", "--quiet"], ":quit\n");

    assert!(!run.success, "{}", run.output());
    assert!(run.stderr.contains("--quiet"), "{}", run.output());
    assert!(!run.data.path().join("tasks").exists());
}
