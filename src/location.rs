/// A location in source text, represented by a zero-based byte offset.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    /// The zero-based byte offset in the source text.
    pub offset: usize,
}

impl Position {
    /// Create a position from a zero-based byte offset.
    pub const fn new(offset: usize) -> Self {
        Self { offset }
    }

    /// Compute the one-based line and column for this position in `source`.
    /// Columns count Unicode scalar values, and CRLF is treated as one line break.
    pub fn line_column(self, source: &str) -> (usize, usize) {
        let mut line = 1;
        let mut column = 1;
        let mut previous_was_cr = false;

        for (byte_offset, character) in source.char_indices() {
            if byte_offset + character.len_utf8() > self.offset {
                break;
            }
            match character {
                '\r' => {
                    line += 1;
                    column = 1;
                    previous_was_cr = true;
                }
                '\n' => {
                    if !previous_was_cr {
                        line += 1;
                    }
                    column = 1;
                    previous_was_cr = false;
                }
                _ => {
                    column += 1;
                    previous_was_cr = false;
                }
            }
        }

        (line, column)
    }
}

/// A half-open range in source text, represented by byte offsets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Span {
    /// The inclusive start position of the range.
    pub start: Position,
    /// The exclusive end position of the range.
    pub end: Position,
}

impl Span {
    /// Create a span from its inclusive start and exclusive end positions.
    pub const fn new(start: Position, end: Position) -> Self {
        Self { start, end }
    }
}
