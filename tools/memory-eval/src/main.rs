//! `ukma-memory-eval` — read a dataset, score this build's retrieval, write a report.
//!
//! Usage:
//!
//! ```text
//! ukma-memory-eval --format locomo --input benchmark/locomo/sample.json [--top-k 5] [--output report.json] [--judge]
//! ```
//!
//! The report goes to stdout when `--output` is omitted, so it can be diffed
//! against a previous run without a temporary file.
//!
//! `--judge` (S11-S07) enables the LLM judge arm through the S11-S01 wiring:
//! the process-wide `LlmRuntime` built from `UKMA_LLM_*`. An unconfigured
//! runtime is a named refusal — the judge never runs on a fallback model —
//! and an enabled run's disclosure names the judge model + version.

use std::process::ExitCode;

use ukma_memory_eval::{
    dataset::DatasetFormat, embedding::EmbeddingArm, judge::JudgeArm, render, run_with,
    DEFAULT_TOP_K,
};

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
    let mut judge = false;
    let mut embedding_name: Option<String> = None;
    let mut embedding_dir: Option<String> = None;

    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--format" => {
                let value = args.next().ok_or("--format needs a value")?;
                format = Some(DatasetFormat::parse(&value).ok_or_else(|| {
                    format!(
                        "unknown --format `{value}`; expected `locomo`, `longmemeval`, or `tau2`"
                    )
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
            "--judge" => {
                judge = true;
            }
            "--embedding" => {
                embedding_name = Some(args.next().ok_or("--embedding needs a value")?);
            }
            "--embedding-dir" => {
                embedding_dir = Some(args.next().ok_or("--embedding-dir needs a value")?);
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

    // The embedding arm fails closed, by name: a run that asked for a vector
    // channel and cannot load one exits 1 rather than printing a report whose
    // channel would be a lie (same rule as the judge arm).
    let embedding = match embedding_name.as_deref() {
        None => None,
        Some(name) => Some(EmbeddingArm::from_options(name, embedding_dir.as_deref())?),
    };
    let judge_arm = if judge {
        // S11-S01 wiring: the judge arm reaches the LLM only through the
        // composition-layer runtime. Unconfigured is a named refusal (never
        // a fallback model), so a reported judge number is always a real one.
        Some(JudgeArm::from_env()?)
    } else {
        None
    };
    let report = run_with(
        format,
        &input,
        &text,
        top_k,
        judge_arm.as_ref(),
        embedding.as_ref(),
    )
    .map_err(|error| error.to_string())?;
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
usage: ukma-memory-eval --format <locomo|longmemeval|tau2> --input <dataset.json> [--top-k N] [--output report.json] [--judge] [--embedding static [--embedding-dir DIR]]

  --format   dataset shape
  --input    dataset file
  --top-k    results retrieved per sample (default 5)
  --output   write the report here instead of stdout
  --judge    enable the LLM judge arm (S11-S07 wiring; refuses, naming the
             missing UKMA_LLM_* variables, when the runtime is unwired)
  --embedding  enable the vector channel (`static` = model2vec; refuses,
             naming the missing model directory, when none is provisioned)
  --embedding-dir  model directory override (else CODEGRAPH_STATIC_MODEL,
             else ~/.codegraph/static_models/jina-code-static-256)";
