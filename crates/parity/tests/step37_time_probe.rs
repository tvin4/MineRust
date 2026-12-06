//! Step 37b data: how vanilla 26.3 sends the world clock (ignored; needs the
//! owner's installation).
//!
//! `cargo test -p parity --test step37_time_probe -- --ignored --nocapture`
//!
//! Joins with the scripted bot, idles, and prints the `set_time` cadence with
//! `advance_time` true, then false. Traces land in `target/parity/`. No GUI.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use data::PacketIds;
use parity::{from_hex, join_steps, load_parity_env, Client, ParityEnv, Step, Trace, Vanilla};
use protocol::{PacketReader, SetTime};

fn parity_env_or_skip() -> Option<ParityEnv> {
    match load_parity_env() {
        Ok(env) => Some(env),
        Err(error) => {
            eprintln!("SKIP: parity environment is not configured: {error}");
            None
        }
    }
}

fn out_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("parity")
}

/// Joins and idles for `secs`; returns the recorded trace.
async fn idle_session(env: &ParityEnv, ids: Arc<PacketIds>, addr: SocketAddr, secs: u64) -> Trace {
    let mut steps = join_steps(env, &ids, addr.port());
    steps.push(Step::quiet(
        Duration::from_secs(secs),
        Duration::from_secs(secs + 10),
    ));
    let mut client = Client::connect("vanilla", addr, Arc::clone(&ids))
        .await
        .expect("connect to vanilla");
    if let Err(error) = client.run(&steps).await {
        eprintln!("session ended early: {error}");
    }
    client.into_trace()
}

/// Prints every `set_time` in the trace: count, first/last game_time, clocks.
fn report(name: &str, trace: &Trace, ids: &PacketIds) {
    let id = ids.id(SetTime::KEY);
    let mut rows = Vec::new();
    for entry in &trace.packets {
        if entry.direction != parity::TraceDirection::Clientbound || entry.id != id {
            continue;
        }
        let bytes = from_hex(&entry.payload).expect("hex payload");
        let mut reader = PacketReader::new(&bytes);
        if let Ok(packet) = SetTime::decode_payload(&mut reader) {
            rows.push(packet);
        }
    }
    println!(
        "{name}: {} set_time packet(s) in {} traced packet(s)",
        rows.len(),
        trace.len()
    );
    if let (Some(first), Some(last)) = (rows.first(), rows.last()) {
        println!(
            "  first game_time={} clocks={:?}",
            first.game_time, first.clocks
        );
        println!(
            "  last  game_time={} clocks={:?}",
            last.game_time, last.clocks
        );
        let with_clocks = rows.iter().filter(|p| !p.clocks.is_empty()).count();
        println!("  packets with clocks (join-style): {with_clocks}");
        let mut deltas = Vec::new();
        for pair in rows.windows(2) {
            deltas.push(pair[1].game_time - pair[0].game_time);
        }
        if !deltas.is_empty() {
            let min = deltas.iter().min().copied().unwrap_or(0);
            let max = deltas.iter().max().copied().unwrap_or(0);
            println!("  consecutive game_time deltas: min={min} max={max}");
        }
    }
}

#[tokio::test]
#[ignore = "needs the owner's vanilla installation; starts a real server"]
async fn step37_time_probe() {
    let Some(env) = parity_env_or_skip() else {
        return;
    };
    let ids = Arc::new(env.packet_ids().expect("packet ids"));
    let port = env.vanilla_port().expect("server-port in properties");
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().expect("addr");

    let mut vanilla = Vanilla::start(&env).await.expect("vanilla starts");
    vanilla
        .command("gamerule advance_time true")
        .await
        .expect("set advance_time true");

    let running = idle_session(&env, Arc::clone(&ids), addr, 40).await;
    let _ = running.save(&out_dir().join("step37-time-true.json"));
    report("advance_time=true", &running, &ids);

    vanilla
        .command("gamerule advance_time false")
        .await
        .expect("set advance_time false");
    tokio::time::sleep(Duration::from_secs(2)).await;

    let frozen = idle_session(&env, Arc::clone(&ids), addr, 40).await;
    let _ = frozen.save(&out_dir().join("step37-time-false.json"));
    report("advance_time=false", &frozen, &ids);

    vanilla.stop().await.expect("vanilla stops cleanly");
}
