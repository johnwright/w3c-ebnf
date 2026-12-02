use crate::Grammar;
use crate::ast::*;
use crate::lexer::{Token, lexer};
use crate::location::{Position, Span};
use crate::result::{GrammarError, LexerError, ParseError, ParseResult};

/// Parse W3C EBNF source text into a validated [`Grammar`].
///
/// The input is a sequence of rules of the form `name ::= expression`, with
/// optional whitespace and `/* ... */` comments between tokens.
///
/// After parsing, the rules are checked with the same validation as
/// [`Grammar::new`].
///
/// # Errors
///
/// Returns [`GrammarError::Parse`] if the input isn't valid W3C EBNF syntax,
/// or another [`GrammarError`] variant if the rules fail validation (for example,
/// an undefined symbol or a rule that can match the empty string).
///
/// # Example
///
/// ```
/// let grammar = w3c_ebnf::parse(r#"greeting ::= "hello" | "hi""#).unwrap();
/// assert_eq!(grammar.rules()[0].name, "greeting");
/// ```
pub fn parse(input: &str) -> Result<Grammar, GrammarError> {
    let mut parser = Parser::new(input);
    let mut rules = Vec::new();

    while !parser.at_end()? {
        let rule = parser.parse_rule()?;
        rules.push(rule);
    }

    if rules.is_empty() {
        let eof = Position::new(input.len());
        return Err(GrammarError::EmptyGrammar {
            span: Span::new(Position::default(), eof),
        });
    }

    Grammar::new(rules)
}

#[derive(Debug, Clone, PartialEq)]
struct TokenWithSpan {
    token: Token,
    span: Span,
}

struct Parser<'a> {
    lex: logos::Lexer<'a, Token>,
    input: &'a str,
    peek_cache: Option<TokenWithSpan>,
    peek_cache_2: Option<TokenWithSpan>,
}

impl<'a> Parser<'a> {
    fn new(input: &'a str) -> Self {
        Parser {
            lex: lexer(input),
            input,
            peek_cache: None,
            peek_cache_2: None,
        }
    }

    /// Pull the next token from the lexer, converting any lexer error to a ParseError.
    fn next_token(&mut self) -> ParseResult<TokenWithSpan> {
        match self.lex.next() {
            Some(Ok(token)) => Ok(TokenWithSpan {
                token,
                span: Span::new(
                    Position::new(self.lex.span().start),
                    Position::new(self.lex.span().end),
                ),
            }),
            Some(Err(e)) => {
                let lexer_span = self.lex.span();
                let error_span = match &e {
                    LexerError::InvalidChar(character) => {
                        let offset = self.input[lexer_span.clone()]
                            .find(*character)
                            .map_or(lexer_span.start, |relative| lexer_span.start + relative);
                        Span::new(
                            Position::new(offset),
                            Position::new(offset + character.len_utf8()),
                        )
                    }
                    _ => Span::new(
                        Position::new(lexer_span.start),
                        Position::new(lexer_span.end),
                    ),
                };
                Err(ParseError::from_lexer_error(e, error_span))
            }
            None => Ok(TokenWithSpan {
                token: Token::Eof,
                span: Span::new(
                    Position::new(self.input.len()),
                    Position::new(self.input.len()),
                ),
            }),
        }
    }

    fn at_end(&mut self) -> ParseResult<bool> {
        // If we already have a cached peek, we're not at the end (unless it's EOF).
        if matches!(
            self.peek_cache.as_ref().map(|token| &token.token),
            Some(Token::Eof)
        ) {
            return Ok(true);
        }
        if self.peek_cache.is_some() {
            return Ok(false);
        }
        // Pull the next token to check.
        match self.next_token()? {
            TokenWithSpan {
                token: Token::Eof, ..
            } => Ok(true),
            token => {
                self.peek_cache = Some(token);
                Ok(false)
            }
        }
    }

    fn peek(&mut self) -> ParseResult<Option<&Token>> {
        if self.peek_cache.is_none() {
            self.peek_cache = Some(self.next_token()?);
        }
        Ok(self.peek_cache.as_ref().map(|token| &token.token))
    }

    fn peek_second(&mut self) -> ParseResult<Option<&Token>> {
        if self.peek_cache.is_none() {
            self.peek_cache = Some(self.next_token()?);
        }
        if self.peek_cache_2.is_none() {
            self.peek_cache_2 = Some(self.next_token()?);
        }
        Ok(self.peek_cache_2.as_ref().map(|token| &token.token))
    }

    fn advance(&mut self) -> ParseResult<TokenWithSpan> {
        // If we have a first-level cache, promote the second-level cache first
        if let Some(token) = self.peek_cache.take() {
            self.peek_cache = self.peek_cache_2.take();
            Ok(token)
        } else if let Some(token) = self.peek_cache_2.take() {
            Ok(token)
        } else {
            self.next_token()
        }
    }

    fn expect(&mut self, expected: &Token) -> ParseResult<Span> {
        let token = self.advance()?;
        if &token.token == expected {
            Ok(token.span)
        } else {
            Err(ParseError::new(
                format!("Expected {}, got {}", expected, token.token),
                token.span,
            ))
        }
    }

    fn parse_rule(&mut self) -> ParseResult<Rule> {
        let name_token = self.advance()?;
        let name_span = name_token.span;
        let name = match name_token.token {
            Token::Name(n) => n,
            other => {
                return Err(ParseError::new(
                    format!("Expected rule name, got {}", other),
                    name_span,
                ));
            }
        };

        self.expect(&Token::ColonColonEquals)?;
        let expression = self.parse_expression()?;

        Ok(Rule {
            name,
            expression,
            name_span,
        })
    }

    /// expression ::= subtraction ("|" subtraction)*
    fn parse_expression(&mut self) -> ParseResult<Expression> {
        let mut alts = vec![self.parse_subtraction()?];

        while matches!(self.peek()?, Some(Token::Pipe)) {
            self.advance()?;
            alts.push(self.parse_subtraction()?);
        }

        if alts.len() == 1 {
            Ok(alts.into_iter().next().unwrap())
        } else {
            let span = Span::new(
                alts.first().unwrap().span().start,
                alts.last().unwrap().span().end,
            );
            Ok(Expression::Alt {
                alternatives: alts,
                span,
            })
        }
    }

    /// subtraction ::= concatenation ("-" concatenation)?
    fn parse_subtraction(&mut self) -> ParseResult<Expression> {
        let left = self.parse_concatenation()?;

        if matches!(self.peek()?, Some(Token::Minus)) {
            let operator_span = self.advance()?.span;
            let right = self.parse_concatenation()?;
            let span = Span::new(left.span().start, right.span().end);
            Ok(Expression::Sub {
                left: Box::new(left),
                right: Box::new(right),
                span,
                operator_span,
            })
        } else {
            Ok(left)
        }
    }

    /// concatenation ::= term+
    fn parse_concatenation(&mut self) -> ParseResult<Expression> {
        let mut items = vec![self.parse_term()?];

        while !self.is_concat_boundary()? {
            items.push(self.parse_term()?);
        }

        if items.len() == 1 {
            Ok(items.into_iter().next().unwrap())
        } else {
            let span = Span::new(
                items.first().unwrap().span().start,
                items.last().unwrap().span().end,
            );
            Ok(Expression::Concat {
                expressions: items,
                span,
            })
        }
    }

    /// Check whether the current position is a boundary where concatenation should stop.
    fn is_concat_boundary(&mut self) -> ParseResult<bool> {
        match self.peek()? {
            Some(Token::Pipe)
            | Some(Token::RParen)
            | Some(Token::Star)
            | Some(Token::Plus)
            | Some(Token::Question)
            | Some(Token::Minus)
            | Some(Token::ColonColonEquals)
            | Some(Token::Eof) => Ok(true),
            // If the next token is a Name followed by ::= it's the start of a new rule
            Some(Token::Name(_)) => {
                Ok(matches!(self.peek_second()?, Some(Token::ColonColonEquals)))
            }
            _ => Ok(false),
        }
    }

    /// term ::= factor [*+?]?
    fn parse_term(&mut self) -> ParseResult<Expression> {
        let inner = self.parse_factor()?;
        match self.peek()? {
            Some(Token::Question) => {
                let operator_span = self.advance()?.span;
                let span = Span::new(inner.span().start, operator_span.end);
                Ok(Expression::Opt {
                    inner: Box::new(inner),
                    span,
                })
            }
            Some(Token::Star) => {
                let operator_span = self.advance()?.span;
                let span = Span::new(inner.span().start, operator_span.end);
                Ok(Expression::Star {
                    inner: Box::new(inner),
                    span,
                })
            }
            Some(Token::Plus) => {
                let operator_span = self.advance()?.span;
                let span = Span::new(inner.span().start, operator_span.end);
                Ok(Expression::Plus {
                    inner: Box::new(inner),
                    span,
                })
            }
            _ => Ok(inner),
        }
    }

    /// factor ::= String | CharCode | CharClass | Symbol | "(" expression ")"
    fn parse_factor(&mut self) -> ParseResult<Expression> {
        let spanned_token = self.advance()?;
        let token_span = spanned_token.span;
        let expression = match spanned_token.token {
            Token::Name(name) => Expression::Symbol {
                name,
                span: token_span,
            },
            Token::DoubleQuoted(value) | Token::SingleQuoted(value) => Expression::StringLiteral {
                value,
                span: token_span,
            },
            Token::CharCode(code) => Expression::CharCode {
                code,
                span: token_span,
            },
            Token::LParen => {
                let expression = self.parse_expression()?;
                let closing_span = self.expect(&Token::RParen)?;
                let span = Span::new(token_span.start, closing_span.end);
                return Ok(expression.with_span(span));
            }
            Token::CharClass(class) => Expression::CharClass {
                class,
                span: token_span,
            },
            other => {
                return Err(ParseError::new(
                    format!(
                        "Expected a name, string literal, character code, character class, or parenthesized expression, got {}",
                        other
                    ),
                    token_span,
                ));
            }
        };
        Ok(expression)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_rule() {
        let grammar = parse(r#"Foo ::= "bar""#).unwrap();
        assert_eq!(grammar.rules().len(), 1);
        assert_eq!(grammar.rules()[0].name, "Foo");
        assert!(matches!(
            &grammar.rules()[0].expression,
            Expression::StringLiteral { value, .. } if value == "bar"
        ));
        assert_eq!(grammar.rules()[0].name_span.start, Position::new(0));
        assert_eq!(grammar.rules()[0].name_span.end, Position::new(3));
        assert_eq!(
            grammar.rules()[0].expression.span(),
            Span::new(Position::new(8), Position::new(13))
        );
    }

    #[test]
    fn alternation() {
        let grammar = parse(r#"Foo ::= "a" | "b""#).unwrap();
        assert_eq!(grammar.rules()[0].name, "Foo");
        match &grammar.rules()[0].expression {
            Expression::Alt {
                alternatives, span, ..
            } => {
                assert_eq!(alternatives.len(), 2);
                assert_eq!(*span, Span::new(Position::new(8), Position::new(17)));
            }
            other => panic!("Expected alternation, got {:?}", other),
        }
    }

    #[test]
    fn repetition() {
        let grammar = parse(r#"Foo ::= "a"+ "#).unwrap();
        assert_eq!(grammar.rules()[0].name, "Foo");
        match &grammar.rules()[0].expression {
            Expression::Plus { inner, span } => {
                assert!(
                    matches!(inner.as_ref(), Expression::StringLiteral { value, .. } if value == "a")
                );
                assert_eq!(*span, Span::new(Position::new(8), Position::new(12)));
            }
            other => panic!("Expected repetition, got {:?}", other),
        }
    }

    #[test]
    fn char_class() {
        let grammar = parse(r#"Foo ::= [a-zA-Z]"#).unwrap();
        assert_eq!(grammar.rules()[0].name, "Foo");
        match &grammar.rules()[0].expression {
            Expression::CharClass { class, .. } => {
                assert!(!class.negated);
                assert_eq!(class.items.len(), 2);
            }
            other => panic!("Expected CharClass, got {:?}", other),
        }
    }

    #[test]
    fn grouping() {
        let input = r#"Foo ::= ("a" | "b")+"#;
        let grammar = parse(input).unwrap();
        match &grammar.rules()[0].expression {
            Expression::Plus { inner, span } => {
                assert_eq!(
                    *span,
                    Span::new(Position::new(8), Position::new(input.len()),)
                );
                match inner.as_ref() {
                    Expression::Alt { alternatives, span } => {
                        assert_eq!(alternatives.len(), 2);
                        assert_eq!(
                            *span,
                            Span::new(
                                Position::new(8),
                                Position::new(input.rfind(')').unwrap() + 1),
                            )
                        );
                    }
                    other => panic!("Expected alternation inside group, got {:?}", other),
                }
            }
            other => panic!("Expected repetition, got {:?}", other),
        }
    }

    #[test]
    fn name_reference() {
        let input = r#"foo ::= Bar Baz
            Bar ::= "a"
            Baz ::= "b"
        "#;
        let grammar = parse(input).unwrap();
        assert_eq!(grammar.rules()[0].name, "foo");
        match &grammar.rules()[0].expression {
            Expression::Concat { expressions, .. } => {
                assert_eq!(expressions.len(), 2);
                assert!(
                    matches!(&expressions[0], Expression::Symbol { name, .. } if name == "Bar")
                );
                assert!(
                    matches!(&expressions[1], Expression::Symbol { name, .. } if name == "Baz")
                );
                assert_eq!(
                    expressions[0].span(),
                    Span::new(
                        Position::new(input.find("Bar").unwrap()),
                        Position::new(input.find("Bar").unwrap() + "Bar".len()),
                    )
                );
                assert_eq!(
                    grammar.rules()[0].expression.span(),
                    Span::new(
                        Position::new(input.find("Bar").unwrap()),
                        Position::new(input.find("Baz").unwrap() + "Baz".len()),
                    )
                );
            }
            other => panic!("Expected concat, got {:?}", other),
        }
    }

    #[test]
    fn atomic_expression_spans_cover_source_tokens() {
        let input = r#"foo ::= Name "x" 'y' #x20 [a-z]
            Name ::= "n"
        "#;
        let grammar = parse(input).unwrap();
        let Expression::Concat { expressions, .. } = &grammar.rules()[0].expression else {
            panic!("Expected concatenation");
        };
        let expected_span = |token: &str| {
            let start = input.find(token).unwrap();
            Span::new(Position::new(start), Position::new(start + token.len()))
        };

        assert_eq!(expressions.len(), 5);
        for (expression, token) in expressions
            .iter()
            .zip(["Name", "\"x\"", "'y'", "#x20", "[a-z]"])
        {
            assert_eq!(expression.span(), expected_span(token));
        }
    }

    #[test]
    fn char_code() {
        let grammar = parse(r#"Foo ::= #x20"#).unwrap();
        assert_eq!(grammar.rules()[0].name, "Foo");
        assert!(matches!(
            &grammar.rules()[0].expression,
            Expression::CharCode { code: ' ', .. }
        ));
    }

    #[test]
    fn multiple_rules() {
        let grammar = parse(
            r#"
            Foo ::= "hello" | 'world'
            bar ::= Foo+
        "#,
        )
        .unwrap();
        assert_eq!(grammar.rules().len(), 2);
        assert_eq!(grammar.rules()[0].name, "Foo");
        assert_eq!(grammar.rules()[1].name, "bar");
    }

    #[test]
    fn comment_in_input() {
        let grammar = parse(r#"/* comment */ foo ::= "bar""#).unwrap();
        assert_eq!(grammar.rules().len(), 1);
        assert_eq!(grammar.rules()[0].name, "foo");
    }

    #[test]
    fn syntax_errors_format_tokens_for_readability() {
        let cases = [
            (r#"Foo ::= ("a""#, "Expected ')', got end of input"),
            (
                "Foo ::= )",
                "Expected a name, string literal, character code, character class, or parenthesized expression, got ')'",
            ),
            (r#") ::= "a""#, "Expected rule name, got ')'"),
        ];

        for (source, expected) in cases {
            match parse(source) {
                Err(GrammarError::Parse(error)) => assert_eq!(error.message(), expected),
                other => panic!("Expected parse error, got {:?}", other),
            }
        }
    }

    #[test]
    fn subtraction() {
        // Subtraction in a lexer rule (upper-case name) is allowed
        let grammar = parse(r#"Foo ::= [a-z] - [aeiou]"#).unwrap();
        assert_eq!(grammar.rules()[0].name, "Foo");
        match &grammar.rules()[0].expression {
            Expression::Sub {
                left,
                right,
                span,
                operator_span,
            } => {
                match left.as_ref() {
                    Expression::CharClass { class, .. } => assert!(!class.negated),
                    other => panic!("Expected CharClass on left, got {:?}", other),
                }
                match right.as_ref() {
                    Expression::CharClass { class, .. } => assert!(!class.negated),
                    other => panic!("Expected CharClass on right, got {:?}", other),
                }
                assert_eq!(*span, Span::new(Position::new(8), Position::new(23)));
                assert_eq!(
                    *operator_span,
                    Span::new(Position::new(14), Position::new(15))
                );
            }
            other => panic!("Expected subtraction, got {:?}", other),
        }
    }

    #[test]
    fn nested_subtractions_keep_their_operator_positions() {
        let input = "Foo ::= ([a-z] - [b]) - 'c'";
        let grammar = parse(input).unwrap();
        let outer_position = input.rmatch_indices(" - ").next().unwrap().0 + 1;
        let inner_position = input.match_indices(" - ").next().unwrap().0 + 1;

        match &grammar.rules()[0].expression {
            Expression::Sub {
                left,
                operator_span,
                span,
                ..
            } => {
                assert_eq!(
                    *operator_span,
                    Span::new(
                        Position::new(outer_position),
                        Position::new(outer_position + 1)
                    )
                );
                assert_eq!(
                    *span,
                    Span::new(Position::new(8), Position::new(input.len()),)
                );
                assert_eq!(
                    left.operator_position(),
                    Some(Position::new(inner_position))
                );
            }
            other => panic!("Expected outer subtraction, got {:?}", other),
        }
    }

    #[test]
    fn invalid_char_code_surrogate() {
        // #xD800 is a Unicode surrogate, not a valid scalar value
        let result = parse(r#"Foo ::= #xD800"#);
        match result {
            Err(GrammarError::Parse(e)) => {
                assert_eq!(e.message(), "Invalid character code: #xD800")
            }
            other => panic!("Expected parse error, got {:?}", other),
        }
    }

    #[test]
    fn invalid_char_code_overflow() {
        // #x1FFFFFFFF exceeds u32::MAX
        let result = parse(r#"Foo ::= #x1FFFFFFFF"#);
        match result {
            Err(GrammarError::Parse(e)) => {
                assert_eq!(e.message(), "Invalid character code: #x1FFFFFFFF")
            }
            other => panic!("Expected parse error, got {:?}", other),
        }
    }

    #[test]
    fn invalid_char_code_above_max() {
        // #x110000 exceeds the maximum Unicode code point U+10FFFF
        let result = parse(r#"Foo ::= #x110000"#);
        match result {
            Err(GrammarError::Parse(e)) => {
                assert_eq!(e.message(), "Invalid character code: #x110000")
            }
            other => panic!("Expected parse error, got {:?}", other),
        }
    }

    #[test]
    fn invalid_char_range_plain() {
        // [z-a] — plain range where end < start
        let result = parse(r#"Foo ::= [z-a]"#);
        match result {
            Err(GrammarError::Parse(e)) => {
                assert_eq!(e.message(), "Invalid character range: [z-a]")
            }
            other => panic!("Expected parse error, got {:?}", other),
        }
    }

    #[test]
    fn invalid_char_range_hex() {
        // [#x7A-#x61] — hex range where end < start ('z'-'a')
        let result = parse(r#"Foo ::= [#x7A-#x61]"#);
        match result {
            Err(GrammarError::Parse(e)) => {
                assert_eq!(e.message(), "Invalid character range: [#x7A-#x61]")
            }
            other => panic!("Expected parse error, got {:?}", other),
        }
    }

    #[test]
    fn invalid_char_message() {
        // A form feed inside a string literal
        let result = parse("Foo ::= \"a\x0Cb\"");
        match result {
            Err(GrammarError::Parse(e)) => assert_eq!(
                e.message(),
                "Invalid character U+000C (use a hex code like #xC instead)"
            ),
            other => panic!("Expected parse error, got {:?}", other),
        }
    }
}
