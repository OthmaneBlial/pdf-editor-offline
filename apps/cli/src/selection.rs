pub use pdf_core::selection::{parse, parse_unique};
/// Byte offsets where a phrase starts. Any run of spaces or line ends counts as one space.
pub(crate) fn matches(text: &str, phrase: &str) -> Vec<usize> {
    let (mut flat, mut places) = (String::with_capacity(text.len()), Vec::new());
    for (place, letter) in text.char_indices() {
        if letter.is_whitespace() {
            if flat.ends_with(' ') {
                continue;
            }
            flat.push(' ');
        } else {
            flat.push(letter);
        }
        places.resize(flat.len(), place);
    }
    let phrase = phrase.split_whitespace().collect::<Vec<_>>().join(" ");
    flat.match_indices(&phrase)
        .filter_map(|(at, _)| places.get(at).copied())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn a_phrase_is_found_across_lines_at_its_own_place() {
        assert_eq!(matches("\u{e9} one\n  two one two", "one two"), [3, 13]);
        assert!(matches("onetwo", "one two").is_empty());
    }
}
