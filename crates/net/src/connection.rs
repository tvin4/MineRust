//! Connection handling: handshake parsing and the status, login,
//! configuration and play state machines.
//!
//! The states live in their own modules — [`login`] (login and
//! configuration) and [`play`] (the play loop) — this file reads the
//! handshake and routes the connection to the state it asks for.

mod login;
mod play;

use std::sync::Arc;
use std::time::Duration;

use data::{GameData, PacketIds};
use protocol::{
    decode_frame, Handshake, NextState, PingRequest, PongResponse, ProtocolState, StatusInfo,
    StatusRequest, StatusResponse,
};
use tokio::io::{AsyncRead, AsyncWrite, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tracing::{debug, info, warn};

use crate::error::ConnectionError;
use crate::frame::{read_tracked, write_tracked};
use crate::game::{self, GameHandle};
use crate::loader::Loader;

pub use play::WorldInfo;

/// What login and configuration learned about the client before play
/// starts: the name of Login Start and the view distance the client asked
/// for in configuration (`None` when it sent no `client_information`).
///
/// Grouped into one argument so the play loop stays readable — the name
/// drives the join sequence, the view distance caps the chunk radius.
#[derive(Debug)]
pub(super) struct Client {
    /// Player name of Login Start.
    pub(super) player_name: String,
    /// View distance of the last `client_information`, in chunks.
    pub(super) view_distance: Option<i32>,
}

/// Maximum time a connection may spend before reaching the play state
/// (handshake, status, login and configuration). Once in play there is no
/// global timeout: a joined client is kept alive by keep-alives instead.
// SOURCE: wiki, unverified (the timeout/keep-alive numbers are our own,
// matching the wiki's suggested intervals; only a live client proves them).
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a shutdown waits for the game thread to leave its tick loop
/// before the process is allowed to exit anyway.
const SHUTDOWN_JOIN_TIMEOUT: Duration = Duration::from_secs(2);

/// Accepts connections until Ctrl+C, then stops the game thread.
///
/// The status document, the loaded game data and the packet ids are shared
/// as immutable `Arc`s; there is no mutable shared state on this path.
/// `loader` is the chunk loader pool (`None` for a server without a world,
/// no chunks are sent) and `world` carries the join values of the save —
/// both read at startup on the server side.
///
/// Keeps the M4.1 game configuration (no region pool); [`serve_with`] takes
/// one from the caller.
pub async fn serve(
    listener: TcpListener,
    status: Arc<StatusInfo>,
    game_data: Arc<GameData>,
    packet_ids: Arc<PacketIds>,
    loader: Option<Loader>,
    world: WorldInfo,
) -> std::io::Result<()> {
    serve_with(
        game::GameConfig::default(),
        listener,
        status,
        game_data,
        packet_ids,
        loader,
        world,
    )
    .await
}

/// [`serve`] with an explicit game configuration (the server crate passes
/// the region-pool `workers` from `server.toml`).
pub async fn serve_with(
    game_config: game::GameConfig,
    listener: TcpListener,
    status: Arc<StatusInfo>,
    game_data: Arc<GameData>,
    packet_ids: Arc<PacketIds>,
    loader: Option<Loader>,
    world: WorldInfo,
) -> std::io::Result<()> {
    serve_with_metrics(
        game_config,
        None,
        listener,
        status,
        game_data,
        packet_ids,
        loader,
        world,
    )
    .await
}

/// Result of stopping the accept loop and its game thread.
///
/// A caller that owns persistence must only take a final snapshot when
/// `game_stopped` is true: after a join timeout the detached game thread may
/// still mutate the world.
pub struct ServeExit {
    /// Accept-loop or shutdown error.
    pub result: std::io::Result<()>,
    /// Whether the single writer game thread was joined successfully.
    pub game_stopped: bool,
}

/// [`serve_with`] plus the game-thread shutdown status the server's final
/// persistence barrier needs (Шаг 22b).
pub async fn serve_with_shutdown_status(
    game_config: game::GameConfig,
    listener: TcpListener,
    status: Arc<StatusInfo>,
    game_data: Arc<GameData>,
    packet_ids: Arc<PacketIds>,
    loader: Option<Loader>,
    world: WorldInfo,
) -> ServeExit {
    serve_core(
        game_config,
        None,
        listener,
        status,
        game_data,
        packet_ids,
        loader,
        world,
    )
    .await
}

/// [`serve_with`] with a caller-owned tick-metrics handle (M4.4 B): the
/// in-process parity walker passes its own [`game::TickMetricsHandle`] and
/// reads the run's percentiles from it afterwards, instead of scraping the
/// `game tick` log lines. `None` keeps the private handle.
#[allow(clippy::too_many_arguments)]
pub async fn serve_with_metrics(
    game_config: game::GameConfig,
    metrics: Option<Arc<game::TickMetricsHandle>>,
    listener: TcpListener,
    status: Arc<StatusInfo>,
    game_data: Arc<GameData>,
    packet_ids: Arc<PacketIds>,
    loader: Option<Loader>,
    world: WorldInfo,
) -> std::io::Result<()> {
    let exit = serve_core(
        game_config,
        metrics,
        listener,
        status,
        game_data,
        packet_ids,
        loader,
        world,
    )
    .await;
    if exit.game_stopped {
        exit.result
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "the game thread did not stop within the timeout",
        ))
    }
}

/// Shared accept loop behind the public wrappers.
#[allow(clippy::too_many_arguments)]
async fn serve_core(
    game_config: game::GameConfig,
    metrics: Option<Arc<game::TickMetricsHandle>>,
    listener: TcpListener,
    status: Arc<StatusInfo>,
    game_data: Arc<GameData>,
    packet_ids: Arc<PacketIds>,
    loader: Option<Loader>,
    world: WorldInfo,
) -> ServeExit {
    // One game thread owns the players of this server (ARCH-M4 §0). It runs
    // until this function returns; on shutdown it is asked to stop and
    // joined with a timeout, so a stuck tick cannot block the exit.
    // Шаг 37b: the clock lives in the game config; clone it before the config
    // moves into the game thread, so a joining connection can read it.
    let clock = Arc::clone(&game_config.clock);
    let (game_thread, game) = match game::GameHandle::spawn_with_metrics(game_config, metrics) {
        Ok(handles) => handles,
        Err(error) => {
            return ServeExit {
                result: Err(error),
                game_stopped: true,
            }
        }
    };
    let configuration_claims = Arc::new(login::ConfigurationClaims::default());
    let accepting = async move {
        loop {
            let (stream, peer) = listener.accept().await?;
            let inputs = ConnectionInputs {
                status: Arc::clone(&status),
                game_data: Arc::clone(&game_data),
                packet_ids: Arc::clone(&packet_ids),
                loader: loader.clone(),
                world,
                clock: Arc::clone(&clock),
                game: game.clone(),
                configuration_claims: Arc::clone(&configuration_claims),
            };
            tokio::spawn(async move {
                match handle_connection(stream, inputs).await {
                    Ok(()) => debug!(%peer, "connection closed"),
                    Err(ConnectionError::TimedOut) => debug!(%peer, "connection timed out"),
                    Err(err) if err.is_client_disconnect() => {
                        debug!(%peer, %err, "client disconnected");
                    }
                    Err(err) => warn!(%peer, %err, "connection failed"),
                }
            });
        }
    };
    let result = tokio::select! {
        result = accepting => result,
        _ = shutdown_signal() => {
            info!("shutdown signal received");
            Ok(())
        }
    };
    let game_stopped = match game_thread.join_timeout(SHUTDOWN_JOIN_TIMEOUT) {
        Ok(()) => true,
        Err(err) => {
            warn!(%err, "the game thread did not stop in time");
            false
        }
    };
    ServeExit {
        result,
        game_stopped,
    }
}

/// Immutable/shared inputs cloned for one accepted connection.
struct ConnectionInputs {
    status: Arc<StatusInfo>,
    game_data: Arc<GameData>,
    packet_ids: Arc<PacketIds>,
    loader: Option<Loader>,
    world: WorldInfo,
    /// The shared world clock (Шаг 37b) the join sends.
    clock: Arc<game::clock::WorldClock>,
    game: GameHandle,
    configuration_claims: Arc<login::ConfigurationClaims>,
}

/// Resolves when the process is asked to shut down.
///
/// Ctrl+C everywhere; on Windows also Ctrl+Break and a console-window close
/// (CTRL_CLOSE_EVENT), so closing the window stops the game thread instead
/// of being an unclean kill. The vanilla console `stop` command on stdin also
/// stops it. Each signal is awaited by its own task, so one failed handler
/// never disturbs the others.
async fn shutdown_signal() {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<()>(1);
    let ctrl_c_tx = tx.clone();
    tokio::spawn(async move {
        ctrl_c_or_pending().await;
        let _ = ctrl_c_tx.send(()).await;
    });
    #[cfg(windows)]
    watch_windows_signals(&tx);
    // Vanilla parity: the console `stop` command ends the server gracefully
    // (the scenario runner stops the vanilla stand this way). A detached std
    // thread is used so a blocked stdin read can never hold the runtime's
    // shutdown or a test process open.
    let stop_tx = tx.clone();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        watch_console(stdin.lock(), stop_tx);
    });
    drop(tx);
    // Every sender is held by a parked task, so this only returns on a
    // signal (or when the runtime shuts down).
    let _ = rx.recv().await;
}

/// True for the console command that means "shut down", case-insensitively
/// like the vanilla console (`stop`).
fn is_stop_command(line: &str) -> bool {
    line.trim().eq_ignore_ascii_case("stop")
}

/// Reads console lines and signals `stop` on the first `stop` command. End of
/// input, a read error, or any other command ends the loop without signalling
/// (the sender is dropped, which alone must never stop the server).
fn watch_console<R: std::io::BufRead>(reader: R, stop: tokio::sync::mpsc::Sender<()>) {
    for line in reader.lines() {
        match line {
            Ok(line) if is_stop_command(&line) => {
                let _ = stop.blocking_send(());
                return;
            }
            Ok(_) => {}
            Err(_) => return,
        }
    }
}

/// Spawns one waiter per Windows control event that means "stop".
#[cfg(windows)]
fn watch_windows_signals(tx: &tokio::sync::mpsc::Sender<()>) {
    if let Ok(mut signal) = tokio::signal::windows::ctrl_break() {
        let tx = tx.clone();
        tokio::spawn(async move {
            signal.recv().await;
            let _ = tx.send(()).await;
        });
    } else {
        warn!("could not listen for Ctrl+Break");
    }
    if let Ok(mut signal) = tokio::signal::windows::ctrl_close() {
        let tx = tx.clone();
        tokio::spawn(async move {
            signal.recv().await;
            let _ = tx.send(()).await;
        });
    } else {
        warn!("could not listen for the window-close signal");
    }
}

/// Ctrl+C; never resolves when the handler cannot be installed.
async fn ctrl_c_or_pending() {
    if let Err(err) = tokio::signal::ctrl_c().await {
        warn!(%err, "could not listen for the shutdown signal");
        // Never resolve: without a signal there is nothing to react to.
        std::future::pending::<()>().await;
    }
}

/// Runs a pre-play future under [`CONNECTION_TIMEOUT`].
async fn with_timeout<F, T>(future: F) -> Result<T, ConnectionError>
where
    F: std::future::Future<Output = Result<T, ConnectionError>>,
{
    match tokio::time::timeout(CONNECTION_TIMEOUT, future).await {
        Ok(result) => result,
        Err(_) => Err(ConnectionError::TimedOut),
    }
}

/// Drives one connection from the handshake into its target state.
///
/// Status and login (including configuration) run under
/// [`CONNECTION_TIMEOUT`]; the play state that follows is not capped.
async fn handle_connection(
    stream: TcpStream,
    inputs: ConnectionInputs,
) -> Result<(), ConnectionError> {
    let ids = inputs.packet_ids.as_ref();
    let (read_half, write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    let mut writer = write_half;

    let body = with_timeout(read_tracked(&mut reader, ProtocolState::Handshake)).await?;
    let (packet_id, mut payload) = decode_frame(&body)?;
    if packet_id != ids.id(Handshake::KEY) {
        return Err(ConnectionError::UnexpectedPacket {
            id: packet_id,
            state: "handshake",
        });
    }
    let handshake = Handshake::decode_payload(&mut payload)?;
    payload.ensure_empty()?;
    debug!(
        protocol = handshake.protocol_version,
        address = %handshake.server_address,
        port = handshake.server_port,
        "handshake received"
    );

    match handshake.next_state {
        NextState::Status => {
            with_timeout(status_state(&mut reader, &mut writer, &inputs.status, ids)).await
        }
        NextState::Login => {
            let client = with_timeout(login::login_state(
                &mut reader,
                &mut writer,
                &inputs.game_data,
                ids,
                &inputs.configuration_claims,
            ))
            .await?;
            let Some(client) = client else {
                return Ok(());
            };
            play::play_state(
                reader,
                writer,
                play::Session {
                    game_data: &inputs.game_data,
                    status: &inputs.status,
                    client: &client,
                    ids,
                    world: play::World {
                        loader: inputs.loader,
                        info: inputs.world,
                        clock: inputs.clock,
                    },
                },
                inputs.game,
            )
            .await
        }
        // Transfer is a separate protocol flow not needed by M2.
        NextState::Transfer => {
            debug!("transfer state not implemented, closing connection");
            Ok(())
        }
    }
}

/// Serves the status state until the client disconnects or completes a ping.
async fn status_state<R, W>(
    reader: &mut R,
    writer: &mut W,
    status: &StatusInfo,
    ids: &PacketIds,
) -> Result<(), ConnectionError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    loop {
        let body = read_tracked(reader, ProtocolState::Status).await?;
        let (packet_id, mut payload) = decode_frame(&body)?;
        match packet_id {
            // A client may also send a ping without a preceding request.
            id if id == ids.id(StatusRequest::KEY) => {
                StatusRequest::decode_payload(&mut payload)?;
                let response = StatusResponse {
                    json: status.to_json(),
                };
                write_tracked(
                    writer,
                    ProtocolState::Status,
                    ids.id(StatusResponse::KEY),
                    &response.encode_payload()?,
                )
                .await?;
            }
            id if id == ids.id(PingRequest::KEY) => {
                let ping = PingRequest::decode_payload(&mut payload)?;
                payload.ensure_empty()?;
                let pong = PongResponse {
                    payload: ping.payload,
                };
                write_tracked(
                    writer,
                    ProtocolState::Status,
                    ids.id(PongResponse::KEY),
                    &pong.encode_payload(),
                )
                .await?;
                // The protocol says the connection closes after the pong.
                return Ok(());
            }
            id => {
                return Err(ConnectionError::UnexpectedPacket {
                    id,
                    state: "status",
                });
            }
        }
    }
}

#[cfg(test)]
mod console_tests {
    use super::{is_stop_command, watch_console};

    #[test]
    fn the_stop_command_is_recognised_case_insensitively_and_trimmed() {
        assert!(is_stop_command("stop"));
        assert!(is_stop_command("STOP"));
        assert!(is_stop_command("  Stop  \r"));
        assert!(!is_stop_command("stopwatch"));
        assert!(!is_stop_command("say stop"));
        assert!(!is_stop_command(""));
    }

    #[test]
    fn a_stop_line_signals_shutdown() {
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        watch_console(std::io::Cursor::new(b"list\nstop\nignored\n".to_vec()), tx);
        assert_eq!(rx.try_recv(), Ok(()));
    }

    #[test]
    fn other_commands_and_end_of_input_do_not_signal_shutdown() {
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        watch_console(std::io::Cursor::new(b"list\ntps\nstopwatch\n".to_vec()), tx);
        assert!(rx.try_recv().is_err());
    }
}
