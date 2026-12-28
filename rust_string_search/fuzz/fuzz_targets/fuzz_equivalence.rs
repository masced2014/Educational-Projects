#![no_main]

use std::ops::ControlFlow;

use libfuzzer_sys::fuzz_target;
use string_search::{Algorithm, Match, search};

fn matches(text: &[u8], patterns: &[&[u8]], algorithm: Algorithm) -> Vec<Match> {
    let mut found = Vec::new();
    search(text, patterns, algorithm, |item| {
        found.push(item);
        ControlFlow::Continue(())
    })
    .unwrap();
    found.sort_unstable_by_key(|item| (item.pattern_index, item.start, item.end));
    found
}

fn compare(text: &[u8], patterns: &[&[u8]]) {
    let expected = matches(text, patterns, Algorithm::Naive);
    for algorithm in Algorithm::ALL {
        assert_eq!(
            matches(text, patterns, algorithm),
            expected,
            "{algorithm:?}"
        );
    }
}

fuzz_target!(|data: &[u8]| {
    if data.len() < 3 {
        return;
    }
    let first_len = 1 + data[0] as usize % (data.len() - 2);
    let first = &data[1..1 + first_len];
    let rest = &data[1 + first_len..];
    let second_len = 1 + rest[0] as usize % rest.len();
    let second = &rest[..second_len];
    let text = &rest[second_len..];
    let patterns = [first, second];
    compare(text, &patterns);

    let prefix_len = 1 + data[0] as usize % data.len().min(32);
    let repeated = &data[..prefix_len];
    let mut embedded = Vec::with_capacity(data.len() + 2 * prefix_len);
    embedded.extend_from_slice(data);
    embedded.extend_from_slice(repeated);
    embedded.extend_from_slice(repeated);
    let overlapping = &embedded[data.len()..data.len() + prefix_len + 1];
    compare(&embedded, &[repeated, repeated, overlapping]);
});
