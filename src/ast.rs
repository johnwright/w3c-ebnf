use std::collections::HashSet;

use crate::location::{Position, Span};

/// A single grammar production rule.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    /// The name of the symbol being defined.
    pub name: String,
    /// The right-hand side expression.
    pub expression: Expression,
    /// The byte range of the rule name.
    pub name_span: Span,
}

impl Rule {
    /// Returns `true` if the rule name starts with an upper-case letter,
    /// indicating a lexer rule.
    pub fn is_lexer_rule(&self) -> bool {
        Self::is_lexer_name(&self.name)
    }

    /// Returns `true` if a rule name starts with an upper-case letter,
    /// indicating a lexer rule.
    pub fn is_lexer_name(name: &str) -> bool {
        name.chars()
            .next()
            .map(|c| c.is_ascii_uppercase())
            .unwrap_or(false)
    }
}

/// An EBNF expression node.
///
/// For expressions constructed without source text, pass [`Span::default()`].
#[derive(Debug, Clone, PartialEq)]
pub enum Expression {
    /// A reference to another symbol (e.g. `Name`, `foo`).
    Symbol {
        /// The referenced symbol name.
        name: String,
        /// The byte range of the symbol name.
        span: Span,
    },

    /// A literal string in double or single quotes.
    StringLiteral {
        /// The literal value.
        value: String,
        /// The byte range including the quotation marks.
        span: Span,
    },

    /// A character class, e.g. `[a-zA-Z]` or `[^0-9]`.
    CharClass {
        /// The parsed character class.
        class: CharClass,
        /// The byte range including the square brackets.
        span: Span,
    },

    /// A Unicode code point, e.g. `#x20`.
    CharCode {
        /// The decoded character.
        code: char,
        /// The byte range of the code point token.
        span: Span,
    },

    /// Alternation: `A | B | C`
    Alt {
        /// The alternatives.
        alternatives: Vec<Expression>,
        /// The byte range from the first to the last alternative.
        span: Span,
    },

    /// Concatenation: `A B C` (implicit, via adjacency)
    Concat {
        /// The concatenated expressions.
        expressions: Vec<Expression>,
        /// The byte range from the first to the last expression.
        span: Span,
    },

    /// Subtraction: `A - B`
    Sub {
        /// The expression to match (`A`).
        left: Box<Expression>,
        /// The expression whose matches are excluded (`B`).
        right: Box<Expression>,
        /// The byte range from the left to the right expression.
        span: Span,
        /// The span of the subtraction operator.
        operator_span: Span,
    },

    /// Optional: `A?`
    Opt {
        /// The optional expression.
        inner: Box<Expression>,
        /// The byte range including the `?` operator.
        span: Span,
    },

    /// Kleene star (zero or more): `A*`
    Star {
        /// The repeated expression.
        inner: Box<Expression>,
        /// The byte range including the `*` operator.
        span: Span,
    },

    /// Kleene plus (one or more): `A+`
    Plus {
        /// The repeated expression.
        inner: Box<Expression>,
        /// The byte range including the `+` operator.
        span: Span,
    },
}

impl Expression {
    /// The source span associated with this expression.
    pub fn span(&self) -> Span {
        match self {
            Self::Symbol { span, .. }
            | Self::StringLiteral { span, .. }
            | Self::CharClass { span, .. }
            | Self::CharCode { span, .. }
            | Self::Alt { span, .. }
            | Self::Concat { span, .. }
            | Self::Sub { span, .. }
            | Self::Opt { span, .. }
            | Self::Star { span, .. }
            | Self::Plus { span, .. } => *span,
        }
    }

    /// Returns a copy of this expression with its source [`Span`] replaced by `span`.
    pub(crate) fn with_span(mut self, span: Span) -> Self {
        match &mut self {
            Self::Symbol { span: current, .. }
            | Self::StringLiteral { span: current, .. }
            | Self::CharClass { span: current, .. }
            | Self::CharCode { span: current, .. }
            | Self::Alt { span: current, .. }
            | Self::Concat { span: current, .. }
            | Self::Sub { span: current, .. }
            | Self::Opt { span: current, .. }
            | Self::Star { span: current, .. }
            | Self::Plus { span: current, .. } => *current = span,
        }
        self
    }

    /// The source position of a subtraction operator, when this is a subtraction.
    pub fn operator_position(&self) -> Option<Position> {
        match self {
            Self::Sub { operator_span, .. } => Some(operator_span.start),
            _ => None,
        }
    }

    pub(crate) fn collect_symbols_with_spans(&self) -> Vec<(&str, Span)> {
        let mut symbols = Vec::new();
        self.collect_symbols_into(&mut symbols);
        symbols
    }

    fn collect_symbols_into<'a>(&'a self, out: &mut Vec<(&'a str, Span)>) {
        match self {
            Self::Symbol { name, span } => {
                out.push((name, *span));
            }
            Self::Alt { alternatives, .. } => {
                for item in alternatives {
                    item.collect_symbols_into(out);
                }
            }
            Self::Concat { expressions, .. } => {
                for item in expressions {
                    item.collect_symbols_into(out);
                }
            }
            Self::Sub { left, right, .. } => {
                left.collect_symbols_into(out);
                right.collect_symbols_into(out);
            }
            Self::Opt { inner, .. } | Self::Star { inner, .. } | Self::Plus { inner, .. } => {
                inner.collect_symbols_into(out)
            }
            Self::StringLiteral { .. } | Self::CharClass { .. } | Self::CharCode { .. } => {}
        }
    }

    pub(crate) fn is_nullable(&self, nullable_rules: &HashSet<String>) -> bool {
        match self {
            Self::Symbol { name, .. } => nullable_rules.contains(name.as_str()),
            Self::StringLiteral { value, .. } => value.is_empty(),
            Self::CharClass { .. } | Self::CharCode { .. } => false,
            Self::Opt { .. } | Self::Star { .. } => true,
            Self::Plus { inner, .. } => inner.is_nullable(nullable_rules),
            Self::Alt { alternatives, .. } => alternatives
                .iter()
                .any(|item| item.is_nullable(nullable_rules)),
            Self::Concat { expressions, .. } => expressions
                .iter()
                .all(|item| item.is_nullable(nullable_rules)),
            Self::Sub { left, right, .. } => {
                // Rules referenced from `right` are treated as non-nullable (empty set) rather than
                // looked up in `nullable_rules`, which grows during the fixed-point loop and would
                // make the result depend on rule order. If such a rule is nullable, it fails this
                // check itself, so the result is exact for any grammar that passes validation.
                left.is_nullable(nullable_rules) && !right.is_nullable(&HashSet::new())
            }
        }
    }

    pub(crate) fn is_productive(&self, productive_rules: &HashSet<String>) -> bool {
        match self {
            Self::Symbol { name, .. } => productive_rules.contains(name.as_str()),
            Self::StringLiteral { .. } | Self::CharClass { .. } | Self::CharCode { .. } => true,
            Self::Opt { .. } | Self::Star { .. } => true,
            Self::Plus { inner, .. } => inner.is_productive(productive_rules),
            Self::Alt { alternatives, .. } => alternatives
                .iter()
                .any(|item| item.is_productive(productive_rules)),
            Self::Concat { expressions, .. } => expressions
                .iter()
                .all(|item| item.is_productive(productive_rules)),
            Self::Sub { left, .. } => left.is_productive(productive_rules),
        }
    }
}

/// Parsed character class data (negation flag and items).
#[derive(Debug, Clone, PartialEq)]
pub struct CharClass {
    /// `true` if the class starts with `^`, so it matches any character *not* listed.
    pub negated: bool,
    /// The characters and ranges listed in the class, in order. Never empty.
    pub items: Vec<ClassItem>,
}

/// An item inside a character class.
#[derive(Debug, Clone, PartialEq)]
pub enum ClassItem {
    /// A single character.
    Char(char),
    /// A range of characters, e.g. `a-z`.
    Range {
        /// The first character in the range (inclusive).
        start: char,
        /// The last character in the range (inclusive). Never less than `start`.
        end: char,
    },
}
