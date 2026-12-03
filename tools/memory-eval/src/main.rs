//! `ukma-memory-eval` — read a dataset, score this build's retrieval, write a report.
//!
//! Usage:
//!
//! ```text
//! ukma-memory-eval --format locomo --input benchmark/locomo/sample.json [--top-k 5] [--output report.json]
//! ```
//!
//! The report goes to stdout when `--output` is omitted, so it can be diffed
//! against a previous run without a temporary file.

use std::process::ExitCode;

use ukma_memory_eval::{dataset::DatasetFormat, render, run, DEFAULT_TOP_K};

fn main() -> ExitCode {
    match real_main() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn real_main() -> Result<(), String> {
    let mut format: Option<DatasetFormat> = None;
    let mut input: Option<String> = None;
    let mut output: Option<String> = None;
    let mut top_k = DEFAULT_TOP_K;

    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--format" => {
                let value = args.next().ok_or("--format needs a value")?;
                format = Some(DatasetFormat::parse(&value).ok_or_else(|| {
                    format!("unknown --format `{value}`; expected `locomo` or `longmemeval`")
                })?);
            }
            "--input" => input = Some(args.next().ok_or("--input needs a value")?),
            "--output" => output = Some(args.next().ok_or("--output needs a value")?),
            "--top-k" => {
                let value = args.next().ok_or("--top-k needs a value")?;
                top_k = value
                    .parse::<u32>()
                    .map_err(|_| format!("--top-k `{value}` is not a number"))?;
                if top_k == 0 {
                    return Err("--top-k must be at least 1".to_string());
                }
            }
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => return Err(format!("unknown argument `{other}`\n{USAGE}")),
        }
    }

    let format = format.ok_or_else(|| format!("--format is required\n{USAGE}"))?;
    let input = input.ok_or_else(|| format!("--input is required\n{USAGE}"))?;
    let text = std::fs::read_to_string(&input)
        .map_err(|error| format!("cannot read `{input}`: {error}"))?;

    let report = run(format, &input, &text, top_k).map_err(|error| error.to_string())?;
    let mut rendered = serde_json::to_string_pretty(&render(&report))
        .map_err(|error| format!("cannot render the report: {error}"))?;
    rendered.push('\n');
    match output {
        Some(path) => std::fs::write(&path, rendered)
            .map_err(|error| format!("cannot write `{path}`: {error}"))?,
        None => print!("{rendered}"),
    }
    Ok(())
}

const USAGE: &str = "\
usage: ukma-memory-eval --format <locomo|longmemeval> --input <dataset.json> [--top-k N] [--output report.json]

  --format   dataset shape
  --input    dataset file
  --top-k    results retrieved per sample (default 5)
  --output   write the report here instead of stdout";
