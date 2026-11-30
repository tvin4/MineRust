//! `trace-dump`: decode recorded proxy JSONL traces by packet name.
//!
//! This is the tool the scenario runner uses instead of hand-decoding base64
//! in PowerShell (see `problems.md`, step 26b). It never invents bytes: a
//! packet without a codec prints as hex plus its length.
//!
//! ```text
//! trace-dump <proxy-conn.jsonl>... [--packet <name>[,<name>...]]...
//!            [--dir sb|cb] [--fields] [--json|--csv]
//!            [--from-ms <ms>] [--to-ms <ms>] [--raw] [--list-names]
//! ```
//!
//! `--packet` may repeat and accepts a comma-separated list. `--dir sb` keeps
//! `serverbound`, `--dir cb` keeps `clientbound`. `--fields` decodes the
//! payload; without it rows show only `seq/ms/dir/state/name/len`.

use std::process::ExitCode;

use parity::dump::{read_rows, run, DumpError, DumpOptions, Output};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print_usage();
        return if args.is_empty() {
            ExitCode::from(2)
        } else {
            ExitCode::SUCCESS
        };
    }
    match execute(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("trace-dump: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Runs one command described by the raw arguments.
fn execute(args: &[String]) -> Result<(), DumpError> {
    if has_flag(args, "--list-names") {
        return list_names(args);
    }
    let files = files(args);
    if files.is_empty() {
        print_usage();
        return Ok(());
    }
    let options = DumpOptions {
        names: packet_names(args),
        direction: match argument(args, "--dir") {
            Some(value) if value == "sb" || value == "serverbound" => {
                Some("serverbound".to_owned())
            }
            Some(value) if value == "cb" || value == "clientbound" => {
                Some("clientbound".to_owned())
            }
            Some(other) => {
                eprintln!("trace-dump: --dir must be sb|cb, got {other}");
                std::process::exit(2);
            }
            None => None,
        },
        from_ms: number(args, "--from-ms"),
        to_ms: number(args, "--to-ms"),
        fields: has_flag(args, "--fields"),
        raw: has_flag(args, "--raw"),
        output: if has_flag(args, "--json") {
            Output::Json
        } else if has_flag(args, "--csv") {
            Output::Csv
        } else {
            Output::Text
        },
    };
    let output = run(&files, &options)?;
    print!("{output}");
    Ok(())
}

/// Prints every packet name of the inputs with its row count.
fn list_names(args: &[String]) -> Result<(), DumpError> {
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for file in files(args) {
        for row in read_rows(std::path::Path::new(&file))? {
            *counts.entry(row.name).or_default() += 1;
        }
    }
    for (name, count) in counts {
        println!("{count}\t{name}");
    }
    Ok(())
}

/// Positional file arguments, excluding values that belong to `--flag value`.
fn files(args: &[String]) -> Vec<String> {
    let mut result = Vec::new();
    let mut skip = false;
    for arg in args {
        if skip {
            skip = false;
            continue;
        }
        if let Some(flag) = arg.strip_prefix("--") {
            // Flags with a value consume the next argument; boolean flags do
            // not. `--packet` is the only repeatable value flag here, and a
            // comma list stays in one argument.
            if matches!(flag, "packet" | "dir" | "from-ms" | "to-ms") {
                skip = true;
            }
            continue;
        }
        result.push(arg.clone());
    }
    result
}

/// Every `--packet` value, split on commas, in order.
fn packet_names(args: &[String]) -> Vec<String> {
    let mut names = Vec::new();
    let mut expect = false;
    for arg in args {
        if expect {
            names.extend(
                arg.split(',')
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned),
            );
            expect = false;
        } else if arg == "--packet" {
            expect = true;
        }
    }
    names
}

/// Value of `--flag value`.
fn argument(args: &[String], flag: &str) -> Option<String> {
    let index = args.iter().position(|arg| arg == flag)?;
    args.get(index + 1).cloned()
}

/// Parses a numeric value of `--flag number`.
fn number(args: &[String], flag: &str) -> Option<f64> {
    let value = argument(args, flag)?;
    match value.parse() {
        Ok(number) => Some(number),
        Err(_) => {
            eprintln!("trace-dump: {flag} expects a number, got {value}");
            std::process::exit(2);
        }
    }
}

/// Whether a boolean flag is present.
fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|arg| arg == flag)
}

/// Prints the command synopsis.
fn print_usage() {
    eprintln!(
        "usage: trace-dump <proxy-conn.jsonl>... [--packet <name>[,<name>...]]... \
         [--dir sb|cb] [--fields] [--json|--csv] [--from-ms <ms>] [--to-ms <ms>] \
         [--raw] [--list-names]"
    );
}
