//! Dynamic help generation for CLI applications
//!
//! This module provides the [`HelpFormatter`] trait and its default
//! implementation [`DefaultHelpFormatter`], which generate help text
//! from a [`CommandsConfig`] at runtime.
//!
//! # Design
//!
//! - The trait is public and `dyn`-compatible so users can supply custom implementations.
//! - The default implementation outputs English-only text; custom implementations
//!   choose their own language.
//! - The formatter is instantiated lazily — only when help is requested
//!   (`--help`, `-h`, or the `:help` directive in the REPL) — and outputs
//!   to the terminal only.
//! - In the REPL, the application help is followed by the list of
//!   directives, rendered by [`HelpFormatter::format_directives`]. That
//!   method has a default implementation, so a custom formatter only needs
//!   [`HelpFormatter::format_app`] and [`HelpFormatter::format_command`].
//!
//! # Extension point
//!
//! Users of the framework can supply their own formatter via
//! [`CliBuilder::help_formatter()`](crate::builder::CliBuilder::help_formatter):
//!
//! ```
//! use dynamic_cli::help::HelpFormatter;
//! use dynamic_cli::config::schema::CommandsConfig;
//!
//! struct MyFormatter;
//!
//! impl HelpFormatter for MyFormatter {
//!     fn format_app(&self, config: &CommandsConfig) -> String {
//!         format!("Custom help for {}", config.metadata.prompt)
//!     }
//!
//!     fn format_command(&self, config: &CommandsConfig, command: &str) -> String {
//!         format!("Custom help for command '{command}' in {}", config.metadata.prompt)
//!     }
//! }
//! ```

use crate::config::directive::{DirectiveDefinition, DIRECTIVE_PREFIX};
use crate::config::schema::{
    ArgumentType, CommandDefinition, CommandsConfig, OptionDefinition, ValidationRule,
};
use colored::Colorize;

// ============================================================================
// Public trait
// ============================================================================

/// Generates help text from a runtime configuration.
///
/// [`format_app`](Self::format_app) and
/// [`format_command`](Self::format_command) receive the full
/// [`CommandsConfig`] so implementations have access to metadata, commands,
/// and global options. [`format_directives`](Self::format_directives)
/// receives the REPL directive table and has a default implementation, so
/// a formatter only needs the first two methods.
///
/// # Object safety
///
/// This trait has no generic methods and no `Self` return types, so it is
/// fully `dyn`-compatible. It can be used as `Box<dyn HelpFormatter>`.
///
/// # Example
///
/// ```
/// use dynamic_cli::help::{HelpFormatter, DefaultHelpFormatter};
/// use dynamic_cli::config::schema::{CommandsConfig, Metadata};
///
/// let config = CommandsConfig {
///     metadata: Metadata {
///         version: "1.0.0".to_string(),
///         prompt: "myapp".to_string(),
///         prompt_suffix: " > ".to_string(),
///     },
///     commands: vec![],
///     global_options: vec![],
///     directives: vec![],
/// };
///
/// let formatter = DefaultHelpFormatter::new();
/// let help = formatter.format_app(&config);
/// assert!(help.contains("myapp"));
/// assert!(help.contains("1.0.0"));
/// ```
pub trait HelpFormatter {
    /// Generate help text for the whole application.
    ///
    /// Lists all commands with their descriptions, and prints usage.
    fn format_app(&self, config: &CommandsConfig) -> String;

    /// Generate help text for a single command.
    ///
    /// Looks up `command` by name **or alias** and prints its arguments,
    /// options, and aliases. If the command is not found, returns an
    /// informative error string (never panics).
    fn format_command(&self, config: &CommandsConfig, command: &str) -> String;

    /// Generate the list of REPL directives.
    ///
    /// `directives` is the effective table, with the names, aliases and
    /// descriptions set by the `directives:` configuration section. The
    /// REPL shows the result after the application help.
    ///
    /// Names and aliases are stored without their leading `:`; the output
    /// is expected to show it, since that is what the user types.
    ///
    /// The default implementation renders plain text, without colours:
    ///
    /// ```text
    /// DIRECTIVES:
    ///     :help [command]      Show the application help, or the help of a command [aliases: :h, :?]
    ///     :load <path>         Run every line of a script file
    ///     :quit                Save the session history and leave [aliases: :q]
    ///     :exit                Leave without saving the session history
    /// ```
    ///
    /// It returns an empty string for an empty table.
    ///
    /// # Example
    ///
    /// ```
    /// use dynamic_cli::config::{effective_directives, DirectiveDefinition, ReplDirective};
    /// use dynamic_cli::config::schema::CommandsConfig;
    /// use dynamic_cli::help::HelpFormatter;
    ///
    /// struct MyFormatter;
    ///
    /// impl HelpFormatter for MyFormatter {
    ///     fn format_app(&self, _config: &CommandsConfig) -> String {
    ///         String::new()
    ///     }
    ///     fn format_command(&self, _config: &CommandsConfig, command: &str) -> String {
    ///         command.to_string()
    ///     }
    /// }
    ///
    /// let overrides = vec![DirectiveDefinition {
    ///     implementation: ReplDirective::Help,
    ///     name: "aide".to_string(),
    ///     aliases: vec![],
    ///     description: "Afficher l'aide".to_string(),
    /// }];
    /// let list = MyFormatter.format_directives(&effective_directives(&overrides));
    /// assert!(list.contains(":aide [command]"));
    /// assert!(list.contains("Afficher l'aide"));
    /// ```
    fn format_directives(&self, directives: &[DirectiveDefinition]) -> String {
        directive_section(directives, false)
    }
}

// ============================================================================
// Default implementation
// ============================================================================

/// Default help formatter — colored, aligned, English-only output.
///
/// Outputs English text to the terminal. If you need another language,
/// implement [`HelpFormatter`] and supply it via
/// [`CliBuilder::help_formatter()`](crate::builder::CliBuilder::help_formatter).
/// Uses the [`colored`] crate for terminal output. Colours are applied
/// automatically and disabled when the terminal does not support them.
///
/// Column widths are computed dynamically so that descriptions are aligned
/// regardless of command or argument name lengths.
///
/// # Example
///
/// ```
/// use dynamic_cli::help::DefaultHelpFormatter;
///
/// let fmt = DefaultHelpFormatter::new();
/// // or equivalently:
/// let fmt = DefaultHelpFormatter::default();
/// ```
#[derive(Debug, Default)]
pub struct DefaultHelpFormatter;

impl DefaultHelpFormatter {
    /// Create a new `DefaultHelpFormatter`.
    pub fn new() -> Self {
        Self
    }

    // -----------------------------------------------------------------------
    // Private helpers
    // -----------------------------------------------------------------------

    /// Return the display string for an [`ArgumentType`].
    fn type_label(t: ArgumentType) -> &'static str {
        t.as_str()
    }

    /// Pad `s` to at least `width` characters with trailing spaces.
    ///
    /// `width` must be measured with [`display_width`], which counts
    /// characters the same way.
    fn pad(s: &str, width: usize) -> String {
        format!("{:<width$}", s, width = width)
    }

    /// Resolve a command by name or alias. Returns `None` if not found.
    fn find_command<'a>(config: &'a CommandsConfig, name: &str) -> Option<&'a CommandDefinition> {
        config
            .commands
            .iter()
            .find(|cmd| cmd.name == name || cmd.aliases.iter().any(|a| a == name))
    }

    /// Format the ARGUMENTS section of a command.
    ///
    /// Each line ends with a summary of the argument's validation rules,
    /// e.g. `[>= 0]` or `[ext: yaml|yml] [must exist]`.
    fn format_arguments(cmd: &CommandDefinition) -> String {
        if cmd.arguments.is_empty() {
            return String::new();
        }

        // Compute column width from the longest argument name.
        let col_width = cmd
            .arguments
            .iter()
            .map(|a| display_width(&a.name))
            .max()
            .unwrap_or(0)
            + 4; // minimum padding

        let mut out = format!("\n{}\n", "ARGUMENTS:".bold());
        for arg in &cmd.arguments {
            let req = if arg.required { "required" } else { "optional" };
            let label = format!("({}, {req})", Self::type_label(arg.arg_type));
            out.push_str(&format!(
                "    {}  {}  {}{}\n",
                Self::pad(&arg.name, col_width).green(),
                label.dimmed(),
                arg.description,
                Self::validation_summary(&arg.validation).dimmed()
            ));
        }
        out
    }

    /// Summarise validation rules as bracketed notes, each preceded by a
    /// space: `[>= 0]`, `[<= 100]`, `[0..=100]`, `[ext: yaml|yml]`,
    /// `[must exist]`.
    ///
    /// Rules that check nothing (`must_exist: false`, a range without
    /// bounds, an empty extension list) are left out. Empty when no rule
    /// remains.
    fn validation_summary(rules: &[ValidationRule]) -> String {
        rules
            .iter()
            .filter_map(|rule| match rule {
                ValidationRule::MustExist { must_exist: true } => Some("must exist".to_string()),
                ValidationRule::MustExist { must_exist: false } => None,
                ValidationRule::Extensions { extensions } if extensions.is_empty() => None,
                ValidationRule::Extensions { extensions } => {
                    Some(format!("ext: {}", extensions.join("|")))
                }
                ValidationRule::Range { min, max } => match (min, max) {
                    (Some(min), Some(max)) => Some(format!("{min}..={max}")),
                    (Some(min), None) => Some(format!(">= {min}")),
                    (None, Some(max)) => Some(format!("<= {max}")),
                    (None, None) => None,
                },
            })
            .map(|note| format!(" [{note}]"))
            .collect()
    }

    /// Build the flag string of an option: long form first, then short
    /// form (`--verbose, -v`), or the name when it has neither.
    fn option_flags(opt: &OptionDefinition) -> String {
        let long = opt.long.as_deref().map(|l| format!("--{l}"));
        let short = opt.short.as_deref().map(|s| format!("-{s}"));
        match (long, short) {
            (Some(long), Some(short)) => format!("{long}, {short}"),
            (Some(flag), None) | (None, Some(flag)) => flag,
            (None, None) => opt.name.clone(),
        }
    }

    /// Build the label after an option's flags: markers in parentheses,
    /// then the allowed values.
    ///
    /// A scalar option shows its type, `(string)`; a repeatable option
    /// shows `(repeatable)` instead, since its occurrences are typed by
    /// their sub-parameters. `required` is added to mandatory options.
    /// `choices` follow in braces: the allowed values of a scalar option,
    /// the discriminants of a repeatable one (their keys are left to the
    /// item help).
    fn option_label(opt: &OptionDefinition) -> String {
        let kind = if opt.repeatable {
            "repeatable"
        } else {
            Self::type_label(opt.option_type)
        };
        let mut label = if opt.required {
            format!("({kind}, required)")
        } else {
            format!("({kind})")
        };
        if !opt.choices.is_empty() {
            label.push_str(&format!(" {{{}}}", opt.choices.join("|")));
        }
        label
    }

    /// Format a section of options under `title` (`OPTIONS:`,
    /// `GLOBAL OPTIONS:`). Empty when `options` is empty.
    fn format_option_section(title: &str, options: &[OptionDefinition]) -> String {
        if options.is_empty() {
            return String::new();
        }

        let flags: Vec<String> = options.iter().map(Self::option_flags).collect();
        let col_width = flags.iter().map(|f| display_width(f)).max().unwrap_or(0) + 4;

        let mut out = format!("\n{}\n", title.bold());
        for (opt, flag) in options.iter().zip(flags.iter()) {
            let default_note = opt
                .default
                .as_deref()
                .map(|d| format!(" [default: {d}]"))
                .unwrap_or_default();
            out.push_str(&format!(
                "    {}  {}  {}{}\n",
                Self::pad(flag, col_width).yellow(),
                Self::option_label(opt).dimmed(),
                opt.description,
                default_note.dimmed()
            ));
        }
        out
    }

    /// Format the ALIASES section of a command.
    fn format_aliases(cmd: &CommandDefinition) -> String {
        if cmd.aliases.is_empty() {
            return String::new();
        }
        format!(
            "\n{}\n    {}\n",
            "ALIASES:".bold(),
            cmd.aliases.join(", ").italic()
        )
    }

    /// Build the inline usage of a command after its name (e.g.
    /// `<input> [output] [options] [global options]`).
    ///
    /// `[global options]` is added when the application declares any.
    /// Tokens are joined by single spaces, without leading or trailing
    /// space; the result is empty for a command with neither arguments nor
    /// options, in an application without global options.
    fn usage_args(cmd: &CommandDefinition, has_global_options: bool) -> String {
        let mut tokens: Vec<String> = cmd
            .arguments
            .iter()
            .map(|a| {
                if a.required {
                    format!("<{}>", a.name)
                } else {
                    format!("[{}]", a.name)
                }
            })
            .collect();

        if !cmd.options.is_empty() {
            tokens.push("[options]".to_string());
        }

        if has_global_options {
            tokens.push("[global options]".to_string());
        }

        tokens.join(" ")
    }
}

impl HelpFormatter for DefaultHelpFormatter {
    /// Format the application-level help (list of all commands).
    ///
    /// # Output structure
    ///
    /// ```text
    /// myapp 1.0.0
    ///
    /// USAGE:
    ///     <command> [arguments] [options] [global options]
    ///
    /// COMMANDS:
    ///     hello      Say hello to someone
    ///     process    Process data files
    ///
    /// GLOBAL OPTIONS:
    ///     --verbose, -v      (bool)  Report more detail
    /// ```
    ///
    /// `[global options]` and the GLOBAL OPTIONS section only appear when
    /// the configuration declares global options.
    ///
    /// The output is the same in CLI and REPL mode. How to ask for the help
    /// of one command differs between them, so the interface appends that
    /// line itself.
    fn format_app(&self, config: &CommandsConfig) -> String {
        let mut out = String::new();

        // Header: "prompt version"
        out.push_str(&format!(
            "{} {}\n",
            config.metadata.prompt.bold().cyan(),
            config.metadata.version.dimmed()
        ));

        // USAGE
        out.push('\n');
        out.push_str(&format!("{}\n", "USAGE:".bold()));
        let globals = if config.global_options.is_empty() {
            ""
        } else {
            " [global options]"
        };
        out.push_str(&format!(
            "    {} [arguments] [options]{globals}\n",
            "<command>".green()
        ));

        // COMMANDS
        if !config.commands.is_empty() {
            out.push('\n');
            out.push_str(&format!("{}\n", "COMMANDS:".bold()));

            let col_width = config
                .commands
                .iter()
                .map(|c| display_width(&c.name))
                .max()
                .unwrap_or(0)
                + 4;

            for cmd in &config.commands {
                out.push_str(&format!(
                    "    {}  {}\n",
                    Self::pad(&cmd.name, col_width).green(),
                    cmd.description
                ));
            }
        }

        // GLOBAL OPTIONS (omitted when there are none)
        out.push_str(&Self::format_option_section(
            "GLOBAL OPTIONS:",
            &config.global_options,
        ));

        out
    }

    /// Format help for a single command, looked up by name or alias.
    ///
    /// # Output structure
    ///
    /// ```text
    /// add — Add a task
    ///
    /// USAGE:
    ///     add <title> [options] [global options]
    ///
    /// ARGUMENTS:
    ///     title      (string, required)  Task title
    ///
    /// OPTIONS:
    ///     --priority, -p      (string) {low|medium|high}  Task priority [default: medium]
    ///     --notify            (repeatable) {email|webhook}  Notify on completion
    ///
    /// GLOBAL OPTIONS:
    ///     --verbose, -v      (bool)  Report more detail
    ///
    /// ALIASES:
    ///     new
    /// ```
    ///
    /// - Options show their flags long form first, their type (or
    ///   `repeatable`), `required` when mandatory, then their choices; a
    ///   repeatable option lists its discriminants, not their keys.
    /// - Arguments end with a summary of their validation rules, e.g.
    ///   `[>= 0]`, `[ext: yaml|yml]`, `[must exist]`.
    /// - The application's global options follow the command's own.
    /// - Empty sections are omitted.
    ///
    /// If the command is not found, returns a message listing available commands.
    fn format_command(&self, config: &CommandsConfig, command: &str) -> String {
        let Some(cmd) = Self::find_command(config, command) else {
            // Unknown command — list available names to guide the user.
            let available = config
                .commands
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            return format!(
                "{} '{}'\n\nAvailable commands: {}\n",
                "Unknown command:".red().bold(),
                command,
                available
            );
        };

        let mut out = String::new();

        // Header: "name — description"
        out.push_str(&format!(
            "{} — {}\n",
            cmd.name.bold().cyan(),
            cmd.description
        ));

        // USAGE
        out.push('\n');
        out.push_str(&format!("{}\n", "USAGE:".bold()));
        out.push_str(&format!("    {}", cmd.name.green()));
        let usage = Self::usage_args(cmd, !config.global_options.is_empty());
        if !usage.is_empty() {
            out.push(' ');
            out.push_str(&usage);
        }
        out.push('\n');

        // ARGUMENTS, OPTIONS, GLOBAL OPTIONS, ALIASES (empty sections are
        // omitted)
        out.push_str(&Self::format_arguments(cmd));
        out.push_str(&Self::format_option_section("OPTIONS:", &cmd.options));
        out.push_str(&Self::format_option_section(
            "GLOBAL OPTIONS:",
            &config.global_options,
        ));
        out.push_str(&Self::format_aliases(cmd));

        out
    }

    /// Format the list of REPL directives, in the layout of the default
    /// trait implementation with colours.
    ///
    /// # Output structure
    ///
    /// ```text
    /// DIRECTIVES:
    ///     :help [command]      Show the application help, or the help of a command [aliases: :h, :?]
    ///     :load <path>         Run every line of a script file
    ///     :quit                Save the session history and leave [aliases: :q]
    ///     :exit                Leave without saving the session history
    /// ```
    fn format_directives(&self, directives: &[DirectiveDefinition]) -> String {
        directive_section(directives, true)
    }
}

// ============================================================================
// Column widths
// ============================================================================

/// Width of `s` in characters, the unit [`DefaultHelpFormatter::pad`]
/// pads to.
///
/// Every column width goes through this function: counting bytes
/// (`str::len`) would shift the column after a non-ASCII name, such as a
/// translated command, option or directive.
fn display_width(s: &str) -> usize {
    s.chars().count()
}

// ============================================================================
// Directive list
// ============================================================================

/// Render the DIRECTIVES section, coloured when `styled` is set.
///
/// Shared by the default [`HelpFormatter::format_directives`] (plain) and
/// [`DefaultHelpFormatter`] (coloured) so both keep the same layout: one
/// line per directive with its usage under the effective name, the
/// description, then the aliases when there are any.
fn directive_section(directives: &[DirectiveDefinition], styled: bool) -> String {
    if directives.is_empty() {
        return String::new();
    }

    let rows: Vec<(String, String)> = directives
        .iter()
        .map(|def| {
            let aliases = if def.aliases.is_empty() {
                String::new()
            } else {
                let prefixed: Vec<String> = def
                    .aliases
                    .iter()
                    .map(|alias| format!("{}{}", DIRECTIVE_PREFIX, alias))
                    .collect();
                format!(" [aliases: {}]", prefixed.join(", "))
            };
            (def.usage_line(), aliases)
        })
        .collect();

    let col_width = rows
        .iter()
        .map(|(usage, _)| display_width(usage))
        .max()
        .unwrap_or(0)
        + 4;

    let header = "DIRECTIVES:";
    let mut out = if styled {
        format!("\n{}\n", header.bold())
    } else {
        format!("\n{}\n", header)
    };

    for (def, (usage, aliases)) in directives.iter().zip(rows) {
        let usage = DefaultHelpFormatter::pad(&usage, col_width);
        if styled {
            out.push_str(&format!(
                "    {}  {}{}\n",
                usage.green(),
                def.description,
                aliases.dimmed()
            ));
        } else {
            out.push_str(&format!("    {}  {}{}\n", usage, def.description, aliases));
        }
    }
    out
}

// ============================================================================
// Interface hints
// ============================================================================

/// Footer an interface appends after the application help, telling how to
/// get the help of one command, e.g.
/// `Type ':help <command>' for more information on a command.`
///
/// `lead` is the verb phrase (`"Type"`, `"Run with"`) and `invocation` what
/// the user enters (`":help <command>"`, `"--help <command>"`). Shared by
/// both interfaces so the line keeps a single style.
pub(crate) fn command_help_footer(lead: &str, invocation: &str) -> String {
    format!(
        "\n{} '{}' {}\n",
        lead.dimmed(),
        invocation.italic(),
        "for more information on a command.".dimmed()
    )
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::directive::{effective_directives, ReplDirective};
    use crate::config::schema::{
        ArgumentDefinition, ArgumentType, CommandDefinition, Metadata, OptionDefinition,
    };
    use std::collections::HashMap;

    // Disable ANSI codes in tests so assertions work on plain text.
    fn no_color() {
        colored::control::set_override(false);
    }

    // -----------------------------------------------------------------------
    // Test fixtures
    // -----------------------------------------------------------------------

    fn make_config() -> CommandsConfig {
        CommandsConfig {
            metadata: Metadata {
                version: "1.0.0".to_string(),
                prompt: "myapp".to_string(),
                prompt_suffix: " > ".to_string(),
            },
            commands: vec![
                CommandDefinition {
                    name: "hello".to_string(),
                    aliases: vec!["hi".to_string(), "hey".to_string()],
                    description: "Say hello to someone".to_string(),
                    required: false,
                    arguments: vec![ArgumentDefinition {
                        name: "name".to_string(),
                        arg_type: ArgumentType::String,
                        required: true,
                        description: "Name to greet".to_string(),
                        validation: vec![],
                        secure: false,
                    }],
                    options: vec![OptionDefinition {
                        name: "loud".to_string(),
                        short: Some("l".to_string()),
                        long: Some("loud".to_string()),
                        option_type: ArgumentType::Bool,
                        required: false,
                        default: None,
                        description: "Use uppercase".to_string(),
                        choices: vec![],
                        repeatable: false,
                        option_parameters: HashMap::new(),
                    }],
                    implementation: "hello_handler".to_string(),
                    continue_on_failure: false,
                    requires_success: false,
                },
                CommandDefinition {
                    name: "process".to_string(),
                    aliases: vec![],
                    description: "Process data files".to_string(),
                    required: true,
                    arguments: vec![],
                    options: vec![],
                    implementation: "process_handler".to_string(),
                    continue_on_failure: false,
                    requires_success: false,
                },
            ],
            global_options: vec![],
            directives: vec![],
        }
    }

    fn make_formatter() -> DefaultHelpFormatter {
        DefaultHelpFormatter::new()
    }

    // -----------------------------------------------------------------------
    // DefaultHelpFormatter — construction
    // -----------------------------------------------------------------------

    #[test]
    // Intentional: this test locks in the public API guarantee that
    // `::new()` and `::default()` are equivalent construction paths
    // (documented at the struct's rustdoc, line ~111) — not leftover
    // test scaffolding, so the `::default()` call must stay.
    #[allow(clippy::default_constructed_unit_structs)]
    fn test_new_and_default_are_equivalent() {
        // Both construction paths compile and produce the same type.
        let _a = DefaultHelpFormatter::new();
        let _b = DefaultHelpFormatter::default();
    }

    // -----------------------------------------------------------------------
    // format_app
    // -----------------------------------------------------------------------

    #[test]
    fn test_format_app_contains_prompt_and_version() {
        no_color();
        let config = make_config();
        let out = make_formatter().format_app(&config);

        assert!(out.contains("myapp"), "should contain prompt");
        assert!(out.contains("1.0.0"), "should contain version");
    }

    #[test]
    fn test_format_app_contains_all_commands() {
        no_color();
        let config = make_config();
        let out = make_formatter().format_app(&config);

        assert!(out.contains("hello"), "should list command 'hello'");
        assert!(out.contains("process"), "should list command 'process'");
        assert!(
            out.contains("Say hello to someone"),
            "should include description"
        );
    }

    #[test]
    fn test_format_app_contains_usage_and_commands_sections() {
        no_color();
        let config = make_config();
        let out = make_formatter().format_app(&config);

        assert!(out.contains("USAGE:"), "should have USAGE section");
        assert!(out.contains("COMMANDS:"), "should have COMMANDS section");
    }

    #[test]
    fn test_format_app_usage_line_has_no_prompt_prefix() {
        no_color();
        let config = make_config();
        let out = make_formatter().format_app(&config);

        assert!(
            out.contains("\n    <command> [arguments] [options]\n"),
            "USAGE line valid in both modes: {out}"
        );
        assert!(!out.contains("myapp <command>"), "{out}");
    }

    #[test]
    fn test_format_app_has_no_footer() {
        no_color();
        let config = make_config();
        let out = make_formatter().format_app(&config);

        // The interface appends its own footer.
        assert!(!out.contains("--help"), "{out}");
        assert!(!out.contains("for more information"), "{out}");
        assert!(out.ends_with("Process data files\n"), "{out}");
    }

    #[test]
    fn test_command_help_footer() {
        no_color();
        assert_eq!(
            command_help_footer("Type", ":aide <command>"),
            "\nType ':aide <command>' for more information on a command.\n"
        );
    }

    #[test]
    fn test_format_app_empty_commands() {
        no_color();
        let mut config = make_config();
        config.commands.clear();
        let out = make_formatter().format_app(&config);

        // Should still render without panicking; no COMMANDS section.
        assert!(out.contains("myapp"));
        assert!(!out.contains("COMMANDS:"));
    }

    // -----------------------------------------------------------------------
    // format_command — known command
    // -----------------------------------------------------------------------

    #[test]
    fn test_format_command_by_name() {
        no_color();
        let config = make_config();
        let out = make_formatter().format_command(&config, "hello");

        assert!(out.contains("hello"), "should contain command name");
        assert!(
            out.contains("Say hello to someone"),
            "should contain description"
        );
    }

    #[test]
    fn test_format_command_by_alias() {
        no_color();
        let config = make_config();
        // "hi" is an alias for "hello"
        let out = make_formatter().format_command(&config, "hi");

        // Resolves to the canonical command
        assert!(out.contains("hello"));
        assert!(out.contains("Say hello to someone"));
    }

    #[test]
    fn test_format_command_shows_arguments() {
        no_color();
        let config = make_config();
        let out = make_formatter().format_command(&config, "hello");

        assert!(out.contains("ARGUMENTS:"), "should have ARGUMENTS section");
        assert!(out.contains("name"), "should list argument name");
        assert!(out.contains("string"), "should show argument type");
        assert!(out.contains("required"), "should show required status");
        assert!(out.contains("Name to greet"), "should show description");
    }

    #[test]
    fn test_format_command_shows_options() {
        no_color();
        let config = make_config();
        let out = make_formatter().format_command(&config, "hello");

        assert!(out.contains("OPTIONS:"), "should have OPTIONS section");
        assert!(out.contains("-l"), "should show short flag");
        assert!(out.contains("--loud"), "should show long flag");
        assert!(
            out.contains("Use uppercase"),
            "should show option description"
        );
    }

    #[test]
    fn test_format_command_shows_aliases() {
        no_color();
        let config = make_config();
        let out = make_formatter().format_command(&config, "hello");

        assert!(out.contains("ALIASES:"), "should have ALIASES section");
        assert!(out.contains("hi"), "should list alias 'hi'");
        assert!(out.contains("hey"), "should list alias 'hey'");
    }

    #[test]
    fn test_format_command_no_aliases_section_when_empty() {
        no_color();
        let config = make_config();
        // "process" has no aliases
        let out = make_formatter().format_command(&config, "process");

        assert!(!out.contains("ALIASES:"), "should omit ALIASES section");
    }

    #[test]
    fn test_format_command_no_arguments_section_when_empty() {
        no_color();
        let config = make_config();
        let out = make_formatter().format_command(&config, "process");

        assert!(!out.contains("ARGUMENTS:"), "should omit ARGUMENTS section");
    }

    #[test]
    fn test_format_command_no_options_section_when_empty() {
        no_color();
        let config = make_config();
        let out = make_formatter().format_command(&config, "process");

        assert!(!out.contains("OPTIONS:"), "should omit OPTIONS section");
    }

    // -----------------------------------------------------------------------
    // format_command — unknown command
    // -----------------------------------------------------------------------

    #[test]
    fn test_format_command_unknown_returns_error_string() {
        no_color();
        let config = make_config();
        let out = make_formatter().format_command(&config, "nonexistent");

        assert!(
            out.contains("Unknown command"),
            "should signal unknown command"
        );
        assert!(
            out.contains("nonexistent"),
            "should echo the unknown name back"
        );
    }

    #[test]
    fn test_format_command_unknown_lists_available() {
        no_color();
        let config = make_config();
        let out = make_formatter().format_command(&config, "nonexistent");

        // Should list alternatives so the user can self-correct.
        assert!(
            out.contains("hello"),
            "should list available command 'hello'"
        );
        assert!(
            out.contains("process"),
            "should list available command 'process'"
        );
    }

    // -----------------------------------------------------------------------
    // HelpFormatter trait — object safety check
    // -----------------------------------------------------------------------

    #[test]
    fn test_trait_is_dyn_compatible() {
        no_color();
        // If this compiles, the trait is object-safe.
        let formatter: Box<dyn HelpFormatter> = Box::new(DefaultHelpFormatter::new());
        let config = make_config();
        let _ = formatter.format_app(&config);
    }

    // -----------------------------------------------------------------------
    // Option default display in options section
    // -----------------------------------------------------------------------

    #[test]
    fn test_format_command_shows_default_value() {
        no_color();
        let mut config = make_config();
        // Add a default value to the 'loud' option
        config.commands[0].options[0].default = Some("false".to_string());
        let out = make_formatter().format_command(&config, "hello");

        assert!(out.contains("false"), "should show default value");
    }

    // -----------------------------------------------------------------------
    // Custom HelpFormatter implementation (framework extensibility)
    // -----------------------------------------------------------------------

    struct MinimalFormatter;

    impl HelpFormatter for MinimalFormatter {
        fn format_app(&self, config: &CommandsConfig) -> String {
            config.metadata.prompt.clone()
        }
        fn format_command(&self, _config: &CommandsConfig, command: &str) -> String {
            command.to_string()
        }
    }

    #[test]
    fn test_custom_formatter_via_trait_object() {
        let config = make_config();
        let f: Box<dyn HelpFormatter> = Box::new(MinimalFormatter);

        assert_eq!(f.format_app(&config), "myapp");
        assert_eq!(f.format_command(&config, "hello"), "hello");
    }

    // -----------------------------------------------------------------------
    // format_command — USAGE line spacing
    // -----------------------------------------------------------------------

    /// The USAGE line of `cmd`, as rendered by `format_command`.
    fn usage_line(config: &CommandsConfig, cmd: &str) -> String {
        let out = make_formatter().format_command(config, cmd);
        out.lines()
            .skip_while(|line| *line != "USAGE:")
            .nth(1)
            .expect("USAGE line")
            .to_string()
    }

    #[test]
    fn test_format_command_usage_without_arguments_or_options() {
        // Regression: the line used to end with a space (`add` in
        // examples/rpn_calculator.rs).
        no_color();
        assert_eq!(usage_line(&make_config(), "process"), "    process");
    }

    #[test]
    fn test_format_command_usage_options_without_arguments() {
        // Regression: two spaces before `[options]` (`list` in
        // examples/task_runner.rs).
        no_color();
        let mut config = make_config();
        config.commands[1].options = config.commands[0].options.clone();
        assert_eq!(usage_line(&config, "process"), "    process [options]");
    }

    #[test]
    fn test_format_command_usage_arguments_and_options() {
        no_color();
        let mut config = make_config();
        assert_eq!(usage_line(&config, "hello"), "    hello <name> [options]");

        config.commands[0].options.clear();
        assert_eq!(usage_line(&config, "hello"), "    hello <name>");
    }

    // -----------------------------------------------------------------------
    // Option lines — flags, markers, choices
    // -----------------------------------------------------------------------

    /// Scalar string option with neither choices nor default.
    fn option(name: &str, long: Option<&str>, short: Option<&str>) -> OptionDefinition {
        OptionDefinition {
            name: name.to_string(),
            short: short.map(str::to_string),
            long: long.map(str::to_string),
            option_type: ArgumentType::String,
            required: false,
            default: None,
            description: format!("{name} description"),
            choices: vec![],
            repeatable: false,
            option_parameters: HashMap::new(),
        }
    }

    /// Repeatable option with discriminants `email` (key `to`) and
    /// `webhook` (keys `url`, `token`).
    fn repeatable_option() -> OptionDefinition {
        let param = |name: &str| ArgumentDefinition {
            name: name.to_string(),
            arg_type: ArgumentType::String,
            required: true,
            description: format!("{name} key"),
            validation: vec![],
            secure: false,
        };
        let mut opt = option("notify", Some("notify"), None);
        opt.repeatable = true;
        opt.choices = vec!["email".to_string(), "webhook".to_string()];
        opt.option_parameters = HashMap::from([
            ("email".to_string(), vec![param("to")]),
            ("webhook".to_string(), vec![param("url"), param("token")]),
        ]);
        opt
    }

    /// The line of `section` (e.g. `"OPTIONS:"`) that contains `needle`.
    fn section_line(out: &str, section: &str, needle: &str) -> String {
        out.lines()
            .skip_while(|line| *line != section)
            .skip(1)
            .take_while(|line| !line.is_empty())
            .find(|line| line.contains(needle))
            .unwrap_or_else(|| panic!("no '{needle}' under {section}: {out}"))
            .to_string()
    }

    #[test]
    fn test_option_flags_long_form_first() {
        no_color();
        let out = make_formatter().format_command(&make_config(), "hello");
        assert!(
            out.contains("    --loud, -l      (bool)  Use uppercase\n"),
            "{out}"
        );
    }

    #[test]
    fn test_option_flags_single_form_or_name() {
        assert_eq!(
            DefaultHelpFormatter::option_flags(&option("o", Some("output"), None)),
            "--output"
        );
        assert_eq!(
            DefaultHelpFormatter::option_flags(&option("o", None, Some("o"))),
            "-o"
        );
        assert_eq!(
            DefaultHelpFormatter::option_flags(&option("raw", None, None)),
            "raw"
        );
    }

    #[test]
    fn test_option_label_required_marker() {
        let mut opt = option("level", Some("level"), None);
        assert_eq!(DefaultHelpFormatter::option_label(&opt), "(string)");
        opt.required = true;
        assert_eq!(
            DefaultHelpFormatter::option_label(&opt),
            "(string, required)"
        );
    }

    #[test]
    fn test_option_label_inline_choices() {
        let mut opt = option("priority", Some("priority"), Some("p"));
        opt.choices = vec!["low".to_string(), "medium".to_string(), "high".to_string()];
        assert_eq!(
            DefaultHelpFormatter::option_label(&opt),
            "(string) {low|medium|high}"
        );
    }

    #[test]
    fn test_option_label_repeatable_lists_discriminants() {
        let mut opt = repeatable_option();
        assert_eq!(
            DefaultHelpFormatter::option_label(&opt),
            "(repeatable) {email|webhook}"
        );
        opt.required = true;
        assert_eq!(
            DefaultHelpFormatter::option_label(&opt),
            "(repeatable, required) {email|webhook}"
        );
    }

    #[test]
    fn test_format_command_repeatable_option_without_keys() {
        no_color();
        let mut config = make_config();
        config.commands[0].options.push(repeatable_option());
        let out = make_formatter().format_command(&config, "hello");

        let line = section_line(&out, "OPTIONS:", "--notify");
        assert!(line.contains("(repeatable) {email|webhook}"), "{line}");
        for key in ["to key", "url key", "token key", "to=", "url=", "token="] {
            assert!(!out.contains(key), "key '{key}' must not be listed: {out}");
        }
    }

    #[test]
    fn test_format_command_option_line_layout() {
        no_color();
        let mut config = make_config();
        let mut opt = option("priority", Some("priority"), Some("p"));
        opt.choices = vec!["low".to_string(), "high".to_string()];
        opt.default = Some("low".to_string());
        config.commands[0].options = vec![opt];
        let out = make_formatter().format_command(&config, "hello");

        assert!(
            out.contains(
                "    --priority, -p      (string) {low|high}  priority description [default: low]\n"
            ),
            "{out}"
        );
    }

    // -----------------------------------------------------------------------
    // Argument lines — validation summary
    // -----------------------------------------------------------------------

    #[test]
    fn test_validation_summary_each_rule() {
        let summary = |rules: Vec<ValidationRule>| DefaultHelpFormatter::validation_summary(&rules);

        assert_eq!(summary(vec![]), "");
        assert_eq!(
            summary(vec![ValidationRule::MustExist { must_exist: true }]),
            " [must exist]"
        );
        assert_eq!(
            summary(vec![ValidationRule::Extensions {
                extensions: vec!["yaml".to_string(), "yml".to_string()]
            }]),
            " [ext: yaml|yml]"
        );
        assert_eq!(
            summary(vec![ValidationRule::Range {
                min: Some(0.0),
                max: Some(100.0)
            }]),
            " [0..=100]"
        );
        assert_eq!(
            summary(vec![ValidationRule::Range {
                min: Some(-1.5),
                max: None
            }]),
            " [>= -1.5]"
        );
        assert_eq!(
            summary(vec![ValidationRule::Range {
                min: None,
                max: Some(10.0)
            }]),
            " [<= 10]"
        );
    }

    #[test]
    fn test_validation_summary_skips_rules_that_check_nothing() {
        let rules = vec![
            ValidationRule::MustExist { must_exist: false },
            ValidationRule::Extensions { extensions: vec![] },
            ValidationRule::Range {
                min: None,
                max: None,
            },
        ];
        assert_eq!(DefaultHelpFormatter::validation_summary(&rules), "");
    }

    #[test]
    fn test_format_command_argument_validation_on_line() {
        no_color();
        let mut config = make_config();
        config.commands[0].arguments[0].arg_type = ArgumentType::Path;
        config.commands[0].arguments[0].validation = vec![
            ValidationRule::Extensions {
                extensions: vec!["yaml".to_string()],
            },
            ValidationRule::MustExist { must_exist: true },
        ];
        let out = make_formatter().format_command(&config, "hello");

        assert!(
            out.contains("(path, required)  Name to greet [ext: yaml] [must exist]\n"),
            "{out}"
        );
    }

    #[test]
    fn test_format_command_argument_without_validation_unchanged() {
        no_color();
        let out = make_formatter().format_command(&make_config(), "hello");
        assert!(
            out.contains("    name      (string, required)  Name to greet\n"),
            "{out}"
        );
    }

    // -----------------------------------------------------------------------
    // Global options
    // -----------------------------------------------------------------------

    /// `make_config()` with a `--verbose, -v` flag and a required
    /// `--level {strict|relaxed}` as global options.
    fn config_with_globals() -> CommandsConfig {
        let mut verbose = option("verbose", Some("verbose"), Some("v"));
        verbose.option_type = ArgumentType::Bool;
        let mut level = option("level", Some("level"), None);
        level.required = true;
        level.choices = vec!["strict".to_string(), "relaxed".to_string()];

        let mut config = make_config();
        config.global_options = vec![verbose, level];
        config
    }

    #[test]
    fn test_format_app_global_options_section() {
        no_color();
        let out = make_formatter().format_app(&config_with_globals());

        assert!(
            out.contains("\n    <command> [arguments] [options] [global options]\n"),
            "{out}"
        );
        let verbose = section_line(&out, "GLOBAL OPTIONS:", "--verbose");
        assert_eq!(
            verbose,
            "    --verbose, -v      (bool)  verbose description"
        );
        let level = section_line(&out, "GLOBAL OPTIONS:", "--level");
        assert!(
            level.contains("(string, required) {strict|relaxed}"),
            "{level}"
        );
        // After the command list.
        assert!(out.find("COMMANDS:") < out.find("GLOBAL OPTIONS:"), "{out}");
    }

    #[test]
    fn test_format_command_global_options_section() {
        no_color();
        let config = config_with_globals();
        let out = make_formatter().format_command(&config, "hello");

        let options = out.find("\nOPTIONS:").expect("OPTIONS");
        let globals = out.find("\nGLOBAL OPTIONS:").expect("GLOBAL OPTIONS");
        let aliases = out.find("\nALIASES:").expect("ALIASES");
        assert!(options < globals && globals < aliases, "{out}");
        section_line(&out, "GLOBAL OPTIONS:", "--verbose, -v");

        assert_eq!(
            usage_line(&config, "hello"),
            "    hello <name> [options] [global options]"
        );
        assert_eq!(
            usage_line(&config, "process"),
            "    process [global options]"
        );
    }

    #[test]
    fn test_global_options_omitted_when_empty() {
        no_color();
        let config = make_config();
        let app = make_formatter().format_app(&config);
        let cmd = make_formatter().format_command(&config, "hello");

        for out in [&app, &cmd] {
            assert!(!out.contains("GLOBAL OPTIONS:"), "{out}");
            assert!(!out.contains("[global options]"), "{out}");
        }
    }

    // -----------------------------------------------------------------------
    // Column alignment with non-ASCII names
    // -----------------------------------------------------------------------

    /// Assert that, under `section`, the line of `longest` (the widest
    /// entry of its column) has exactly the minimum gap after it: the 4
    /// characters of padding plus the 2-space separator.
    ///
    /// Padding always brings every line of a section to the same width
    /// in characters, so a width measured in bytes does not misalign the
    /// column: it widens the gap after a non-ASCII entry.
    fn assert_minimum_gap(out: &str, section: &str, longest: &str) {
        let line = section_line(out, section, longest);
        let gap = format!("    {longest}      ");
        assert!(
            line.starts_with(&gap) && !line[gap.len()..].starts_with(' '),
            "{section}: expected 6 spaces after '{longest}': {line:?}"
        );
    }

    #[test]
    fn test_display_width_counts_characters() {
        assert_eq!(display_width("chargé"), 6);
        assert_eq!("chargé".len(), 7);
        assert_eq!(display_width(""), 0);
    }

    #[test]
    fn test_commands_gap_with_non_ascii_name() {
        no_color();
        let mut config = make_config();
        config.commands[1].name = "procédure".to_string();
        let out = make_formatter().format_app(&config);

        assert_minimum_gap(&out, "COMMANDS:", "procédure");
    }

    #[test]
    fn test_arguments_gap_with_non_ascii_name() {
        no_color();
        let mut config = make_config();
        let mut second = config.commands[0].arguments[0].clone();
        second.name = "élève".to_string();
        config.commands[0].arguments.push(second);
        let out = make_formatter().format_command(&config, "hello");

        assert_minimum_gap(&out, "ARGUMENTS:", "élève");
    }

    #[test]
    fn test_options_gap_with_non_ascii_flags() {
        no_color();
        let mut config = make_config();
        config.commands[0]
            .options
            .push(option("durée", Some("durée"), Some("d")));
        let out = make_formatter().format_command(&config, "hello");

        assert_minimum_gap(&out, "OPTIONS:", "--durée, -d");
    }

    #[test]
    fn test_global_options_gap_with_non_ascii_flags() {
        no_color();
        let mut config = config_with_globals();
        config
            .global_options
            .push(option("modèle", Some("modèle-détaillé"), None));

        let app = make_formatter().format_app(&config);
        assert_minimum_gap(&app, "GLOBAL OPTIONS:", "--modèle-détaillé");
        let cmd = make_formatter().format_command(&config, "hello");
        assert_minimum_gap(&cmd, "GLOBAL OPTIONS:", "--modèle-détaillé");
    }

    #[test]
    fn test_directives_gap_with_non_ascii_name() {
        no_color();
        let table = effective_directives(&[directive(
            ReplDirective::Load,
            "chargé-le-fichié",
            &[],
            "Charger",
        )]);
        let load = table
            .iter()
            .find(|def| def.name == "chargé-le-fichié")
            .expect("load directive");
        let out = make_formatter().format_directives(&table);

        assert_minimum_gap(&out, "DIRECTIVES:", &load.usage_line());
    }

    // -----------------------------------------------------------------------
    // Acceptance — examples/configs/task_runner.yaml
    // -----------------------------------------------------------------------

    #[test]
    fn test_task_runner_add_help() {
        no_color();
        let config = crate::config::loader::load_yaml(include_str!(
            "../../examples/configs/task_runner.yaml"
        ))
        .expect("task_runner.yaml");
        let out = make_formatter().format_command(&config, "add");

        let priority = section_line(&out, "OPTIONS:", "--priority");
        assert!(
            priority.contains("(string) {low|medium|high}"),
            "{priority}"
        );
        assert!(priority.ends_with("[default: medium]"), "{priority}");

        let notify = section_line(&out, "OPTIONS:", "--notify");
        assert!(notify.contains("(repeatable) {email|webhook}"), "{notify}");
        assert!(!out.contains("Recipient address"), "{out}");
        assert!(!out.contains("Endpoint URL"), "{out}");
    }

    // -----------------------------------------------------------------------
    // format_directives
    // -----------------------------------------------------------------------

    fn directive(
        implementation: ReplDirective,
        name: &str,
        aliases: &[&str],
        description: &str,
    ) -> DirectiveDefinition {
        DirectiveDefinition {
            implementation,
            name: name.to_string(),
            aliases: aliases.iter().map(|a| a.to_string()).collect(),
            description: description.to_string(),
        }
    }

    #[test]
    fn test_format_directives_default_table() {
        no_color();
        let out = make_formatter().format_directives(&effective_directives(&[]));
        assert_eq!(
            out,
            "\nDIRECTIVES:\n\
             \x20   :help [command]      Show the application help, or the help of a command [aliases: :h, :?]\n\
             \x20   :load <path>         Run every line of a script file\n\
             \x20   :quit                Save the session history and leave [aliases: :q]\n\
             \x20   :exit                Leave without saving the session history\n"
        );
    }

    #[test]
    fn test_format_directives_uses_effective_names() {
        no_color();
        let table = effective_directives(&[
            directive(ReplDirective::Help, "aide", &["a", "?"], "Afficher l'aide"),
            directive(ReplDirective::Exit, "sortir", &[], "Sortir"),
        ]);
        let out = make_formatter().format_directives(&table);

        assert!(out.contains(":aide [command]"), "{out}");
        assert!(out.contains("Afficher l'aide [aliases: :a, :?]"), "{out}");
        assert!(out.contains(":sortir"), "{out}");
        assert!(!out.contains(":help"), "{out}");
        assert!(!out.contains(":h,"), "{out}");
        assert!(!out.contains(":exit"), "{out}");
    }

    #[test]
    fn test_format_directives_aligns_non_ascii_names() {
        no_color();
        let table =
            effective_directives(&[directive(ReplDirective::Load, "chargé", &[], "Charger")]);
        let out = make_formatter().format_directives(&table);

        // Every description starts at the same character column.
        let columns: Vec<usize> = out
            .lines()
            .skip(2)
            .zip(&table)
            .map(|(line, def)| {
                let byte = line.find(&def.description).expect("description");
                line[..byte].chars().count()
            })
            .collect();
        assert!(columns.windows(2).all(|w| w[0] == w[1]), "{out}");
    }

    #[test]
    fn test_format_directives_empty_table() {
        assert_eq!(make_formatter().format_directives(&[]), "");
        assert_eq!(MinimalFormatter.format_directives(&[]), "");
    }

    #[test]
    fn test_format_directives_trait_default_is_plain() {
        // `MinimalFormatter` does not implement `format_directives`.
        let table = effective_directives(&[]);
        let out = MinimalFormatter.format_directives(&table);

        assert!(!out.contains('\x1b'), "{out:?}");
        assert_eq!(out, directive_section(&table, false));
        for def in &table {
            assert!(out.contains(&def.usage_line()), "{out}");
            assert!(out.contains(&def.description), "{out}");
        }
    }

    #[test]
    fn test_format_directives_default_matches_trait_layout() {
        // Same layout; the default formatter only adds colours.
        no_color();
        let table = effective_directives(&[]);
        assert_eq!(
            make_formatter().format_directives(&table),
            MinimalFormatter.format_directives(&table)
        );
    }
}
