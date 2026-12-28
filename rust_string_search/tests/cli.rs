use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

fn command() -> Command {
    Command::new(env!("CARGO_BIN_EXE_rust-string-search"))
}

#[test]
fn search_json_limit_and_count() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("text.txt");
    fs::write(&file, "Hello hello\nhEllo!").unwrap();
    let out = command()
        .args(["search", "hello", "-f"])
        .arg(&file)
        .args(["--ignore-case", "--whole-word", "--json", "--limit", "2"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lines: Vec<serde_json::Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["start_byte"], 0);
    assert_eq!(lines[1]["start_byte"], 6);

    let out = command()
        .args(["search", "hello", "-f"])
        .arg(&file)
        .args(["-i", "--count", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()["count"],
        3
    );
}

#[test]
fn multi_pattern_info_and_benchmark() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("text.txt");
    fs::write(&file, "banana bandana").unwrap();
    let out = command()
        .args(["info", "ana", "ban", "-f"])
        .arg(&file)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .contains("aho-corasick")
    );
    let out = command()
        .args(["benchmark", "ana", "ban", "-f"])
        .arg(&file)
        .args(["--iterations", "1"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8(out.stdout).unwrap().lines().count(), 8);
}

#[test]
fn reports_invalid_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("invalid");
    fs::write(&file, [0xff]).unwrap();
    let out = command()
        .args(["search", "word", "-f"])
        .arg(&file)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not valid UTF-8"));
    let out = command()
        .args(["search", "", "-f"])
        .arg(&file)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("empty"));
}

#[test]
fn each_algorithm_and_human_output() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("text.txt");
    fs::write(&file, "banana catfish cat").unwrap();
    for algorithm in [
        "auto",
        "naive",
        "boyer-moore",
        "horspool",
        "kmp",
        "rabin-karp",
        "aho-corasick",
        "reference",
    ] {
        let out = command()
            .args(["search", "ana", "-f"])
            .arg(&file)
            .args(["--algorithm", algorithm, "--context", "0"])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{algorithm}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let output = String::from_utf8(out.stdout).unwrap();
        assert_eq!(output.lines().count(), 2, "{algorithm}");
        assert!(output.contains("1:2 bytes 1..4"));
        assert!(output.contains("context=\"ana\""));
    }
    let out = command()
        .args(["search", "cat", "-f"])
        .arg(&file)
        .args(["--whole-word", "--count"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(out.stdout, b"1\n");
}

#[test]
fn stdin_info_and_selected_benchmark() {
    let mut child = command()
        .args(["search", "cat", "-f", "-", "--count"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"cat cat").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert_eq!(out.stdout, b"2\n");

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("text.txt");
    fs::write(&file, "ACGTACGT").unwrap();
    for (pattern, reason) in [("A", "at most 3"), ("ACGT", "at most 8")] {
        let out = command()
            .args(["info", pattern, "-f"])
            .arg(&file)
            .output()
            .unwrap();
        assert!(out.status.success());
        assert!(String::from_utf8(out.stdout).unwrap().contains(reason));
    }
    fs::write(&file, "A varied sample containing many letters").unwrap();
    let out = command()
        .args(["info", "sample", "-f"])
        .arg(&file)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .contains("diverse sample")
    );

    let out = command()
        .args(["benchmark", "sample", "-f"])
        .arg(&file)
        .args(["--algorithms", "auto,kmp", "--iterations", "1"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8(out.stdout).unwrap().lines().count(), 3);
}

#[test]
fn rejects_zero_limit_and_missing_file() {
    let out = command()
        .args(["search", "a", "-f", "missing", "--limit", "0"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let out = command()
        .args(["search", "a", "-f", "nonexistent-file"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("reading"));
}

#[test]
fn streaming_matches_chunk_boundaries_and_regular_search() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("large.txt");
    let text = format!("{}éCATéCAT", "x".repeat(65535));
    fs::write(&file, text).unwrap();
    for algorithm in [
        "naive",
        "boyer-moore",
        "horspool",
        "kmp",
        "rabin-karp",
        "aho-corasick",
        "reference",
        "auto",
    ] {
        let run = |streaming: bool| {
            let mut cmd = command();
            cmd.args(["search", "éC", "CAT", "ATé", "-f"])
                .arg(&file)
                .args(["--algorithm", algorithm, "--json"]);
            if streaming {
                cmd.arg("--stream");
            }
            let out = cmd.output().unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let mut matches: Vec<_> = String::from_utf8(out.stdout)
                .unwrap()
                .lines()
                .map(|line| {
                    let record: serde_json::Value = serde_json::from_str(line).unwrap();
                    (
                        record["pattern_index"].as_u64().unwrap(),
                        record["start_byte"].as_u64().unwrap(),
                        record["end_byte"].as_u64().unwrap(),
                    )
                })
                .collect();
            matches.sort_unstable();
            matches
        };
        assert_eq!(run(true), run(false), "{algorithm}");
        assert_eq!(run(true).len(), 5);
    }
}

#[test]
fn streaming_count_limit_invalid_utf8_and_conflicts() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("text.txt");
    fs::write(&file, format!("{}aaaa", "x".repeat(65534))).unwrap();
    let out = command()
        .args(["search", "aa", "-f"])
        .arg(&file)
        .args(["--stream", "--count", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()["count"],
        3
    );
    let out = command()
        .args(["search", "aa", "-f"])
        .arg(&file)
        .args(["--stream", "--limit", "1"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8(out.stdout).unwrap().lines().count(), 1);
    for option in ["--ignore-case", "--whole-word", "--context"] {
        let out = command()
            .args(["search", "a", "-f"])
            .arg(&file)
            .args(["--stream", option, "1"])
            .output()
            .unwrap();
        assert!(!out.status.success(), "{option}");
    }

    fs::write(&file, [b'a', 0xff]).unwrap();
    let out = command()
        .args(["search", "a", "-f"])
        .arg(&file)
        .args(["--stream", "--count"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not valid UTF-8"));
    fs::write(&file, [b'a', 0xc3]).unwrap();
    let out = command()
        .args(["search", "a", "-f"])
        .arg(&file)
        .args(["--stream", "--count"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not valid UTF-8"));
}

#[test]
fn streaming_handles_patterns_longer_than_a_chunk_and_stdin() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("long-pattern.txt");
    let pattern = "p".repeat(65_537);
    fs::write(&file, "p".repeat(65_538)).unwrap();
    for algorithm in ["kmp", "aho-corasick", "reference"] {
        let out = command()
            .arg("search")
            .arg(&pattern)
            .arg("-f")
            .arg(&file)
            .args(["--stream", "--count", "--algorithm", algorithm])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, b"2\n", "{algorithm}");
    }

    let mut child = command()
        .args(["search", "ana", "-f", "-", "--stream", "--count"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"banana").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert_eq!(out.stdout, b"2\n");
}

#[test]
fn multi_pattern_columns_work_when_matches_are_out_of_order() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("long-line.txt");
    fs::write(
        &file,
        format!("{}early{}late", "é".repeat(300), "x".repeat(260)),
    )
    .unwrap();
    let out = command()
        .args(["search", "late", "early", "-f"])
        .arg(&file)
        .args(["--algorithm", "kmp", "--json", "--context", "0"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let records: Vec<serde_json::Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["column"], 566);
    assert_eq!(records[1]["column"], 301);
}
