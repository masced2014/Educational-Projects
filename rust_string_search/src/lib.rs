//! Educational byte-oriented string search algorithms.
//!
//! All algorithms report overlapping matches, including duplicate patterns.
//! See the project README for ordering, text semantics, and complexity.

pub mod algorithms;
pub mod text;

use std::fmt;
use std::ops::ControlFlow;

/// A search implementation. `Auto` chooses based on the inputs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Algorithm {
    /// A simple nested-loop baseline.
    Naive,
    /// Full Boyer–Moore, with bad-character and good-suffix shifts.
    BoyerMoore,
    /// Boyer–Moore–Horspool.
    Horspool,
    /// Knuth–Morris–Pratt.
    Kmp,
    /// Rabin–Karp with byte-by-byte collision verification.
    RabinKarp,
    /// Aho–Corasick for multiple patterns.
    AhoCorasick,
    /// A reference implementation using `memchr::memmem`.
    Reference,
    /// A provisional, input-dependent choice.
    Auto,
}

impl Algorithm {
    /// All explicit implementations, in benchmark order.
    pub const ALL: [Self; 7] = [
        Self::Naive,
        Self::BoyerMoore,
        Self::Horspool,
        Self::Kmp,
        Self::RabinKarp,
        Self::AhoCorasick,
        Self::Reference,
    ];

    /// Stable name used in output.
    pub fn name(self) -> &'static str {
        match self {
            Self::Naive => "naive",
            Self::BoyerMoore => "boyer-moore",
            Self::Horspool => "horspool",
            Self::Kmp => "kmp",
            Self::RabinKarp => "rabin-karp",
            Self::AhoCorasick => "aho-corasick",
            Self::Reference => "reference",
            Self::Auto => "auto",
        }
    }
}

/// A match in the input byte slice.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Match {
    /// Index in the supplied pattern list.
    pub pattern_index: usize,
    /// Start byte offset, inclusive.
    pub start: usize,
    /// End byte offset, exclusive.
    pub end: usize,
}

/// Invalid search input.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct InvalidPattern;

impl fmt::Display for InvalidPattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("at least one non-empty pattern is required")
    }
}

impl std::error::Error for InvalidPattern {}

/// Select an algorithm using an inexpensive, uncalibrated heuristic.
///
/// The first 64 KiB of text is sampled. This is a starting point for
/// experimentation, not a guarantee of the fastest choice.
pub fn select_algorithm(haystack: &[u8], patterns: &[&[u8]]) -> Algorithm {
    if patterns.len() > 1 {
        return Algorithm::AhoCorasick;
    }
    if patterns.first().is_none_or(|pattern| pattern.len() <= 3) {
        return Algorithm::Kmp;
    }
    let mut seen = [false; 256];
    for &byte in haystack.iter().take(64 * 1024) {
        seen[byte as usize] = true;
    }
    if seen.iter().filter(|&&value| value).count() <= 8 {
        Algorithm::Kmp
    } else {
        Algorithm::Horspool
    }
}

/// Visit all overlapping matches, or stop when the callback returns `Break`.
///
/// Single-pattern algorithms visit patterns in input order and offsets in
/// ascending order. Aho–Corasick visits matches by ascending end offset.
/// Empty patterns and an empty pattern list are rejected.
pub fn search<F>(
    haystack: &[u8],
    patterns: &[&[u8]],
    algorithm: Algorithm,
    mut emit: F,
) -> Result<(), InvalidPattern>
where
    F: FnMut(Match) -> ControlFlow<()>,
{
    if patterns.is_empty() || patterns.iter().any(|pattern| pattern.is_empty()) {
        return Err(InvalidPattern);
    }
    let algorithm = if algorithm == Algorithm::Auto {
        select_algorithm(haystack, patterns)
    } else {
        algorithm
    };
    if algorithm == Algorithm::AhoCorasick {
        let _ = algorithms::aho_corasick(haystack, patterns, &mut emit);
        return Ok(());
    }
    for (pattern_index, pattern) in patterns.iter().enumerate() {
        let mut on_offset = |start| {
            emit(Match {
                pattern_index,
                start,
                end: start + pattern.len(),
            })
        };
        let result = match algorithm {
            Algorithm::Naive => algorithms::naive(haystack, pattern, &mut on_offset),
            Algorithm::BoyerMoore => algorithms::boyer_moore(haystack, pattern, &mut on_offset),
            Algorithm::Horspool => algorithms::horspool(haystack, pattern, &mut on_offset),
            Algorithm::Kmp => algorithms::kmp(haystack, pattern, &mut on_offset),
            Algorithm::RabinKarp => algorithms::rabin_karp(haystack, pattern, &mut on_offset),
            Algorithm::Reference => algorithms::reference(haystack, pattern, &mut on_offset),
            Algorithm::AhoCorasick | Algorithm::Auto => unreachable!(),
        };
        if result.is_break() {
            break;
        }
    }
    Ok(())
}
