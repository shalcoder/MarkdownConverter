mod models;
mod pipeline;
mod protocol;

use models::DOCLING_UNAVAILABLE_MSG;
use protocol::{
    conversion_result, emit_json, is_supported_engine, write_markdown_exclusive, BatchInputLine,
    CheckOutput, WriteOutcome,
};
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Debug, Default)]
struct CliArgs {
    engine: Option<String>,
    check: bool,
    batch: bool,
    input: Option<PathBuf>,
    output: Option<PathBuf>,
    models_dir: Option<PathBuf>,
    help: bool,
}

fn parse_args<I: IntoIterator<Item = String>>(iter: I) -> Result<CliArgs, String> {
    let mut args = CliArgs::default();
    let mut it = iter.into_iter();
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--help" | "-h" => args.help = true,
            "--check" => args.check = true,
            "--batch" => args.batch = true,
            "--engine" => {
                let value = it
                    .next()
                    .ok_or_else(|| "Missing value for --engine".to_string())?;
                args.engine = Some(value);
            }
            "--input" => {
                let value = it
                    .next()
                    .ok_or_else(|| "Missing value for --input".to_string())?;
                args.input = Some(PathBuf::from(value));
            }
            "--output" => {
                let value = it
                    .next()
                    .ok_or_else(|| "Missing value for --output".to_string())?;
                args.output = Some(PathBuf::from(value));
            }
            "--models-dir" => {
                let value = it
                    .next()
                    .ok_or_else(|| "Missing value for --models-dir".to_string())?;
                args.models_dir = Some(PathBuf::from(value));
            }
            other => return Err(format!("Unknown argument: {other}")),
        }
    }
    Ok(args)
}

fn print_usage() {
    eprintln!(
        "markdownconverter-ml v{}\n\
         Optional zero-Python pure-Rust OCR sidecar (ocrs + rten + pdf_oxide).\n\n\
         Usage:\n\
           markdownconverter-ml --check --engine <rapidocr-rs|docling-rs> [--models-dir <dir>]\n\
           markdownconverter-ml --engine <rapidocr-rs|docling-rs> --input <src> --output <dst> [--models-dir <dir>]\n\
           markdownconverter-ml --batch --engine <rapidocr-rs|docling-rs> [--models-dir <dir>]",
        env!("CARGO_PKG_VERSION")
    );
}

fn run_check(engine: &str, models_dir: &Path) -> ExitCode {
    if !is_supported_engine(engine) {
        emit_json(&CheckOutput {
            engine: engine.to_string(),
            available: false,
            version: None,
            error: Some(format!("Unsupported engine: {engine}")),
        });
        return ExitCode::SUCCESS;
    }

    if engine == "docling-rs" {
        emit_json(&CheckOutput {
            engine: engine.to_string(),
            available: false,
            version: None,
            error: Some(DOCLING_UNAVAILABLE_MSG.to_string()),
        });
        return ExitCode::SUCCESS;
    }

    let status = models::check_models(engine, models_dir);
    if status.is_ready() {
        emit_json(&CheckOutput {
            engine: engine.to_string(),
            available: true,
            version: Some(env!("CARGO_PKG_VERSION").to_string()),
            error: None,
        });
    } else {
        emit_json(&CheckOutput {
            engine: engine.to_string(),
            available: false,
            version: None,
            error: Some(status.missing_summary()),
        });
    }
    ExitCode::SUCCESS
}

fn ensure_engine_ready(engine: &str, models_dir: &Path) -> Result<(), String> {
    if engine == "docling-rs" {
        return Err(DOCLING_UNAVAILABLE_MSG.to_string());
    }
    let status = models::check_models(engine, models_dir);
    if !status.is_ready() {
        return Err(status.missing_summary());
    }
    Ok(())
}

fn convert_one(engine: &str, source: &Path, destination: &Path, models_dir: &Path) -> (&'static str, String) {
    if destination.exists() {
        return ("skipped", "Markdown file already exists".to_string());
    }

    match pipeline::run_conversion(engine, source, models_dir) {
        Ok(markdown) => match write_markdown_exclusive(destination, &markdown) {
            Ok(WriteOutcome::Converted) => ("converted", destination.display().to_string()),
            Ok(WriteOutcome::Skipped) => ("skipped", "Markdown file already exists".to_string()),
            Err(err) => ("failed", err),
        },
        Err(err) => ("failed", err),
    }
}

fn run_single(engine: &str, source: &Path, destination: &Path, models_dir: &Path) -> ExitCode {
    let source_str = source.display().to_string();
    let dst_str = destination.display().to_string();
    if let Err(reason) = ensure_engine_ready(engine, models_dir) {
        emit_json(&conversion_result(
            "failed",
            engine,
            &source_str,
            &dst_str,
            format!("Engine '{engine}' is not available: {reason}"),
        ));
        return ExitCode::from(2);
    }

    let (status, details) = convert_one(engine, source, destination, models_dir);
    emit_json(&conversion_result(status, engine, &source_str, &dst_str, details));
    if status == "failed" {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn run_batch(engine: &str, models_dir: &Path) -> ExitCode {
    if let Err(reason) = ensure_engine_ready(engine, models_dir) {
        eprintln!("Engine '{engine}' is not available: {reason}");
        return ExitCode::from(2);
    }

    let mut any_failed = false;
    let stdin = io::stdin().lock();
    for line_result in stdin.lines() {
        let raw = match line_result {
            Ok(line) => line,
            Err(err) => {
                any_failed = true;
                emit_json(&conversion_result(
                    "failed",
                    engine,
                    "",
                    "",
                    format!("Failed to read stdin: {err}"),
                ));
                break;
            }
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let item: BatchInputLine = match serde_json::from_str(trimmed) {
            Ok(parsed) => parsed,
            Err(err) => {
                any_failed = true;
                emit_json(&conversion_result(
                    "failed",
                    engine,
                    "",
                    "",
                    format!("Invalid JSON input line: {err}"),
                ));
                continue;
            }
        };
        if item.source.is_empty() || item.destination.is_empty() {
            any_failed = true;
            emit_json(&conversion_result(
                "failed",
                engine,
                &item.source,
                &item.destination,
                "Batch item must include non-empty string 'source' and 'destination' fields",
            ));
            continue;
        }
        let (status, details) = convert_one(
            engine,
            Path::new(&item.source),
            Path::new(&item.destination),
            models_dir,
        );
        if status == "failed" {
            any_failed = true;
        }
        emit_json(&conversion_result(
            status,
            engine,
            &item.source,
            &item.destination,
            details,
        ));
    }

    if any_failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(parsed) => parsed,
        Err(err) => {
            eprintln!("error: {err}");
            print_usage();
            return ExitCode::from(2);
        }
    };

    if args.help {
        print_usage();
        return ExitCode::SUCCESS;
    }

    let Some(engine) = args.engine.as_deref() else {
        eprintln!("error: --engine is required");
        print_usage();
        return ExitCode::from(2);
    };

    let models_dir = models::resolve_models_dir(args.models_dir.as_deref());
    let has_io = args.input.is_some() || args.output.is_some();

    if args.check {
        if args.batch || has_io {
            eprintln!("error: --check cannot be combined with --batch, --input, or --output");
            return ExitCode::from(2);
        }
        return run_check(engine, &models_dir);
    }

    if !is_supported_engine(engine) {
        eprintln!("error: unsupported engine '{engine}'. Expected rapidocr-rs or docling-rs.");
        return ExitCode::from(2);
    }

    if args.batch {
        if has_io {
            eprintln!("error: --batch cannot be combined with --input or --output");
            return ExitCode::from(2);
        }
        return run_batch(engine, &models_dir);
    }

    match (args.input.as_deref(), args.output.as_deref()) {
        (Some(input), Some(output)) => run_single(engine, input, output, &models_dir),
        _ => {
            eprintln!("error: single-file mode requires both --input and --output (or use --check / --batch)");
            ExitCode::from(2)
        }
    }
}
