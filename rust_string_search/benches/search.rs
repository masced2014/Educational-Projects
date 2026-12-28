use std::hint::black_box;
use std::ops::ControlFlow;

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use string_search::text::PreparedText;
use string_search::{Algorithm, search};

fn benchmarks(c: &mut Criterion) {
    let prose = "A quick brown fox jumps over the lazy dog. ".repeat(2048);
    let repetitive = "ACGT".repeat(22000);
    let mut group = c.benchmark_group("search");
    for (name, text, pattern) in [
        ("prose", prose.as_bytes(), b"brown fox".as_slice()),
        ("repetitive", repetitive.as_bytes(), b"ACGTACGA".as_slice()),
    ] {
        for algorithm in Algorithm::ALL {
            group.bench_with_input(
                BenchmarkId::new(name, algorithm.name()),
                &algorithm,
                |b, &a| {
                    b.iter(|| {
                        let mut count = 0usize;
                        search(black_box(text), &[black_box(pattern)], a, |_| {
                            count += 1;
                            ControlFlow::Continue(())
                        })
                        .unwrap();
                        black_box(count);
                    });
                },
            );
        }
    }
    group.finish();

    let mut group = c.benchmark_group("dense_columns");
    for size in [100_000, 200_000, 400_000, 800_000] {
        let text = "a".repeat(size);
        let prepared = PreparedText::new(&text, false, false);
        group.bench_with_input(BenchmarkId::from_parameter(size), &size, |b, &size| {
            b.iter(|| {
                for offset in 0..size {
                    black_box(prepared.line_column(black_box(offset)));
                }
            });
        });
    }
    group.finish();
}

criterion_group!(benches, benchmarks);
criterion_main!(benches);
