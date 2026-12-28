# Rust String Search

An educational Rust library and command-line app for exploring literal string
search in text and PDFs. Compare textbook algorithms on the same input, inspect an
automatic choice, and test that implementations agree. See
[Architecture](docs/architecture.md) for design, trade-offs, and complexity.

## Requirements and build

- Rust and Cargo 1.85 or newer.
- Text inputs and CLI patterns must be UTF-8. PDF support requires Poppler's
  `pdftotext` executable on `PATH` (for example, install `poppler-utils` on
  Debian/Ubuntu). Searches and PDF extraction are local.

From this directory:

```sh
cargo build --release --locked
./target/release/rust-string-search --help
./target/release/rust-string-search search --help
```

In the examples below, `search` refers to `./target/release/rust-string-search`.
Replace it with that path, or put the binary on your `PATH`.

## Usage guide

```sh
# Find all literal, case-sensitive occurrences, including overlaps.
./target/release/rust-string-search search fox -f data/sample.txt

# Search an extractable PDF, or explicitly identify PDF on standard input.
./target/release/rust-string-search search example -f document.pdf
./target/release/rust-string-search search example -f - --input-format pdf < document.pdf

# Choose an implementation; "bm" is an alias for "boyer-moore".
./target/release/rust-string-search search ana -f data/sample.txt --algorithm boyer-moore

# Multiple patterns, Unicode lowercase matching and word boundaries.
./target/release/rust-string-search search fox rust -f data/sample.txt -i -w

# Search standard input. Patterns may also include spaces when shell-quoted.
printf 'one two one\n' | ./target/release/rust-string-search search one -f -

# Script-friendly output and limits.
./target/release/rust-string-search search fox -f data/sample.txt --json --limit 2
./target/release/rust-string-search search fox -f data/sample.txt --count --json

# Search files larger than RAM using bounded-memory, case-sensitive search.
./target/release/rust-string-search search fox -f data/sample.txt --stream
./target/release/rust-string-search search fox -f data/sample.txt --stream --count

# Inspect the heuristic and compare implementations on your own text.
./target/release/rust-string-search info fox -f data/sample.txt
./target/release/rust-string-search benchmark fox -f data/sample.txt --iterations 5
./target/release/rust-string-search benchmark fox -f data/sample.txt --algorithms kmp,horspool,reference
```

Patterns are literal, not regular expressions. Empty patterns are rejected.
Searches may span line breaks. To search for a pattern beginning with `-`, put
the file option first and use `--` before the pattern, for example
`search -f data/sample.txt -- -word`.

### PDF input

`search`, `info` and `benchmark` treat file names ending in `.pdf`
(case-insensitive) as PDFs. Other file names and stdin default to text; use
`--input-format pdf` or `--input-format text` to override detection. PDFs
are read into memory and converted to UTF-8 by `pdftotext` before searching.
`--stream` is not supported with PDF input. Extraction errors, including
password-protected PDFs that cannot be opened, return a nonzero status.

PDF results include a one-based `page` (also present in JSON), identified by
the start of the match. Byte offsets, line numbers, columns, and context refer
to the extracted text, **not** to the PDF file or its visual coordinates. Pages
are joined in document order with `\n\f\n`; a match starting in that separator
belongs to the preceding page, and patterns can span pages. Extraction may
reorder or omit text, insert whitespace, or differ from the visual document.
Image-only pages require OCR, which is not provided. If the entire document
has no extractable text, a warning is printed on stderr.

### Results and text semantics

- Every overlapping occurrence is reported. Duplicate patterns are treated as
  distinct patterns, identified by their zero-based `pattern_index`.
- Default output contains the one-based line and column, the original
  zero-based byte range `[start, end)`, pattern and escaped context.
  `--context N` controls the number of Unicode scalar values on each side;
  the entire match is always included.
- `--json` produces **JSON Lines**, one object per match with `pattern_index`,
  `pattern`, `start_byte`, `end_byte`, `line`, `column` and `context`.
  `--count --json` instead prints one object, `{"count":N}`. `--count` counts
  matches across all patterns, and cannot be combined with `--limit`.
- Line numbers count `\n`, beginning at 1; columns count Unicode scalar values,
  not bytes, grapheme clusters, or terminal display cells. In CRLF text the
  carriage return is part of the preceding line. Byte offsets refer to the
  unmodified text input (or extracted PDF text), even with `-i`.
- `-i` lowercases each Unicode scalar independently for both pattern and text,
  mapping results back to original character boundaries. It is **not** full
  Unicode case folding, locale-sensitive matching, or Unicode normalization:
  for example, `ß` does not match `ss`, and canonically equivalent composed
  and decomposed strings need not match. A match cannot begin or end inside a
  lowercase expansion of a single original character.
- `-w` requires a Unicode word boundary at **both** ends, using
  `unicode-segmentation`'s word-boundary rules on the original text. This
  checks boundaries rather than requiring the pattern itself to be a word.
- Ordering depends on the algorithm: single-pattern implementations process
  patterns in input order and offsets in ascending order per pattern;
  Aho–Corasick emits by ascending match **end** offset. Therefore `--limit`
  returns the first matches in the chosen algorithm's order, not necessarily
  the globally earliest starts. `auto` may select either ordering.
- No matches is a successful command with no match output (or count `0`).
  Invalid options, empty patterns, invalid UTF-8, and I/O errors return a
  nonzero exit status.

### Large inputs

Use **`--stream`** for bounded-memory search of a UTF-8 file or stdin. It reads
in chunks, retaining up to the longest pattern length minus one byte so matches
that cross chunk boundaries are not missed or duplicated. It reports original
byte offsets and patterns, but not line, column, or context. With `--json`,
each object has `pattern_index`, `pattern`, `start_byte`, and `end_byte`;
`--count --json` has the same count schema as normal mode.

Streaming is case-sensitive and does not support `-i`, `-w`, or `--context`:
these combinations are rejected. Chunks are processed in input order;
within each chunk, match order follows the selected algorithm, so it can differ
from normal mode for multiple patterns. `--limit` stops early, so remaining
unread input is not checked for UTF-8 errors. Without a limit, invalid UTF-8 or
read errors may be reported **after** earlier match output has been written.
Streaming `auto` selects from the first read, which may be shorter than 64 KiB,
especially for stdin. Pattern tables, the retained overlap, and Aho–Corasick's
output lists still consume memory proportional to pattern data. Large patterns
can also make repeated chunk preprocessing expensive.

Without `--stream`, input is read completely into memory, including stdin.
PDF input additionally requires memory for the PDF and extracted text.
Normal search borrows that text; line indexes, optional word-boundary indexes,
column checkpoints, algorithm tables, and lowercase text/offset mappings consume additional memory.
In particular, `-i` can use much more memory than the source file. Results are
emitted as found, so `--count` and `--limit` do not require storing all matches,
but they do **not** avoid loading the input.

## Algorithm selection

`--algorithm` accepts `auto` (default), `naive`, `boyer-moore`, `horspool`,
`kmp`, `rabin-karp`, `aho-corasick`, and `reference` (the `memchr::memmem`
finder). All produce the same set of matches, with the ordering caveat above.

`auto` is an **unvalidated starting heuristic**, not a performance promise:
multiple patterns select Aho–Corasick; otherwise a pattern of at most 3 bytes
selects KMP; otherwise KMP is chosen if the first 64 KiB of searchable text
contains at most 8 distinct bytes, and Horspool is chosen for a more diverse
sample. The sample and length are byte-based, including for UTF-8. Use `info`
to see the choice and `benchmark` to compare against your actual workload.
The best implementation depends on pattern length, text distribution,
frequency of matches, hardware and other factors.

The CLI benchmark reports mean elapsed milliseconds and match counts. It
includes algorithm preprocessing, scanning and match filtering on every
iteration, but excludes file reading, Unicode preparation, and result
formatting. Count comparison can detect some errors, but does not prove equal
match positions. Timings are exploratory, not a rigorous statistical analysis.
`cargo bench --bench search` runs Criterion benchmarks on generated prose,
repetitive DNA-like text and dense single-line column lookup. The focused
column benchmark can be run with `cargo bench --bench search -- dense_columns`.

For illustration only, a local **release** run on an aarch64 machine with
Rust 1.93 searched 200,000 repeated synthetic English sentences for
`interesting` (200,000 hits; 3 iterations). Mean milliseconds were:

| naive | Boyer–Moore | Horspool | KMP | Rabin–Karp | Aho–Corasick | reference |
|---:|---:|---:|---:|---:|---:|---:|
| 19.630 | 11.214 | 6.402 | 31.105 | 33.708 | 155.107 | 2.137 |

This repetitive example is not representative evidence for the heuristic;
run your own benchmarks. It illustrates why an optimized library reference
can outperform educational implementations.

## Using the library

The library searches arbitrary bytes; unlike the CLI it does not require UTF-8.
The callback can stop a search early with `ControlFlow::Break(())`.

```rust
use std::ops::ControlFlow;
use string_search::{search, Algorithm};

let mut offsets = Vec::new();
search(b"banana", &[b"ana"], Algorithm::Kmp, |found| {
    offsets.push(found.start);
    ControlFlow::Continue(())
}).unwrap();
assert_eq!(offsets, vec![1, 3]);
```

Generate API docs with `cargo doc --no-deps --open`.

## Development and verification

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
cargo bench --bench search -- --test   # quick benchmark smoke test
cargo llvm-cov --summary-only --fail-under-lines 95  # requires cargo-llvm-cov
cargo +nightly fuzz run fuzz_equivalence -- -max_total_time=30  # requires cargo-fuzz
```

The tests include exhaustive small inputs, generated arbitrary bytes,
deliberately embedded multi-pattern overlaps, Unicode mapping, and CLI
integration. Controlled short-read tests cover cross-chunk matches and UTF-8
characters split across reads. The fuzz target compares every implementation
against the naive baseline, for arbitrary and deliberately embedded patterns.
Coverage and fuzzing depend on separately installed Rust tools.

## License

MIT; see [LICENSE](LICENSE).
