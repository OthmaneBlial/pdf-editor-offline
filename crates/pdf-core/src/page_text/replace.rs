//! Find and replace over whole pages, across line ends.

use super::{PageTextEdit, TextBlock, TextEdit};
use crate::{Error, PdfDocument, Result};
use serde::{Deserialize, Serialize};
use std::ops::Range;

const LONGEST: usize = 4096;
/// Skipped places listed in a report. The count goes on after that.
const LISTED: usize = 200;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextReplacement {
    pub find: String,
    pub replace: String,
    #[serde(default)]
    pub match_case: bool,
    #[serde(default)]
    pub whole_words: bool,
    /// Pages to search, starting at 1. None means all.
    #[serde(default)]
    pub pages: Vec<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextReplacementReport {
    /// Places that were changed.
    pub replaced: u32,
    /// Pages that were changed.
    pub pages: Vec<u32>,
    /// Places that were found but could not be changed.
    pub skipped: u32,
    pub reasons: Vec<SkippedText>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkippedText {
    pub page: u32,
    pub text: String,
    pub reason: String,
}

impl PdfDocument {
    /// Replace a text wherever pages show it. Places that cannot be edited stay
    /// unchanged and are reported.
    pub fn replace_text(&mut self, request: &TextReplacement) -> Result<TextReplacementReport> {
        self.ensure_editable()?;
        let search = Search::new(request)?;
        let count = self.page_count() as u32;
        let mut pages: Vec<u32> = request.pages.clone();
        pages.sort_unstable();
        pages.dedup();
        if pages.is_empty() {
            pages = (1..=count).collect();
        }
        if pages.iter().any(|page| *page == 0 || *page > count) {
            return Err(Error::Pages("page is out of range"));
        }
        let mut report = TextReplacementReport::default();
        for page in pages {
            let before = report.replaced;
            self.replace_on_page(page, &search, request, &mut report)?;
            if report.replaced > before {
                report.pages.push(page);
            }
        }
        Ok(report)
    }

    fn replace_on_page(
        &mut self,
        page: u32,
        search: &Search,
        request: &TextReplacement,
        report: &mut TextReplacementReport,
    ) -> Result<()> {
        let text = self.page_text(page)?;
        let mut found = Vec::new();
        for block in &text.blocks {
            let old = block.text();
            let places = search.places(&old);
            if places.is_empty() {
                continue;
            }
            if !block.editable {
                let reason = block.reason.clone().unwrap_or_default();
                report.skip(page, block, places.len(), reason);
                continue;
            }
            let new = replaced(&old, &places, &request.replace);
            if new != old {
                found.push((block, places.len(), new, old));
            }
        }
        if found.is_empty() {
            return Ok(());
        }
        let edit = |(block, _, new, old): &(&TextBlock, usize, String, String)| TextEdit {
            block: block.id,
            expected: old.clone(),
            text: new.clone(),
            ..Default::default()
        };
        let all = PageTextEdit {
            page,
            digest: text.digest,
            edits: found.iter().map(edit).collect(),
        };
        match self.edit_page_text(&all) {
            Ok(()) => {
                report.replaced += found.iter().map(|found| found.1 as u32).sum::<u32>();
                return Ok(());
            }
            Err(Error::Refused(_) | Error::Verification(_) | Error::Limit(_)) => {}
            Err(error) => return Err(error),
        }
        // One place cannot be written: change the others one after another.
        for (block, places, new, old) in &found {
            let now = self.page_text(page)?;
            let same = |other: &&TextBlock| {
                other.text() == *old && other.lines[0].quad == block.lines[0].quad
            };
            let Some(current) = now.blocks.iter().find(same) else {
                report.skip(page, block, *places, "The text moved.".into());
                continue;
            };
            let single = PageTextEdit {
                page,
                digest: now.digest,
                edits: vec![TextEdit {
                    block: current.id,
                    expected: old.clone(),
                    text: new.clone(),
                    ..Default::default()
                }],
            };
            match self.edit_page_text(&single) {
                Ok(()) => report.replaced += *places as u32,
                Err(
                    Error::Refused(reason) | Error::Verification(reason) | Error::Limit(reason),
                ) => {
                    report.skip(page, block, *places, reason.into());
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

impl TextReplacementReport {
    fn skip(&mut self, page: u32, block: &TextBlock, places: usize, reason: String) {
        self.skipped += places as u32;
        if self.reasons.len() < LISTED {
            self.reasons.push(SkippedText {
                page,
                text: block.text().chars().take(120).collect(),
                reason,
            });
        }
    }
}

fn replaced(old: &str, places: &[Range<usize>], new: &str) -> String {
    let mut output = String::new();
    let mut at = 0;
    for place in places {
        output.push_str(&old[at..place.start]);
        output.push_str(new);
        at = place.end;
    }
    output.push_str(&old[at..]);
    output
}

struct Search {
    wanted: Vec<String>,
    match_case: bool,
    whole_words: bool,
}

impl Search {
    fn new(request: &TextReplacement) -> Result<Self> {
        let invalid = |text: &str| text.len() > LONGEST || text.chars().any(char::is_control);
        if request.find.trim().is_empty() || invalid(&request.find) || invalid(&request.replace) {
            return Err(Error::Invalid(
                "give the text to find on one line, up to 4096 bytes",
            ));
        }
        let mut search = Self {
            wanted: Vec::new(),
            match_case: request.match_case,
            whole_words: request.whole_words,
        };
        search.wanted = request.find.chars().map(|c| search.fold(c)).collect();
        Ok(search)
    }

    fn fold(&self, c: char) -> String {
        match c {
            '\u{a0}' => " ".into(),
            c if self.match_case => c.into(),
            c => c.to_lowercase().collect(),
        }
    }

    /// Byte ranges of the text that match, from left to right.
    fn places(&self, text: &str) -> Vec<Range<usize>> {
        let letters: Vec<(usize, char)> = text.char_indices().collect();
        let offset = |at: usize| letters.get(at).map_or(text.len(), |(offset, _)| *offset);
        let word = |at: Option<usize>| {
            at.and_then(|at| letters.get(at))
                .is_some_and(|(_, c)| c.is_alphanumeric() || *c == '_')
        };
        let mut places = Vec::new();
        let mut at = 0;
        while at < letters.len() {
            let end = self.matches(&letters, at).filter(|end| {
                !self.whole_words
                    || [at, *end]
                        .iter()
                        .all(|edge| !(word(edge.checked_sub(1)) && word(Some(*edge))))
            });
            if let Some(end) = end {
                places.push(offset(at)..offset(end));
                at = end;
            } else {
                at += 1;
            }
        }
        places
    }

    fn matches(&self, letters: &[(usize, char)], mut at: usize) -> Option<usize> {
        let letter = |at: usize| letters.get(at).map(|(_, c)| *c);
        for (index, wanted) in self.wanted.iter().enumerate() {
            let c = letter(at)?;
            if c == '\n' && wanted == " " && index > 0 {
                at += 1;
                continue;
            }
            if c == '-' && letter(at + 1) == Some('\n') && index > 0 {
                // A hyphen at the end of a line can be part of the word or not.
                at += 2;
                if wanted == "-" {
                    continue;
                }
                if self.fold(letter(at)?) != *wanted {
                    return None;
                }
                at += 1;
                continue;
            }
            if self.fold(c) != *wanted {
                return None;
            }
            at += 1;
        }
        Some(at)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn places(text: &str, find: &str, match_case: bool, whole_words: bool) -> Vec<String> {
        let request = TextReplacement {
            find: find.into(),
            match_case,
            whole_words,
            ..Default::default()
        };
        let search = Search::new(&request).unwrap();
        let places = search.places(text);
        places.into_iter().map(|place| text[place].into()).collect()
    }

    #[test]
    fn finds_across_line_ends_and_hyphens() {
        assert_eq!(places("one\ntwo", "one two", false, false), ["one\ntwo"]);
        assert_eq!(
            places("exam-\nple", "example", false, false),
            ["exam-\nple"]
        );
        assert_eq!(places("well-\nknown", "well-known", false, false).len(), 1);
        assert_eq!(places("aaa", "aa", false, false), ["aa"]);
        assert!(places("one\n", "one ", false, false).len() < 2);
        assert!(places("exam-", "example", false, false).is_empty());
    }

    #[test]
    fn case_and_words_are_respected() {
        assert_eq!(places("Été ÉTÉ été", "été", false, false).len(), 3);
        assert_eq!(places("Été ÉTÉ été", "été", true, false), ["été"]);
        assert_eq!(places("cat concat cat's cat", "cat", true, true).len(), 3);
        assert_eq!(places("C++ and C++11", "C++", true, true).len(), 2);
    }
}
