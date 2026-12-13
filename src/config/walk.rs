//! Walk of the abstract command structure (internal)
//!
//! Resolves a sequence of words to a position in the structure every
//! configuration shares, and lists what may come next. The structure is
//! independent of how a command is typed:
//!
//! ```text
//! invocation        = command , { element } ;
//! element           = argument | option | global_option ;
//! option            = scalar_option | repeatable_option ;
//! scalar_option     = option_ref , [ value ] ;
//! repeatable_option = option_ref , discriminant , { parameter } ;
//! parameter         = key , value ;
//! ```
//!
//! The configuration gives the content: names, aliases, flags, argument
//! order, discriminants and their keys.
//!
//! Two layers:
//!
//! - [`Cursor`] moves through the abstract structure only: enter a
//!   command, an option, an argument, a discriminant, a parameter. It
//!   knows what has already been given and what may follow.
//! - Translators read the words of a concrete syntax and drive the
//!   cursor. Two readings of the CLI syntax exist:
//!   - [`resolve_line`]: the words of a command line, as typed to run
//!     it. A bare word is an argument value, `key=value` a parameter.
//!     Returns the position reached and what may follow it.
//!   - [`resolve_item`]: the words naming one item of a command, as
//!     typed after `--help`. A bare word is an argument name, a key is
//!     named without `=`. Returns the position named.
//!
//! A line holds a single command: the walk does not follow a chain of
//! commands. The module reads the configuration only; it validates
//! neither types nor values, and never replaces the parser.

// DA-032 (#103), implemented by #107. First caller: item help (#111).
// The line reading waits for completion and guided input (v0.12.0).

use crate::config::schema::{
    ArgumentDefinition, ArgumentType, CommandDefinition, CommandsConfig, OptionDefinition,
};

/// A position in the abstract command structure
///
/// An option owned by a command is reported as [`Position::Option`]; an
/// option declared in `global_options` as [`Position::GlobalOption`],
/// with the command it was given in, if any. Discriminants and
/// parameters keep the command (if any) of the option that owns them.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Position<'a> {
    /// Nothing resolved yet
    Root,

    /// A command, named by its name or one of its aliases
    ///
    /// Help names the command by the word as typed; the definition is
    /// read by the line reading's callers (v0.12.0) and by the tests.
    Command(#[cfg_attr(not(test), allow(dead_code))] &'a CommandDefinition),

    /// A positional argument of a command
    Argument {
        command: &'a CommandDefinition,
        argument: &'a ArgumentDefinition,
    },

    /// An option of a command
    Option {
        command: &'a CommandDefinition,
        option: &'a OptionDefinition,
    },

    /// A global option, given before any command or within one
    GlobalOption {
        command: Option<&'a CommandDefinition>,
        option: &'a OptionDefinition,
    },

    /// A discriminant of a repeatable option
    Discriminant {
        command: Option<&'a CommandDefinition>,
        option: &'a OptionDefinition,
        discriminant: &'a str,
    },

    /// A sub-parameter (key) of a discriminant
    Parameter {
        command: Option<&'a CommandDefinition>,
        option: &'a OptionDefinition,
        discriminant: &'a str,
        parameter: &'a ArgumentDefinition,
    },
}

/// An item that may follow a position
#[cfg_attr(not(test), allow(dead_code))] // line reading, until v0.12.0
#[derive(Debug, Clone, Copy)]
pub(crate) enum Next<'a> {
    /// A command name
    Command(&'a CommandDefinition),

    /// A value for the next positional argument
    Argument(&'a ArgumentDefinition),

    /// An option of the current command
    Option(&'a OptionDefinition),

    /// A global option
    GlobalOption(&'a OptionDefinition),

    /// The value of the option just given
    Value(&'a OptionDefinition),

    /// A discriminant of the repeatable option just given
    Discriminant(&'a str),

    /// A key of the current occurrence not given yet
    Key(&'a ArgumentDefinition),
}

/// Result of [`resolve_line`]
#[cfg_attr(not(test), allow(dead_code))] // line reading, until v0.12.0
#[derive(Debug, Clone)]
pub(crate) struct Resolution<'a> {
    /// The position reached by the last word
    pub(crate) position: Position<'a>,

    /// What may follow that position
    pub(crate) next: Vec<Next<'a>>,
}

/// A word the walk could not resolve
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unresolved {
    /// Index of the word in the input sequence
    pub(crate) index: usize,

    /// The word itself
    pub(crate) word: String,

    /// What the walk would have accepted at that point, as typed
    /// (`--long`, `-s`, command names, discriminants, keys). Empty when
    /// nothing may follow the previous word.
    pub(crate) candidates: Vec<String>,
}

impl Unresolved {
    fn new(index: usize, word: &str, candidates: Vec<String>) -> Self {
        Self {
            index,
            word: word.to_string(),
            candidates,
        }
    }
}

/// How an option is designated
#[derive(Debug, Clone, Copy)]
pub(crate) enum Flag<'w> {
    /// `--name`, without dashes
    Long(&'w str),
    /// `-s`, without the dash
    Short(char),
}

/// An option found from a flag, with where it was declared
#[derive(Debug, Clone, Copy)]
pub(crate) struct FoundOption<'a> {
    pub(crate) option: &'a OptionDefinition,
    pub(crate) global: bool,
}

/// The repeatable-option occurrence being filled
#[derive(Debug, Clone)]
struct Occurrence<'a> {
    option: &'a OptionDefinition,
    discriminant: &'a str,
    keys_given: Vec<&'a str>,
}

/// Cursor over the abstract command structure
///
/// Holds the position reached and what has been given so far: the
/// command, how many positional arguments, which scalar options and
/// global options, and the keys of the current occurrence. Each
/// `enter_*` method moves the cursor if the item exists at that point
/// and returns `false` otherwise, leaving the cursor unchanged.
#[derive(Debug, Clone)]
pub(crate) struct Cursor<'a> {
    config: &'a CommandsConfig,
    command: Option<&'a CommandDefinition>,
    position: Position<'a>,
    arguments_given: usize,
    options_given: Vec<&'a str>,
    globals_given: Vec<&'a str>,
    occurrence: Option<Occurrence<'a>>,
}

impl<'a> Cursor<'a> {
    /// A cursor at the root of `config`
    pub(crate) fn new(config: &'a CommandsConfig) -> Self {
        Self {
            config,
            command: None,
            position: Position::Root,
            arguments_given: 0,
            options_given: Vec::new(),
            globals_given: Vec::new(),
            occurrence: None,
        }
    }

    /// The position reached
    pub(crate) fn position(&self) -> Position<'a> {
        self.position
    }

    /// The command entered, if any
    #[cfg_attr(not(test), allow(dead_code))] // line reading, until v0.12.0
    pub(crate) fn command(&self) -> Option<&'a CommandDefinition> {
        self.command
    }

    /// Enter a command by name or alias; only before any command
    pub(crate) fn enter_command(&mut self, word: &str) -> bool {
        if self.command.is_some() {
            return false;
        }
        let found = self
            .config
            .commands
            .iter()
            .find(|cmd| cmd.name == word || cmd.aliases.iter().any(|a| a == word));
        match found {
            Some(command) => {
                self.command = Some(command);
                self.position = Position::Command(command);
                true
            }
            None => false,
        }
    }

    /// Look an option up by flag, among the current command's options and
    /// the global options
    ///
    /// The validator rejects a command option that reuses a flag of a
    /// global option, so at most one of the two lookups can match: the
    /// order below carries no precedence.
    pub(crate) fn find_option(&self, flag: Flag<'_>) -> Option<FoundOption<'a>> {
        let matches = |option: &&OptionDefinition| match flag {
            Flag::Long(name) => option.long.as_deref() == Some(name),
            Flag::Short(letter) => {
                let mut chars = option.short.as_deref().unwrap_or("").chars();
                chars.next() == Some(letter) && chars.next().is_none()
            }
        };

        let local = self
            .command
            .and_then(|command| command.options.iter().find(matches))
            .map(|option| FoundOption {
                option,
                global: false,
            });

        local.or_else(|| {
            self.config
                .global_options
                .iter()
                .find(matches)
                .map(|option| FoundOption {
                    option,
                    global: true,
                })
        })
    }

    /// Enter an option found by [`Self::find_option`]
    pub(crate) fn enter_option(&mut self, found: FoundOption<'a>) {
        let option = found.option;
        self.occurrence = None;
        if found.global {
            if !option.repeatable {
                self.globals_given.push(&option.name);
            }
            self.position = Position::GlobalOption {
                command: self.command,
                option,
            };
        } else {
            // A found local option implies a command.
            let command = self.command.expect("local option without command");
            if !option.repeatable {
                self.options_given.push(&option.name);
            }
            self.position = Position::Option { command, option };
        }
    }

    /// Enter the next positional argument, if the command has one left
    #[cfg_attr(not(test), allow(dead_code))] // line reading, until v0.12.0
    pub(crate) fn enter_next_argument(&mut self) -> bool {
        let Some(command) = self.command else {
            return false;
        };
        match command.arguments.get(self.arguments_given) {
            Some(argument) => {
                self.arguments_given += 1;
                self.occurrence = None;
                self.position = Position::Argument { command, argument };
                true
            }
            None => false,
        }
    }

    /// Enter a positional argument by name, whatever its order
    pub(crate) fn enter_argument_named(&mut self, name: &str) -> bool {
        let Some(command) = self.command else {
            return false;
        };
        match command.arguments.iter().find(|a| a.name == name) {
            Some(argument) => {
                self.occurrence = None;
                self.position = Position::Argument { command, argument };
                true
            }
            None => false,
        }
    }

    /// Enter a discriminant of the repeatable option the cursor is on
    pub(crate) fn enter_discriminant(&mut self, word: &str) -> bool {
        let Some(option) = self.current_option() else {
            return false;
        };
        if !option.repeatable {
            return false;
        }
        match option.choices.iter().find(|c| c.as_str() == word) {
            Some(discriminant) => {
                self.occurrence = Some(Occurrence {
                    option,
                    discriminant,
                    keys_given: Vec::new(),
                });
                self.position = Position::Discriminant {
                    command: self.command,
                    option,
                    discriminant,
                };
                true
            }
            None => false,
        }
    }

    /// Enter a key of the current occurrence, if the discriminant has it
    ///
    /// A key given again is accepted, as the parser does (the last value
    /// wins there); it is simply not offered again by [`Self::next_keys`].
    pub(crate) fn enter_parameter(&mut self, key: &str) -> bool {
        let command = self.command;
        let Some(occurrence) = self.occurrence.as_mut() else {
            return false;
        };
        let parameter = occurrence
            .option
            .option_parameters
            .get(occurrence.discriminant)
            .and_then(|params| params.iter().find(|p| p.name == key));
        match parameter {
            Some(parameter) => {
                if !occurrence.keys_given.contains(&key) {
                    occurrence.keys_given.push(&parameter.name);
                }
                self.position = Position::Parameter {
                    command,
                    option: occurrence.option,
                    discriminant: occurrence.discriminant,
                    parameter,
                };
                true
            }
            None => false,
        }
    }

    /// Close the current occurrence: its keys can no longer be given
    #[cfg_attr(not(test), allow(dead_code))] // line reading, until v0.12.0
    pub(crate) fn end_occurrence(&mut self) {
        self.occurrence = None;
    }

    /// Elements that may follow at command level (or at the root)
    ///
    /// At the root: every command, then the global options not given.
    /// Within a command: the next positional argument, the command's
    /// options (scalar ones not given yet, repeatable ones always), then
    /// the global options not given.
    pub(crate) fn next_elements(&self) -> Vec<Next<'a>> {
        let mut next = Vec::new();
        match self.command {
            None => next.extend(self.config.commands.iter().map(Next::Command)),
            Some(command) => {
                if let Some(argument) = command.arguments.get(self.arguments_given) {
                    next.push(Next::Argument(argument));
                }
                next.extend(
                    command
                        .options
                        .iter()
                        .filter(|o| o.repeatable || !self.options_given.contains(&o.name.as_str()))
                        .map(Next::Option),
                );
            }
        }
        next.extend(
            self.config
                .global_options
                .iter()
                .filter(|o| o.repeatable || !self.globals_given.contains(&o.name.as_str()))
                .map(Next::GlobalOption),
        );
        next
    }

    /// Discriminants of the repeatable option the cursor is on
    #[cfg_attr(not(test), allow(dead_code))] // line reading, until v0.12.0
    pub(crate) fn next_discriminants(&self) -> Vec<Next<'a>> {
        self.current_option()
            .filter(|o| o.repeatable)
            .map(|o| o.choices.iter().map(|c| Next::Discriminant(c)).collect())
            .unwrap_or_default()
    }

    /// Keys of the current occurrence not given yet
    pub(crate) fn next_keys(&self) -> Vec<Next<'a>> {
        let Some(occurrence) = &self.occurrence else {
            return Vec::new();
        };
        occurrence
            .option
            .option_parameters
            .get(occurrence.discriminant)
            .map(|params| {
                params
                    .iter()
                    .filter(|p| !occurrence.keys_given.contains(&p.name.as_str()))
                    .map(Next::Key)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The option the cursor is on, command or global
    fn current_option(&self) -> Option<&'a OptionDefinition> {
        match self.position {
            Position::Option { option, .. } | Position::GlobalOption { option, .. } => Some(option),
            _ => None,
        }
    }

    /// Candidates for a word at command level (or at the root), as typed
    ///
    /// With `argument_names`, every argument of the command is listed by
    /// name first: the item reading names an argument whatever its order,
    /// so the next positional argument alone would hide the others.
    /// Without it, no argument is listed: the line reading takes argument
    /// values, which have no name to offer.
    fn element_candidates(&self, argument_names: bool) -> Vec<String> {
        let mut candidates = Vec::new();
        if argument_names {
            if let Some(command) = self.command {
                candidates.extend(command.arguments.iter().map(|a| a.name.clone()));
            }
        }
        for next in self.next_elements() {
            match next {
                Next::Command(command) => candidates.push(command.name.clone()),
                Next::Option(option) | Next::GlobalOption(option) => {
                    candidates.extend(flags_of(option))
                }
                _ => {}
            }
        }
        candidates
    }

    /// Every flag that may be typed at command level, as typed
    #[cfg_attr(not(test), allow(dead_code))] // line reading, until v0.12.0
    fn flag_candidates(&self) -> Vec<String> {
        let local = self.command.map(|c| c.options.as_slice()).unwrap_or(&[]);
        local
            .iter()
            .chain(self.config.global_options.iter())
            .flat_map(flags_of)
            .collect()
    }

    fn discriminant_candidates(&self) -> Vec<String> {
        self.current_option()
            .filter(|o| o.repeatable)
            .map(|o| o.choices.clone())
            .unwrap_or_default()
    }

    fn key_candidates(&self) -> Vec<String> {
        self.next_keys()
            .into_iter()
            .filter_map(|next| match next {
                Next::Key(parameter) => Some(parameter.name.clone()),
                _ => None,
            })
            .collect()
    }
}

/// The flags of an option, as typed: `--long`, then `-s`
fn flags_of(option: &OptionDefinition) -> Vec<String> {
    let mut flags = Vec::new();
    if let Some(long) = &option.long {
        flags.push(format!("--{}", long));
    }
    if let Some(short) = &option.short {
        flags.push(format!("-{}", short));
    }
    flags
}

// ============================================================================
// CLI syntax, line reading
// ============================================================================

/// What the line reading expects for the next word
#[cfg_attr(not(test), allow(dead_code))] // line reading, until v0.12.0
#[derive(Debug, Clone, Copy)]
enum Expect<'a> {
    /// An element: command, argument value or flag
    Element,
    /// The value of a scalar option
    Value(&'a OptionDefinition),
    /// The discriminant of a repeatable option
    Discriminant,
    /// `key=value` pairs of the current occurrence, or an element
    Parameters,
}

/// Resolve the words of a command line, as typed to run it
///
/// Follows the CLI syntax the parser accepts, the REPL included:
///
/// - the first word is a command name or alias; global options may come
///   before it;
/// - `--long` and `--long=value`; `-s`, `-s value` and `-svalue`;
/// - a word starting with `-` and a digit is an argument value (negative
///   number);
/// - a boolean option takes no value;
/// - a repeatable option takes a discriminant, then `key=value` words
///   until a word that starts with `-` or holds no `=`;
/// - any other word is the value of the next positional argument.
///
/// An incomplete line resolves to where it stops: `config --model`
/// stops on the option and offers its discriminants. Keys already given
/// in the current occurrence are not offered again.
///
/// # Errors
///
/// [`Unresolved`] for the first word that names nothing at its place:
/// unknown command or flag, unknown discriminant or key, a value with no
/// positional argument left, `--long=value` or `-svalue` on a repeatable
/// option.
#[cfg_attr(not(test), allow(dead_code))] // line reading, until v0.12.0
pub(crate) fn resolve_line<'a, S: AsRef<str>>(
    config: &'a CommandsConfig,
    words: &[S],
) -> Result<Resolution<'a>, Unresolved> {
    let mut cursor = Cursor::new(config);
    let mut expect = Expect::Element;

    for (index, word) in words.iter().enumerate() {
        let word = word.as_ref();
        match expect {
            Expect::Value(_) => {
                // Taken as is, even if it starts with `-`: the cursor
                // stays on the option.
                expect = Expect::Element;
                continue;
            }
            Expect::Discriminant => {
                if !cursor.enter_discriminant(word) {
                    return Err(Unresolved::new(
                        index,
                        word,
                        cursor.discriminant_candidates(),
                    ));
                }
                expect = Expect::Parameters;
                continue;
            }
            Expect::Parameters => {
                if !word.starts_with('-') {
                    if let Some((key, _value)) = word.split_once('=') {
                        if !cursor.enter_parameter(key) {
                            return Err(Unresolved::new(index, word, cursor.key_candidates()));
                        }
                        continue;
                    }
                }
                // The occurrence ends here; the word is an element.
                cursor.end_occurrence();
            }
            Expect::Element => {}
        }
        expect = line_element(&mut cursor, index, word)?;
    }

    let next = match expect {
        Expect::Element => cursor.next_elements(),
        Expect::Value(option) => vec![Next::Value(option)],
        Expect::Discriminant => cursor.next_discriminants(),
        Expect::Parameters => {
            let mut next = cursor.next_keys();
            next.extend(cursor.next_elements());
            next
        }
    };

    Ok(Resolution {
        position: cursor.position(),
        next,
    })
}

/// Read one element of a line: command, flag or argument value
#[cfg_attr(not(test), allow(dead_code))] // line reading, until v0.12.0
fn line_element<'a>(
    cursor: &mut Cursor<'a>,
    index: usize,
    word: &str,
) -> Result<Expect<'a>, Unresolved> {
    // Command names come first: an alias such as `-` or `+` is a command.
    if cursor.command().is_none() && cursor.enter_command(word) {
        return Ok(Expect::Element);
    }

    if let Some(rest) = word.strip_prefix("--") {
        let (name, attached) = match rest.split_once('=') {
            Some((name, _value)) => (name, true),
            None => (rest, false),
        };
        let found = cursor
            .find_option(Flag::Long(name))
            .ok_or_else(|| Unresolved::new(index, word, cursor.flag_candidates()))?;
        if attached && found.option.repeatable {
            return Err(Unresolved::new(index, word, Vec::new()));
        }
        cursor.enter_option(found);
        return Ok(if attached {
            Expect::Element
        } else {
            after_flag(found.option)
        });
    }

    let mut chars = word.chars();
    if chars.next() == Some('-') {
        if let Some(letter) = chars.next() {
            if !letter.is_ascii_digit() {
                let found = cursor
                    .find_option(Flag::Short(letter))
                    .ok_or_else(|| Unresolved::new(index, word, cursor.flag_candidates()))?;
                let attached = chars.next().is_some();
                if attached && found.option.repeatable {
                    return Err(Unresolved::new(index, word, Vec::new()));
                }
                cursor.enter_option(found);
                // An attached value completes a value option; on a
                // boolean option the parser ignores it.
                return Ok(if attached {
                    Expect::Element
                } else {
                    after_flag(found.option)
                });
            }
        }
    }

    // Argument value (a negative number included).
    if cursor.enter_next_argument() {
        Ok(Expect::Element)
    } else {
        Err(Unresolved::new(
            index,
            word,
            cursor.element_candidates(false),
        ))
    }
}

/// What a flag given without an attached value expects next
#[cfg_attr(not(test), allow(dead_code))] // line reading, until v0.12.0
fn after_flag(option: &OptionDefinition) -> Expect<'_> {
    if option.repeatable {
        Expect::Discriminant
    } else if matches!(option.option_type, ArgumentType::Bool) {
        Expect::Element
    } else {
        Expect::Value(option)
    }
}

// ============================================================================
// CLI syntax, item reading
// ============================================================================

/// Resolve the words naming one item, as typed after `--help`
///
/// ```text
/// item_path = command , [ item ] | global_flag , [ occurrence ] ;
/// item      = argument_name | flag , [ occurrence ] ;
/// occurrence = discriminant , [ key ] ;
/// ```
///
/// A flag is `--long` or `-s`, looked up in the command's options first,
/// then in the global options. A key is named without `=`. An empty
/// sequence resolves to [`Position::Root`].
///
/// # Errors
///
/// [`Unresolved`] for the first word that names nothing at its place,
/// with the candidates at that level; a word after an argument, a scalar
/// option or a key has no candidates.
pub(crate) fn resolve_item<'a, S: AsRef<str>>(
    config: &'a CommandsConfig,
    words: &[S],
) -> Result<Position<'a>, Unresolved> {
    let mut cursor = Cursor::new(config);

    for (index, word) in words.iter().enumerate() {
        let word = word.as_ref();
        let resolved = match cursor.position() {
            Position::Root => cursor.enter_command(word) || item_flag(&mut cursor, word).is_some(),
            Position::Command(_) => {
                item_flag(&mut cursor, word).is_some() || cursor.enter_argument_named(word)
            }
            Position::Option { option, .. } | Position::GlobalOption { option, .. } => {
                option.repeatable && cursor.enter_discriminant(word)
            }
            Position::Discriminant { .. } => cursor.enter_parameter(word),
            Position::Argument { .. } | Position::Parameter { .. } => false,
        };

        if !resolved {
            let candidates = match cursor.position() {
                Position::Root | Position::Command(_) => cursor.element_candidates(true),
                Position::Option { .. } | Position::GlobalOption { .. } => {
                    cursor.discriminant_candidates()
                }
                Position::Discriminant { .. } => cursor.key_candidates(),
                Position::Argument { .. } | Position::Parameter { .. } => Vec::new(),
            };
            return Err(Unresolved::new(index, word, candidates));
        }
    }

    Ok(cursor.position())
}

/// Enter the option a whole `--long` or `-s` word names
fn item_flag<'a>(cursor: &mut Cursor<'a>, word: &str) -> Option<FoundOption<'a>> {
    let flag = if let Some(long) = word.strip_prefix("--") {
        Flag::Long(long)
    } else {
        let mut chars = word.strip_prefix('-')?.chars();
        let letter = chars.next()?;
        if chars.next().is_some() {
            return None;
        }
        Flag::Short(letter)
    };
    let found = cursor.find_option(flag)?;
    cursor.enter_option(found);
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{load_config, load_yaml, validate_config};

    // ------------------------------------------------------------------
    // Fixtures
    // ------------------------------------------------------------------

    const EXAMPLES: [&str; 5] = [
        "advanced_rpn",
        "calculator",
        "file_manager",
        "simple_rpn",
        "task_runner",
    ];

    fn example(name: &str) -> CommandsConfig {
        let path = format!(
            "{}/examples/configs/{}.yaml",
            env!("CARGO_MANIFEST_DIR"),
            name
        );
        let config = load_config(&path).unwrap_or_else(|e| panic!("{}: {}", path, e));
        validate_config(&config).unwrap();
        config
    }

    /// Excerpt of `src/cli/commands.yml` from chrom-rs
    /// (github.com/biface/chromatography, 5cc3227): the `config` command
    /// (three repeatable options, alias `build`) and `save` (`-d`).
    const CHROM_RS_EXCERPT: &str = r#"
metadata:
  version: "0.5.0"
  prompt: "chrom-rs"
  prompt_suffix: " > "
commands:
  - name: config
    aliases: [build]
    description: "Build model/solver/scenario configuration"
    required: false
    arguments: []
    options:
      - name: model
        long: model
        option_type: string
        description: "Model fields, repeatable"
        choices: [single, multi, species]
        repeatable: true
        option_parameters:
          single:
            - { name: lambda, arg_type: float, required: false, description: "λ" }
            - { name: langmuir-k, arg_type: float, required: false, description: "K" }
            - { name: port-number, arg_type: float, required: false, description: "N" }
            - { name: porosity, arg_type: float, required: false, description: "ε" }
            - { name: velocity, arg_type: float, required: false, description: "u" }
            - { name: column-length, arg_type: float, required: false, description: "L" }
            - { name: n-points, arg_type: integer, required: false, description: "Nz" }
          multi:
            - { name: n-points, arg_type: integer, required: false, description: "Nz" }
            - { name: porosity, arg_type: float, required: false, description: "ε" }
            - { name: velocity, arg_type: float, required: false, description: "u" }
            - { name: column-length, arg_type: float, required: false, description: "L" }
          species:
            - { name: name, arg_type: string, required: true, description: "Species name" }
            - { name: lambda, arg_type: float, required: false, description: "λ" }
            - { name: langmuir-k, arg_type: float, required: false, description: "K" }
            - { name: port-number, arg_type: integer, required: false, description: "N" }
      - name: solver
        long: solver
        option_type: string
        description: "Solver fields, repeatable"
        choices: [RK4, Euler]
        repeatable: true
        option_parameters:
          RK4:
            - { name: total-time, arg_type: float, required: false, description: "T" }
            - { name: time-steps, arg_type: integer, required: false, description: "steps" }
            - { name: step, arg_type: integer, required: false, description: "keep" }
          Euler:
            - { name: total-time, arg_type: float, required: false, description: "T" }
            - { name: time-steps, arg_type: integer, required: false, description: "steps" }
            - { name: step, arg_type: integer, required: false, description: "keep" }
      - name: initial-condition
        long: initial-condition
        option_type: string
        description: "Scenario initial condition"
        choices: [zero]
      - name: injection
        long: injection
        option_type: string
        description: "Injection profile, repeatable"
        choices: [default, species-override]
        repeatable: true
        option_parameters:
          default:
            - { name: type, arg_type: string, required: true, description: "kind" }
            - { name: center, arg_type: float, required: false, description: "c" }
            - { name: width, arg_type: float, required: false, description: "w" }
            - { name: peak-concentration, arg_type: float, required: false, description: "p" }
            - { name: time, arg_type: float, required: false, description: "t" }
            - { name: amount, arg_type: float, required: false, description: "a" }
          species-override:
            - { name: species, arg_type: string, required: true, description: "s" }
            - { name: type, arg_type: string, required: true, description: "kind" }
            - { name: center, arg_type: float, required: false, description: "c" }
            - { name: width, arg_type: float, required: false, description: "w" }
            - { name: peak-concentration, arg_type: float, required: false, description: "p" }
            - { name: time, arg_type: float, required: false, description: "t" }
            - { name: amount, arg_type: float, required: false, description: "a" }
    implementation: config_handler
  - name: save
    description: "Serialise a pending target"
    required: false
    arguments: []
    options:
      - name: project-dir
        short: "d"
        long: project-dir
        option_type: path
        default: "."
        description: "Directory the destination file is resolved relative to"
      - name: target
        long: target
        option_type: string
        required: true
        description: "Which pending builder slot to serialise"
        choices: [model-single, model-multi, solver, scenario]
      - name: file
        long: file
        option_type: path
        required: true
        description: "Destination file path"
    implementation: save_handler
global_options: []
"#;

    fn chrom() -> CommandsConfig {
        let config = load_yaml(CHROM_RS_EXCERPT).unwrap();
        validate_config(&config).unwrap();
        config
    }

    /// Global options (none of the examples declares any), a repeatable
    /// option with a short flag, a command option sharing a short flag
    /// with a global one (allowed until global options are validated).
    const GLOBALS: &str = r#"
metadata:
  version: "1.0.0"
  prompt: "app"
  prompt_suffix: " > "
commands:
  - name: run
    aliases: [r]
    description: "Run a project"
    required: false
    arguments:
      - { name: source, arg_type: path, required: true, description: "Source" }
      - { name: count, arg_type: integer, required: false, description: "Count" }
    options:
      - name: output
        short: o
        long: output
        option_type: string
        description: "Outputs"
        choices: [csv, json]
        repeatable: true
        option_parameters:
          csv:
            - { name: file, arg_type: path, required: true, description: "File" }
          json:
            - { name: file, arg_type: path, required: true, description: "File" }
      - name: detail
        short: v
        long: detail
        option_type: bool
        description: "Command-level detail"
    implementation: run_handler
  - name: status
    description: "Show status"
    required: false
    arguments: []
    options: []
    implementation: status_handler
global_options:
  - name: verbose
    short: v
    long: verbose
    option_type: bool
    description: "Verbose output"
  - name: project-dir
    short: d
    long: project-dir
    option_type: path
    default: "."
    description: "Project directory"
  - name: level
    long: level
    option_type: string
    description: "Strictness"
    choices: [strict, relaxed]
"#;

    fn globals() -> CommandsConfig {
        load_yaml(GLOBALS).unwrap()
    }

    // ------------------------------------------------------------------
    // Helpers
    // ------------------------------------------------------------------

    fn words(line: &str) -> Vec<&str> {
        line.split_whitespace().collect()
    }

    fn line<'a>(config: &'a CommandsConfig, input: &str) -> Resolution<'a> {
        resolve_line(config, &words(input))
            .unwrap_or_else(|e| panic!("line {:?} unresolved: {:?}", input, e))
    }

    fn line_err(config: &CommandsConfig, input: &str) -> Unresolved {
        match resolve_line(config, &words(input)) {
            Err(e) => e,
            Ok(r) => panic!("line {:?} resolved to {:?}", input, r.position),
        }
    }

    fn item<'a>(config: &'a CommandsConfig, input: &str) -> Position<'a> {
        resolve_item(config, &words(input))
            .unwrap_or_else(|e| panic!("item {:?} unresolved: {:?}", input, e))
    }

    fn item_err(config: &CommandsConfig, input: &str) -> Unresolved {
        match resolve_item(config, &words(input)) {
            Err(e) => e,
            Ok(p) => panic!("item {:?} resolved to {:?}", input, p),
        }
    }

    /// A position as `kind:name[/name...]`, for compact assertions
    fn describe(position: Position<'_>) -> String {
        match position {
            Position::Root => "root".to_string(),
            Position::Command(c) => format!("command:{}", c.name),
            Position::Argument { command, argument } => {
                format!("argument:{}/{}", command.name, argument.name)
            }
            Position::Option { command, option } => {
                format!("option:{}/{}", command.name, option.name)
            }
            Position::GlobalOption { command, option } => format!(
                "global:{}/{}",
                command.map(|c| c.name.as_str()).unwrap_or("-"),
                option.name
            ),
            Position::Discriminant {
                option,
                discriminant,
                ..
            } => format!("discriminant:{}/{}", option.name, discriminant),
            Position::Parameter {
                option,
                discriminant,
                parameter,
                ..
            } => format!(
                "parameter:{}/{}/{}",
                option.name, discriminant, parameter.name
            ),
        }
    }

    /// What may follow, as `kind:name`
    fn next(resolution: &Resolution<'_>) -> Vec<String> {
        resolution
            .next
            .iter()
            .map(|n| match n {
                Next::Command(c) => format!("command:{}", c.name),
                Next::Argument(a) => format!("argument:{}", a.name),
                Next::Option(o) => format!("option:{}", o.name),
                Next::GlobalOption(o) => format!("global:{}", o.name),
                Next::Value(o) => format!("value:{}", o.name),
                Next::Discriminant(d) => format!("discriminant:{}", d),
                Next::Key(k) => format!("key:{}", k.name),
            })
            .collect()
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    // ------------------------------------------------------------------
    // Line reading: root and commands
    // ------------------------------------------------------------------

    #[test]
    fn line_empty_is_root_and_offers_commands_and_globals() {
        let config = globals();
        let r = line(&config, "");
        assert_eq!(describe(r.position), "root");
        assert_eq!(
            next(&r),
            strings(&[
                "command:run",
                "command:status",
                "global:verbose",
                "global:project-dir",
                "global:level"
            ])
        );
    }

    #[test]
    fn line_command_by_name_and_alias() {
        let config = example("task_runner");
        assert_eq!(describe(line(&config, "add").position), "command:add");
        assert_eq!(describe(line(&config, "create").position), "command:add");

        let config = chrom();
        assert_eq!(describe(line(&config, "build").position), "command:config");
    }

    #[test]
    fn line_symbol_aliases_are_commands_not_flags() {
        let config = example("simple_rpn");
        let minus = config
            .commands
            .iter()
            .find(|c| c.aliases.iter().any(|a| a == "-"))
            .unwrap();
        assert_eq!(
            describe(line(&config, "-").position),
            format!("command:{}", minus.name)
        );
    }

    #[test]
    fn line_unknown_command_lists_commands() {
        let config = example("file_manager");
        let e = line_err(&config, "lst");
        assert_eq!(e.index, 0);
        assert_eq!(e.word, "lst");
        assert_eq!(e.candidates, strings(&["list", "info", "search", "stats"]));
    }

    #[test]
    fn line_command_offers_arguments_options_and_globals() {
        let config = globals();
        let r = line(&config, "run");
        assert_eq!(
            next(&r),
            strings(&[
                "argument:source",
                "option:output",
                "option:detail",
                "global:verbose",
                "global:project-dir",
                "global:level"
            ])
        );
    }

    // ------------------------------------------------------------------
    // Line reading: arguments
    // ------------------------------------------------------------------

    #[test]
    fn line_positional_values_fill_arguments_in_order() {
        let config = example("calculator");
        assert_eq!(describe(line(&config, "add 1").position), "argument:add/a");
        let r = line(&config, "add 1 2");
        assert_eq!(describe(r.position), "argument:add/b");
        assert!(!next(&r).iter().any(|n| n.starts_with("argument:")));
    }

    #[test]
    fn line_negative_number_is_an_argument_value() {
        let config = example("calculator");
        assert_eq!(
            describe(line(&config, "add -3 -4.5").position),
            "argument:add/b"
        );
    }

    #[test]
    fn line_value_with_no_argument_left_is_unresolved() {
        let config = example("calculator");
        let e = line_err(&config, "add 1 2 3");
        assert_eq!(e.index, 3);
        assert_eq!(e.word, "3");
        assert!(e.candidates.is_empty());

        let config = example("task_runner");
        let e = line_err(&config, "list extra");
        assert_eq!(
            e.candidates,
            strings(&["--all", "-a", "--quiet", "-q", "--style"])
        );
    }

    // ------------------------------------------------------------------
    // Line reading: scalar options
    // ------------------------------------------------------------------

    #[test]
    fn line_value_option_forms() {
        let config = example("task_runner");

        let r = line(&config, "add x --priority");
        assert_eq!(describe(r.position), "option:add/priority");
        assert_eq!(next(&r), strings(&["value:priority"]));

        for input in [
            "add x --priority high",
            "add x --priority=high",
            "add x -p high",
            "add x -phigh",
        ] {
            let r = line(&config, input);
            assert_eq!(describe(r.position), "option:add/priority", "{}", input);
            assert!(
                !next(&r).contains(&"option:priority".to_string()),
                "{}: priority offered again",
                input
            );
            assert!(next(&r).contains(&"option:notify".to_string()));
        }
    }

    #[test]
    fn line_value_is_taken_as_is_even_with_a_dash() {
        let config = example("file_manager");
        let r = line(&config, "search -p -x");
        assert_eq!(describe(r.position), "option:search/pattern");
        assert_eq!(next(&r), strings(&["argument:directory"]));
    }

    #[test]
    fn line_boolean_option_takes_no_value() {
        let config = example("task_runner");
        let r = line(&config, "list --all");
        assert_eq!(describe(r.position), "option:list/all");
        // No value follows; only the global options are left to offer.
        assert_eq!(next(&r), strings(&["global:quiet", "global:style"]));
        assert_eq!(
            describe(line(&config, "list -a").position),
            "option:list/all"
        );
    }

    #[test]
    fn line_unknown_flag_lists_flags() {
        let config = example("task_runner");
        let e = line_err(&config, "add x --priorty high");
        assert_eq!(e.index, 2);
        assert_eq!(
            e.candidates,
            strings(&["--priority", "-p", "--notify", "--quiet", "-q", "--style"])
        );

        let e = line_err(&config, "add x -z");
        assert_eq!(e.word, "-z");
    }

    // ------------------------------------------------------------------
    // Line reading: repeatable options
    // ------------------------------------------------------------------

    #[test]
    fn line_repeatable_option_offers_discriminants() {
        let config = chrom();
        let r = line(&config, "config --model");
        assert_eq!(describe(r.position), "option:config/model");
        assert_eq!(
            next(&r),
            strings(&[
                "discriminant:single",
                "discriminant:multi",
                "discriminant:species"
            ])
        );
    }

    #[test]
    fn line_discriminant_offers_its_keys_then_elements() {
        let config = chrom();
        let r = line(&config, "config --model species");
        assert_eq!(describe(r.position), "discriminant:model/species");
        assert_eq!(
            next(&r),
            strings(&[
                "key:name",
                "key:lambda",
                "key:langmuir-k",
                "key:port-number",
                "option:model",
                "option:solver",
                "option:initial-condition",
                "option:injection"
            ])
        );
    }

    #[test]
    fn line_keys_already_given_are_not_offered() {
        let config = chrom();
        let r = line(&config, "config --model species name=Ascorbic lambda=1.0");
        assert_eq!(describe(r.position), "parameter:model/species/lambda");
        let n = next(&r);
        assert_eq!(
            &n[..2],
            &strings(&["key:langmuir-k", "key:port-number"])[..]
        );
        assert!(!n.contains(&"key:name".to_string()));
        assert!(!n.contains(&"key:lambda".to_string()));
    }

    #[test]
    fn line_key_given_again_is_accepted_like_the_parser() {
        let config = chrom();
        let r = line(&config, "config --model species name=A name=B");
        assert_eq!(describe(r.position), "parameter:model/species/name");
        assert!(!next(&r).contains(&"key:name".to_string()));
    }

    #[test]
    fn line_new_occurrence_starts_with_fresh_keys() {
        let config = chrom();
        let r = line(
            &config,
            "build --model species name=A lambda=1 --model species",
        );
        assert_eq!(describe(r.position), "discriminant:model/species");
        assert!(next(&r).contains(&"key:name".to_string()));

        let r = line(
            &config,
            "config --model single lambda=1 --solver RK4 step=2",
        );
        assert_eq!(describe(r.position), "parameter:solver/RK4/step");
        assert_eq!(
            &next(&r)[..2],
            &strings(&["key:total-time", "key:time-steps"])[..]
        );
    }

    #[test]
    fn line_bare_word_ends_the_occurrence() {
        let config = example("task_runner");
        let r = line(&config, "add --notify email to=a@b.org Ship");
        assert_eq!(describe(r.position), "argument:add/description");
        assert!(!next(&r).iter().any(|n| n.starts_with("key:")));
    }

    #[test]
    fn line_flag_ends_the_occurrence() {
        let config = example("task_runner");
        let r = line(&config, "add x --notify webhook url=u --priority");
        assert_eq!(describe(r.position), "option:add/priority");
        assert_eq!(next(&r), strings(&["value:priority"]));
    }

    #[test]
    fn line_unknown_discriminant_lists_choices() {
        let config = chrom();
        let e = line_err(&config, "config --solver RK5");
        assert_eq!(e.index, 2);
        assert_eq!(e.candidates, strings(&["RK4", "Euler"]));
    }

    #[test]
    fn line_unknown_key_lists_remaining_keys() {
        let config = chrom();
        let e = line_err(&config, "config --injection default type=Dirac colour=red");
        assert_eq!(e.index, 4);
        assert_eq!(e.word, "colour=red");
        assert_eq!(
            e.candidates,
            strings(&["center", "width", "peak-concentration", "time", "amount"])
        );
    }

    #[test]
    fn line_attached_value_on_repeatable_option_is_unresolved() {
        let config = chrom();
        let e = line_err(&config, "config --model=species");
        assert_eq!(e.index, 1);
        assert!(e.candidates.is_empty());

        let config = globals();
        let e = line_err(&config, "run src -ocsv");
        assert_eq!(e.index, 2);
        // The space-separated short form is fine.
        assert_eq!(
            describe(line(&config, "run src -o csv file=a.csv").position),
            "parameter:output/csv/file"
        );
    }

    // ------------------------------------------------------------------
    // Line reading: global options
    // ------------------------------------------------------------------

    #[test]
    fn line_global_option_before_the_command() {
        let config = globals();
        let r = line(&config, "--verbose");
        assert_eq!(describe(r.position), "global:-/verbose");
        assert!(!next(&r).contains(&"global:verbose".to_string()));
        assert!(next(&r).contains(&"command:run".to_string()));

        let r = line(&config, "--project-dir /tmp r");
        assert_eq!(describe(r.position), "command:run");
        assert!(!next(&r).contains(&"global:project-dir".to_string()));
    }

    #[test]
    fn line_global_option_within_a_command() {
        let config = globals();
        let r = line(&config, "run src --level");
        assert_eq!(describe(r.position), "global:run/level");
        assert_eq!(next(&r), strings(&["value:level"]));

        let r = line(&config, "run src --level strict -d /tmp");
        assert_eq!(describe(r.position), "global:run/project-dir");
        assert_eq!(
            next(&r),
            strings(&[
                "argument:count",
                "option:output",
                "option:detail",
                "global:verbose"
            ])
        );
    }

    #[test]
    fn line_command_option_found_before_global_option() {
        // `-v` is both `--detail` (command) and `--verbose` (global).
        let config = globals();
        assert_eq!(
            describe(line(&config, "run src -v").position),
            "option:run/detail"
        );
        assert_eq!(describe(line(&config, "-v").position), "global:-/verbose");
    }

    #[test]
    fn line_unknown_flag_before_the_command_lists_global_flags() {
        let config = globals();
        let e = line_err(&config, "--quiet run");
        assert_eq!(e.index, 0);
        assert_eq!(
            e.candidates,
            strings(&["--verbose", "-v", "--project-dir", "-d", "--level"])
        );
    }

    // ------------------------------------------------------------------
    // Item reading
    // ------------------------------------------------------------------

    #[test]
    fn item_every_level() {
        let config = chrom();
        assert_eq!(describe(item(&config, "")), "root");
        assert_eq!(describe(item(&config, "config")), "command:config");
        assert_eq!(
            describe(item(&config, "build --model")),
            "option:config/model"
        );
        assert_eq!(
            describe(item(&config, "config --model species")),
            "discriminant:model/species"
        );
        assert_eq!(
            describe(item(&config, "config --model species lambda")),
            "parameter:model/species/lambda"
        );
        assert_eq!(
            describe(item(&config, "save -d")),
            "option:save/project-dir"
        );
        assert_eq!(
            describe(item(&config, "save --project-dir")),
            "option:save/project-dir"
        );
    }

    #[test]
    fn item_argument_by_name_in_any_order() {
        let config = globals();
        assert_eq!(describe(item(&config, "run count")), "argument:run/count");
        assert_eq!(describe(item(&config, "r source")), "argument:run/source");
    }

    #[test]
    fn item_global_option_alone_or_within_a_command() {
        let config = globals();
        assert_eq!(
            describe(item(&config, "--project-dir")),
            "global:-/project-dir"
        );
        assert_eq!(describe(item(&config, "-d")), "global:-/project-dir");
        assert_eq!(describe(item(&config, "run --level")), "global:run/level");
    }

    #[test]
    fn item_unknown_word_at_each_level() {
        let config = chrom();

        let e = item_err(&config, "solve");
        assert_eq!(
            (e.index, e.candidates.clone()),
            (0, strings(&["config", "save"]))
        );

        let e = item_err(&config, "save --dir");
        assert_eq!(e.index, 1);
        assert_eq!(
            e.candidates,
            strings(&["--project-dir", "-d", "--target", "--file"])
        );

        let e = item_err(&config, "config --model ternary");
        assert_eq!(e.index, 2);
        assert_eq!(e.candidates, strings(&["single", "multi", "species"]));

        let e = item_err(&config, "config --model species kappa");
        assert_eq!(e.index, 3);
        assert_eq!(
            e.candidates,
            strings(&["name", "lambda", "langmuir-k", "port-number"])
        );
    }

    #[test]
    fn item_unknown_word_lists_arguments_too() {
        let config = globals();
        let e = item_err(&config, "run sorce");
        // Every argument by name, not only the first positional one.
        assert_eq!(
            e.candidates,
            strings(&[
                "source",
                "count",
                "--output",
                "-o",
                "--detail",
                "-v",
                "--verbose",
                "-v",
                "--project-dir",
                "-d",
                "--level"
            ])
        );
    }

    #[test]
    fn item_nothing_after_a_leaf() {
        let config = chrom();
        // After a key
        let e = item_err(&config, "config --model species lambda name");
        assert_eq!(e.index, 4);
        assert!(e.candidates.is_empty());
        // After a scalar option
        let e = item_err(&config, "save --target solver");
        assert_eq!(e.index, 2);
        assert!(e.candidates.is_empty());

        let config = globals();
        // After an argument
        let e = item_err(&config, "run source count");
        assert_eq!(e.index, 2);
        assert!(e.candidates.is_empty());
    }

    #[test]
    fn item_key_is_named_without_value() {
        let config = chrom();
        let e = item_err(&config, "config --model species lambda=1");
        assert_eq!(e.index, 3);
        // `--long=value` and `-svalue` do not name an option.
        assert_eq!(item_err(&config, "save --target=solver").index, 1);
        assert_eq!(item_err(&config, "save -dx").index, 1);
    }

    #[test]
    fn discriminant_and_parameter_keep_their_command() {
        let config = chrom();
        let owner = |p: Position<'_>| match p {
            Position::Discriminant { command, .. } | Position::Parameter { command, .. } => {
                command.map(|c| c.name.clone())
            }
            other => panic!("not an occurrence position: {:?}", other),
        };
        assert_eq!(
            owner(item(&config, "build --solver Euler")),
            Some("config".to_string())
        );
        assert_eq!(
            owner(line(&config, "config --solver Euler step=3").position),
            Some("config".to_string())
        );
    }

    // ------------------------------------------------------------------
    // Cursor
    // ------------------------------------------------------------------

    #[test]
    fn cursor_refuses_items_out_of_place() {
        let config = chrom();
        let mut cursor = Cursor::new(&config);
        assert!(!cursor.enter_next_argument());
        assert!(!cursor.enter_argument_named("x"));
        assert!(!cursor.enter_discriminant("species"));
        assert!(!cursor.enter_parameter("name"));
        assert!(cursor.next_discriminants().is_empty());
        assert!(cursor.next_keys().is_empty());

        assert!(cursor.enter_command("config"));
        assert!(!cursor.enter_command("save"));
        assert!(!cursor.enter_discriminant("species"));

        let found = cursor.find_option(Flag::Long("initial-condition")).unwrap();
        cursor.enter_option(found);
        // A scalar option has no discriminant, even one in its choices.
        assert!(!cursor.enter_discriminant("zero"));
        assert!(cursor.next_discriminants().is_empty());
    }

    // ------------------------------------------------------------------
    // Cross-check with the parser, on every example and on chrom-rs
    // ------------------------------------------------------------------

    use crate::context::ExecutionContext;
    use crate::error::{DynamicCliError, ParseError};
    use crate::executor::{CommandHandler, ParsedArgs};
    use crate::parser::{CliParser, ReplParser};
    use crate::registry::CommandRegistry;

    struct NoopHandler;
    impl CommandHandler for NoopHandler {
        fn execute(
            &self,
            _context: &mut dyn ExecutionContext,
            _args: &ParsedArgs,
        ) -> crate::error::Result<()> {
            Ok(())
        }
    }

    fn registry(config: &CommandsConfig) -> CommandRegistry {
        let mut registry = CommandRegistry::new();
        for command in &config.commands {
            registry
                .register_sync(command.clone(), Box::new(NoopHandler))
                .unwrap();
        }
        registry
    }

    /// A value the type parser accepts for `arg_type`
    fn sample(arg_type: ArgumentType) -> &'static str {
        match arg_type {
            ArgumentType::Integer => "1",
            ArgumentType::Float => "1.5",
            ArgumentType::Bool => "true",
            ArgumentType::String | ArgumentType::Path => "x",
        }
    }

    /// Words following a flag so that the occurrence or the value is
    /// complete: a value, or a discriminant with its required keys
    fn completion(option: &OptionDefinition, discriminant: Option<&str>) -> Vec<String> {
        if option.repeatable {
            let discriminant = discriminant.unwrap_or(&option.choices[0]);
            let mut words = vec![discriminant.to_string()];
            for p in &option.option_parameters[discriminant] {
                if p.required {
                    words.push(format!("{}={}", p.name, sample(p.arg_type)));
                }
            }
            words
        } else if matches!(option.option_type, ArgumentType::Bool) {
            vec![]
        } else {
            vec![option
                .choices
                .first()
                .cloned()
                .unwrap_or_else(|| sample(option.option_type).to_string())]
        }
    }

    /// True when the parser rejected the words as naming nothing
    fn rejects_structure(result: &crate::error::Result<impl std::fmt::Debug>) -> bool {
        matches!(
            result,
            Err(DynamicCliError::Parse(
                ParseError::UnknownCommand { .. }
                    | ParseError::UnknownOption { .. }
                    | ParseError::UnknownDiscriminant { .. }
                    | ParseError::UnknownOptionParameter { .. }
            ))
        )
    }

    fn cross_check(name: &str, config: &CommandsConfig) {
        let registry = registry(config);
        let repl = ReplParser::new(&registry);

        for command in &config.commands {
            // Names and aliases: same command for both.
            for word in std::iter::once(&command.name).chain(command.aliases.iter()) {
                let walked = line(config, word);
                assert_eq!(
                    describe(walked.position),
                    format!("command:{}", command.name),
                    "{}: {}",
                    name,
                    word
                );
                assert_eq!(
                    registry.resolve_name(word),
                    Some(command.name.as_str()),
                    "{}: {}",
                    name,
                    word
                );
                assert!(!rejects_structure(&repl.parse_line_typed(word)));
            }

            let parser = CliParser::new(command);
            for option in &command.options {
                let discriminants: Vec<Option<&str>> = if option.repeatable {
                    option.choices.iter().map(|c| Some(c.as_str())).collect()
                } else {
                    vec![None]
                };
                for flag in flags_of(option) {
                    for discriminant in &discriminants {
                        let mut args = vec![flag.clone()];
                        args.extend(completion(option, *discriminant));
                        let mut walked = vec![command.name.clone()];
                        walked.extend(args.iter().cloned());

                        assert!(
                            resolve_line(config, &walked).is_ok(),
                            "{}: walk rejects {:?}",
                            name,
                            walked
                        );
                        assert!(
                            !rejects_structure(&parser.parse_typed(&args)),
                            "{}: parser rejects {:?}",
                            name,
                            args
                        );

                        // Every key of the discriminant: accepted by both.
                        if let Some(d) = discriminant {
                            for p in &option.option_parameters[*d] {
                                let mut args = args.clone();
                                args.push(format!("{}={}", p.name, sample(p.arg_type)));
                                let mut walked = vec![command.name.clone()];
                                walked.extend(args.iter().cloned());
                                assert!(resolve_line(config, &walked).is_ok(), "{:?}", walked);
                                assert!(
                                    !rejects_structure(&parser.parse_typed(&args)),
                                    "{:?}",
                                    args
                                );
                            }

                            // An unknown key: rejected by both.
                            let mut args = args.clone();
                            args.push("zz-unknown=1".to_string());
                            let mut walked = vec![command.name.clone()];
                            walked.extend(args.iter().cloned());
                            assert!(resolve_line(config, &walked).is_err(), "{:?}", walked);
                            assert!(rejects_structure(&parser.parse_typed(&args)), "{:?}", args);
                        }
                    }

                    // An unknown discriminant: rejected by both.
                    if option.repeatable {
                        let args = vec![flag.clone(), "zz-unknown".to_string()];
                        let walked = [&[command.name.clone()][..], &args[..]].concat();
                        assert!(resolve_line(config, &walked).is_err(), "{:?}", walked);
                        assert!(rejects_structure(&parser.parse_typed(&args)), "{:?}", args);
                    }
                }
            }

            // An unknown flag: rejected by both.
            for flag in ["--zz-unknown", "-Z"] {
                let walked = vec![command.name.as_str(), flag];
                assert!(resolve_line(config, &walked).is_err(), "{:?}", walked);
                assert!(
                    rejects_structure(&parser.parse_typed(&[flag.to_string()])),
                    "{}: {} {}",
                    name,
                    command.name,
                    flag
                );
            }
        }

        // An unknown command: rejected by both.
        assert!(resolve_line(config, &["zz-unknown"]).is_err());
        assert!(rejects_structure(&repl.parse_line_typed("zz-unknown")));
    }

    #[test]
    fn cross_check_with_parser_on_examples() {
        for name in EXAMPLES {
            cross_check(name, &example(name));
        }
    }

    #[test]
    fn cross_check_with_parser_on_chrom_rs_excerpt() {
        cross_check("chrom-rs", &chrom());
    }
}
