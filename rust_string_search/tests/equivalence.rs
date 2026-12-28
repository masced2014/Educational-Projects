use std::ops::ControlFlow;

use proptest::prelude::*;
use string_search::{Algorithm, Match, search, select_algorithm};

fn matches(text: &[u8], patterns: &[&[u8]], algorithm: Algorithm) -> Vec<Match> {
    let mut found = Vec::new();
    search(text, patterns, algorithm, |m| {
        found.push(m);
        ControlFlow::Continue(())
    })
    .unwrap();
    found.sort_unstable_by_key(|m| (m.pattern_index, m.start, m.end));
    found
}

fn words(alphabet: &[u8], max_len: usize) -> Vec<Vec<u8>> {
    let mut all = vec![vec![]];
    let mut level = vec![vec![]];
    for _ in 0..max_len {
        level = level
            .iter()
            .flat_map(|prefix| {
                alphabet.iter().map(move |&b| {
                    let mut word = prefix.clone();
                    word.push(b);
                    word
                })
            })
            .collect();
        all.extend(level.iter().cloned());
    }
    all
}

#[test]
fn exhaustive_small_binary_inputs() {
    let texts = words(b"ab", 7);
    let patterns = words(b"ab", 5);
    for text in &texts {
        for pattern in patterns.iter().filter(|p| !p.is_empty()) {
            let pats = [pattern.as_slice()];
            let expected = matches(text, &pats, Algorithm::Naive);
            for algorithm in Algorithm::ALL {
                assert_eq!(
                    matches(text, &pats, algorithm),
                    expected,
                    "{algorithm:?} text={text:?} pattern={pattern:?}"
                );
            }
        }
    }
}

#[test]
fn multiple_patterns_duplicates_suffixes_and_overlaps() {
    let patterns: &[&[u8]] = &[b"a", b"aa", b"aaa", b"aa", b"ba", b"aba", b"zz"];
    let expected = matches(b"abaaabaaa", patterns, Algorithm::Naive);
    for algorithm in Algorithm::ALL {
        assert_eq!(
            matches(b"abaaabaaa", patterns, algorithm),
            expected,
            "{algorithm:?}"
        );
    }
    assert_eq!(matches(b"abaaabaaa", patterns, Algorithm::Auto), expected);
}

#[test]
fn diverse_deterministic_inputs() {
    let mut state = 0x1234_5678_u64;
    for _ in 0..500 {
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        };
        let text: Vec<u8> = (0..100).map(|_| next() % 6).collect();
        let start = (next() as usize) % 80;
        let len = (next() as usize % 20) + 1;
        let patterns: &[&[u8]] = &[&text[start..start + len], b"missing"];
        let expected = matches(&text, patterns, Algorithm::Naive);
        for algorithm in Algorithm::ALL {
            assert_eq!(
                matches(&text, patterns, algorithm),
                expected,
                "{algorithm:?}"
            );
        }
    }
}

#[test]
fn validates_patterns_and_supports_early_stop() {
    assert_eq!(
        string_search::InvalidPattern.to_string(),
        "at least one non-empty pattern is required"
    );
    for algorithm in Algorithm::ALL {
        assert!(search(b"abc", &[], algorithm, |_| ControlFlow::Continue(())).is_err());
        assert!(search(b"abc", &[b""], algorithm, |_| ControlFlow::Continue(())).is_err());
        let mut count = 0;
        search(b"aaaa", &[b"a", b"aa"], algorithm, |_| {
            count += 1;
            ControlFlow::Break(())
        })
        .unwrap();
        assert_eq!(count, 1, "{algorithm:?}");
    }
}

#[test]
fn auto_selection() {
    assert_eq!(
        select_algorithm(b"text", &[b"one", b"two"]),
        Algorithm::AhoCorasick
    );
    assert_eq!(select_algorithm(b"some text", &[b"a"]), Algorithm::Kmp);
    assert_eq!(select_algorithm(b"ACGTACGT", &[b"ACGT"]), Algorithm::Kmp);
    assert_eq!(
        select_algorithm(b"English sample text", &[b"sample"]),
        Algorithm::Horspool
    );
}

proptest! {
    #[test]
    fn arbitrary_byte_inputs_agree(
        text in proptest::collection::vec(any::<u8>(), 0..200),
        patterns in proptest::collection::vec(proptest::collection::vec(any::<u8>(), 1..16), 1..6)
    ) {
        let refs: Vec<&[u8]> = patterns.iter().map(Vec::as_slice).collect();
        let expected = matches(&text, &refs, Algorithm::Naive);
        for algorithm in Algorithm::ALL {
            prop_assert_eq!(matches(&text, &refs, algorithm), expected.clone(), "{:?}", algorithm);
        }
    }

    #[test]
    fn embedded_overlapping_patterns_agree(
            prefix in proptest::collection::vec(0u8..4, 0..40),
            repeated in proptest::collection::vec(0u8..4, 1..16),
            suffix in proptest::collection::vec(0u8..4, 0..40),
        ) {
            let mut text = prefix;
            let overlap_start = text.len();
            text.extend_from_slice(&repeated);
            text.extend_from_slice(&repeated);
            text.extend_from_slice(&suffix);
            let mut overlap = repeated.clone();
            overlap.extend_from_slice(&repeated[..1]);
            let patterns: &[&[u8]] = &[&repeated, &repeated, &overlap, &[255]];
            let expected = matches(&text, patterns, Algorithm::Naive);
            prop_assert!(expected.iter().any(|m| m.pattern_index == 0 && m.start == overlap_start));
            prop_assert!(expected.iter().any(|m| m.pattern_index == 2 && m.start == overlap_start));
            for algorithm in Algorithm::ALL {
                prop_assert_eq!(matches(&text, patterns, algorithm), expected.clone(), "{:?}", algorithm);
            }
    }

    #[test]
    fn embedded_unicode_patterns_agree(
            prefix in proptest::collection::vec(prop::sample::select(vec!['a', 'é', '🙂', '\n']), 0..30),
            repeated in proptest::collection::vec(prop::sample::select(vec!['a', 'é', '🙂']), 1..10),
            suffix in proptest::collection::vec(prop::sample::select(vec!['a', 'é', '🙂']), 0..30),
        ) {
            let pattern: String = repeated.iter().collect();
            let text: String = prefix.iter().chain(&repeated).chain(&repeated).chain(&suffix).collect();
            let patterns = [pattern.as_bytes(), pattern.as_bytes(), "🙂".as_bytes()];
            let expected = matches(text.as_bytes(), &patterns, Algorithm::Naive);
            prop_assert!(expected.iter().filter(|m| m.pattern_index == 0).count() >= 2);
            for algorithm in Algorithm::ALL {
                prop_assert_eq!(matches(text.as_bytes(), &patterns, algorithm), expected.clone(), "{:?}", algorithm);
        }
    }
}
