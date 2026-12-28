//! UTF-8 text preparation and original-offset mapping for the CLI.

use std::borrow::Cow;

use unicode_segmentation::UnicodeSegmentation;

use crate::Match;

const COLUMN_CHECKPOINT_INTERVAL: usize = 256;

/// Searchable text and the mapping back to the original UTF-8 input.
pub struct PreparedText<'a> {
    original: &'a str,
    searchable: Cow<'a, str>,
    // Only original character boundaries are valid match boundaries.
    boundaries: Option<Vec<(usize, usize)>>,
    word_boundaries: Option<Vec<usize>>,
    line_starts: Vec<usize>,
    column_checkpoints: Vec<(usize, usize)>,
}

/// Lowercase each Unicode scalar independently, without normalization.
pub fn lowercase(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

impl<'a> PreparedText<'a> {
    /// Prepare text for searching. Whole-word mode uses Unicode word boundaries.
    pub fn new(original: &'a str, ignore_case: bool, whole_word: bool) -> Self {
        let (searchable, boundaries) = if ignore_case {
            let mut searchable = String::new();
            let mut mapping = Vec::new();
            for (offset, ch) in original.char_indices() {
                mapping.push((searchable.len(), offset));
                searchable.extend(ch.to_lowercase());
            }
            mapping.push((searchable.len(), original.len()));
            (Cow::Owned(searchable), Some(mapping))
        } else {
            (Cow::Borrowed(original), None)
        };
        let word_boundaries = whole_word.then(|| {
            let mut offsets: Vec<_> = original
                .split_word_bound_indices()
                .map(|(offset, _)| offset)
                .collect();
            offsets.push(original.len());
            offsets
        });
        let mut line_starts = vec![0];
        let mut column_checkpoints = Vec::new();
        let mut column = 0;
        for (offset, ch) in original.char_indices() {
            if ch == '\n' {
                line_starts.push(offset + 1);
                column = 0;
            } else {
                column += 1;
                if column % COLUMN_CHECKPOINT_INTERVAL == 0 {
                    column_checkpoints.push((offset + ch.len_utf8(), column));
                }
            }
        }
        Self {
            original,
            searchable,
            boundaries,
            word_boundaries,
            line_starts,
            column_checkpoints,
        }
    }

    /// Bytes to pass to the search algorithms.
    pub fn bytes(&self) -> &[u8] {
        self.searchable.as_bytes()
    }

    /// Map a candidate to original byte offsets and apply boundary filtering.
    pub fn original_match(&self, candidate: Match) -> Option<Match> {
        let (start, end) = if let Some(mapping) = &self.boundaries {
            let start = mapping
                .binary_search_by_key(&candidate.start, |&(offset, _)| offset)
                .ok()?;
            let end = mapping
                .binary_search_by_key(&candidate.end, |&(offset, _)| offset)
                .ok()?;
            (mapping[start].1, mapping[end].1)
        } else {
            (candidate.start, candidate.end)
        };
        if !self.original.is_char_boundary(start) || !self.original.is_char_boundary(end) {
            return None;
        }
        if let Some(boundaries) = &self.word_boundaries {
            if boundaries.binary_search(&start).is_err() || boundaries.binary_search(&end).is_err()
            {
                return None;
            }
        }
        Some(Match {
            start,
            end,
            ..candidate
        })
    }

    /// One-based line and Unicode-scalar column of a match start.
    pub fn line_column(&self, start: usize) -> (usize, usize) {
        let line = self.line_starts.partition_point(|&offset| offset <= start) - 1;
        let line_start = self.line_starts[line];
        let checkpoint = self
            .column_checkpoints
            .partition_point(|&(offset, _)| offset <= start);
        let (offset, preceding) = checkpoint
            .checked_sub(1)
            .map(|index| self.column_checkpoints[index])
            .filter(|&(offset, _)| offset >= line_start)
            .unwrap_or((line_start, 0));
        let column = preceding + self.original[offset..start].chars().count() + 1;
        (line + 1, column)
    }

    /// Original text around a match, with at most `radius` scalars on each side.
    pub fn context(&self, found: Match, radius: usize) -> &'a str {
        let before = if radius == 0 {
            found.start
        } else {
            self.original[..found.start]
                .char_indices()
                .rev()
                .nth(radius - 1)
                .map_or(0, |(i, _)| i)
        };
        let after = self.original[found.end..]
            .char_indices()
            .nth(radius)
            .map_or(self.original.len(), |(i, _)| found.end + i);
        &self.original[before..after]
    }
}
