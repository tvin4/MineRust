//! Step 37b debt: what `game_event` codes/shapes vanilla 26.3 sends for
//! `/weather rain|thunder|clear` (ignored; needs the owner's installation).
//!
//! `cargo test -p parity --test step37_weather_probe -- --ignored --nocapture`

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use data::PacketIds;
use parity::{from_hex, join_steps, load_parity_env, Client, ParityEnv, Step, Trace, Vanilla};
use protocol::{GameEvent, PacketReader};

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

#[tokio::test]
#[ignore = "needs the owner's vanilla installation; starts a real server"]
async fn step37_weather_probe() {
    let Some(env) = parity_env_or_skip() else {
        return;
    };
    let ids = Arc::new(env.packet_ids().expect("packet ids"));
    let port = env.vanilla_port().expect("server-port in properties");
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().expect("addr");

    let mut vanilla = Vanilla::start(&env).await.expect("vanilla starts");
    // Freeze the natural weather so only the commands change it.
    let _ = vanilla.command("gamerule advance_weather false").await;

    let client = idle_session(&env, Arc::clone(&ids), addr, 14);
    let commands = async {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let _ = vanilla.command("weather rain").await;
        tokio::time::sleep(Duration::from_secs(3)).await;
        let _ = vanilla.command("weather thunder").await;
        tokio::time::sleep(Duration::from_secs(3)).await;
        let _ = vanilla.command("weather clear").await;
        tokio::time::sleep(Duration::from_secs(3)).await;
    };
    let (trace, ()) = tokio::join!(client, commands);

    let _ = trace.save(&out_dir().join("step37-weather.json"));
    let event_id = ids.id(GameEvent::KEY);
    println!("game_event rows:");
    for entry in &trace.packets {
        if entry.direction != parity::TraceDirection::Clientbound || entry.id != event_id {
            continue;
        }
        let bytes = from_hex(&entry.payload).expect("hex");
        let mut reader = PacketReader::new(&bytes);
        if let Ok(event) = GameEvent::decode_payload(&mut reader) {
            if event.event == 13 {
                continue;
            }
            println!(
                "  event={} value={} hex={}",
                event.event,
                event.value,
                bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
            );
        }
    }
    vanilla.stop().await.expect("vanilla stops cleanly");
}
