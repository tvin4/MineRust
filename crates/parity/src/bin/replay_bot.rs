//! `replay-bot` - repeat a recorded serverbound stream against a server
//! without the GUI client (step 27c).
//!
//! ```text
//! replay-bot --trace <proxy-conn.jsonl> --port 25566 --out <replay.jsonl> \
//!            [--max-uses 10] [--max-ms 60000] [--speed 2.0] \
//!            [--max-gap-ticks 4] [--compare <vanilla.jsonl>] \
//!            [--port2 25567 --out2 <replay2.jsonl>] \
//!            [--ids <reports/packets.json>] [--json]
//! ```
//!
//! The trace is the mcproxy JSONL (the same file `trace-dump` reads). The
//! bot logs in with the scripted join, replays the serverbound play packets
//! at their relative offsets, auto-answers keep-alive/teleport/chunk-batch,
//! and writes every packet to `--out`. With `--compare`, the replay's
//! clientbound play packets are diffed against the vanilla recording
//! (entity ids, teleport ids and `update_attributes` order normalised;
//! `block_changed_ack` excluded because servers coalesce it).
//!
//! `--speed` divides every replayed offset and `--max-gap-ticks` caps the
//! idle gap between two packets (a tick is 50 ms) before that division
//! (step 28c): the bot already answers the transport probes itself, so the
//! recorded wait for them is dead time. Both default to off, which replays
//! at the recorded pace and keeps tick-aligned movement tick-aligned.
//!
//! With `--port2`/`--out2`, the same stream drives **two servers at once**
//! on one relative clock, and the two recordings are diffed against each
//! other: vanilla vs ours in a single wall-clock pass, or ours vs ours as the
//! determinism proof.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use parity::{
    compress_schedule, load_parity_env, render_report, replay_diff, run_replay_at, run_replay_pair,
    schedule_from_rows, trace_from_jsonl, truncate_after_uses, truncate_schedule, ParityEnv,
    ReplayPacket, ReplayReport,
};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("replay-bot: {message}");
            ExitCode::FAILURE
        }
    }
}

/// Arguments of one run.
#[derive(Default)]
struct Args {
    trace: Option<PathBuf>,
    out: Option<PathBuf>,
    out2: Option<PathBuf>,
    compare: Option<PathBuf>,
    ids: Option<PathBuf>,
    port: Option<u16>,
    port2: Option<u16>,
    max_uses: Option<usize>,
    max_ms: Option<u64>,
    speed: f64,
    max_gap_ticks: Option<u32>,
    json: bool,
}

fn run() -> Result<(), String> {
    let args = parse_args(std::env::args().skip(1))?;
    let trace = args.trace.ok_or("--trace is required")?;
    let out = args.out.ok_or("--out is required")?;
    let port = args.port.ok_or("--port is required")?;
    let pair = match (args.port2, args.out2.as_ref()) {
        (Some(port2), Some(out2)) => Some((port2, out2.clone())),
        (None, None) => None,
        _ => return Err("--port2 and --out2 must be given together".to_owned()),
    };

    let env = load_parity_env().map_err(|error| format!("parity environment: {error}"))?;
    let ids = load_ids(&env, args.ids.as_deref())?;
    let schedule = load_schedule(
        &trace,
        args.max_uses,
        args.max_ms,
        args.speed,
        args.max_gap_ticks,
    )?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("tokio: {error}"))?;

    if let Some((port2, out2)) = pair {
        let (first, second) = runtime
            .block_on(run_replay_pair(
                &env,
                ids,
                (port, port2),
                &schedule,
                (&out, &out2),
            ))
            .map_err(|error| format!("replay pair: {error}"))?;
        emit(args.json, &out, &out2, first, Some(second))
    } else {
        let report = runtime
            .block_on(run_replay_at(&env, ids, port, &schedule, &out))
            .map_err(|error| format!("replay: {error}"))?;
        match args.compare {
            Some(vanilla) => emit(args.json, &vanilla, &out, report, None),
            None => emit_plain(args.json, report),
        }
    }
}

/// Loads the packet ids from `--ids` or the parity environment.
fn load_ids(env: &ParityEnv, explicit: Option<&Path>) -> Result<Arc<data::PacketIds>, String> {
    match explicit {
        Some(path) => Ok(Arc::new(
            data::load_packets_report(path).map_err(|error| format!("packets report: {error}"))?,
        )),
        None => Ok(Arc::new(
            env.packet_ids()
                .map_err(|error| format!("packet ids: {error}"))?,
        )),
    }
}

/// Reads the trace and turns it into a bounded, optionally compressed replay
/// schedule.
fn load_schedule(
    trace: &Path,
    max_uses: Option<usize>,
    max_ms: Option<u64>,
    speed: f64,
    max_gap_ticks: Option<u32>,
) -> Result<Vec<ReplayPacket>, String> {
    let rows = parity::dump::read_rows(trace)
        .map_err(|error| format!("trace {}: {error}", trace.display()))?;
    let mut schedule = schedule_from_rows(&rows);
    if let Some(limit) = max_uses {
        truncate_after_uses(&mut schedule, limit);
    }
    truncate_schedule(&mut schedule, max_ms);
    // Truncation is by recorded offset, so it runs before the compression
    // rewrites the offsets.
    compress_schedule(&mut schedule, speed, max_gap_ticks);
    if schedule.is_empty() {
        return Err(format!(
            "trace {} has no replayed serverbound play packets",
            trace.display()
        ));
    }
    Ok(schedule)
}

/// Prints a report and the clientbound diff `left -> right`.
fn emit(
    json: bool,
    left: &Path,
    right: &Path,
    report: ReplayReport,
    second: Option<ReplayReport>,
) -> Result<(), String> {
    let left_trace = trace_from_jsonl(left, "left")
        .map_err(|error| format!("trace {}: {error}", left.display()))?;
    let right_trace = trace_from_jsonl(right, "right")
        .map_err(|error| format!("trace {}: {error}", right.display()))?;
    let diff = replay_diff(&left_trace, &right_trace);
    if json {
        let line = serde_json::json!({
            "sent": report.sent,
            "received": report.received,
            "uses": report.uses,
            "stop": format!("{:?}", report.stop),
            "second": second.map(|other| serde_json::json!({
                "sent": other.sent,
                "received": other.received,
                "uses": other.uses,
                "stop": format!("{:?}", other.stop),
            })),
            "identical": diff.is_identical(),
            "count_rows": diff.counts.len(),
            "payload_rows": diff.payloads.len(),
        });
        println!("{line}");
    } else {
        print_report(report);
        if let Some(other) = second {
            print_report(other);
        }
        print!(
            "{}",
            render_report(
                &format!("{} -> {}", left_trace.target, right_trace.target),
                &diff
            )
        );
    }
    Ok(())
}

/// Prints one report without a diff (no comparison requested).
fn emit_plain(json: bool, report: ReplayReport) -> Result<(), String> {
    if json {
        let line = serde_json::json!({
            "sent": report.sent,
            "received": report.received,
            "uses": report.uses,
            "stop": format!("{:?}", report.stop),
        });
        println!("{line}");
    } else {
        print_report(report);
    }
    Ok(())
}

/// Prints `sent/received/uses/stop` for one replay.
fn print_report(report: ReplayReport) {
    println!(
        "replay: sent={} received={} uses={} stop={:?}",
        report.sent, report.received, report.uses, report.stop
    );
}

/// Parses `--flag value` pairs.
fn parse_args(args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut parsed = Args {
        speed: 1.0,
        ..Args::default()
    };
    let mut pending: Option<String> = None;
    for arg in args {
        if let Some(flag) = pending.take() {
            let value = arg;
            match flag.as_str() {
                "--trace" => parsed.trace = Some(PathBuf::from(value)),
                "--out" => parsed.out = Some(PathBuf::from(value)),
                "--out2" => parsed.out2 = Some(PathBuf::from(value)),
                "--compare" => parsed.compare = Some(PathBuf::from(value)),
                "--ids" => parsed.ids = Some(PathBuf::from(value)),
                "--port" => {
                    parsed.port = Some(value.parse().map_err(|_| format!("bad --port {value}"))?)
                }
                "--port2" => {
                    parsed.port2 = Some(value.parse().map_err(|_| format!("bad --port2 {value}"))?)
                }
                "--max-uses" => {
                    parsed.max_uses = Some(
                        value
                            .parse()
                            .map_err(|_| format!("bad --max-uses {value}"))?,
                    )
                }
                "--max-ms" => {
                    parsed.max_ms =
                        Some(value.parse().map_err(|_| format!("bad --max-ms {value}"))?)
                }
                "--speed" => {
                    let speed: f64 = value.parse().map_err(|_| format!("bad --speed {value}"))?;
                    if !speed.is_finite() || speed <= 0.0 {
                        return Err(format!("--speed must be positive, got {value}"));
                    }
                    parsed.speed = speed;
                }
                "--max-gap-ticks" => {
                    parsed.max_gap_ticks = Some(
                        value
                            .parse()
                            .map_err(|_| format!("bad --max-gap-ticks {value}"))?,
                    )
                }
                other => return Err(format!("unknown flag {other}")),
            }
            continue;
        }
        match arg.as_str() {
            "--json" => parsed.json = true,
            "--help" | "-h" => {
                println!(
                    "replay-bot --trace <jsonl> --port <n> --out <jsonl> \
                     [--max-uses n] [--max-ms n] [--speed x] [--max-gap-ticks n] \
                     [--compare <jsonl>] [--port2 n --out2 <jsonl>] [--ids <json>] [--json]"
                );
                std::process::exit(0);
            }
            flag if flag.starts_with("--") => pending = Some(flag.to_owned()),
            other => return Err(format!("unexpected argument {other}")),
        }
    }
    if let Some(flag) = pending {
        return Err(format!("{flag} expects a value"));
    }
    Ok(parsed)
}
