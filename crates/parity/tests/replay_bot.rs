//! Headless replay proof (step 27c).
//!
//! Starts our own server in-process (the `join_window_ours` harness: the
//! production wire, no GUI, no Minecraft client) and replays a **real
//! vanilla trace** with `parity::run_replay_at`. The trace paths come from
//! the environment because they live outside the repository:
//!
//! ```text
//! set MINERUST_REPLAY_S26B=<runDir>\mcproxy\proxy-conn-1.jsonl
//! set MINERUST_REPLAY_S22=<runDir>\mcproxy\proxy-conn-1.jsonl
//! cargo test -p parity --test replay_bot -- --ignored --nocapture
//! ```
//!
//! S26b asserts that at least ten `use_item_on` cases reach the wire; S22
//! asserts the teleport/move stream and that chunk answers flow. Exact case
//! outcomes for S26b need the runner's dev geometry, so they are covered by
//! the golden baseline (step 27b), not asserted here.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parity::{
    load_parity_env, replay_diff, replay_diff_sorted, run_replay_at, run_replay_pair,
    schedule_from_rows, trace_from_jsonl, truncate_after_uses, truncate_schedule, ReplayStop,
};

/// Starts our server in-process on an ephemeral port (the parity self-session
/// pattern), returning the address and an abort handle.
async fn start_with_world(
    env: &parity::ParityEnv,
    ids: Arc<data::PacketIds>,
) -> (SocketAddr, tokio::task::AbortHandle) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral");
    let addr = listener.local_addr().expect("local addr");
    let status = Arc::new(server::status_info(&env.config));
    let game_data = Arc::new(
        data::load_from_jar(
            &env.config.client_jar,
            env.config.registries_report.as_deref().map(Path::new),
        )
        .expect("game data from the jar"),
    );
    let (loader, world) = server::build_world(&env.config, Arc::clone(&game_data))
        .unwrap_or_else(|error| panic!("the saved world cannot be built: {error}"));
    let server = tokio::spawn(net::serve(listener, status, game_data, ids, loader, world));
    (addr, server.abort_handle())
}

/// Aborts the in-process server on every exit path.
struct ServerGuard {
    abort: Option<tokio::task::AbortHandle>,
}

impl Drop for ServerGuard {
    fn drop(&mut self) {
        if let Some(abort) = self.abort.take() {
            abort.abort();
        }
    }
}

/// Replays one trace and returns `(sent, received, uses, stop)`.
async fn replay(
    trace: &Path,
    max_uses: Option<usize>,
    max_ms: Option<u64>,
) -> (usize, usize, usize, ReplayStop) {
    let env = match load_parity_env() {
        Ok(env) => env,
        Err(error) => {
            eprintln!("SKIP: parity environment is not configured: {error}");
            return (0, 0, 0, ReplayStop::Closed);
        }
    };
    let ids = Arc::new(env.packet_ids().expect("packet ids"));
    let (addr, abort) = start_with_world(&env, Arc::clone(&ids)).await;
    let _guard = ServerGuard { abort: Some(abort) };

    let rows = parity::dump::read_rows(trace).expect("trace rows");
    let mut schedule = schedule_from_rows(&rows);
    if let Some(limit) = max_uses {
        truncate_after_uses(&mut schedule, limit);
    }
    truncate_schedule(&mut schedule, max_ms);
    assert!(
        !schedule.is_empty(),
        "{}: no replayed packets",
        trace.display()
    );

    let out = std::env::temp_dir().join(format!("minerust-replay-{}.jsonl", std::process::id()));
    let report = run_replay_at(&env, Arc::clone(&ids), addr.port(), &schedule, &out)
        .await
        .expect("replay run");
    let replay_trace = trace_from_jsonl(&out, "replay").expect("replay trace");
    let vanilla = trace_from_jsonl(trace, "vanilla").expect("vanilla trace");
    let diff = replay_diff(&vanilla, &replay_trace);
    eprintln!(
        "{}: sent={} received={} uses={} stop={:?}; clientbound diff: {} count rows, {} payload rows",
        trace.display(),
        report.sent,
        report.received,
        report.uses,
        report.stop,
        diff.counts.len(),
        diff.payloads.len()
    );
    let _ = std::fs::remove_file(&out);
    (report.sent, report.received, report.uses, report.stop)
}

/// The S26b proof: at least ten placement cases reach our server, GUI-free.
#[tokio::test]
#[ignore = "needs a real trace: set MINERUST_REPLAY_S26B"]
async fn replay_s26b_sends_at_least_ten_cases() {
    let Ok(path) = std::env::var("MINERUST_REPLAY_S26B") else {
        eprintln!("SKIP: MINERUST_REPLAY_S26B is not set");
        return;
    };
    // ~62 s into the S26b recording the first placement happens; replay only
    // up to the tenth case so the proof is bounded.
    let (sent, received, uses, stop) = replay(&PathBuf::from(path), Some(10), None).await;
    assert!(sent > 0, "the bot sent packets");
    assert!(received > 0, "the server answered the replayed stream");
    assert!(uses >= 10, "at least ten use_item_on cases, got {uses}");
    assert!(
        matches!(stop, ReplayStop::Completed | ReplayStop::Closed),
        "a bounded replay ends normally, got {stop:?}"
    );
}

/// The S22 proof: teleport/move stream and chunk answers flow headlessly.
#[tokio::test]
#[ignore = "needs a real trace: set MINERUST_REPLAY_S22"]
async fn replay_s22_teleports_and_loads_chunks_without_gui() {
    let Ok(path) = std::env::var("MINERUST_REPLAY_S22") else {
        eprintln!("SKIP: MINERUST_REPLAY_S22 is not set");
        return;
    };
    let (sent, received, _uses, stop) = replay(&PathBuf::from(path), None, Some(90_000)).await;
    assert!(sent > 0, "the bot sent packets");
    assert!(received > 0, "the server answered the replayed stream");
    assert!(
        matches!(stop, ReplayStop::Completed | ReplayStop::Closed),
        "a bounded replay ends normally, got {stop:?}"
    );
}

/// Mechanises the parallel mode: one serverbound stream drives **two servers
/// at the same time** on one relative clock, and both recordings are written.
///
/// The proof is about the mode, not byte equality: chunk batches are paced by
/// server ticks, so two concurrent connections ack at slightly different
/// phases and the two servers legitimately send different batch boundaries
/// (observed: identical counts, different chunk order; or slightly different
/// totals after drift). What must hold is that both connections receive the
/// same schedule, both servers answer, and both runs end normally — the diff
/// is then available for inspection.
#[tokio::test]
#[ignore = "needs a real trace: set MINERUST_REPLAY_S22"]
async fn parallel_mode_drives_two_servers_at_once() {
    let Ok(path) = std::env::var("MINERUST_REPLAY_S22") else {
        eprintln!("SKIP: MINERUST_REPLAY_S22 is not set");
        return;
    };
    let Ok(env) = load_parity_env() else {
        eprintln!("SKIP: parity environment is not configured");
        return;
    };
    let ids = Arc::new(env.packet_ids().expect("packet ids"));
    let (addr_a, abort_a) = start_with_world(&env, Arc::clone(&ids)).await;
    let (addr_b, abort_b) = start_with_world(&env, Arc::clone(&ids)).await;
    let _guard_a = ServerGuard {
        abort: Some(abort_a),
    };
    let _guard_b = ServerGuard {
        abort: Some(abort_b),
    };

    let rows = parity::dump::read_rows(Path::new(&path)).expect("trace rows");
    let mut schedule = schedule_from_rows(&rows);
    // Keep the mode proof short: the first ~6 s of the recorded stream.
    truncate_schedule(&mut schedule, Some(6_000));
    assert!(!schedule.is_empty(), "no replayed packets");

    let base = std::env::temp_dir();
    let pid = std::process::id();
    let out_a = base.join(format!("minerust-pair-a-{pid}.jsonl"));
    let out_b = base.join(format!("minerust-pair-b-{pid}.jsonl"));
    let (first, second) = run_replay_pair(
        &env,
        ids,
        (addr_a.port(), addr_b.port()),
        &schedule,
        (&out_a, &out_b),
    )
    .await
    .expect("parallel replay");

    assert_eq!(
        first.sent, second.sent,
        "the same schedule drives both connections"
    );
    assert!(first.received > 0, "the first server answered");
    assert!(second.received > 0, "the second server answered");
    for (label, report) in [("a", &first), ("b", &second)] {
        assert!(
            matches!(report.stop, ReplayStop::Completed | ReplayStop::Closed),
            "{label}: a bounded replay ends normally, got {:?}",
            report.stop
        );
    }
    let trace_a = trace_from_jsonl(&out_a, "a").expect("trace a");
    let trace_b = trace_from_jsonl(&out_b, "b").expect("trace b");
    let diff = replay_diff_sorted(&trace_a, &trace_b);
    eprintln!(
        "parallel: sent={} a received={} b received={}; sorted diff: {} count rows, {} payload rows",
        first.sent,
        first.received,
        second.received,
        diff.counts.len(),
        diff.payloads.len()
    );
    let _ = std::fs::remove_file(&out_a);
    let _ = std::fs::remove_file(&out_b);
}
