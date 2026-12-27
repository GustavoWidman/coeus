/// cuts `text` to at most `limit` bytes, never within a character, and marks
/// the cut with an ellipsis
pub fn clip(text: &mut String, limit: usize) {
    if text.len() > limit {
        let end = text.floor_char_boundary(limit);
        text.truncate(end);
        text.push('…');
    }
}
