//! Values of the global options given on one line (internal)
//!
//! A global option is declared once, in `global_options`, and applies to
//! every command. On a line it may appear anywhere: before the first
//! command, among the options of any command, in any segment of a chain.
//! It holds one value for the whole line, so it is given at most once.
//!
//! [`GlobalValues`] collects the values met while a line is parsed. The
//! parser records into it ([`GlobalValues::record`]); the caller then
//! closes the line with [`GlobalValues::finish`], which merges the values
//! set at REPL launch, applies the defaults and checks the required
//! global options. The defaults are applied only there, after the merge:
//! a value set at launch is one the user typed, never a default.

use crate::config::schema::OptionDefinition;
use crate::error::{ParseError, Result};
use crate::parser::cli_parser::{check_choices, read_long_value, read_short_value};
use crate::parser::type_parser;
use std::collections::HashMap;

/// Global option values given on one line
#[derive(Debug)]
pub(crate) struct GlobalValues<'a> {
    /// Declared global options; empty when the application has none
    definitions: &'a [OptionDefinition],

    /// Values given on the line, by option name
    given: HashMap<String, String>,
}

impl<'a> GlobalValues<'a> {
    /// Start a line with no global value given yet
    pub(crate) fn new(definitions: &'a [OptionDefinition]) -> Self {
        Self {
            definitions,
            given: HashMap::new(),
        }
    }

    /// Global option whose long flag is `long` (typed without `--`)
    pub(crate) fn find_long(&self, long: &str) -> Option<&'a OptionDefinition> {
        self.definitions
            .iter()
            .find(|option| option.long.as_deref() == Some(long))
    }

    /// Global option whose short flag is `short` (typed without `-`)
    pub(crate) fn find_short(&self, short: &str) -> Option<&'a OptionDefinition> {
        self.definitions
            .iter()
            .find(|option| option.short.as_deref() == Some(short))
    }

    /// Long flags of the global options, as listed in unknown-option
    /// suggestions
    pub(crate) fn longs(&self) -> impl Iterator<Item = String> + '_ {
        self.definitions.iter().filter_map(|o| o.long.clone())
    }

    /// Short flags of the global options, as listed in unknown-option
    /// suggestions
    pub(crate) fn shorts(&self) -> impl Iterator<Item = String> + '_ {
        self.definitions.iter().filter_map(|o| o.short.clone())
    }

    /// Record the value given for `option` on the line
    ///
    /// # Errors
    ///
    /// - [`ParseError::InvalidChoice`] if the option declares `choices`
    ///   and `value` is not one of them
    /// - [`ParseError::DuplicateGlobalOption`] if the option was already
    ///   given on the line
    pub(crate) fn record(&mut self, option: &OptionDefinition, value: String) -> Result<()> {
        check_choices(option, &value)?;

        if self.given.contains_key(&option.name) {
            let flag = display_flag(option);
            return Err(ParseError::DuplicateGlobalOption {
                suggestion: Some(format!(
                    "Give {} once: its value applies to every command of the line.",
                    flag
                )),
                option: flag,
            }
            .into());
        }

        self.given.insert(option.name.clone(), value);
        Ok(())
    }

    /// Read the global options at the start of `args`, before the first
    /// command name
    ///
    /// Stops at the first word that is not the flag of a global option
    /// and returns the number of words read. A flag that is not global is
    /// left to the caller, which resolves it as a command name, as when
    /// the application declares no global option. Flags and values take
    /// the same forms as anywhere else on the line.
    ///
    /// # Errors
    ///
    /// Those of [`Self::record`], and the errors raised for a missing or
    /// mistyped value.
    pub(crate) fn read_leading(&mut self, args: &[String]) -> Result<usize> {
        let mut index = 0;

        while index < args.len() {
            let arg = &args[index];

            if let Some(body) = arg.strip_prefix("--") {
                let (name, inline) = match body.find('=') {
                    Some(eq) => (&body[..eq], Some(&body[eq + 1..])),
                    None => (body, None),
                };
                let Some(option) = self.find_long(name) else {
                    break;
                };
                let value = read_long_value(option, inline, args, &mut index)?;
                self.record(option, value)?;
            } else if is_short_flag(arg) {
                let Some(option) = self.find_short(&arg[1..2]) else {
                    break;
                };
                let value = read_short_value(option, &arg[1..2], arg, args, &mut index)?;
                self.record(option, value)?;
            } else {
                break;
            }

            index += 1;
        }

        Ok(index)
    }

    /// Values given on the line only, without defaults
    ///
    /// Used for the values given at REPL launch, which keep only what the
    /// user typed: a default must not stop a line from giving the option.
    pub(crate) fn into_given(self) -> HashMap<String, String> {
        self.given
    }

    /// Close the line: merge the launch values, apply the defaults and
    /// check the required global options
    ///
    /// `launch` holds the values set when the REPL was launched; it is
    /// empty in CLI mode and for scripts.
    ///
    /// # Errors
    ///
    /// - [`ParseError::GlobalOptionSetAtLaunch`] if the line gives an
    ///   option already set at launch
    /// - [`ParseError::MissingGlobalOption`] if a `required` option is
    ///   absent from both the line and the launch values
    pub(crate) fn finish(
        self,
        launch: &HashMap<String, String>,
    ) -> Result<HashMap<String, String>> {
        // Declaration order keeps the reported option deterministic
        for option in self.definitions {
            if self.given.contains_key(&option.name) && launch.contains_key(&option.name) {
                let flag = display_flag(option);
                return Err(ParseError::GlobalOptionSetAtLaunch {
                    suggestion: Some(format!(
                        "Remove {} from the line: the value given at launch applies \
                         to the whole session.",
                        flag
                    )),
                    option: flag,
                }
                .into());
            }
        }

        let mut values = launch.clone();
        values.extend(self.given);

        for option in self.definitions {
            if values.contains_key(&option.name) {
                continue;
            }
            if let Some(default) = &option.default {
                let parsed = type_parser::parse_value(default, option.option_type)?;
                values.insert(option.name.clone(), parsed);
            } else if option.required {
                let flag = display_flag(option);
                return Err(ParseError::MissingGlobalOption {
                    suggestion: Some(format!("Give {} anywhere on the line.", flag)),
                    option: flag,
                }
                .into());
            }
        }

        Ok(values)
    }
}

/// The flag of an option as typed: `--long`, or `-s` without a long form
pub(crate) fn display_flag(option: &OptionDefinition) -> String {
    match (&option.long, &option.short) {
        (Some(long), _) => format!("--{}", long),
        (None, Some(short)) => format!("-{}", short),
        (None, None) => option.name.clone(),
    }
}

/// Whether `arg` reads as a short flag rather than a value
///
/// Same rule as the parser: `-` followed by anything but a digit, so a
/// negative number stays a value.
pub(crate) fn is_short_flag(arg: &str) -> bool {
    arg.starts_with('-')
        && !arg.starts_with("--")
        && arg.len() > 1
        && !arg
            .chars()
            .nth(1)
            .map(|c| c.is_ascii_digit())
            .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::schema::ArgumentType;
    use crate::error::DynamicCliError;

    fn option(
        name: &str,
        short: Option<&str>,
        long: Option<&str>,
        option_type: ArgumentType,
    ) -> OptionDefinition {
        OptionDefinition {
            name: name.to_string(),
            short: short.map(str::to_string),
            long: long.map(str::to_string),
            option_type,
            required: false,
            default: None,
            description: String::new(),
            choices: vec![],
            repeatable: false,
            option_parameters: HashMap::new(),
        }
    }

    fn definitions() -> Vec<OptionDefinition> {
        let mut level = option("level", None, Some("level"), ArgumentType::String);
        level.choices = vec!["strict".to_string(), "relaxed".to_string()];
        let mut dir = option(
            "project-dir",
            Some("d"),
            Some("project-dir"),
            ArgumentType::Path,
        );
        dir.default = Some(".".to_string());
        vec![
            option("verbose", Some("v"), Some("verbose"), ArgumentType::Bool),
            dir,
            level,
            option("quiet", Some("q"), None, ArgumentType::Bool),
        ]
    }

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn read_leading_reads_every_flag_form() {
        let defs = definitions();
        let mut globals = GlobalValues::new(&defs);
        let args = words("-v --level=strict -dsrc run x");
        assert_eq!(globals.read_leading(&args).unwrap(), 3);
        let given = globals.finish(&HashMap::new()).unwrap();
        assert_eq!(given.get("verbose").map(String::as_str), Some("true"));
        assert_eq!(given.get("level").map(String::as_str), Some("strict"));
        assert_eq!(given.get("project-dir").map(String::as_str), Some("src"));
    }

    #[test]
    fn read_leading_reads_a_value_in_the_next_word() {
        let defs = definitions();
        let mut globals = GlobalValues::new(&defs);
        let args = words("--project-dir out run");
        assert_eq!(globals.read_leading(&args).unwrap(), 2);
    }

    #[test]
    fn into_given_leaves_defaults_out() {
        let defs = definitions();
        let mut globals = GlobalValues::new(&defs);
        globals.read_leading(&words("-v")).unwrap();
        let given = globals.into_given();
        assert_eq!(given.len(), 1);
        assert!(!given.contains_key("project-dir"));
    }

    #[test]
    fn read_leading_stops_at_a_word_that_is_not_a_global_flag() {
        let defs = definitions();
        for line in ["run -v", "--force run", "-x run", "-3 run"] {
            let mut globals = GlobalValues::new(&defs);
            assert_eq!(globals.read_leading(&words(line)).unwrap(), 0, "{}", line);
        }
    }

    #[test]
    fn read_leading_without_definitions_reads_nothing() {
        let mut globals = GlobalValues::new(&[]);
        assert_eq!(globals.read_leading(&words("--verbose run")).unwrap(), 0);
    }

    #[test]
    fn read_leading_reports_a_missing_value() {
        let defs = definitions();
        let mut globals = GlobalValues::new(&defs);
        let err = globals.read_leading(&words("--level")).unwrap_err();
        assert!(matches!(
            err,
            DynamicCliError::Parse(ParseError::InvalidSyntax { .. })
        ));
    }

    #[test]
    fn record_rejects_a_second_value() {
        let defs = definitions();
        let mut globals = GlobalValues::new(&defs);
        let err = globals
            .read_leading(&words("-v --verbose run"))
            .unwrap_err();
        match err {
            DynamicCliError::Parse(ParseError::DuplicateGlobalOption { option, .. }) => {
                assert_eq!(option, "--verbose")
            }
            other => panic!("expected DuplicateGlobalOption, got {:?}", other),
        }
    }

    #[test]
    fn record_rejects_a_value_outside_choices() {
        let defs = definitions();
        let mut globals = GlobalValues::new(&defs);
        let err = globals.read_leading(&words("--level lax run")).unwrap_err();
        match err {
            DynamicCliError::Parse(ParseError::InvalidChoice {
                arg_name, value, ..
            }) => {
                assert_eq!(arg_name, "level");
                assert_eq!(value, "lax");
            }
            other => panic!("expected InvalidChoice, got {:?}", other),
        }
    }

    #[test]
    fn finish_applies_defaults_and_keeps_launch_values() {
        let defs = definitions();
        let mut globals = GlobalValues::new(&defs);
        globals.read_leading(&words("--level relaxed")).unwrap();
        let launch = HashMap::from([("verbose".to_string(), "true".to_string())]);

        let values = globals.finish(&launch).unwrap();
        assert_eq!(values.get("verbose").map(String::as_str), Some("true"));
        assert_eq!(values.get("level").map(String::as_str), Some("relaxed"));
        assert_eq!(values.get("project-dir").map(String::as_str), Some("."));
        assert!(!values.contains_key("quiet"));
    }

    #[test]
    fn finish_rejects_an_option_set_at_launch() {
        let defs = definitions();
        let mut globals = GlobalValues::new(&defs);
        globals.read_leading(&words("-v")).unwrap();
        let launch = HashMap::from([("verbose".to_string(), "true".to_string())]);

        match globals.finish(&launch).unwrap_err() {
            DynamicCliError::Parse(ParseError::GlobalOptionSetAtLaunch { option, .. }) => {
                assert_eq!(option, "--verbose")
            }
            other => panic!("expected GlobalOptionSetAtLaunch, got {:?}", other),
        }
    }

    #[test]
    fn finish_reports_a_missing_required_option() {
        let mut defs = definitions();
        defs[2].required = true;

        match GlobalValues::new(&defs)
            .finish(&HashMap::new())
            .unwrap_err()
        {
            DynamicCliError::Parse(ParseError::MissingGlobalOption { option, .. }) => {
                assert_eq!(option, "--level")
            }
            other => panic!("expected MissingGlobalOption, got {:?}", other),
        }

        let launch = HashMap::from([("level".to_string(), "strict".to_string())]);
        assert!(GlobalValues::new(&defs).finish(&launch).is_ok());
    }

    #[test]
    fn display_flag_prefers_the_long_form() {
        let defs = definitions();
        assert_eq!(display_flag(&defs[0]), "--verbose");
        assert_eq!(display_flag(&defs[3]), "-q");
        assert_eq!(
            display_flag(&option("bare", None, None, ArgumentType::Bool)),
            "bare"
        );
    }
}
