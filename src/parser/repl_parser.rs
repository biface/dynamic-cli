//! REPL line parser
//!
//! This module provides the [`ReplParser`] which parses interactive REPL
//! command lines. It works with the [`CommandRegistry`] to resolve command
//! names and aliases, then delegates to [`CliParser`] for argument parsing.
//!
//! Two entry points share that path: [`ReplParser::parse_line`] returns
//! string values only, [`ReplParser::parse_line_typed`] also keeps
//! repeatable options. The REPL interface uses the typed one.
//!
//! # Example
//!
//! ```
//! use dynamic_cli::parser::repl_parser::ReplParser;
//! use dynamic_cli::registry::CommandRegistry;
//! use dynamic_cli::config::schema::{CommandDefinition, ArgumentType};
//! use dynamic_cli::executor::{CommandHandler, ParsedArgs};
//! use dynamic_cli::context::ExecutionContext;
//!
//! // Create registry
//! let mut registry = CommandRegistry::new();
//!
//! // Register a command
//! let definition = CommandDefinition {
//!     name: "hello".to_string(),
//!     aliases: vec!["hi".to_string()],
//!     description: "Say hello".to_string(),
//!     required: false,
//!     arguments: vec![],
//!     options: vec![],
//!     implementation: "handler".to_string(),
//!     continue_on_failure: false,
//!     requires_success: false,
//! };
//!
//! // Dummy handler for example
//! struct DummyHandler;
//! impl CommandHandler for DummyHandler {
//!     fn execute(
//!         &self,
//!         _context: &mut dyn ExecutionContext,
//!         _args: &ParsedArgs,
//!     ) -> dynamic_cli::error::Result<()> {
//!         Ok(())
//!     }
//! }
//!
//! registry.register_sync(definition, Box::new(DummyHandler)).unwrap();
//!
//! // Parse a REPL line
//! let parser = ReplParser::new(&registry);
//! let parsed = parser.parse_line("hi").unwrap();
//! assert_eq!(parsed.command_name, "hello");
//! ```

use crate::config::schema::CommandDefinition;
use crate::error::{ParseError, Result};
use crate::parser::cli_parser::{CliParser, ParsedValue};
use crate::parser::globals::GlobalValues;
use crate::parser::ParsedArgs;
use crate::registry::CommandRegistry;
use std::collections::HashMap;

/// REPL line parser
///
/// Parses interactive command lines in REPL mode. The parser:
/// 1. Splits the line into command name and arguments
/// 2. Resolves the command name (including aliases) via the registry
/// 3. Delegates to [`CliParser`] for argument parsing
///
/// # Lifetime
///
/// Holds a reference to a [`CommandRegistry`] and therefore has a
/// lifetime parameter `'a`.
///
/// # Example
///
/// ```no_run
/// use dynamic_cli::parser::repl_parser::ReplParser;
/// use dynamic_cli::registry::CommandRegistry;
///
/// let registry = CommandRegistry::new();
/// let parser = ReplParser::new(&registry);
///
/// // Parse various command formats
/// let parsed = parser.parse_line("command arg1 arg2").unwrap();
/// let parsed = parser.parse_line("cmd --option value").unwrap();
/// let parsed = parser.parse_line("alias -v").unwrap();
/// ```
pub struct ReplParser<'a> {
    /// Reference to the command registry for name resolution
    registry: &'a CommandRegistry,
}

/// Parsed REPL command
///
/// Contains the resolved command name and parsed arguments.
/// This structure is the output of [`ReplParser::parse_line`]; see
/// [`ParsedTypedCommand`] for the form that keeps repeatable options.
///
/// # Fields
///
/// - `command_name`: The canonical command name (aliases are resolved)
/// - `arguments`: HashMap of argument/option names to their string values
///
/// # Example
///
/// ```
/// use dynamic_cli::parser::repl_parser::ParsedCommand;
/// use std::collections::HashMap;
///
/// let mut args = HashMap::new();
/// args.insert("input".to_string(), "file.txt".to_string());
///
/// let parsed = ParsedCommand {
///     command_name: "process".to_string(),
///     arguments: args,
/// };
///
/// assert_eq!(parsed.command_name, "process");
/// assert_eq!(parsed.arguments.get("input"), Some(&"file.txt".to_string()));
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedCommand {
    /// The canonical command name (after alias resolution)
    pub command_name: String,

    /// Parsed arguments and options
    pub arguments: HashMap<String, String>,
}

/// Parsed REPL command, repeatable options included
///
/// Output of [`ReplParser::parse_line_typed`]. Same role as
/// [`ParsedCommand`], but `arguments` is a [`ParsedArgs`]: scalar values
/// through [`ParsedArgs::get_scalar`], every occurrence of a repeatable
/// option through [`ParsedArgs::get_repeated`]. It can be handed to a
/// command handler as is.
///
/// # Example
///
/// ```
/// use dynamic_cli::parser::repl_parser::ParsedTypedCommand;
/// use dynamic_cli::parser::ParsedArgs;
///
/// let parsed = ParsedTypedCommand {
///     command_name: "process".to_string(),
///     arguments: ParsedArgs::from_scalars(
///         [("input".to_string(), "file.txt".to_string())].into_iter().collect(),
///     ),
/// };
///
/// assert_eq!(parsed.arguments.get_scalar("input"), Some("file.txt"));
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedTypedCommand {
    /// The canonical command name (after alias resolution)
    pub command_name: String,

    /// Parsed arguments and options, repeatable options included
    pub arguments: ParsedArgs,
}

impl<'a> ReplParser<'a> {
    /// Create a new REPL parser with the given registry
    ///
    /// # Arguments
    ///
    /// * `registry` - The command registry for resolving command names
    ///
    /// # Example
    ///
    /// ```
    /// use dynamic_cli::parser::repl_parser::ReplParser;
    /// use dynamic_cli::registry::CommandRegistry;
    ///
    /// let registry = CommandRegistry::new();
    /// let parser = ReplParser::new(&registry);
    /// ```
    pub fn new(registry: &'a CommandRegistry) -> Self {
        Self { registry }
    }

    /// Parse a REPL command line
    ///
    /// Parses a complete command line as entered in the REPL.
    /// The line is split into tokens, the first token is resolved as
    /// a command name (or alias), and remaining tokens are parsed
    /// as arguments and options.
    ///
    /// Values come back as plain strings, through [`CliParser::parse`]:
    /// repeatable options and global options are validated but left out
    /// of the result. Use [`Self::parse_line_typed`] to keep them.
    ///
    /// # Arguments
    ///
    /// * `line` - The command line to parse
    ///
    /// # Returns
    ///
    /// A [`ParsedCommand`] containing the command name and parsed arguments
    ///
    /// # Errors
    ///
    /// - [`ParseError::UnknownCommand`] if the command is not registered
    /// - [`ParseError::InvalidSyntax`] if the line is empty or malformed
    /// - Any errors from [`CliParser`] during argument parsing
    ///
    /// # Example
    ///
    /// ```no_run
    /// # use dynamic_cli::parser::repl_parser::ReplParser;
    /// # use dynamic_cli::registry::CommandRegistry;
    /// # let registry = CommandRegistry::new();
    /// let parser = ReplParser::new(&registry);
    ///
    /// // Simple command
    /// let parsed = parser.parse_line("help").unwrap();
    ///
    /// // Command with arguments
    /// let parsed = parser.parse_line("process input.txt output.txt").unwrap();
    ///
    /// // Command with options
    /// let parsed = parser.parse_line("run --verbose --count=10").unwrap();
    /// ```
    pub fn parse_line(&self, line: &str) -> Result<ParsedCommand> {
        let mut globals = GlobalValues::new(self.registry.global_options());
        let (command_name, definition, args) = self.resolve_line(line, &mut globals)?;
        let typed = CliParser::new(definition).parse_typed_with_globals(&args, &mut globals)?;
        globals.finish(&HashMap::new())?;

        let arguments = typed
            .into_iter()
            .filter_map(|(name, value)| match value {
                ParsedValue::Scalar(s) => Some((name, s)),
                ParsedValue::Repeated(_) => None,
            })
            .collect();

        Ok(ParsedCommand {
            command_name,
            arguments,
        })
    }

    /// Parse a REPL command line, keeping repeatable options
    ///
    /// Same tokenization, name resolution and errors as
    /// [`Self::parse_line`], but the arguments are parsed with
    /// [`CliParser::parse_typed`]: every occurrence of a repeatable
    /// option is kept, in the order typed, and reachable through
    /// [`ParsedArgs::get_repeated`]. Scalar values are reachable through
    /// [`ParsedArgs::get_scalar`], as with the CLI.
    ///
    /// Global options declared in the registry
    /// ([`CommandRegistry::set_global_options`]) are accepted anywhere on
    /// the line, before the command name included, and reachable through
    /// [`ParsedArgs::get_global`], defaults applied.
    ///
    /// # Errors
    ///
    /// Those of [`Self::parse_line`], plus the errors raised for
    /// repeatable options (unknown discriminant, unknown or missing
    /// sub-parameter, duplicate occurrence), identical to the CLI's, and
    /// for global options (given twice, required but missing).
    ///
    /// # Example
    ///
    /// ```
    /// use dynamic_cli::parser::repl_parser::ReplParser;
    /// use dynamic_cli::registry::CommandRegistry;
    /// use dynamic_cli::config::schema::{
    ///     ArgumentDefinition, ArgumentType, CommandDefinition, OptionDefinition,
    /// };
    /// use dynamic_cli::executor::{CommandHandler, ParsedArgs};
    /// use dynamic_cli::context::ExecutionContext;
    /// use std::collections::HashMap;
    ///
    /// struct ConfigHandler;
    /// impl CommandHandler for ConfigHandler {
    ///     fn execute(
    ///         &self,
    ///         _context: &mut dyn ExecutionContext,
    ///         _args: &ParsedArgs,
    ///     ) -> dynamic_cli::error::Result<()> {
    ///         Ok(())
    ///     }
    /// }
    ///
    /// let species = ArgumentDefinition {
    ///     name: "name".to_string(),
    ///     arg_type: ArgumentType::String,
    ///     required: true,
    ///     description: "Species name".to_string(),
    ///     validation: vec![],
    ///     secure: false,
    /// };
    /// let definition = CommandDefinition {
    ///     name: "config".to_string(),
    ///     aliases: vec![],
    ///     description: "Configure the model".to_string(),
    ///     required: false,
    ///     arguments: vec![],
    ///     options: vec![OptionDefinition {
    ///         name: "model".to_string(),
    ///         short: None,
    ///         long: Some("model".to_string()),
    ///         option_type: ArgumentType::String,
    ///         required: false,
    ///         default: None,
    ///         description: "Model component".to_string(),
    ///         choices: vec!["species".to_string()],
    ///         repeatable: true,
    ///         option_parameters: HashMap::from([("species".to_string(), vec![species])]),
    ///     }],
    ///     implementation: "config_handler".to_string(),
    ///     continue_on_failure: false,
    ///     requires_success: false,
    /// };
    ///
    /// let mut registry = CommandRegistry::new();
    /// registry.register_sync(definition, Box::new(ConfigHandler)).unwrap();
    ///
    /// let parser = ReplParser::new(&registry);
    /// let parsed = parser
    ///     .parse_line_typed("config --model species name=A --model species name=B")
    ///     .unwrap();
    ///
    /// let occurrences = parsed.arguments.get_repeated("model").unwrap();
    /// assert_eq!(occurrences.len(), 2);
    /// assert_eq!(occurrences[1].params.get("name"), Some(&"B".to_string()));
    /// ```
    pub fn parse_line_typed(&self, line: &str) -> Result<ParsedTypedCommand> {
        self.parse_line_typed_with_launch(line, &HashMap::new())
    }

    /// [`Self::parse_line_typed`], with the global option values set when
    /// the REPL was launched
    ///
    /// A launch value applies to the line unless the line gives the same
    /// option again, which is an error.
    pub(crate) fn parse_line_typed_with_launch(
        &self,
        line: &str,
        launch: &HashMap<String, String>,
    ) -> Result<ParsedTypedCommand> {
        let mut globals = GlobalValues::new(self.registry.global_options());
        let (command_name, definition, args) = self.resolve_line(line, &mut globals)?;
        let values = CliParser::new(definition).parse_typed_with_globals(&args, &mut globals)?;
        let global_values = globals.finish(launch)?;

        Ok(ParsedTypedCommand {
            command_name,
            arguments: ParsedArgs::new(values).with_globals(global_values),
        })
    }

    /// Tokenize a line and resolve its first token as a command
    ///
    /// Shared by [`Self::parse_line`] and [`Self::parse_line_typed`],
    /// which differ only in how the remaining tokens are parsed.
    ///
    /// Global options before the command name are recorded in `globals`.
    /// Returns the canonical command name, its definition and the tokens
    /// that follow the command name.
    fn resolve_line(
        &self,
        line: &str,
        globals: &mut GlobalValues<'a>,
    ) -> Result<(String, &'a CommandDefinition, Vec<String>)> {
        // Tokenize the line (respecting quotes)
        let tokens = self.tokenize(line)?;

        if tokens.is_empty() {
            return Err(ParseError::InvalidSyntax {
                details: "Empty command line".to_string(),
                hint: Some("Type a command or 'help' for available commands".to_string()),
            }
            .into());
        }

        // DD-034 (#105): global options may come before the command name
        let start = globals.read_leading(&tokens)?;
        if start == tokens.len() {
            return Err(ParseError::InvalidSyntax {
                details: "No command specified".to_string(),
                hint: Some("Type a command or 'help' for available commands".to_string()),
            }
            .into());
        }

        // First remaining token is the command name
        let input_name = &tokens[start];

        // Resolve command name (handles aliases)
        let command_name = self
            .registry
            .resolve_name(input_name)
            .ok_or_else(|| {
                // Get list of all available commands for suggestions
                let available: Vec<String> = self
                    .registry
                    .list_commands()
                    .iter()
                    .flat_map(|cmd| {
                        let mut names = vec![cmd.name.clone()];
                        names.extend(cmd.aliases.clone());
                        names
                    })
                    .collect();

                ParseError::unknown_command_with_suggestions(input_name, &available)
            })?
            .to_string();

        // Get command definition for argument parsing
        let definition = self
            .registry
            .get_definition(&command_name)
            .expect("Command definition must exist after resolution");

        Ok((command_name, definition, tokens[start + 1..].to_vec()))
    }

    /// Tokenize a command line into arguments
    ///
    /// This function performs simple tokenization by splitting on whitespace
    /// while respecting quoted strings. It handles:
    /// - Single quotes: `'quoted string'`
    /// - Double quotes: `"quoted string"`
    /// - Escaped quotes within quotes: `"say \"hello\""`
    ///
    /// # Arguments
    ///
    /// * `line` - The line to tokenize
    ///
    /// # Returns
    ///
    /// Vector of token strings
    ///
    /// # Errors
    ///
    /// Returns [`ParseError::InvalidSyntax`] if quotes are unbalanced
    ///
    /// # Example
    ///
    /// ```
    /// # use dynamic_cli::parser::repl_parser::ReplParser;
    /// # use dynamic_cli::registry::CommandRegistry;
    /// # let registry = CommandRegistry::new();
    /// # let parser = ReplParser::new(&registry);
    /// // Simple tokens
    /// let tokens = parser.tokenize("cmd arg1 arg2").unwrap();
    /// assert_eq!(tokens, vec!["cmd", "arg1", "arg2"]);
    ///
    /// // Quoted strings
    /// let tokens = parser.tokenize(r#"cmd "hello world""#).unwrap();
    /// assert_eq!(tokens, vec!["cmd", "hello world"]);
    /// ```
    pub fn tokenize(&self, line: &str) -> Result<Vec<String>> {
        let mut tokens = Vec::new();
        let mut current_token = String::new();
        let mut in_quotes = false;
        let mut quote_char = ' ';
        let mut chars = line.chars().peekable();

        while let Some(ch) = chars.next() {
            match ch {
                // Handle quotes
                '"' | '\'' => {
                    if in_quotes && ch == quote_char {
                        // End of quoted string
                        in_quotes = false;
                        quote_char = ' ';
                    } else if !in_quotes {
                        // Start of quoted string
                        in_quotes = true;
                        quote_char = ch;
                    } else {
                        // Quote char inside different quotes
                        current_token.push(ch);
                    }
                }

                // Handle whitespace
                ' ' | '\t' => {
                    if in_quotes {
                        current_token.push(ch);
                    } else if !current_token.is_empty() {
                        tokens.push(current_token.clone());
                        current_token.clear();
                    }
                }

                // Handle escape sequences
                '\\' => {
                    if let Some(&next_ch) = chars.peek() {
                        if in_quotes && (next_ch == quote_char || next_ch == '\\') {
                            chars.next(); // Consume the escaped character
                            current_token.push(next_ch);
                        } else {
                            current_token.push(ch);
                        }
                    } else {
                        current_token.push(ch);
                    }
                }

                // Regular character
                _ => {
                    current_token.push(ch);
                }
            }
        }

        // Check for unbalanced quotes
        if in_quotes {
            return Err(ParseError::InvalidSyntax {
                details: format!("Unbalanced quote: {}", quote_char),
                hint: Some("Make sure all quotes are properly closed".to_string()),
            }
            .into());
        }

        // Add last token if any
        if !current_token.is_empty() {
            tokens.push(current_token);
        }

        Ok(tokens)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::schema::{
        ArgumentDefinition, ArgumentType, CommandDefinition, OptionDefinition,
    };
    use crate::context::ExecutionContext;
    use crate::executor::{CommandHandler, ParsedArgs};

    // Dummy handler for tests
    struct TestHandler;

    impl CommandHandler for TestHandler {
        fn execute(
            &self,
            _context: &mut dyn ExecutionContext,
            _args: &ParsedArgs,
        ) -> crate::error::Result<()> {
            Ok(())
        }
    }

    /// Helper to create a test registry with some commands
    fn create_test_registry() -> CommandRegistry {
        let mut registry = CommandRegistry::new();

        // Register "hello" command with "hi" alias
        let hello_def = CommandDefinition {
            name: "hello".to_string(),
            aliases: vec!["hi".to_string(), "greet".to_string()],
            description: "Say hello".to_string(),
            required: false,
            arguments: vec![ArgumentDefinition {
                name: "name".to_string(),
                arg_type: ArgumentType::String,
                required: false,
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
                default: Some("false".to_string()),
                description: "Loud greeting".to_string(),
                choices: vec![],
                repeatable: false,
                option_parameters: HashMap::new(),
            }],
            implementation: "hello_handler".to_string(),
            continue_on_failure: false,
            requires_success: false,
        };

        registry
            .register_sync(hello_def, Box::new(TestHandler))
            .unwrap();

        // Register "process" command
        let process_def = CommandDefinition {
            name: "process".to_string(),
            aliases: vec!["proc".to_string()],
            description: "Process files".to_string(),
            required: false,
            arguments: vec![
                ArgumentDefinition {
                    name: "input".to_string(),
                    arg_type: ArgumentType::Path,
                    required: true,
                    description: "Input file".to_string(),
                    validation: vec![],
                    secure: false,
                },
                ArgumentDefinition {
                    name: "output".to_string(),
                    arg_type: ArgumentType::Path,
                    required: false,
                    description: "Output file".to_string(),
                    validation: vec![],
                    secure: false,
                },
            ],
            options: vec![OptionDefinition {
                name: "verbose".to_string(),
                short: Some("v".to_string()),
                long: Some("verbose".to_string()),
                option_type: ArgumentType::Bool,
                required: false,
                default: Some("false".to_string()),
                description: "Verbose output".to_string(),
                choices: vec![],
                repeatable: false,
                option_parameters: HashMap::new(),
            }],
            implementation: "process_handler".to_string(),
            continue_on_failure: false,
            requires_success: false,
        };

        registry
            .register_sync(process_def, Box::new(TestHandler))
            .unwrap();

        registry
    }

    // ========================================================================
    // Tokenization tests
    // ========================================================================

    #[test]
    fn test_tokenize_simple() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);

        let tokens = parser.tokenize("hello world").unwrap();
        assert_eq!(tokens, vec!["hello", "world"]);
    }

    #[test]
    fn test_tokenize_multiple_spaces() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);

        let tokens = parser.tokenize("hello    world   test").unwrap();
        assert_eq!(tokens, vec!["hello", "world", "test"]);
    }

    #[test]
    fn test_tokenize_double_quotes() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);

        let tokens = parser.tokenize(r#"hello "world test""#).unwrap();
        assert_eq!(tokens, vec!["hello", "world test"]);
    }

    #[test]
    fn test_tokenize_single_quotes() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);

        let tokens = parser.tokenize("hello 'world test'").unwrap();
        assert_eq!(tokens, vec!["hello", "world test"]);
    }

    #[test]
    fn test_tokenize_escaped_quotes() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);

        let tokens = parser.tokenize(r#"hello "say \"hi\"""#).unwrap();
        assert_eq!(tokens, vec!["hello", r#"say "hi""#]);
    }

    #[test]
    fn test_tokenize_unbalanced_quotes() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);

        let result = parser.tokenize(r#"hello "world"#);
        assert!(result.is_err());
    }

    #[test]
    fn test_tokenize_empty_line() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);

        let tokens = parser.tokenize("").unwrap();
        assert!(tokens.is_empty());
    }

    #[test]
    fn test_tokenize_only_spaces() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);

        let tokens = parser.tokenize("    ").unwrap();
        assert!(tokens.is_empty());
    }

    // ========================================================================
    // Command name resolution tests
    // ========================================================================

    #[test]
    fn test_parse_command_by_name() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);

        let parsed = parser.parse_line("hello").unwrap();
        assert_eq!(parsed.command_name, "hello");
    }

    #[test]
    fn test_parse_command_by_alias() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);

        let parsed = parser.parse_line("hi").unwrap();
        assert_eq!(parsed.command_name, "hello");

        let parsed = parser.parse_line("greet").unwrap();
        assert_eq!(parsed.command_name, "hello");
    }

    #[test]
    fn test_parse_unknown_command() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);

        let result = parser.parse_line("unknown");
        assert!(result.is_err());

        match result.unwrap_err() {
            crate::error::DynamicCliError::Parse(ParseError::UnknownCommand {
                command, ..
            }) => {
                assert_eq!(command, "unknown");
            }
            other => panic!("Expected UnknownCommand error, got {:?}", other),
        }
    }

    #[test]
    fn test_parse_empty_line() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);

        let result = parser.parse_line("");
        assert!(result.is_err());
    }

    // ========================================================================
    // Argument parsing tests
    // ========================================================================

    #[test]
    fn test_parse_command_with_arguments() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);

        let parsed = parser.parse_line("hello Alice").unwrap();
        assert_eq!(parsed.command_name, "hello");
        assert_eq!(parsed.arguments.get("name"), Some(&"Alice".to_string()));
    }

    #[test]
    fn test_parse_command_with_options() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);

        let parsed = parser.parse_line("hello --loud").unwrap();
        assert_eq!(parsed.command_name, "hello");
        assert_eq!(parsed.arguments.get("loud"), Some(&"true".to_string()));
    }

    #[test]
    fn test_parse_command_with_short_option() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);

        let parsed = parser.parse_line("hello -l").unwrap();
        assert_eq!(parsed.command_name, "hello");
        assert_eq!(parsed.arguments.get("loud"), Some(&"true".to_string()));
    }

    #[test]
    fn test_parse_command_with_multiple_arguments_and_options() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);

        let parsed = parser
            .parse_line("process input.txt output.txt --verbose")
            .unwrap();
        assert_eq!(parsed.command_name, "process");
        assert_eq!(
            parsed.arguments.get("input"),
            Some(&"input.txt".to_string())
        );
        assert_eq!(
            parsed.arguments.get("output"),
            Some(&"output.txt".to_string())
        );
        assert_eq!(parsed.arguments.get("verbose"), Some(&"true".to_string()));
    }

    #[test]
    fn test_parse_alias_with_arguments() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);

        let parsed = parser.parse_line("proc input.txt -v").unwrap();
        assert_eq!(parsed.command_name, "process");
        assert_eq!(
            parsed.arguments.get("input"),
            Some(&"input.txt".to_string())
        );
        assert_eq!(parsed.arguments.get("verbose"), Some(&"true".to_string()));
    }

    // ========================================================================
    // Quoted argument tests
    // ========================================================================

    #[test]
    fn test_parse_quoted_arguments() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);

        let parsed = parser.parse_line(r#"hello "Alice Bob""#).unwrap();
        assert_eq!(parsed.command_name, "hello");
        assert_eq!(parsed.arguments.get("name"), Some(&"Alice Bob".to_string()));
    }

    #[test]
    fn test_parse_quoted_paths() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);

        let parsed = parser
            .parse_line(r#"process "/path/with spaces/file.txt""#)
            .unwrap();
        assert_eq!(parsed.command_name, "process");
        assert_eq!(
            parsed.arguments.get("input"),
            Some(&"/path/with spaces/file.txt".to_string())
        );
    }

    // ========================================================================
    // Integration tests
    // ========================================================================

    #[test]
    fn test_parse_complex_command_line() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);

        let parsed = parser
            .parse_line(r#"proc "input file.txt" "output file.txt" -v"#)
            .unwrap();

        assert_eq!(parsed.command_name, "process");
        assert_eq!(
            parsed.arguments.get("input"),
            Some(&"input file.txt".to_string())
        );
        assert_eq!(
            parsed.arguments.get("output"),
            Some(&"output file.txt".to_string())
        );
        assert_eq!(parsed.arguments.get("verbose"), Some(&"true".to_string()));
    }

    #[test]
    fn test_parsed_command_debug() {
        let mut args = HashMap::new();
        args.insert("test".to_string(), "value".to_string());

        let parsed = ParsedCommand {
            command_name: "test".to_string(),
            arguments: args,
        };

        // Verify Debug trait works
        let debug_str = format!("{:?}", parsed);
        assert!(debug_str.contains("test"));
    }

    #[test]
    fn test_parsed_command_clone() {
        let mut args = HashMap::new();
        args.insert("test".to_string(), "value".to_string());

        let parsed = ParsedCommand {
            command_name: "test".to_string(),
            arguments: args,
        };

        let cloned = parsed.clone();
        assert_eq!(parsed, cloned);
    }

    // ========================================================================
    // Typed parsing: repeatable options kept — #106
    // ========================================================================

    /// Registry with a `config` command holding a repeatable `--model`
    /// option (discriminant `species`, required key `name`, optional
    /// key `lambda`) and a scalar `--label` option.
    fn create_repeatable_registry() -> CommandRegistry {
        let mut registry = CommandRegistry::new();

        let species_params = vec![
            ArgumentDefinition {
                name: "name".to_string(),
                arg_type: ArgumentType::String,
                required: true,
                description: "Species name".to_string(),
                validation: vec![],
                secure: false,
            },
            ArgumentDefinition {
                name: "lambda".to_string(),
                arg_type: ArgumentType::Float,
                required: false,
                description: "Langmuir coefficient".to_string(),
                validation: vec![],
                secure: false,
            },
        ];

        let config_def = CommandDefinition {
            name: "config".to_string(),
            aliases: vec!["cfg".to_string()],
            description: "Configure the model".to_string(),
            required: false,
            arguments: vec![],
            options: vec![
                OptionDefinition {
                    name: "model".to_string(),
                    short: None,
                    long: Some("model".to_string()),
                    option_type: ArgumentType::String,
                    required: false,
                    default: None,
                    description: "Model component".to_string(),
                    choices: vec!["species".to_string()],
                    repeatable: true,
                    option_parameters: HashMap::from([("species".to_string(), species_params)]),
                },
                OptionDefinition {
                    name: "label".to_string(),
                    short: None,
                    long: Some("label".to_string()),
                    option_type: ArgumentType::String,
                    required: false,
                    default: None,
                    description: "Run label".to_string(),
                    choices: vec![],
                    repeatable: false,
                    option_parameters: HashMap::new(),
                },
            ],
            implementation: "config_handler".to_string(),
            continue_on_failure: false,
            requires_success: false,
        };

        registry
            .register_sync(config_def, Box::new(TestHandler))
            .unwrap();
        registry
    }

    #[test]
    fn test_parse_line_typed_keeps_repeatable_occurrences_in_order() {
        let registry = create_repeatable_registry();
        let parser = ReplParser::new(&registry);

        let parsed = parser
            .parse_line_typed(
                "config --model species name=Ascorbic lambda=1.5 --model species name=Citric",
            )
            .unwrap();

        assert_eq!(parsed.command_name, "config");
        let occurrences = parsed.arguments.get_repeated("model").unwrap();
        assert_eq!(occurrences.len(), 2);
        assert_eq!(occurrences[0].discriminant, "species");
        assert_eq!(
            occurrences[0].params.get("name"),
            Some(&"Ascorbic".to_string())
        );
        assert_eq!(
            occurrences[0].params.get("lambda"),
            Some(&"1.5".to_string())
        );
        assert_eq!(
            occurrences[1].params.get("name"),
            Some(&"Citric".to_string())
        );
    }

    #[test]
    fn test_parse_line_typed_keeps_scalars_next_to_occurrences() {
        let registry = create_repeatable_registry();
        let parser = ReplParser::new(&registry);

        let parsed = parser
            .parse_line_typed("cfg --label run1 --model species name=A")
            .unwrap();

        assert_eq!(parsed.command_name, "config");
        assert_eq!(parsed.arguments.get_scalar("label"), Some("run1"));
        assert_eq!(parsed.arguments.get_repeated("model").unwrap().len(), 1);
    }

    #[test]
    fn test_parse_line_typed_scalar_only_line_matches_parse_line() {
        let registry = create_test_registry();
        let parser = ReplParser::new(&registry);
        let line = "proc input.txt -v";

        let scalar = parser.parse_line(line).unwrap();
        let typed = parser.parse_line_typed(line).unwrap();

        assert_eq!(typed.command_name, scalar.command_name);
        assert_eq!(typed.arguments.to_scalar_map(), scalar.arguments);
    }

    #[test]
    fn test_parse_line_still_drops_repeatable_occurrences() {
        // parse_line() keeps its string-only contract: the occurrence is
        // validated, then left out of the result.
        let registry = create_repeatable_registry();
        let parser = ReplParser::new(&registry);

        let parsed = parser
            .parse_line("config --model species name=Ascorbic")
            .unwrap();

        assert_eq!(parsed.command_name, "config");
        assert!(parsed.arguments.is_empty());
    }

    #[test]
    fn test_parse_line_typed_unknown_discriminant_error() {
        let registry = create_repeatable_registry();
        let parser = ReplParser::new(&registry);

        match parser.parse_line_typed("config --model reaction name=A") {
            Err(crate::error::DynamicCliError::Parse(ParseError::UnknownDiscriminant {
                option,
                value,
                ..
            })) => {
                assert_eq!(option, "--model");
                assert_eq!(value, "reaction");
            }
            other => panic!("Expected UnknownDiscriminant, got {:?}", other),
        }
    }

    #[test]
    fn test_parse_line_typed_unknown_key_error() {
        let registry = create_repeatable_registry();
        let parser = ReplParser::new(&registry);

        match parser.parse_line_typed("config --model species name=A colour=red") {
            Err(crate::error::DynamicCliError::Parse(ParseError::UnknownOptionParameter {
                key,
                ..
            })) => assert_eq!(key, "colour"),
            other => panic!("Expected UnknownOptionParameter, got {:?}", other),
        }
    }

    #[test]
    fn test_parse_line_typed_unknown_command_and_empty_line() {
        let registry = create_repeatable_registry();
        let parser = ReplParser::new(&registry);

        assert!(matches!(
            parser.parse_line_typed("confg"),
            Err(crate::error::DynamicCliError::Parse(
                ParseError::UnknownCommand { .. }
            ))
        ));
        assert!(matches!(
            parser.parse_line_typed("   "),
            Err(crate::error::DynamicCliError::Parse(
                ParseError::InvalidSyntax { .. }
            ))
        ));
    }

    #[test]
    fn test_parsed_typed_command_clone_and_eq() {
        let typed = ParsedTypedCommand {
            command_name: "test".to_string(),
            arguments: ParsedArgs::default(),
        };
        assert_eq!(typed.clone(), typed);
    }

    // ── Global options (DD-034, #108) ───────────────────────────────────────

    /// `create_test_registry()` plus `--verbose`/`-v` and `--level`
    /// (choices, default `relaxed`)
    fn globals_registry(level_required: bool) -> CommandRegistry {
        let mut registry = create_test_registry();
        let flag = |name: &str, short: Option<&str>, option_type| OptionDefinition {
            name: name.to_string(),
            short: short.map(str::to_string),
            long: Some(name.to_string()),
            option_type,
            required: false,
            default: None,
            description: String::new(),
            choices: vec![],
            repeatable: false,
            option_parameters: HashMap::new(),
        };
        let mut level = flag("level", None, ArgumentType::String);
        level.choices = vec!["strict".to_string(), "relaxed".to_string()];
        if level_required {
            level.required = true;
        } else {
            level.default = Some("relaxed".to_string());
        }
        registry.set_global_options(vec![flag("verbose", Some("v"), ArgumentType::Bool), level]);
        registry
    }

    #[test]
    fn test_parse_line_typed_global_option_before_and_after_the_command() {
        let registry = globals_registry(false);
        let parser = ReplParser::new(&registry);

        for line in [
            "-v hello Alice --loud",
            "hello Alice -v --loud",
            "hi --verbose Alice -l",
        ] {
            let parsed = parser.parse_line_typed(line).unwrap();
            assert_eq!(parsed.command_name, "hello", "{}", line);
            assert_eq!(
                parsed.arguments.get_global("verbose"),
                Some("true"),
                "{}",
                line
            );
            assert_eq!(
                parsed.arguments.get_global("level"),
                Some("relaxed"),
                "{}",
                line
            );
            assert_eq!(
                parsed.arguments.get_scalar("name"),
                Some("Alice"),
                "{}",
                line
            );
            assert_eq!(
                parsed.arguments.get_scalar("loud"),
                Some("true"),
                "{}",
                line
            );
        }
    }

    #[test]
    fn test_parse_line_typed_global_option_given_twice_is_an_error() {
        let registry = globals_registry(false);
        let parser = ReplParser::new(&registry);
        assert!(matches!(
            parser.parse_line_typed("-v hello Alice --verbose"),
            Err(crate::error::DynamicCliError::Parse(
                ParseError::DuplicateGlobalOption { .. }
            ))
        ));
    }

    #[test]
    fn test_parse_line_typed_required_global_option_missing_is_an_error() {
        let registry = globals_registry(true);
        let parser = ReplParser::new(&registry);
        assert!(matches!(
            parser.parse_line_typed("hello Alice"),
            Err(crate::error::DynamicCliError::Parse(
                ParseError::MissingGlobalOption { .. }
            ))
        ));
        let parsed = parser
            .parse_line_typed("hello Alice --level strict")
            .unwrap();
        assert_eq!(parsed.arguments.get_global("level"), Some("strict"));
    }

    #[test]
    fn test_parse_line_typed_with_launch_values() {
        let registry = globals_registry(true);
        let parser = ReplParser::new(&registry);
        let launch = HashMap::from([("level".to_string(), "strict".to_string())]);

        let parsed = parser
            .parse_line_typed_with_launch("hello Alice -v", &launch)
            .unwrap();
        assert_eq!(parsed.arguments.get_global("level"), Some("strict"));
        assert_eq!(parsed.arguments.get_global("verbose"), Some("true"));

        assert!(matches!(
            parser.parse_line_typed_with_launch("hello Alice --level relaxed", &launch),
            Err(crate::error::DynamicCliError::Parse(
                ParseError::GlobalOptionSetAtLaunch { .. }
            ))
        ));
    }

    #[test]
    fn test_parse_line_typed_global_options_only_is_an_error() {
        let registry = globals_registry(false);
        let parser = ReplParser::new(&registry);
        assert!(matches!(
            parser.parse_line_typed("--verbose"),
            Err(crate::error::DynamicCliError::Parse(
                ParseError::InvalidSyntax { .. }
            ))
        ));
    }

    #[test]
    fn test_parse_line_accepts_and_drops_global_options() {
        let registry = globals_registry(false);
        let parser = ReplParser::new(&registry);
        let parsed = parser.parse_line("-v hello Alice").unwrap();
        assert_eq!(parsed.arguments.get("name"), Some(&"Alice".to_string()));
        assert!(!parsed.arguments.contains_key("verbose"));

        assert!(matches!(
            parser.parse_line("-v hello Alice -v"),
            Err(crate::error::DynamicCliError::Parse(
                ParseError::DuplicateGlobalOption { .. }
            ))
        ));
    }
}
