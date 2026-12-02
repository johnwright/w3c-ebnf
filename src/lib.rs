//! A parser for the W3C variant of Extended Backus-Naur Form (EBNF)
//! as defined in the [XML 1.0 specification, Section 6 Notation](https://www.w3.org/TR/xml/#sec-notation).
//!
//! This crate parses EBNF grammar definitions into an AST representation.
//!
//! # Example
//!
//! ```
//! use w3c_ebnf::{parse, Checks};
//!
//! let ebnf = r#"
//!     foo ::= "hello" | 'world'
//!     bar ::= foo+
//! "#;
//!
//! let grammar = parse(ebnf, Checks::ALL).expect("failed to parse grammar");
//! assert_eq!(grammar.rules().len(), 2);
//! ```

#![warn(missing_docs)]

pub use ast::*;
pub use grammar::{Checks, Grammar};
pub use location::{Position, Span};
pub use result::{GrammarError, ParseError};

mod ast;
mod grammar;
mod lexer;
mod location;
mod parser;
mod result;

/// Parse W3C EBNF source text and validate the resulting grammar.
///
/// The `checks` value selects additional validations. Empty-grammar and
/// duplicate-rule checks always run. Use [`parse_with_basic_checks`] when only
/// those basic checks are needed.
///
/// # Errors
///
/// Returns [`GrammarError::ParseError`] if the input isn't valid W3C EBNF syntax, or
/// another [`GrammarError`] variant if the grammar fails validation.
pub fn parse(input: &str, checks: Checks) -> Result<Grammar, GrammarError> {
    let rules = parser::parse(input)?;
    Grammar::new(rules, checks).map_err(|error| match error {
        GrammarError::EmptyGrammar { .. } => GrammarError::EmptyGrammar {
            span: Span::new(Position::default(), Position::new(input.len())),
        },
        error => error,
    })
}

/// Parse W3C EBNF source text using only basic validation checks.
///
/// This checks that the grammar is not empty and has no duplicate rule names.
///
/// # Errors
///
/// Returns [`GrammarError::ParseError`] if the input isn't valid W3C EBNF syntax,
/// [`GrammarError::EmptyGrammar`] if the grammar is empty, or
/// [`GrammarError::DuplicateRule`] if the grammar has duplicate rule names.
pub fn parse_with_basic_checks(input: &str) -> Result<Grammar, GrammarError> {
    parse(input, Checks::BASIC)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_with_basic_checks_skips_optional_checks() {
        assert!(parse_with_basic_checks("foo ::= Missing").is_ok());
        assert!(parse_with_basic_checks("Foo ::= bar\nbar ::= \"a\"").is_ok());
        assert!(parse_with_basic_checks("foo ::= [a-z] - \"a\"").is_ok());
    }

    #[test]
    fn empty_grammar_error_span_covers_source() {
        let input = "  /* no rules here */\n";
        let error = parse_with_basic_checks(input).unwrap_err();
        assert_eq!(
            error.span(),
            Span::new(Position::new(0), Position::new(input.len()))
        );
        assert_eq!(
            parse("", Checks::BASIC).unwrap_err().span(),
            Span::default()
        );
    }
}
