use std::fmt;

use crate::location::Span;

/// Errors produced by the lexer callbacks.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) enum LexerError {
    /// Character class mixes hex codes and plain characters. In a hex class,
    /// a literal `-` or `^` counts as a plain character.
    MixedClassItems,
    /// Invalid Unicode scalar value.
    InvalidCharCode(String),
    /// Character range has end < start (e.g. `[z-a]`).
    InvalidCharRange(String),
    /// Character class has no items (e.g. `[]` or `[^]`).
    EmptyCharClass(String),
    /// A string, comment or character class contains a character outside the
    /// README grammar's `Char` rule (e.g. a form feed or other control character).
    InvalidChar(char),
    /// Unrecognized character (default for unmatched input).
    #[default]
    Unknown,
}

/// A parse error with a human-readable message.
#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    message: String,
    span: Span,
}

impl ParseError {
    pub(crate) fn new(message: impl Into<String>, span: Span) -> Self {
        ParseError {
            message: message.into(),
            span,
        }
    }

    pub(crate) fn from_lexer_error(e: LexerError, span: Span) -> Self {
        match e {
            LexerError::MixedClassItems => ParseError::new(
                "Character class cannot mix hex codes and plain characters",
                span,
            ),
            LexerError::InvalidCharCode(code) => {
                ParseError::new(format!("Invalid character code: {}", code), span)
            }
            LexerError::InvalidCharRange(range) => {
                ParseError::new(format!("Invalid character range: {}", range), span)
            }
            LexerError::EmptyCharClass(class) => {
                ParseError::new(format!("Empty character class: {}", class), span)
            }
            LexerError::InvalidChar(c) => ParseError::new(
                format!(
                    "Invalid character U+{:04X} (use a hex code like #x{:X} instead)",
                    c as u32, c as u32
                ),
                span,
            ),
            LexerError::Unknown => ParseError::new("Unexpected character in input", span),
        }
    }

    /// A human-readable description of the error.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// The source span associated with the parse error.
    pub fn span(&self) -> Span {
        self.span
    }

    /// Format this error with a line and column computed from `source`.
    pub fn format_with_source(&self, source: &str) -> String {
        let (line, column) = self.span.start.line_column(source);
        format!("Parse error at {}:{}: {}", line, column, self.message)
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Parse error at byte offset {}: {}",
            self.span.start.offset, self.message
        )
    }
}

impl std::error::Error for ParseError {}

/// Result type for parsing operations.
pub(crate) type ParseResult<T> = Result<T, ParseError>;

/// Errors produced when validating a `Grammar`.
#[derive(Debug, Clone, PartialEq)]
pub enum GrammarError {
    /// A parse error occurred during tokenisation or parsing.
    ParseError(ParseError),

    /// The grammar contains no rules.
    EmptyGrammar {
        /// The entire input span, or the default span when no source exists.
        span: Span,
    },

    /// A rule name appears more than once.
    DuplicateRule {
        /// The duplicated rule name.
        name: String,
        /// The span of the duplicate definition.
        span: Span,
    },

    /// A symbol is referenced but never defined as a rule.
    UndefinedSymbol {
        /// The referenced symbol name.
        name: String,
        /// The span of the reference.
        span: Span,
    },

    /// A lexer rule references a parser rule.
    LexerRuleReferencesParserRule {
        /// The name of the lexer rule containing the reference.
        lexer_rule: String,
        /// The name of the parser rule it references.
        parser_rule: String,
        /// The span of the reference.
        span: Span,
    },

    /// A parser rule uses the subtraction operator, which is only allowed in lexer rules.
    SubtractionInParserRule {
        /// The name of the parser rule.
        rule: String,
        /// The span of the subtraction operator.
        span: Span,
    },

    /// A rule can derive the empty string (epsilon).
    NullableRule {
        /// The name of the nullable rule.
        rule: String,
        /// The span of the rule name.
        span: Span,
    },

    /// A rule can never derive a string of terminals (infinite recursion without progress).
    UnproductiveRule {
        /// The name of the unproductive rule.
        rule: String,
        /// The span of the rule name.
        span: Span,
    },
}

impl From<ParseError> for GrammarError {
    fn from(e: ParseError) -> Self {
        GrammarError::ParseError(e)
    }
}

impl GrammarError {
    /// The source span associated with this error.
    pub fn span(&self) -> Span {
        match self {
            GrammarError::ParseError(error) => error.span(),
            GrammarError::EmptyGrammar { span }
            | GrammarError::DuplicateRule { span, .. }
            | GrammarError::UndefinedSymbol { span, .. }
            | GrammarError::LexerRuleReferencesParserRule { span, .. }
            | GrammarError::SubtractionInParserRule { span, .. }
            | GrammarError::NullableRule { span, .. }
            | GrammarError::UnproductiveRule { span, .. } => *span,
        }
    }

    /// Format this error with a line and column computed from `source`.
    pub fn format_with_source(&self, source: &str) -> String {
        if let GrammarError::ParseError(error) = self {
            return error.format_with_source(source);
        }

        let message = self.description();
        let (line, column) = self.span().start.line_column(source);
        format!("{} at {}:{}", message, line, column)
    }

    fn description(&self) -> String {
        match self {
            GrammarError::ParseError(error) => format!("Parse error: {}", error.message()),
            GrammarError::EmptyGrammar { .. } => "Grammar contains no rules".to_string(),
            GrammarError::DuplicateRule { name, .. } => {
                format!("Duplicate rule definition: {}", name)
            }
            GrammarError::UndefinedSymbol { name, .. } => {
                format!("Undefined symbol: {}", name)
            }
            GrammarError::LexerRuleReferencesParserRule {
                lexer_rule,
                parser_rule,
                ..
            } => format!(
                "Lexer rule '{}' references parser rule '{}'",
                lexer_rule, parser_rule
            ),
            GrammarError::SubtractionInParserRule { rule, .. } => format!(
                "Parser rule '{}' uses subtraction, which is only allowed in lexer rules",
                rule
            ),
            GrammarError::NullableRule { rule, .. } => {
                format!("Rule '{}' can derive the empty string", rule)
            }
            GrammarError::UnproductiveRule { rule, .. } => {
                format!("Rule '{}' can never derive a string of terminals", rule)
            }
        }
    }
}

impl fmt::Display for GrammarError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let GrammarError::ParseError(error) = self {
            return write!(f, "{}", error);
        }

        write!(f, "{}", self.description())?;
        write!(f, " at byte offset {}", self.span().start.offset)
    }
}

impl std::error::Error for GrammarError {}
