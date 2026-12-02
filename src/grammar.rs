use crate::{Expression, GrammarError, Rule, Span};
use std::collections::HashSet;
use std::ops::{BitOr, BitOrAssign};

/// Represents a grammar consisting of W3C EBNF production rules.
#[derive(Debug, Clone, PartialEq)]
pub struct Grammar {
    rules: Vec<Rule>,
}

impl Grammar {
    /// Create a `Grammar` and apply the selected validation checks.
    ///
    /// The `checks` value selects which additional validations to apply.
    /// Basic empty-grammar and duplicate-rule checks always run.
    pub fn new(rules: Vec<Rule>, checks: Checks) -> Result<Self, GrammarError> {
        if rules.is_empty() {
            return Err(GrammarError::EmptyGrammar {
                span: Span::default(),
            });
        }
        let defined = Self::check_duplicates(&rules)?;
        if checks.contains(Checks::DEFINED_SYMBOLS) {
            Self::check_undefined_symbols(&rules, &defined)?;
        }
        if checks.contains(Checks::LEXER_PARSER_CONVENTIONS) {
            Self::check_no_parser_refs_in_lexer_rules(&rules)?;
            Self::check_no_subtraction_in_parser_rules(&rules)?;
        }
        if checks.contains(Checks::NON_NULLABLE_RULES) {
            Self::check_nullable_rules(&rules)?;
        }
        if checks.contains(Checks::PRODUCTIVE_RULES) {
            Self::check_unproductive_rules(&rules)?;
        }
        Ok(Self { rules })
    }

    /// The grammar's production rules, in the order they were defined.
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    fn check_duplicates(rules: &[Rule]) -> Result<HashSet<String>, GrammarError> {
        let mut defined = HashSet::new();
        for rule in rules {
            if !defined.insert(rule.name.clone()) {
                return Err(GrammarError::DuplicateRule {
                    name: rule.name.clone(),
                    span: rule.name_span,
                });
            }
        }
        Ok(defined)
    }

    fn check_undefined_symbols(
        rules: &[Rule],
        defined: &HashSet<String>,
    ) -> Result<(), GrammarError> {
        for rule in rules {
            for (symbol, span) in rule.expression.collect_symbols_with_spans() {
                if !defined.contains(symbol) {
                    return Err(GrammarError::UndefinedSymbol {
                        name: symbol.to_string(),
                        span,
                    });
                }
            }
        }
        Ok(())
    }

    fn check_no_parser_refs_in_lexer_rules(rules: &[Rule]) -> Result<(), GrammarError> {
        for rule in rules {
            if !rule.is_lexer_rule() {
                continue;
            }
            for (symbol, span) in rule.expression.collect_symbols_with_spans() {
                if !Rule::is_lexer_name(symbol) {
                    return Err(GrammarError::LexerRuleReferencesParserRule {
                        lexer_rule: rule.name.clone(),
                        parser_rule: symbol.to_string(),
                        span,
                    });
                }
            }
        }
        Ok(())
    }

    fn check_no_subtraction_in_parser_rules(rules: &[Rule]) -> Result<(), GrammarError> {
        for rule in rules {
            if rule.is_lexer_rule() {
                continue;
            }
            if let Some(span) = Self::find_first_subtraction_span(&rule.expression) {
                return Err(GrammarError::SubtractionInParserRule {
                    rule: rule.name.clone(),
                    span,
                });
            }
        }
        Ok(())
    }

    fn find_first_subtraction_span(expression: &Expression) -> Option<Span> {
        fn min_span(a: Option<Span>, b: Option<Span>) -> Option<Span> {
            match (a, b) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (Some(span), None) | (None, Some(span)) => Some(span),
                (None, None) => None,
            }
        }

        match expression {
            Expression::Sub {
                left,
                right,
                operator_span,
                ..
            } => {
                let child_span = min_span(
                    Self::find_first_subtraction_span(left),
                    Self::find_first_subtraction_span(right),
                );
                min_span(Some(*operator_span), child_span)
            }
            Expression::Alt { alternatives, .. } => alternatives
                .iter()
                .filter_map(Self::find_first_subtraction_span)
                .min(),
            Expression::Concat { expressions, .. } => expressions
                .iter()
                .filter_map(Self::find_first_subtraction_span)
                .min(),
            Expression::Opt { inner, .. }
            | Expression::Star { inner, .. }
            | Expression::Plus { inner, .. } => Self::find_first_subtraction_span(inner),
            Expression::Symbol { .. }
            | Expression::StringLiteral { .. }
            | Expression::CharClass { .. }
            | Expression::CharCode { .. } => None,
        }
    }

    fn check_nullable_rules(rules: &[Rule]) -> Result<(), GrammarError> {
        let nullable = Self::fixed_point(rules, |expr, known| expr.is_nullable(known));
        for rule in rules {
            if nullable.contains(rule.name.as_str()) {
                return Err(GrammarError::NullableRule {
                    rule: rule.name.clone(),
                    span: rule.name_span,
                });
            }
        }
        Ok(())
    }

    fn check_unproductive_rules(rules: &[Rule]) -> Result<(), GrammarError> {
        let productive = Self::fixed_point(rules, |expr, known| expr.is_productive(known));
        for rule in rules {
            if !productive.contains(rule.name.as_str()) {
                return Err(GrammarError::UnproductiveRule {
                    rule: rule.name.clone(),
                    span: rule.name_span,
                });
            }
        }
        Ok(())
    }

    /// Iteratively compute a property over grammar rules until a fixed point is reached.
    ///
    /// `predicate` determines whether a rule belongs in the known set.
    fn fixed_point(
        rules: &[Rule],
        predicate: fn(&Expression, &HashSet<String>) -> bool,
    ) -> HashSet<String> {
        let mut known = HashSet::new();
        loop {
            let mut changed = false;
            for rule in rules {
                if known.contains(rule.name.as_str()) {
                    continue;
                }
                if predicate(&rule.expression, &known) {
                    known.insert(rule.name.clone());
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        known
    }
}

/// Selects which validation checks are applied when constructing a [`Grammar`](crate::Grammar).
///
/// Combine checks with `|`. Basic checks always run, regardless of this value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Checks(u8);

impl Checks {
    /// Check that there is at least one rule and all rule names are unique.
    pub const BASIC: Self = Self(0);
    /// Check that every referenced symbol has a rule definition.
    pub const DEFINED_SYMBOLS: Self = Self(1 << 0);
    /// Enforce lexer/parser naming conventions, including both lexer references
    /// to parser rules and subtraction in parser rules.
    pub const LEXER_PARSER_CONVENTIONS: Self = Self(1 << 1);
    /// Reject rules that can derive the empty string.
    pub const NON_NULLABLE_RULES: Self = Self(1 << 2);
    /// Reject rules that cannot derive a string containing terminals.
    pub const PRODUCTIVE_RULES: Self = Self(1 << 3);
    /// Enable all validation checks.
    pub const ALL: Self = Self(
        Self::DEFINED_SYMBOLS.0
            | Self::LEXER_PARSER_CONVENTIONS.0
            | Self::NON_NULLABLE_RULES.0
            | Self::PRODUCTIVE_RULES.0,
    );

    pub(crate) const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl BitOr for Checks {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for Checks {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

#[cfg(test)]
mod tests {
    use super::Grammar;
    use crate::{Checks, GrammarError, Position};

    fn parse(input: &str) -> Result<crate::Grammar, GrammarError> {
        grammar_with_checks(input, Checks::ALL)
    }

    fn grammar_with_checks(input: &str, checks: Checks) -> Result<Grammar, GrammarError> {
        Grammar::new(crate::parser::parse(input)?, checks)
    }

    mod empty_grammar {
        use super::*;
        use crate::location::Span;

        #[test]
        fn grammar_new_with_no_rules() {
            assert_eq!(
                Grammar::new(vec![], Checks::BASIC).err(),
                Some(GrammarError::EmptyGrammar {
                    span: Span::default(),
                })
            );
        }
    }

    mod duplicates {
        use super::*;

        #[test]
        fn duplicate_rule_name() {
            let result = grammar_with_checks(
                r#"foo ::= "a"
                foo ::= "b"
            "#,
                Checks::BASIC,
            );

            match result {
                Err(GrammarError::DuplicateRule { name, .. }) => {
                    assert_eq!(name, "foo")
                }
                other => panic!("Expected duplicate rule error, got {:?}", other),
            }
        }
    }

    mod undefined_symbols {
        use super::*;

        #[test]
        fn undefined_symbol() {
            let result = parse(r#"foo ::= Bar"#);
            match result {
                Err(GrammarError::UndefinedSymbol { name, .. }) => {
                    assert_eq!(name, "Bar")
                }
                other => panic!("Expected undefined symbol error, got {:?}", other),
            }
        }

        #[test]
        fn undefined_symbol_in_alternation() {
            let result = parse(r#"foo ::= "a" | Undefined"#);
            match result {
                Err(GrammarError::UndefinedSymbol { name, .. }) => {
                    assert_eq!(name, "Undefined")
                }
                other => panic!("Expected undefined symbol error, got {:?}", other),
            }
        }

        #[test]
        fn undefined_symbol_in_concatenation() {
            let result = parse(r#"foo ::= "a" Missing "b""#);
            match result {
                Err(GrammarError::UndefinedSymbol { name, .. }) => {
                    assert_eq!(name, "Missing")
                }
                other => panic!("Expected undefined symbol error, got {:?}", other),
            }
        }

        #[test]
        fn undefined_symbol_in_repetition() {
            let result = parse(r#"foo ::= Gone+"#);
            match result {
                Err(GrammarError::UndefinedSymbol { name, .. }) => {
                    assert_eq!(name, "Gone")
                }
                other => panic!("Expected undefined symbol error, got {:?}", other),
            }
        }

        #[test]
        fn defined_symbol_is_ok() {
            let result = parse(
                r#"foo ::= Bar
                Bar ::= "a"
            "#,
            );
            assert!(result.is_ok(), "Expected Ok, got {:?}", result.err());
        }
    }

    mod lexer_parser_refs {
        use super::*;

        #[test]
        fn lexer_rule_references_parser_rule() {
            let result = parse(
                r#"Foo ::= bar
                bar ::= "a"
            "#,
            );
            match result {
                Err(GrammarError::LexerRuleReferencesParserRule {
                    lexer_rule,
                    parser_rule,
                    ..
                }) => {
                    assert_eq!(lexer_rule, "Foo");
                    assert_eq!(parser_rule, "bar");
                }
                other => panic!(
                    "Expected LexerRuleReferencesParserRule error, got {:?}",
                    other
                ),
            }
        }

        #[test]
        fn parser_rule_references_lexer_rule() {
            let result = parse(
                r#"foo ::= Bar
                Bar ::= "a"
            "#,
            );
            assert!(result.is_ok(), "Expected Ok, got {:?}", result.err());
        }

        #[test]
        fn lexer_rule_references_only_lexer_rules() {
            let result = parse(
                r#"Foo ::= Bar Baz
                Bar ::= "a"
                Baz ::= "b"
            "#,
            );
            assert!(result.is_ok(), "Expected Ok, got {:?}", result.err());
        }
    }

    mod subtraction {
        use super::*;

        #[test]
        fn subtraction_in_parser_rule() {
            let result = parse(r#"foo ::= [a-z] - [aeiou]"#);
            match result {
                Err(GrammarError::SubtractionInParserRule { rule, .. }) => {
                    assert_eq!(rule, "foo");
                }
                other => panic!("Expected SubtractionInParserRule error, got {:?}", other),
            }
        }

        #[test]
        fn subtraction_in_lexer_rule() {
            let result = parse(r#"Foo ::= [a-z] - [aeiou]"#);
            assert!(result.is_ok(), "Expected Ok, got {:?}", result.err());
        }

        #[test]
        fn subtraction_nested_in_parser_rule() {
            let result = parse(r#"foo ::= ([a-z] - [aeiou])+"#);
            match result {
                Err(GrammarError::SubtractionInParserRule { rule, .. }) => {
                    assert_eq!(rule, "foo");
                }
                other => panic!("Expected SubtractionInParserRule error, got {:?}", other),
            }
        }

        #[test]
        fn subtraction_in_alternation_of_parser_rule() {
            let result = parse(r#"foo ::= "a" | ([b-z] - [m-z])"#);
            match result {
                Err(GrammarError::SubtractionInParserRule { rule, .. }) => {
                    assert_eq!(rule, "foo");
                }
                other => panic!("Expected SubtractionInParserRule error, got {:?}", other),
            }
        }
    }

    mod nullable_rules {
        use super::*;

        #[test]
        fn nullable_rule_optional() {
            let result = parse(
                r#"Foo ::= Bar?
                Bar ::= "a"?
            "#,
            );
            match result {
                Err(GrammarError::NullableRule { rule, .. }) => {
                    assert_eq!(rule, "Foo");
                }
                other => panic!("Expected NullableRule error, got {:?}", other),
            }
        }

        #[test]
        fn nullable_rule_star() {
            let result = parse(r#"Foo ::= "a"*"#);
            match result {
                Err(GrammarError::NullableRule { rule, .. }) => {
                    assert_eq!(rule, "Foo");
                }
                other => panic!("Expected NullableRule error, got {:?}", other),
            }
        }

        #[test]
        fn nullable_rule_empty_string() {
            let result = parse(r#"Foo ::= """#);
            match result {
                Err(GrammarError::NullableRule { rule, .. }) => {
                    assert_eq!(rule, "Foo");
                }
                other => panic!("Expected NullableRule error, got {:?}", other),
            }
        }

        #[test]
        fn nullable_rule_concatenation() {
            let result = parse(
                r#"Foo ::= Bar Baz
                Bar ::= "a"?
                Baz ::= "b"?
            "#,
            );
            match result {
                Err(GrammarError::NullableRule { rule, .. }) => {
                    assert_eq!(rule, "Foo");
                }
                other => panic!("Expected NullableRule error, got {:?}", other),
            }
        }

        #[test]
        fn non_nullable_rule_plus() {
            let result = parse(r#"Foo ::= "a"+"#);
            assert!(result.is_ok(), "Expected Ok, got {:?}", result.err());
        }

        #[test]
        fn non_nullable_rule_literal() {
            let result = parse(r#"Foo ::= "a""#);
            assert!(result.is_ok(), "Expected Ok, got {:?}", result.err());
        }

        #[test]
        fn non_nullable_subtraction_removes_empty_string() {
            // [a-z]* matches "", but "" is subtracted away
            let result = parse(r#"Foo ::= [a-z]* - """#);
            assert!(result.is_ok(), "Expected Ok, got {:?}", result.err());
        }

        #[test]
        fn non_nullable_subtraction_of_optional() {
            // Both sides match "", so the difference doesn't
            let result = parse(r#"Foo ::= [a-z]* - "x"?"#);
            assert!(result.is_ok(), "Expected Ok, got {:?}", result.err());
        }

        #[test]
        fn nullable_subtraction() {
            // [a-z]* matches "" and [0-9] doesn't, so the difference does
            let result = parse(r#"Foo ::= [a-z]* - [0-9]"#);
            match result {
                Err(GrammarError::NullableRule { rule, .. }) => {
                    assert_eq!(rule, "Foo");
                }
                other => panic!("Expected NullableRule error, got {:?}", other),
            }
        }
    }

    mod configurable_checks {
        use super::*;

        #[test]
        fn checks_can_be_combined_and_individually_enabled() {
            let checks = Checks::DEFINED_SYMBOLS | Checks::NON_NULLABLE_RULES;
            assert!(matches!(
                grammar_with_checks("foo ::= \"a\"?", checks),
                Err(GrammarError::NullableRule { .. })
            ));
            assert!(matches!(
                grammar_with_checks("foo ::= Missing", Checks::DEFINED_SYMBOLS),
                Err(GrammarError::UndefinedSymbol { .. })
            ));
            assert!(matches!(
                grammar_with_checks("foo ::= \"a\"?", Checks::NON_NULLABLE_RULES),
                Err(GrammarError::NullableRule { .. })
            ));
            assert!(matches!(
                grammar_with_checks("foo ::= foo", Checks::PRODUCTIVE_RULES),
                Err(GrammarError::UnproductiveRule { .. })
            ));
        }

        #[test]
        fn lexer_parser_convention_checks_are_enabled_together() {
            let checks = Checks::LEXER_PARSER_CONVENTIONS;
            assert!(matches!(
                grammar_with_checks("Foo ::= bar\nbar ::= \"a\"", checks),
                Err(GrammarError::LexerRuleReferencesParserRule { .. })
            ));
            assert!(matches!(
                grammar_with_checks("foo ::= [a-z] - \"a\"", checks),
                Err(GrammarError::SubtractionInParserRule { .. })
            ));
        }

        #[test]
        fn basic_checks_are_always_applied() {
            assert!(matches!(
                grammar_with_checks("", Checks::NON_NULLABLE_RULES),
                Err(GrammarError::EmptyGrammar { .. })
            ));
            assert!(matches!(
                grammar_with_checks("foo ::= \"a\"\nfoo ::= \"b\"", Checks::DEFINED_SYMBOLS),
                Err(GrammarError::DuplicateRule { .. })
            ));
        }
    }

    mod unproductive_rules {
        use super::*;

        #[test]
        fn unproductive_rule_self_recursion() {
            let result = parse(r#"foo ::= foo"#);
            match result {
                Err(GrammarError::UnproductiveRule { rule, .. }) => {
                    assert_eq!(rule, "foo");
                }
                other => panic!("Expected UnproductiveRule error, got {:?}", other),
            }
        }

        #[test]
        fn unproductive_rule_mutual_recursion() {
            let result = parse(
                r#"foo ::= bar
                bar ::= foo
            "#,
            );
            match result {
                Err(GrammarError::UnproductiveRule { rule, .. }) => {
                    assert_eq!(rule, "foo");
                }
                other => panic!("Expected UnproductiveRule error, got {:?}", other),
            }
        }

        #[test]
        fn productive_rule_with_base_case() {
            let result = parse(r#"foo ::= "a" | foo "b""#);
            assert!(result.is_ok(), "Expected Ok, got {:?}", result.err());
        }

        #[test]
        fn productive_rule_simple() {
            let result = parse(r#"foo ::= "hello""#);
            assert!(result.is_ok(), "Expected Ok, got {:?}", result.err());
        }

        #[test]
        fn unproductive_rule_concatenation_with_recursion() {
            // Every expansion of `foo` contains another `foo`, so it never terminates,
            // even though the concatenation also contains a terminal.
            let result = parse(r#"foo ::= "a" foo"#);
            match result {
                Err(GrammarError::UnproductiveRule { rule, .. }) => {
                    assert_eq!(rule, "foo");
                }
                other => panic!("Expected UnproductiveRule error, got {:?}", other),
            }
        }

        #[test]
        fn productive_rule_concatenation() {
            let result = parse(
                r#"foo ::= "a" bar
                bar ::= "b"
            "#,
            );
            assert!(result.is_ok(), "Expected Ok, got {:?}", result.err());
        }

        #[test]
        fn unproductive_rule_plus_with_recursion() {
            // `foo+` needs at least one `foo`, which is itself unproductive.
            let result = parse(r#"foo ::= foo+"#);
            match result {
                Err(GrammarError::UnproductiveRule { rule, .. }) => {
                    assert_eq!(rule, "foo");
                }
                other => panic!("Expected UnproductiveRule error, got {:?}", other),
            }
        }

        #[test]
        fn unproductive_rule_subtraction_with_recursion() {
            // `A - B` only produces strings that `A` produces, so a productive
            // right-hand side doesn't make the rule productive.
            let result = parse(r#"Foo ::= Foo - "a""#);
            match result {
                Err(GrammarError::UnproductiveRule { rule, .. }) => {
                    assert_eq!(rule, "Foo");
                }
                other => panic!("Expected UnproductiveRule error, got {:?}", other),
            }
        }

        #[test]
        fn productive_rule_subtraction() {
            let result = parse(
                r#"Foo ::= Bar - "x"
                Bar ::= [a-z]
            "#,
            );
            assert!(result.is_ok(), "Expected Ok, got {:?}", result.err());
        }
    }

    mod error_positions {
        use super::*;
        use crate::Span;

        #[test]
        fn undefined_symbol_points_to_reference() {
            let input = "foo ::= Missing";
            let error = parse(input).unwrap_err();
            let offset = input.find("Missing").unwrap();
            assert_eq!(
                error.span(),
                Span::new(
                    Position::new(offset),
                    Position::new(offset + "Missing".len())
                )
            );
            assert_eq!(
                error.format_with_source(input),
                "Undefined symbol: Missing at 1:9"
            );
        }

        #[test]
        fn lexer_reference_points_to_reference() {
            let input = "Foo ::= bar\nbar ::= \"a\"";
            let error = parse(input).unwrap_err();
            let offset = input.find("bar").unwrap();
            assert_eq!(
                error.span(),
                Span::new(Position::new(offset), Position::new(offset + "bar".len()))
            );
        }

        #[test]
        fn duplicate_rule_points_to_second_definition() {
            let input = "foo ::= \"a\"\nfoo ::= \"b\"";
            let error = parse(input).unwrap_err();
            let offset = input.rfind("foo").unwrap();
            assert_eq!(
                error.span(),
                Span::new(Position::new(offset), Position::new(offset + "foo".len()))
            );
        }

        #[test]
        fn subtraction_error_points_to_lexically_first_operator() {
            let input = "foo ::= ([a-z] - [b]) - 'c'";
            let error = parse(input).unwrap_err();
            let offset = input.match_indices(" - ").next().unwrap().0 + 1;
            assert_eq!(
                error.span(),
                Span::new(Position::new(offset), Position::new(offset + 1))
            );
        }

        #[test]
        fn nullable_and_unproductive_errors_point_to_rule_names() {
            let nullable = "foo ::= \"a\"?";
            assert_eq!(
                parse(nullable).unwrap_err().span(),
                Span::new(Position::new(0), Position::new(3))
            );

            let unproductive = "foo ::= foo";
            assert_eq!(
                parse(unproductive).unwrap_err().span(),
                Span::new(Position::new(0), Position::new(3))
            );
        }

        #[test]
        fn parse_errors_point_to_unexpected_token() {
            let input = "foo ::= )";
            let error = parse(input).unwrap_err();
            assert_eq!(error.span(), Span::new(Position::new(8), Position::new(9)));
            assert_eq!(
                error.format_with_source(input),
                "Parse error at 1:9: Expected a name, string literal, character code, character class, or parenthesized expression, got ')'"
            );
        }

        #[test]
        fn lexer_errors_point_to_invalid_character() {
            let input = "foo ::= \"x\x0C\"";
            let error = parse(input).unwrap_err();
            assert_eq!(
                error.span(),
                Span::new(Position::new(10), Position::new(11))
            );
        }

        #[test]
        fn source_formatting_handles_unicode_and_crlf() {
            let input = "foo ::= \"💙\" Missing";
            let error = parse(input).unwrap_err();
            let span = error.span();
            assert_eq!(span.start.offset, input.find("Missing").unwrap());
            assert_eq!(span.end.offset - span.start.offset, "Missing".len());
            assert_eq!(span.start.line_column(input), (1, 13));

            let input = "foo ::= \"a\"\r\nbar ::= Missing";
            let error = parse(input).unwrap_err();
            let span = error.span();
            assert_eq!(span.start.line_column(input), (2, 9));
            assert_eq!(span.end.offset - span.start.offset, "Missing".len());
        }
    }

    mod readme_grammar {
        use super::*;

        #[test]
        fn readme_meta_grammar_parses() {
            let readme = std::fs::read_to_string("README.md").expect("README.md should exist");
            let grammar_text = extract_grammar_from_readme(&readme);
            let grammar = parse(&grammar_text);
            assert!(grammar.is_ok(), "README grammar should parse and validate");
        }

        fn extract_grammar_from_readme(readme: &str) -> String {
            use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

            let parser = Parser::new_ext(readme, Options::all());
            let mut in_grammar_block = false;
            let mut grammar = String::new();

            for event in parser {
                match event {
                    Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang))) => {
                        if lang.as_ref() == "ebnf" {
                            in_grammar_block = true;
                        }
                    }
                    Event::End(TagEnd::CodeBlock) => {
                        in_grammar_block = false;
                    }
                    Event::Text(text) if in_grammar_block => {
                        grammar.push_str(&text);
                    }
                    _ => {}
                }
            }

            grammar
        }
    }
}
