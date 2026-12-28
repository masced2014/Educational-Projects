# Architectural design

## Goals and boundaries

Provide a readable educational comparison of exact string-search algorithms,
with a reusable byte-search library and a local UTF-8/PDF CLI. Correct, consistent
match sets and clear semantics take priority over maximal throughput. This is
not a regular-expression engine, an indexed search system, or a full Unicode
case-folding implementation.

```text
CLI: search | benchmark | info
          |
          v
UTF-8 input or pdftotext PDF extraction
          |
          v
optional lowercase / word-boundary preparation
          |
          v
validated patterns -> select algorithm -> byte-search callback
                                             |
                                             v
                          original-offset + word-boundary filter
                                             |
                                             v
                            text / JSON Lines / count / timing
```

## Components

- `src/lib.rs`: `Algorithm`, input validation, automatic choice, `Match` and
  callback-based `search`. A callback can terminate without collecting matches.
- `src/algorithms.rs`: independent byte implementations and the optimized
  `memchr` reference finder. All include overlapping occurrences. Single
  pattern algorithms are called once per pattern; Aho–Corasick scans all
  patterns together.
- `src/text.rs`: prepares UTF-8 CLI input, maps lowercase byte offsets to
  original character boundaries, indexes line starts and optionally Unicode
  word boundaries. The byte library has no dependence on these text semantics.
- `src/main.rs`: argument parsing, input, formatting, benchmarking, and errors.
  PDF input uses the external Poppler `pdftotext` process and retains page
  start offsets in extracted text. Its optional text-only streaming path
  searches bounded byte windows and incrementally validates UTF-8.
- `tests/`: differential algorithm, text-semantics and end-to-end CLI tests.
  `benches/` contains Criterion workloads; `fuzz/` contains a differential
  libFuzzer target.

## Search algorithms

Let `n` be text bytes, `m` one pattern's bytes, `P` total bytes across
patterns, `k` number of patterns and `z` number of emitted matches.

| Implementation | Preprocessing | Search considerations |
|---|---|---|
| Naive | O(1) | O(nm) worst case per pattern; baseline |
| Boyer–Moore | O(m + 256) | bad-character and strong good-suffix shifts; potentially sublinear comparisons; O(nm) worst case without the Galil rule |
| Horspool | O(m + 256) | one shift table; often skips on diverse inputs; O(nm) worst case |
| KMP | O(m) | O(n + m) per pattern, including overlapping matches |
| Rabin–Karp | O(m) | rolling wrapping `u64` hash, with full byte comparison for every hash hit; collisions cannot create false matches, but worst case is O(nm) |
| Aho–Corasick | trie and failure links | scans text once plus output, with expected constant-time hash-map transitions; this educational implementation copies inherited outputs, which can use more than O(P) space |
| Reference | finder construction | uses the maintained `memchr::memmem` finder, restarting one byte after each hit for overlaps; performance is platform dependent |

For multiple patterns, the first five and the reference run independently
for each pattern; their work can grow with `k`. Aho–Corasick is not always
faster: automaton construction, transition lookups and output volume matter.
All implementations accept arbitrary bytes in the library. Algorithms invoke
the callback for matches; they do not allocate a vector of all results.

The automatic choice uses a short sample and pattern count/length only. It
does not learn from measurements, inspect the full distribution, account for
output density, or guarantee an optimal selection. Benchmark and configure
explicitly when speed matters.

## UTF-8, offsets, and ordering

PDF pages are joined with `\n\f\n`; offsets and line/column values refer to
that extracted string, not to bytes or physical positions in the PDF. A page
number denotes the page containing the match start; inserted separators belong
to the preceding page. Page breaks do not prevent cross-page matches. PDF
layout and text extraction are determined by Poppler; OCR is not included.

Exact CLI search operates on UTF-8 bytes. In ignore-case mode each original
Unicode scalar is lowercased independently and its start is mapped to the
corresponding original byte offset, with an additional end sentinel. A
candidate is accepted only if both endpoints map to original scalar boundaries.
This handles byte-length-changing lowercase mappings without reporting partial
original characters. It intentionally does not implement full case folding or
normalization.

Whole-word filtering uses Unicode word boundaries in the original text.
Coordinates are calculated only for reported matches. To avoid repeatedly
scanning an entire long line, preparation stores a byte offset and
zero-based Unicode-scalar column after every 256 scalars within each line.
Line starts and checkpoints are binary-searched for each match; at most 255
scalars are then counted from the nearest applicable checkpoint or line start.
This works even when results arrive out of order. Single-pattern
implementations visit patterns then ascending starts; Aho–Corasick visits
ascending ends. Consumers requiring global start order must sort externally;
the CLI deliberately avoids collecting potentially huge result sets to do so.

## Memory and streaming

Normal mode reads the entire file or stdin before searching. Without `-i`,
search borrows the original bytes. Line starts and column checkpoints are
indexed even for `--count` and benchmarks; word boundaries are indexed when
requested. `-i` additionally stores a transformed copy and per-character
offset map. Each checkpoint stores two `usize` values: on a 64-bit platform,
that is 16 bytes per full 256 scalars of each line (about 6.25% of a long
ASCII line), plus vector capacity overhead. Short lines have no checkpoints.
Preparation takes an additional scalar scan. Pattern tables and Aho–Corasick
outputs add their own space. Context output and callbacks avoid accumulating
all matches.

For a repeatable end-to-end comparison, a local release build on aarch64
searched for `a` in a single ASCII line supplied on stdin, with `--context 0`
and stdout discarded. The following elapsed times are means of two runs; they
include reading, preparation and formatting and are illustrative, not
statistical guarantees:

| Input bytes | Before checkpoints | After checkpoints |
|---:|---:|---:|
| 100,000 | 0.184 s | 0.019 s |
| 200,000 | 0.720 s | 0.038 s |
| 400,000 | 2.806 s | 0.075 s |
| 800,000 | 11.084 s | 0.163 s |

`cargo bench --bench search -- dense_columns` separately measures dense column
lookups with Criterion; it excludes initial text preparation and output.

The `--stream` search mode reads chunks of up to 64 KiB, retains at most
`max_pattern_length - 1` prior bytes, and emits only matches ending after the
retained region. This preserves cross-chunk matches without duplicates.
UTF-8 validation carries incomplete scalar bytes into the next read. Results
contain byte offsets, with no line/column/context; case-insensitive and
whole-word streaming are explicitly rejected. Algorithm preprocessing is
repeated for each chunk, and output ordering is chunk-first; `auto` selects
once based on the first read. A limit stops reading early, so unread input is
not validated. Without a limit, a later error can follow already emitted
output. Memory is bounded by the chunk, longest pattern, algorithm data and
the number of inherited Aho–Corasick outputs, not the total input length.

Supporting Unicode case conversion, word boundaries, context and line/column
in streaming mode would require carrying their additional boundary and
coordinate state across chunks. Memory mapping is not used: it would not itself
guarantee bounded resident memory, and mapping files that may be modified
externally needs careful safety and consistency handling.

## Verification strategy

All algorithms are compared against the naive implementation on exhaustive
small alphabets, deterministic inputs, property-generated byte and Unicode
inputs, and fuzz-generated inputs, with deliberately embedded duplicate
patterns and overlaps. Separate tests exercise mapping, boundaries, controlled
fragmented reads, and real CLI processes. CI checks formatting,
Clippy, tests, API documentation, a minimum 95% line-coverage gate and a
bounded fuzz run. Passing tests and coverage do not prove algorithmic
correctness or a performance advantage.

## References

- [String-searching algorithms](https://en.wikipedia.org/wiki/String-searching_algorithm)
- [Boyer–Moore string-search algorithm](https://en.wikipedia.org/wiki/Boyer%E2%80%93Moore_string-search_algorithm)
- [Unicode text segmentation (UAX #29)](https://www.unicode.org/reports/tr29/)
