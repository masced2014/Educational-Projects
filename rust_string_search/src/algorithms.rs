//! Implementations operate on bytes; text interpretation is a separate layer.

use std::collections::{HashMap, VecDeque};
use std::ops::ControlFlow;

use crate::Match;

type Flow = ControlFlow<()>;

pub(crate) fn naive(text: &[u8], pat: &[u8], emit: &mut impl FnMut(usize) -> Flow) -> Flow {
    if pat.len() > text.len() {
        return ControlFlow::Continue(());
    }
    for start in 0..=text.len() - pat.len() {
        let mut i = 0;
        while i < pat.len() && text[start + i] == pat[i] {
            i += 1;
        }
        if i == pat.len() {
            emit(start)?;
        }
    }
    ControlFlow::Continue(())
}

pub(crate) fn kmp(text: &[u8], pat: &[u8], emit: &mut impl FnMut(usize) -> Flow) -> Flow {
    let mut prefix = vec![0; pat.len()];
    let mut matched = 0;
    for i in 1..pat.len() {
        while matched > 0 && pat[i] != pat[matched] {
            matched = prefix[matched - 1];
        }
        if pat[i] == pat[matched] {
            matched += 1;
        }
        prefix[i] = matched;
    }
    matched = 0;
    for (i, &byte) in text.iter().enumerate() {
        while matched > 0 && byte != pat[matched] {
            matched = prefix[matched - 1];
        }
        if byte == pat[matched] {
            matched += 1;
        }
        if matched == pat.len() {
            emit(i + 1 - pat.len())?;
            matched = prefix[matched - 1];
        }
    }
    ControlFlow::Continue(())
}

pub(crate) fn horspool(text: &[u8], pat: &[u8], emit: &mut impl FnMut(usize) -> Flow) -> Flow {
    let m = pat.len();
    if m > text.len() {
        return ControlFlow::Continue(());
    }
    let mut shift = [m; 256];
    for (i, &byte) in pat[..m - 1].iter().enumerate() {
        shift[byte as usize] = m - i - 1;
    }
    let mut start = 0;
    while start <= text.len() - m {
        if text[start..start + m] == *pat {
            emit(start)?;
        }
        start += shift[text[start + m - 1] as usize];
    }
    ControlFlow::Continue(())
}

// Standard strong-suffix preprocessing: border positions plus fallback shifts.
fn suffix_shifts(pat: &[u8]) -> Vec<usize> {
    let m = pat.len();
    let mut shift = vec![0; m + 1];
    let mut border = vec![0; m + 1];
    let (mut i, mut j) = (m, m + 1);
    border[i] = j;
    while i > 0 {
        while j <= m && pat[i - 1] != pat[j - 1] {
            if shift[j] == 0 {
                shift[j] = j - i;
            }
            j = border[j];
        }
        i -= 1;
        j -= 1;
        border[i] = j;
    }
    j = border[0];
    for (i, entry) in shift.iter_mut().enumerate() {
        if *entry == 0 {
            *entry = j;
        }
        if i == j {
            j = border[j];
        }
    }
    shift
}

pub(crate) fn boyer_moore(text: &[u8], pat: &[u8], emit: &mut impl FnMut(usize) -> Flow) -> Flow {
    let m = pat.len();
    if m > text.len() {
        return ControlFlow::Continue(());
    }
    let mut last = [None; 256];
    for (i, &byte) in pat.iter().enumerate() {
        last[byte as usize] = Some(i);
    }
    let suffix = suffix_shifts(pat);
    let mut start = 0;
    while start <= text.len() - m {
        let mut remaining = m;
        while remaining > 0 && pat[remaining - 1] == text[start + remaining - 1] {
            remaining -= 1;
        }
        if remaining == 0 {
            emit(start)?;
            start += suffix[0];
        } else {
            let i = remaining - 1;
            let bad = last[text[start + i] as usize]
                .map_or(i + 1, |position| i.saturating_sub(position).max(1));
            start += bad.max(suffix[remaining]);
        }
    }
    ControlFlow::Continue(())
}

pub(crate) fn rabin_karp(text: &[u8], pat: &[u8], emit: &mut impl FnMut(usize) -> Flow) -> Flow {
    const BASE: u64 = 257;
    let m = pat.len();
    if m > text.len() {
        return ControlFlow::Continue(());
    }
    let mut power = 1u64;
    let mut target = 0u64;
    let mut window = 0u64;
    for i in 0..m {
        target = target.wrapping_mul(BASE).wrapping_add(pat[i] as u64);
        window = window.wrapping_mul(BASE).wrapping_add(text[i] as u64);
        if i + 1 < m {
            power = power.wrapping_mul(BASE);
        }
    }
    for start in 0..=text.len() - m {
        if target == window && text[start..start + m] == *pat {
            emit(start)?;
        }
        if start < text.len() - m {
            window = window
                .wrapping_sub((text[start] as u64).wrapping_mul(power))
                .wrapping_mul(BASE)
                .wrapping_add(text[start + m] as u64);
        }
    }
    ControlFlow::Continue(())
}

pub(crate) fn reference(text: &[u8], pat: &[u8], emit: &mut impl FnMut(usize) -> Flow) -> Flow {
    let finder = memchr::memmem::Finder::new(pat);
    let mut from = 0;
    while from <= text.len() {
        let Some(relative) = finder.find(&text[from..]) else {
            break;
        };
        let start = from + relative;
        emit(start)?;
        from = start + 1;
    }
    ControlFlow::Continue(())
}

#[derive(Default)]
struct Node {
    next: HashMap<u8, usize>,
    failure: usize,
    output: Vec<usize>,
}

pub(crate) fn aho_corasick(
    text: &[u8],
    patterns: &[&[u8]],
    emit: &mut impl FnMut(Match) -> Flow,
) -> Flow {
    let mut nodes = vec![Node::default()];
    for (index, pat) in patterns.iter().enumerate() {
        let mut state = 0;
        for &byte in *pat {
            state = if let Some(&next) = nodes[state].next.get(&byte) {
                next
            } else {
                let next = nodes.len();
                nodes.push(Node::default());
                nodes[state].next.insert(byte, next);
                next
            };
        }
        nodes[state].output.push(index);
    }
    let mut queue: VecDeque<usize> = nodes[0].next.values().copied().collect();
    while let Some(state) = queue.pop_front() {
        let edges: Vec<(u8, usize)> = nodes[state].next.iter().map(|(&b, &s)| (b, s)).collect();
        for (byte, next) in edges {
            queue.push_back(next);
            let mut fail = nodes[state].failure;
            while fail != 0 && !nodes[fail].next.contains_key(&byte) {
                fail = nodes[fail].failure;
            }
            nodes[next].failure = nodes[fail].next.get(&byte).copied().unwrap_or(0);
            let inherited = nodes[nodes[next].failure].output.clone();
            nodes[next].output.extend(inherited);
        }
    }
    let mut state = 0;
    for (i, &byte) in text.iter().enumerate() {
        while state != 0 && !nodes[state].next.contains_key(&byte) {
            state = nodes[state].failure;
        }
        state = nodes[state].next.get(&byte).copied().unwrap_or(0);
        for &pattern_index in &nodes[state].output {
            emit(Match {
                pattern_index,
                start: i + 1 - patterns[pattern_index].len(),
                end: i + 1,
            })?;
        }
    }
    ControlFlow::Continue(())
}
