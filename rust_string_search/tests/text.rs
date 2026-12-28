use std::ops::ControlFlow;
use string_search::text::{PreparedText, lowercase};
use string_search::{Algorithm, Match, search};

fn find(original: &str, pattern: &str, ignore_case: bool, whole_word: bool) -> Vec<Match> {
    let text = PreparedText::new(original, ignore_case, whole_word);
    let pattern = if ignore_case {
        lowercase(pattern)
    } else {
        pattern.to_owned()
    };
    let mut result = Vec::new();
    search(
        text.bytes(),
        &[pattern.as_bytes()],
        Algorithm::Kmp,
        |candidate| {
            if let Some(found) = text.original_match(candidate) {
                result.push(found);
            }
            ControlFlow::Continue(())
        },
    )
    .unwrap();
    result
}

#[test]
fn lowercase_expansion_maps_to_original_boundaries() {
    let found = find("AİB i\u{307}", "İ", true, false);
    assert_eq!(
        found.iter().map(|m| (m.start, m.end)).collect::<Vec<_>>(),
        vec![(1, 3), (5, 8)]
    );
    assert!(find("İ", "i", true, false).is_empty());
}

#[test]
fn unicode_word_boundaries_and_overlap() {
    let found = find("cat catfish écat cat!", "cat", false, true);
    assert_eq!(
        found.iter().map(|m| m.start).collect::<Vec<_>>(),
        vec![0, 18]
    );
    assert_eq!(find("aaaa", "aa", false, false).len(), 3);
}

#[test]
fn coordinates_and_context_use_unicode_scalars() {
    let original = "éx\nαβγ";
    let text = PreparedText::new(original, false, false);
    let found = Match {
        pattern_index: 0,
        start: 6,
        end: 8,
    };
    assert_eq!(text.line_column(found.start), (2, 2));
    assert_eq!(text.context(found, 0), "β");
    assert_eq!(text.context(found, 1), "αβγ");
    assert_eq!(text.context(found, 40), original);
}

#[test]
fn columns_are_correct_at_checkpoints_across_lines_and_in_reverse_order() {
    let original = format!(
        "{}\n{}\r\n{}",
        "a".repeat(513),
        "é🙂b".repeat(200),
        "λ".repeat(300)
    );
    let text = PreparedText::new(&original, false, false);
    let mut expected = Vec::new();
    let (mut line, mut column) = (1, 1);
    for (offset, ch) in original.char_indices() {
        expected.push((offset, (line, column)));
        if ch == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    expected.push((original.len(), (line, column)));
    for (offset, position) in expected.into_iter().rev() {
        assert_eq!(text.line_column(offset), position, "offset {offset}");
    }
}
