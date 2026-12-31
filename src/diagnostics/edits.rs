//! Turning suggestions into text edits, and applying them to a source text.

use super::position::Position;
use super::rendering::source::byte_offset;
use super::types::InlineSuggestion;

/// A replacement of the bytes `start..end` of a source text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
}

impl TextEdit {
    /// The edit `suggestion` asks for, or `None` when its span isn't in `source`.
    pub fn from_suggestion(source: &str, suggestion: &InlineSuggestion) -> Option<Self> {
        let start = position_offset(source, suggestion.span.start)?;
        let end = position_offset(source, suggestion.span.end)?;
        (start <= end).then(|| Self { start, end, replacement: suggestion.replacement.clone() })
    }

    /// Whether both edits can't be made. Two insertions at one place can't
    /// either, because nothing says which comes first.
    fn conflicts_with(&self, other: &Self) -> bool {
        self.start == other.start || (self.start < other.end && other.start < self.end)
    }
}

/// The byte offset of `position`: a line that counts from 1, and a column that
/// counts characters from 0.
pub fn position_offset(source: &str, position: Position) -> Option<usize> {
    let line = source.split_inclusive('\n').nth(position.line.checked_sub(1)?)?;
    // Both are parts of `source`, so their distance is an offset into it.
    let line_start = line.as_ptr() as usize - source.as_ptr() as usize;
    let text = line.strip_suffix('\n').unwrap_or(line);
    let text = text.strip_suffix('\r').unwrap_or(text);
    Some(line_start + byte_offset(text, position.column))
}

/// Applies `edits` to `source`. An edit that conflicts with an earlier one in
/// the list is left out.
pub fn apply_edits(source: &str, edits: &[TextEdit]) -> String {
    let mut chosen: Vec<&TextEdit> = Vec::new();
    for edit in edits {
        if !chosen.iter().any(|other| other.conflicts_with(edit)) {
            chosen.push(edit);
        }
    }
    chosen.sort_by_key(|edit| edit.start);

    let mut result = String::with_capacity(source.len());
    let mut copied = 0;
    for edit in chosen {
        result.push_str(&source[copied..edit.start]);
        result.push_str(&edit.replacement);
        copied = edit.end;
    }
    result.push_str(&source[copied..]);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::position::Span;

    fn edit(source: &str, line: usize, columns: (usize, usize), replacement: &str) -> TextEdit {
        let span = Span::new(Position::new(line, columns.0), Position::new(line, columns.1));
        TextEdit::from_suggestion(source, &InlineSuggestion::new(span, replacement)).unwrap()
    }

    #[test]
    fn columns_count_characters() {
        let source = "a\n/* é𝄞 */\tdef f\n";
        assert_eq!(apply_edits(source, &[edit(source, 2, (9, 12), "fn")]), "a\n/* é𝄞 */\tfn f\n");
    }

    #[test]
    fn line_endings_and_a_missing_last_newline_are_kept() {
        let source = "var a\r\nvar b\r\nvar c";
        let edits = [1, 2, 3].map(|line| edit(source, line, (0, 3), "let"));
        assert_eq!(apply_edits(source, &edits), "let a\r\nlet b\r\nlet c");
    }

    #[test]
    fn a_column_past_the_line_stops_before_its_ending() {
        let source = "ab\r\ncd\n";
        assert_eq!(position_offset(source, Position::new(1, 99)), Some(2));
        assert_eq!(position_offset(source, Position::new(2, 99)), Some(6));
    }

    #[test]
    fn a_line_outside_the_text_has_no_offset() {
        assert_eq!(position_offset("ab\n", Position::new(0, 0)), None);
        assert_eq!(position_offset("ab\n", Position::new(2, 0)), None);
    }

    #[test]
    fn edits_apply_in_any_order_and_the_first_of_two_that_overlap_wins() {
        let source = "abcdef";
        let edits = [
            edit(source, 1, (4, 6), "Y"),
            edit(source, 1, (0, 2), "X"),
            edit(source, 1, (1, 5), "no"),
            edit(source, 1, (0, 2), "X"),
        ];
        assert_eq!(apply_edits(source, &edits), "XcdY");
    }

    #[test]
    fn neighbouring_edits_both_apply() {
        let source = "abcd";
        let edits = [edit(source, 1, (0, 2), "X"), edit(source, 1, (2, 4), "Y")];
        assert_eq!(apply_edits(source, &edits), "XY");
    }
}
