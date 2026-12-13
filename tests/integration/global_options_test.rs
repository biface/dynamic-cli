//! Integration test — global options from a YAML file (#118)
//!
//! Unit tests set global option definitions on the registry by hand. This
//! file goes through the whole public path instead: a YAML file read by
//! `CliBuilder::config_file()`, the loader, the validator, `build()`, then
//! `run_cli()` and `run_script()`. Handlers record what `get_global()`
//! returns, so each test checks the values a command actually receives.
//!
//! The REPL is covered at binary level in `launch_modes_test.rs`: building
//! a `ReplInterface` in-process reads the history from the real data
//! directory.

use dynamic_cli::error::{ConfigError, ParseError};
use dynamic_cli::prelude::*;
use std::any::Any;
use std::io::Write;
use std::sync::{Arc, Mutex};

// ============================================================================
// Fixtures
// ============================================================================

/// Global options: a flag, and a string with choices and a default.
const BASE_YAML: &str = r#"
metadata: { version: "1.0.0", prompt: "globals", prompt_suffix: " > " }
commands:
  - name: run
    description: "Run a target"
    required: false
    arguments:
      - { name: target, arg_type: string, required: true, description: "Target" }
    options:
      - { name: count, short: c, long: count, option_type: integer, required: false, default: "1", description: "Count" }
    implementation: run_handler
  - name: stop
    description: "Stop"
    required: false
    arguments: []
    options: []
    implementation: stop_handler
global_options:
  - { name: verbose, short: v, long: verbose, option_type: bool, required: false, description: "Verbose" }
  - name: level
    long: level
    option_type: string
    required: false
    default: "low"
    description: "Level"
    choices: [low, high]
"#;

/// One required global option on top of `BASE_YAML`'s.
const REQUIRED_YAML: &str = r#"
  - { name: profile, long: profile, option_type: string, required: true, description: "Profile" }
"#;

/// A command option reusing the long flag of a global option.
const COLLIDING_YAML: &str = r#"
metadata: { version: "1.0.0", prompt: "globals", prompt_suffix: " > " }
commands:
  - name: run
    description: "Run a target"
    required: false
    arguments: []
    options:
      - { name: loud, long: verbose, option_type: bool, required: false, description: "Loud" }
    implementation: run_handler
global_options:
  - { name: verbose, long: verbose, option_type: bool, required: false, description: "Verbose" }
"#;

struct NoContext;

impl ExecutionContext for NoContext {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// What one handler call received: command, `verbose`, `level`, `profile`
#[derive(Debug, PartialEq)]
struct Call {
    command: &'static str,
    verbose: Option<String>,
    level: Option<String>,
    profile: Option<String>,
}

type Calls = Arc<Mutex<Vec<Call>>>;

struct Recorder {
    command: &'static str,
    calls: Calls,
}

impl CommandHandler for Recorder {
    fn execute(&self, _: &mut dyn ExecutionContext, args: &ParsedArgs) -> dynamic_cli::Result<()> {
        let global = |name| args.get_global(name).map(String::from);
        self.calls.lock().unwrap().push(Call {
            command: self.command,
            verbose: global("verbose"),
            level: global("level"),
            profile: global("profile"),
        });
        Ok(())
    }
}

fn call(command: &'static str, verbose: Option<&str>, level: &str) -> Call {
    Call {
        command,
        verbose: verbose.map(String::from),
        level: Some(level.to_string()),
        profile: None,
    }
}

/// A file holding `content`, with the extension the loader expects
fn file_with(content: &str, suffix: &str) -> tempfile::NamedTempFile {
    let mut file = tempfile::Builder::new().suffix(suffix).tempfile().unwrap();
    file.write_all(content.as_bytes()).unwrap();
    file
}

/// Application built from `yaml`, and the calls its handlers record
///
/// The file is returned so it outlives the build.
fn app_from(yaml: &str) -> (dynamic_cli::Result<CliApp>, Calls, tempfile::NamedTempFile) {
    let calls: Calls = Arc::default();
    let config = file_with(yaml, ".yaml");
    let app = CliBuilder::new()
        .config_file(config.path())
        .context(Box::new(NoContext))
        .register_sync_handler(
            "run_handler",
            Box::new(Recorder {
                command: "run",
                calls: Arc::clone(&calls),
            }),
        )
        .register_sync_handler(
            "stop_handler",
            Box::new(Recorder {
                command: "stop",
                calls: Arc::clone(&calls),
            }),
        )
        .build();
    (app, calls, config)
}

/// Run one command line through `run_cli()`
fn run_line(yaml: &str, line: &str) -> (dynamic_cli::Result<()>, Vec<Call>) {
    let (app, calls, _config) = app_from(yaml);
    let args = line.split_whitespace().map(String::from).collect();
    let result = app.unwrap().run_cli(args);
    let calls = std::mem::take(&mut *calls.lock().unwrap());
    (result, calls)
}

fn with_required() -> String {
    format!("{BASE_YAML}{REQUIRED_YAML}")
}

// ============================================================================
// run_cli()
// ============================================================================

#[test]
fn global_options_before_the_command() {
    let (result, calls) = run_line(BASE_YAML, "--verbose --level high run a");
    result.unwrap();
    assert_eq!(calls, vec![call("run", Some("true"), "high")]);
}

#[test]
fn global_options_after_the_command_and_defaults() {
    let (result, calls) = run_line(BASE_YAML, "run a -v --count 2");
    result.unwrap();
    assert_eq!(calls, vec![call("run", Some("true"), "low")]);
}

#[test]
fn a_global_option_applies_to_every_command_of_a_chain() {
    let (result, calls) = run_line(BASE_YAML, "run a --level high stop");
    result.unwrap();
    assert_eq!(
        calls,
        vec![call("run", None, "high"), call("stop", None, "high")]
    );
}

#[test]
fn a_global_option_given_twice_in_a_chain_fails_before_running() {
    let (result, calls) = run_line(BASE_YAML, "run a --verbose stop -v");
    match result {
        Err(DynamicCliError::Parse(ParseError::DuplicateGlobalOption { option, .. })) => {
            assert_eq!(option, "--verbose");
        }
        other => panic!("expected DuplicateGlobalOption, got {other:?}"),
    }
    assert!(calls.is_empty());
}

#[test]
fn a_value_outside_choices_is_rejected() {
    let (result, calls) = run_line(BASE_YAML, "run a --level medium");
    match result {
        Err(DynamicCliError::Parse(ParseError::InvalidChoice { value, choices, .. })) => {
            assert_eq!(value, "medium");
            assert_eq!(choices, vec!["low", "high"]);
        }
        other => panic!("expected InvalidChoice, got {other:?}"),
    }
    assert!(calls.is_empty());
}

#[test]
fn a_required_global_option_missing_from_the_line_fails_it() {
    let (result, calls) = run_line(&with_required(), "run a stop");
    match result {
        Err(DynamicCliError::Parse(ParseError::MissingGlobalOption { option, .. })) => {
            assert_eq!(option, "--profile");
        }
        other => panic!("expected MissingGlobalOption, got {other:?}"),
    }
    assert!(calls.is_empty());
}

#[test]
fn a_required_global_option_given_once_serves_the_chain() {
    let (result, calls) = run_line(&with_required(), "run a stop --profile dev");
    result.unwrap();
    assert_eq!(calls.len(), 2);
    assert!(calls.iter().all(|c| c.profile.as_deref() == Some("dev")));
}

// ============================================================================
// run_script()
// ============================================================================

#[test]
fn each_script_line_holds_its_own_global_values() {
    let (app, calls, _config) = app_from(BASE_YAML);
    let script = file_with(
        "# global options are per line\n\
         --verbose run a\n\
         run b\n\
         run c --level high stop\n\
         run d --level medium\n",
        ".txt",
    );

    let outcome = app
        .unwrap()
        .run_script(script.path(), ScriptErrorPolicy::Continue)
        .unwrap();

    assert_eq!(outcome.lines_executed, 4);
    assert_eq!(outcome.lines_succeeded, 3);
    assert_eq!(outcome.failures.len(), 1);
    assert_eq!(outcome.failures[0].0, 5);
    // A script reports each failing line as an execution error
    // carrying the line number and the parse error.
    assert!(
        outcome.failures[0]
            .1
            .to_string()
            .contains("Invalid value for level: 'medium'"),
        "{}",
        outcome.failures[0].1
    );
    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            call("run", Some("true"), "low"),
            call("run", None, "low"),
            call("run", None, "high"),
            call("stop", None, "high"),
        ]
    );
}

#[test]
fn a_script_line_missing_a_required_global_option_fails_alone() {
    let (app, calls, _config) = app_from(&with_required());
    let script = file_with("--profile dev run a\nrun b\n", ".txt");

    let outcome = app
        .unwrap()
        .run_script(script.path(), ScriptErrorPolicy::Continue)
        .unwrap();

    assert_eq!(outcome.lines_succeeded, 1);
    assert_eq!(outcome.failures[0].0, 2);
    assert_eq!(calls.lock().unwrap().len(), 1);
}

// ============================================================================
// build()
// ============================================================================

#[test]
fn a_command_option_reusing_a_global_flag_is_rejected_at_build() {
    let (app, _calls, _config) = app_from(COLLIDING_YAML);
    match app {
        Err(DynamicCliError::Config(ConfigError::InvalidSchema { reason, .. })) => {
            assert!(reason.contains("verbose"), "{reason}");
        }
        Err(other) => panic!("expected InvalidSchema, got {other:?}"),
        Ok(_) => panic!("expected InvalidSchema, the configuration was accepted"),
    }
}

#[test]
fn a_repeatable_global_option_is_rejected_at_build() {
    let yaml = BASE_YAML.replace(
        "option_type: bool, required: false, description: \"Verbose\" }",
        "option_type: bool, required: false, repeatable: true, description: \"Verbose\" }",
    );
    assert_ne!(yaml, BASE_YAML);
    let (app, _calls, _config) = app_from(&yaml);
    assert!(matches!(
        app,
        Err(DynamicCliError::Config(ConfigError::InvalidSchema { .. }))
    ));
}
