use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::num::NonZeroUsize;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::process::{Command as ProcessCommand, Stdio};
use std::thread;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};
use serde::Serialize;
use string_search::text::{PreparedText, lowercase};
use string_search::{Algorithm, Match, search, select_algorithm};

#[derive(Parser)]
#[command(version, about = "Explore string-search algorithms on text and PDFs")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Search for one or more literal patterns.
    Search(SearchArgs),
    /// Compare implementations using the same input and filtering.
    Benchmark(BenchmarkArgs),
    /// Explain the provisional automatic algorithm choice.
    Info(InputArgs),
}

#[derive(Args)]
struct InputArgs {
    /// One or more non-empty literal UTF-8 patterns.
    #[arg(required = true, num_args = 1..)]
    patterns: Vec<String>,
    /// UTF-8 or PDF file; use - for standard input.
    #[arg(short, long)]
    file: PathBuf,
    /// Detect .pdf files, or explicitly select text or PDF (stdin defaults to text).
    #[arg(long, value_enum, default_value = "auto")]
    input_format: InputFormat,
    /// Apply per-character Unicode lowercase mapping (not full case folding).
    #[arg(short = 'i', long)]
    ignore_case: bool,
    /// Require Unicode word boundaries at both ends of a match.
    #[arg(short = 'w', long)]
    whole_word: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum InputFormat {
    Auto,
    Text,
    Pdf,
}

impl InputArgs {
    fn is_pdf(&self) -> bool {
        match self.input_format {
            InputFormat::Text => false,
            InputFormat::Pdf => true,
            InputFormat::Auto => self
                .file
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf")),
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum AlgorithmArg {
    Auto,
    Naive,
    #[value(alias = "bm")]
    BoyerMoore,
    Horspool,
    Kmp,
    RabinKarp,
    AhoCorasick,
    Reference,
}

impl From<AlgorithmArg> for Algorithm {
    fn from(value: AlgorithmArg) -> Self {
        match value {
            AlgorithmArg::Auto => Self::Auto,
            AlgorithmArg::Naive => Self::Naive,
            AlgorithmArg::BoyerMoore => Self::BoyerMoore,
            AlgorithmArg::Horspool => Self::Horspool,
            AlgorithmArg::Kmp => Self::Kmp,
            AlgorithmArg::RabinKarp => Self::RabinKarp,
            AlgorithmArg::AhoCorasick => Self::AhoCorasick,
            AlgorithmArg::Reference => Self::Reference,
        }
    }
}

#[derive(Args)]
struct SearchArgs {
    #[command(flatten)]
    input: InputArgs,
    /// Algorithm to use.
    #[arg(short, long, value_enum, default_value = "auto")]
    algorithm: AlgorithmArg,
    /// Print only the total number of matches.
    #[arg(long, conflicts_with = "limit")]
    count: bool,
    /// Emit one JSON object per line.
    #[arg(long)]
    json: bool,
    /// Maximum number of matches to output.
    #[arg(long)]
    limit: Option<NonZeroUsize>,
    /// Unicode scalar values of context on each side.
    #[arg(long, conflicts_with = "stream")]
    context: Option<usize>,
    /// Search with bounded input memory, returning byte offsets rather than line/context.
    #[arg(long, conflicts_with_all = ["ignore_case", "whole_word"])]
    stream: bool,
}

#[derive(Args)]
struct BenchmarkArgs {
    #[command(flatten)]
    input: InputArgs,
    /// Number of timed repetitions for each algorithm.
    #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u32).range(1..))]
    iterations: u32,
    /// Algorithms to compare; defaults to all implementations.
    #[arg(long, value_enum, value_delimiter = ',', num_args = 1..)]
    algorithms: Vec<AlgorithmArg>,
}

#[derive(Serialize)]
struct OutputMatch<'a> {
    pattern_index: usize,
    pattern: &'a str,
    start_byte: usize,
    end_byte: usize,
    line: usize,
    column: usize,
    context: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    page: Option<usize>,
}

struct InputText {
    text: String,
    page_starts: Option<Vec<usize>>,
}

impl InputText {
    fn page_at(&self, offset: usize) -> Option<usize> {
        self.page_starts
            .as_ref()
            .map(|starts| starts.partition_point(|&start| start <= offset))
    }
}

fn read_input(input: &InputArgs) -> Result<InputText> {
    let path = &input.file;
    let mut bytes = Vec::new();
    if path.as_os_str() == "-" {
        io::stdin()
            .lock()
            .read_to_end(&mut bytes)
            .context("reading standard input")?;
    } else {
        bytes = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    }
    if !input.is_pdf() {
        let text = String::from_utf8(bytes)
            .with_context(|| format!("{} is not valid UTF-8", path.display()))?;
        return Ok(InputText {
            text,
            page_starts: None,
        });
    }

    let mut child = ProcessCommand::new("pdftotext")
        .args(["-enc", "UTF-8", "-", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("starting pdftotext (install Poppler utilities for PDF support)")?;
    let mut stdin = child.stdin.take().context("opening pdftotext stdin")?;
    let writer = thread::spawn(move || stdin.write_all(&bytes));
    let result = child.wait_with_output().context("running pdftotext");
    let written = writer
        .join()
        .map_err(|_| anyhow::anyhow!("pdftotext input writer panicked"))?;
    let result = result?;
    let diagnostics = String::from_utf8_lossy(&result.stderr);
    if !result.status.success() {
        bail!(
            "extracting PDF {} failed ({}): {}",
            path.display(),
            result.status,
            diagnostics.trim()
        );
    }
    written.context("writing PDF to pdftotext")?;
    if !diagnostics.trim().is_empty() {
        eprintln!("pdftotext: {}", diagnostics.trim());
    }
    let extracted = String::from_utf8(result.stdout).context("pdftotext returned invalid UTF-8")?;
    if !extracted.ends_with('\x0c') {
        bail!("pdftotext output has no final page separator");
    }
    let mut text = String::new();
    let mut starts = Vec::new();
    let mut has_text = false;
    for page_text in extracted.split_terminator('\x0c') {
        if !starts.is_empty() {
            text.push_str("\n\x0c\n");
        }
        starts.push(text.len());
        has_text |= !page_text.trim().is_empty();
        text.push_str(page_text);
    }
    if !has_text {
        eprintln!(
            "warning: {} contains no extractable text; scanned PDFs require OCR",
            path.display()
        );
    }
    Ok(InputText {
        text,
        page_starts: Some(starts),
    })
}

fn prepare_patterns(input: &InputArgs) -> Result<Vec<String>> {
    if input.patterns.iter().any(String::is_empty) {
        bail!("patterns must not be empty");
    }
    Ok(input
        .patterns
        .iter()
        .map(|p| {
            if input.ignore_case {
                lowercase(p)
            } else {
                p.clone()
            }
        })
        .collect())
}

fn run_search(args: SearchArgs) -> Result<()> {
    let patterns = prepare_patterns(&args.input)?;
    let refs: Vec<&[u8]> = patterns.iter().map(|p| p.as_bytes()).collect();
    if args.stream {
        if args.input.is_pdf() {
            bail!("--stream does not support PDF input");
        }
        return run_stream_search(&args, &refs);
    }
    let original = read_input(&args.input)?;
    let text = PreparedText::new(
        &original.text,
        args.input.ignore_case,
        args.input.whole_word,
    );
    let stdout = io::stdout();
    let mut output = io::BufWriter::new(stdout.lock());
    let mut count = 0usize;
    let mut error: Option<anyhow::Error> = None;
    search(text.bytes(), &refs, args.algorithm.into(), |candidate| {
        let Some(found) = text.original_match(candidate) else {
            return ControlFlow::Continue(());
        };
        count += 1;
        if !args.count {
            let (line, column) = text.line_column(found.start);
            let record = OutputMatch {
                pattern_index: found.pattern_index,
                pattern: &args.input.patterns[found.pattern_index],
                start_byte: found.start,
                end_byte: found.end,
                line,
                column,
                context: text.context(found, args.context.unwrap_or(40)),
                page: original.page_at(found.start),
            };
            let result = if args.json {
                serde_json::to_writer(&mut output, &record)
                    .map_err(anyhow::Error::from)
                    .and_then(|_| writeln!(output).map_err(anyhow::Error::from))
            } else {
                (|| -> Result<()> {
                    if let Some(page) = record.page {
                        write!(output, "page {page} ")?;
                    }
                    writeln!(
                        output,
                        "{}:{} bytes {}..{} pattern[{}]={:?} context={:?}",
                        line,
                        column,
                        found.start,
                        found.end,
                        found.pattern_index,
                        record.pattern,
                        record.context
                    )?;
                    Ok(())
                })()
            };
            if let Err(err) = result {
                error = Some(err);
                return ControlFlow::Break(());
            }
        }
        if args.limit.is_some_and(|limit| count >= limit.get()) {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    })?;
    if let Some(err) = error {
        return Err(err.context("writing output"));
    }
    if args.count {
        if args.json {
            writeln!(output, "{{\"count\":{count}}}")?;
        } else {
            writeln!(output, "{count}")?;
        }
    }
    output.flush().context("flushing output")?;
    Ok(())
}

#[derive(Serialize)]
struct StreamMatch<'a> {
    pattern_index: usize,
    pattern: &'a str,
    start_byte: u64,
    end_byte: u64,
}

fn run_stream_search(args: &SearchArgs, patterns: &[&[u8]]) -> Result<()> {
    let input: Box<dyn Read> = if args.input.file.as_os_str() == "-" {
        Box::new(io::stdin())
    } else {
        Box::new(
            File::open(&args.input.file)
                .with_context(|| format!("opening {}", args.input.file.display()))?,
        )
    };
    let output = io::BufWriter::new(io::stdout().lock());
    search_stream(args, patterns, input, output)
}

fn search_stream(
    args: &SearchArgs,
    patterns: &[&[u8]],
    mut input: impl Read,
    mut output: impl Write,
) -> Result<()> {
    let mut buffer = vec![0u8; 64 * 1024];
    let mut window = Vec::new();
    let mut utf8 = Vec::with_capacity(buffer.len() + 4);
    let mut base = 0u64;
    let mut count = 0u64;
    let max_pattern = patterns
        .iter()
        .map(|pattern| pattern.len())
        .max()
        .unwrap_or(1);
    let mut choice: Algorithm = args.algorithm.into();
    let mut selected = false;
    loop {
        let length = input.read(&mut buffer).context("reading input")?;
        if length == 0 {
            if !utf8.is_empty() {
                bail!("{} is not valid UTF-8", args.input.file.display());
            }
            break;
        }
        utf8.extend_from_slice(&buffer[..length]);
        match std::str::from_utf8(&utf8) {
            Ok(_) => utf8.clear(),
            Err(error) if error.error_len().is_none() => {
                let valid = error.valid_up_to();
                utf8.drain(..valid);
            }
            Err(_) => bail!("{} is not valid UTF-8", args.input.file.display()),
        }
        let previous = window.len();
        window.extend_from_slice(&buffer[..length]);
        if !selected {
            if choice == Algorithm::Auto {
                choice = select_algorithm(&window, patterns);
            }
            selected = true;
        }
        let mut error: Option<anyhow::Error> = None;
        let mut stopped = false;
        search(&window, patterns, choice, |found| {
            if found.end <= previous {
                return ControlFlow::Continue(());
            }
            count += 1;
            if !args.count {
                let record = StreamMatch {
                    pattern_index: found.pattern_index,
                    pattern: &args.input.patterns[found.pattern_index],
                    start_byte: base + found.start as u64,
                    end_byte: base + found.end as u64,
                };
                let result = if args.json {
                    serde_json::to_writer(&mut output, &record)
                        .map_err(anyhow::Error::from)
                        .and_then(|_| writeln!(output).map_err(anyhow::Error::from))
                } else {
                    writeln!(
                        output,
                        "bytes {}..{} pattern[{}]={:?}",
                        record.start_byte, record.end_byte, record.pattern_index, record.pattern
                    )
                    .map_err(anyhow::Error::from)
                };
                if let Err(err) = result {
                    error = Some(err);
                    return ControlFlow::Break(());
                }
            }
            if args.limit.is_some_and(|limit| count >= limit.get() as u64) {
                stopped = true;
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })?;
        if let Some(err) = error {
            return Err(err.context("writing output"));
        }
        if stopped {
            break;
        }
        let discard = window.len().saturating_sub(max_pattern - 1);
        window.drain(..discard);
        base = base
            .checked_add(discard as u64)
            .context("input is too large")?;
    }
    if args.count {
        if args.json {
            writeln!(output, "{{\"count\":{count}}}")?;
        } else {
            writeln!(output, "{count}")?;
        }
    }
    output.flush().context("flushing output")?;
    Ok(())
}

fn run_benchmark(args: BenchmarkArgs) -> Result<()> {
    let patterns = prepare_patterns(&args.input)?;
    let refs: Vec<&[u8]> = patterns.iter().map(|p| p.as_bytes()).collect();
    let original = read_input(&args.input)?;
    let text = PreparedText::new(
        &original.text,
        args.input.ignore_case,
        args.input.whole_word,
    );
    let algorithms: Vec<Algorithm> = if args.algorithms.is_empty() {
        Algorithm::ALL.to_vec()
    } else {
        args.algorithms.into_iter().map(Into::into).collect()
    };
    let mut out = io::BufWriter::new(io::stdout().lock());
    writeln!(
        out,
        "algorithm\tmatches\tmean_ms ({} iterations)",
        args.iterations
    )?;
    let mut expected = None;
    for algorithm in algorithms {
        let started = Instant::now();
        let mut count = 0;
        for _ in 0..args.iterations {
            count = 0usize;
            search(text.bytes(), &refs, algorithm, |candidate: Match| {
                if text.original_match(candidate).is_some() {
                    count += 1;
                }
                ControlFlow::Continue(())
            })?;
            std::hint::black_box(count);
        }
        let mean = started.elapsed().as_secs_f64() * 1000.0 / f64::from(args.iterations);
        if expected.is_some_and(|previous| previous != count) {
            bail!(
                "algorithm {} produced a different match count",
                algorithm.name()
            );
        }
        expected = Some(count);
        writeln!(out, "{}\t{}\t{mean:.3}", algorithm.name(), count)?;
    }
    out.flush()?;
    Ok(())
}

fn run_info(input: InputArgs) -> Result<()> {
    let patterns = prepare_patterns(&input)?;
    let refs: Vec<&[u8]> = patterns.iter().map(|p| p.as_bytes()).collect();
    let original = read_input(&input)?;
    let text = PreparedText::new(&original.text, input.ignore_case, input.whole_word);
    let sample = &text.bytes()[..text.bytes().len().min(64 * 1024)];
    let mut seen = [false; 256];
    for &byte in sample {
        seen[byte as usize] = true;
    }
    let distinct = seen.iter().filter(|&&b| b).count();
    let choice = select_algorithm(text.bytes(), &refs);
    let reason = if refs.len() > 1 {
        "multiple patterns"
    } else if refs[0].len() <= 3 {
        "pattern is at most 3 bytes"
    } else if distinct <= 8 {
        "sample contains at most 8 distinct bytes"
    } else {
        "single longer pattern and diverse sample"
    };
    let mut out = io::BufWriter::new(io::stdout().lock());
    writeln!(
        out,
        "text bytes: {}\nsearch bytes: {}\npatterns: {}\nsample bytes: {}\ndistinct sample bytes: {}\nauto: {} ({reason})",
        original.text.len(),
        text.bytes().len(),
        refs.len(),
        sample.len(),
        distinct,
        choice.name()
    )?;
    out.flush()?;
    Ok(())
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Search(args) => run_search(args),
        Command::Benchmark(args) => run_benchmark(args),
        Command::Info(args) => run_info(args),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FragmentedReader<'a> {
        remaining: &'a [u8],
        widths: &'a [usize],
        next: usize,
    }

    impl Read for FragmentedReader<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let width = self.widths[self.next % self.widths.len()];
            self.next += 1;
            let count = width.min(buf.len()).min(self.remaining.len());
            buf[..count].copy_from_slice(&self.remaining[..count]);
            self.remaining = &self.remaining[count..];
            Ok(count)
        }
    }

    #[test]
    fn fragmented_streams_match_naive_for_all_algorithms() {
        let text = "ébanana🙂bananaaaébanana";
        let patterns = ["ana", "banana", "ana", "🙂b", "aa", "é"];
        let refs: Vec<&[u8]> = patterns.iter().map(|pattern| pattern.as_bytes()).collect();
        let mut expected = Vec::new();
        search(text.as_bytes(), &refs, Algorithm::Naive, |found| {
            expected.push((found.pattern_index, found.start, found.end));
            ControlFlow::Continue(())
        })
        .unwrap();
        expected.sort_unstable();
        for widths in [&[1][..], &[2, 1, 3][..], &[7, 4, 1, 10][..]] {
            for algorithm in Algorithm::ALL.into_iter().chain([Algorithm::Auto]) {
                let mut argv = vec![
                    "search",
                    "-f",
                    "-",
                    "--stream",
                    "--json",
                    "--algorithm",
                    algorithm.name(),
                ];
                argv.extend(patterns);
                let Command::Search(args) =
                    Cli::try_parse_from(std::iter::once("test").chain(argv))
                        .unwrap()
                        .command
                else {
                    unreachable!();
                };
                let reader = FragmentedReader {
                    remaining: text.as_bytes(),
                    widths,
                    next: 0,
                };
                let mut output = Vec::new();
                search_stream(&args, &refs, reader, &mut output).unwrap();
                let mut found: Vec<_> = String::from_utf8(output)
                    .unwrap()
                    .lines()
                    .map(|line| {
                        let record: serde_json::Value = serde_json::from_str(line).unwrap();
                        (
                            record["pattern_index"].as_u64().unwrap() as usize,
                            record["start_byte"].as_u64().unwrap() as usize,
                            record["end_byte"].as_u64().unwrap() as usize,
                        )
                    })
                    .collect();
                found.sort_unstable();
                assert_eq!(found, expected, "{algorithm:?} widths={widths:?}");
            }
        }
    }
}
