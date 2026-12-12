//! The play state: the join sequence, the keep-alive loop and the chunk
//! batches of the world.

mod batch;
mod chunk_pace;
mod entities;
mod join;
mod keep_alive;

#[cfg(test)]
mod tests;

#[cfg(test)]
use batch::{sort_by_distance, write_chunk_batch};
use batch::{wait_turn, write_window_move, PendingBatch};
use chunk_pace::ChunkPace;

use data::{GameData, PacketIds};
use protocol::{
    decode_frame, BlockChangedAck, BlockDestruction, BlockUpdate, ChatCommand, ChatCommandSigned,
    ChatMessage, ChunkBatchReceived, ClientCommand, ClientInformation, CommandSuggestion,
    CommandSuggestions, ConfirmTeleportation, ContainerClick, ContainerClose, ContainerSetContent,
    ContainerSetSlot, DisconnectPlay, EntityEvent, GameEvent, KeepAlive, LevelEvent, PacketReader,
    PickItemFromBlock, PlayerAbilities, PlayerAction, PlayerChat, PlayerCommand,
    PlayerInfoGameMode, PlayerInput, Position, ProtocolState, Punch, RemoveEntities, Respawn,
    SetCarriedItem, SetCenterChunk, SetCreativeModeSlot, SetEntityData, SetHealth, SetHeldSlot,
    SetTime, Sound, StatusInfo, SynchronizePlayerPosition, SystemChat, TakeItemEntity, UseItemOn,
    MAX_STRING_CHARS, MOVE_PLAYER_POS, MOVE_PLAYER_POS_ROT, MOVE_PLAYER_ROT,
    MOVE_PLAYER_STATUS_ONLY, PLAY_PLUGIN_MESSAGE,
};
use std::sync::Arc;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::oneshot;
use tokio::time::Instant;
use tracing::{debug, info, trace, warn};

use crate::error::ConnectionError;
use crate::frame::{read_tracked, write_tracked};
use crate::game::{
    chunk_of_position, BlockAction, BlockPlacement, GameHandle, KickFlag, KickReason, MoveKind,
    MoveSlot, MoveState, MoveUpdate, PlayerConnection, PlayerId, PlayerJoin, PlayerPos,
    PlayerdataRuntime, ServerMessage, ToGame, OUTBOUND_CAPACITY,
};
use crate::loader::{LoadError, Loader};
use crate::store::ChunkStore;

use playerdata::{SavedPlayer, NEW_PLAYER_FOOD, NEW_PLAYER_HEALTH, NEW_PLAYER_SATURATION};

use super::Client;

use keep_alive::{keep_alive_millis, wait_for_deadline, KeepAliveWatch, KEEP_ALIVE_INTERVAL};

/// Where a joining player enters and with which vitals (Шаг 18a), resolved
/// once against the save and shared by the wire sequence and the player state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Entry {
    /// Entry pose (a saved pose or the spawn block's centre).
    pub(super) pose: PlayerPos,
    /// Entry health.
    pub(super) health: f32,
    /// Entry food level.
    pub(super) food: i32,
    /// Entry food saturation.
    pub(super) saturation: f32,
}

/// Reads one player's save off the store without blocking the async task
/// (Шаг 18a). A broken file is logged by the runtime and read as "no file".
async fn read_saved(runtime: Arc<PlayerdataRuntime>, player_name: &str) -> Option<SavedPlayer> {
    let uuid = protocol::offline_uuid(player_name);
    match tokio::task::spawn_blocking(move || runtime.read(uuid)).await {
        Ok(saved) => saved,
        Err(err) => {
            warn!(
                %err,
                player = %player_name,
                "the player read task failed, joining as a new player"
            );
            None
        }
    }
}

/// Game mode the join announces (Шаг 18a): the configured mode always wins
/// with `force_gamemode`; without it a saved `playerGameType` is used when
/// the file has one, otherwise the configured mode.
fn resolve_game_mode(game: &GameHandle, saved: Option<&SavedPlayer>) -> i32 {
    let configured = game.default_game_mode();
    match game.playerdata() {
        Some(runtime) if !runtime.force_gamemode => saved
            .and_then(|saved| saved.game_mode)
            .unwrap_or(configured),
        _ => configured,
    }
}

/// Where a joining player enters and with which vitals (Шаг 18a).
///
/// A saved pose is only used without a development spawn override and in the
/// overworld; anything else joins at the spawn block's centre the join always
/// used. The vitals are the file's, or the fresh 20/20/5.
fn resolve_entry(info: &WorldInfo, saved: Option<&SavedPlayer>) -> Entry {
    let fallback = PlayerPos::entry(info.player_spawn_override.unwrap_or(info.spawn));
    let Some(saved) = saved else {
        return Entry {
            pose: fallback,
            health: NEW_PLAYER_HEALTH,
            food: NEW_PLAYER_FOOD,
            saturation: NEW_PLAYER_SATURATION,
        };
    };
    let pose = if info.player_spawn_override.is_none() && saved.is_overworld() {
        PlayerPos {
            x: saved.pose.x,
            y: saved.pose.y,
            z: saved.pose.z,
            yaw: saved.pose.yaw,
            pitch: saved.pose.pitch,
            head_yaw: saved.pose.yaw,
            flags: if saved.on_ground {
                MoveUpdate::ON_GROUND
            } else {
                0
            },
        }
    } else {
        fallback
    };
    Entry {
        pose,
        health: saved.health,
        food: saved.food,
        saturation: saved.saturation,
    }
}

/// Identifier of the dimension the player joins.
const OVERWORLD: &str = "minecraft:overworld";

/// Registry that defines numeric dimension type ids in Login (play).
const DIMENSION_TYPE_REGISTRY: &str = "minecraft:dimension_type";

/// Sea level sent in Login (play).
// SOURCE: wiki, unverified: vanilla value, not read from the game data.
const SEA_LEVEL: i32 = 63;

/// Both distances Login (play) announces when no config was passed (the
/// parity slices and the unit tests build a server without `server.toml`):
/// the same 10/10 the real server's `server.toml` fields default to
/// (`server::DEFAULT_DISTANCES`).
const DEFAULT_DISTANCES: i32 = 10;

/// Spawn block of the empty world; the player teleports to its centre.
const EMPTY_SPAWN: Position = Position { x: 8, y: 64, z: 8 };

/// What the play loop knows about the world a connection joins.
///
/// `spawn` and `hashed_seed` are read from the save at startup (step
/// 3.3e): `spawn` is `Data.spawn.pos` of `level.dat`, `hashed_seed` is
/// the hash of `world_gen_settings.dat`'s `seed`; `view_distance` and
/// `simulation_distance` come from `server.toml` (both default to
/// [`DEFAULT_DISTANCES`]) and are announced in Login (play). The default
/// is the empty M2
/// world — centre block eight and no seed — so a server without a world
/// behaves exactly as before (parity slices included).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorldInfo {
    /// Block the player joins at; the teleport target and the chunk cache
    /// centre are derived from it (`Set Center Chunk` of the join).
    pub spawn: Position,
    /// Optional development-only player spawn override. The default spawn
    /// packet and world data remain unchanged; the server applies this only
    /// to the joining player's teleport after checking the ready chunk store.
    pub player_spawn_override: Option<Position>,
    /// `hashed_seed` of Login (play): the seed's hash, zero without a world.
    pub hashed_seed: i64,
    /// View distance announced in Login (play) (`server.toml`,
    /// `view_distance`) **and the largest radius this server ever sends**:
    /// the radius of a connection is the client's own request capped by
    /// this maximum (`send_radius`), so Login never promises more than the
    /// server is willing to send.
    // SOURCE: the parity test `login_fields` reads 10 out of the vanilla
    // login; 10 is also what `server.toml` defaults the field to.
    pub view_distance: i32,
    /// Simulation distance announced in Login (play) (`server.toml`,
    /// `simulation_distance`). Nothing is simulated yet — the field only
    /// announces the number (M4 and later use it).
    // SOURCE: the parity test `login_fields` reads 10 out of the vanilla
    // login; 10 is also what `server.toml` defaults the field to.
    pub simulation_distance: i32,
}

impl Default for WorldInfo {
    fn default() -> Self {
        Self {
            spawn: EMPTY_SPAWN,
            player_spawn_override: None,
            hashed_seed: 0,
            view_distance: DEFAULT_DISTANCES,
            simulation_distance: DEFAULT_DISTANCES,
        }
    }
}

/// Everything the play loop touches of the world a connection joins: the
/// pool that reads it and the values read from the save (step 3.3e).
/// Grouped into one argument so [`play_state`] stays readable.
pub(super) struct World {
    /// Chunk loader pool; `None` when the server runs without a world.
    pub(super) loader: Option<Loader>,
    /// Join values of the save; the default is the empty M2 world.
    pub(super) info: WorldInfo,
    /// The shared world clock (Шаг 37b): the join sends its current time.
    pub(super) clock: std::sync::Arc<crate::game::clock::WorldClock>,
}

/// The immutable inputs of one play session, grouped so [`play_state`]
/// stays under clippy's argument limit.
pub(super) struct Session<'a> {
    /// Registries and tags the join packets read.
    pub(super) game_data: &'a GameData,
    /// Status document (max players of Login (play)).
    pub(super) status: &'a StatusInfo,
    /// What login and configuration learned about the client.
    pub(super) client: &'a Client,
    /// Numeric packet ids.
    pub(super) ids: &'a PacketIds,
    /// The world this connection joins.
    pub(super) world: World,
}

/// Teleport id of the initial join teleport; the client must confirm it
/// before movement packets are taken seriously.
// SOURCE: wiki, unverified: the id numbering and the confirmation rule are
// documented, never compared against a vanilla server.
const JOIN_TELEPORT_ID: i32 = 1;

/// Serves the play state: sends the join sequence and then keeps the
/// connection alive until the client goes away.
///
/// The join sequence is Login (play), Set Default Spawn Position, Player
/// Info Update, Set Center Chunk, Game Event (start waiting for chunks)
/// and the initial Synchronize Player Position. Afterwards the client's
/// packets are read on a background task so the periodic keep-alive can be
/// sent even while no packet arrives; keep-alive echo and teleport
/// confirmation are handled, the newest movement packet goes into the
/// game thread's slot, and everything else is logged and ignored.
///
/// The player's game state (who is online, whether the entry teleport was
/// confirmed, the newest movement) lives on the game thread: this task only
/// sends the reliable `Join`/`TeleportAck`/`Quit` upward and writes back
/// whatever the tick asks for (M4.1: nothing yet).
///
/// Unlike the states before it, play runs without a global timeout.
///
/// Chunks (step 3.3c) are read by the loader pool, never here: this task
/// queues one batch read over the pool's bounded channel and awaits the
/// reply inside the `select!` loop below, so the keep-alive branch keeps
/// firing while disk reads and payload builds happen on pool threads.
// SOURCE: wiki, unverified: the join order and field values are documented,
// never compared with a vanilla server (see docs/SOURCES.md).
pub(super) async fn play_state<R, W>(
    reader: R,
    mut writer: W,
    session: Session<'_>,
    game: GameHandle,
) -> Result<(), ConnectionError>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin,
{
    let Session {
        game_data,
        status,
        client,
        ids,
        world,
    } = session;
    let player_name = client.player_name.as_str();
    // Chunks go out inside this radius only: what the client asked for in
    // configuration, never more than Login (play) announced (part A, 6).
    let radius = send_radius(client.view_distance, world.info.view_distance);
    // The entity id of Login (play) comes from the game thread's counter:
    // the first player of a server keeps the id the join always announced.
    let player_id = game.next_player_id();
    info!(
        client_view_distance = ?client.view_distance,
        server_view_distance = world.info.view_distance,
        radius,
        player = %player_name,
        %player_id,
        "chunk send radius chosen"
    );
    // Packet 1..6 of the join (module documentation) — recorded packet by
    // packet by the session trace as they go out.
    // The saved state of a returning player (Шаг 18a): read off the store on
    // a blocking thread, never on the async task. `None` when persistence is
    // off and when the file is missing or broken.
    let saved = match game.playerdata() {
        Some(runtime) => read_saved(Arc::clone(runtime), player_name).await,
        None => None,
    };
    if let Some(saved) = &saved {
        if !saved.is_overworld() {
            warn!(
                player = %player_name,
                dimension = %saved.dimension,
                "the saved dimension is not the overworld; joining at the world spawn"
            );
        }
    }
    // Game mode: the configuration wins unless `force_gamemode` is off and
    // the file carries a usable `playerGameType` (Шаг 18a).
    let game_mode = resolve_game_mode(&game, saved.as_ref());
    // Operator level of the session (Шаг 25b): selects the command tree the
    // join declares and what the game thread accepts from this connection.
    let op_level = game.op_level(player_name);
    // Where this player enters and with which vitals.
    let entry = resolve_entry(&world.info, saved.as_ref());
    join::send_join(
        &mut writer,
        game_data,
        status,
        player_name,
        player_id,
        game_mode,
        op_level,
        entry,
        ids,
        &world.info,
        &world.clock,
    )
    .await?;
    // The connection's outbound queue, the kick flag and the movement slot
    // are all created here and half of each goes to the game thread.
    let (outbound, mut outbound_rx) =
        tokio::sync::mpsc::channel::<ServerMessage>(OUTBOUND_CAPACITY);
    let kick = Arc::new(KickFlag::default());
    let last_move = Arc::new(MoveSlot::default());
    let join = PlayerJoin {
        id: player_id,
        name: player_name.to_owned(),
        view_distance: radius,
        spawn: world.info.player_spawn_override.unwrap_or(world.info.spawn),
        game_mode,
        op_level,
        pose: Some(entry.pose),
        health: entry.health,
        food: entry.food,
        saturation: entry.saturation,
        saved_inventory: saved
            .as_ref()
            .map(|saved| saved.inventory.clone())
            .unwrap_or_default(),
        connection: PlayerConnection {
            outbound,
            kick: Arc::clone(&kick),
            last_move: Arc::clone(&last_move),
        },
    };
    if let Err(err) = game.send(ToGame::Join(Box::new(join))).await {
        warn!(%err, player = %player_name, "the game thread is gone, the player is not registered");
    }
    // Unregisters the player on every exit of this task (error, disconnect
    // or panic) without needing an unwind-safe async path.
    let _guard = PlayerGuard {
        game: game.clone(),
        id: player_id,
    };

    // Queue the world read right away: from here on the pool owns disk I/O
    // and payload building, this task only selects on the reply channel.
    let mut loading = match &world.loader {
        Some(loader) => match loader.load_batch().await {
            Ok(pending) => {
                info!(player = %player_name, "chunk batch requested from the loader");
                Some(pending)
            }
            Err(err) => {
                warn!(%err, "chunk loader unavailable, no chunks will be sent");
                None
            }
        },
        None => {
            // The configuration refuses to start without a world (server
            // crate); this still fires for in-process servers started by
            // tests directly through `net::serve`.
            warn!(
                player = %player_name,
                "no chunk loader: this server sends no chunks at all"
            );
            None
        }
    };
    // The client's chunk cache centre (M4.4 B): the entry chunk first, then
    // the chunk of every `StreamChunks` event. The join window is built from
    // it once the world is ready, so a player that moved before the read
    // finished still gets exactly its current window.
    let mut stream_center = chunk_of_position(entry.pose.x, entry.pose.z);

    // Frames are read on a background task: reading must survive the
    // select-loop branches below (a cancelled frame read would drop bytes
    // it already consumed and desynchronise the stream), while the keep
    // alive must go out even when the client sends nothing.
    let (frame_tx, mut frame_rx) =
        tokio::sync::mpsc::channel::<Result<Vec<u8>, ConnectionError>>(16);
    tokio::spawn(async move {
        let mut reader = reader;
        loop {
            match read_tracked(&mut reader, ProtocolState::Play).await {
                Ok(body) => {
                    if frame_tx.send(Ok(body)).await.is_err() {
                        break;
                    }
                }
                Err(err) => {
                    let _ = frame_tx.send(Err(err)).await;
                    break;
                }
            }
        }
    });

    let mut keep_alive =
        tokio::time::interval_at(Instant::now() + KEEP_ALIVE_INTERVAL, KEEP_ALIVE_INTERVAL);
    let mut watch = KeepAliveWatch::default();
    // Step 3.3d: no pace until the client names one — the burst opens
    // with its first flush instead of going out whole (batch module: the
    // recorded vanilla burst is 9 of 72 chunks before the answer).
    let mut pace = ChunkPace::default();
    // The burst on its way: written one sub-batch per turn of this loop,
    // never inside one branch — the reader stays serviceable between two
    // sub-batches, so a keep-alive is answered and the pace answer lands
    // while the burst is still going (the sub_batches=1 symptom: writing
    // the whole burst in the loading branch folded the read side into the
    // write, and `chunk_batch_received` arrived only after it).
    let mut pending: Option<PendingBatch> = None;
    loop {
        tokio::select! {
            // The client must answer the outstanding keep-alive in time,
            // otherwise the connection ends (like a kick).
            _ = wait_for_deadline(watch.deadline()) => {
                return Err(ConnectionError::KeepAliveTimeout);
            }
            _ = keep_alive.tick() => {
                let packet = KeepAlive { id: keep_alive_millis() };
                write_tracked(
                    &mut writer,
                    ProtocolState::Play,
                    ids.id(KeepAlive::KEY),
                    &packet.encode_payload(),
                )
                .await?;
                watch.on_sent(Instant::now());
            }
            // The world read finished: the batch goes out here, in its own
            // branch, so nothing else of the loop waited for the disk.
            result = batch_reply(&mut loading), if loading.is_some() => {
                loading = None;
                match result {
                    Ok(Ok(chunks)) => {
                        info!(found = chunks.len(), "world read finished, chunks found");
                        pending = Some(PendingBatch::new(
                            chunks,
                            stream_center.0,
                            stream_center.1,
                            radius,
                        ));
                    }
                    Ok(Err(err)) => warn!(%err, "world read failed, no chunks sent"),
                    Err(err) => warn!(%err, "chunk loader dropped the reply"),
                }
            }
            // One sub-batch of the queue — the opening flush right away, the
            // paced tail one game tick after the previous one, and after
            // the opening only once the pace answer (or its guard deadline)
            // is in. From M4.4 B the sender stays for the whole session: a
            // window move appends to its queue and wakes this arm
            // ([`Stage::Parked`] leaves it silent while nothing is queued).
            turn = wait_turn(pending.as_ref().map(PendingBatch::stage)), if pending.is_some() => {
                let Some(batch) = pending.as_mut() else {
                    // The arm is guarded by `is_some()`; keep the branch
                    // exhaustive instead of an unreachable assumption.
                    continue;
                };
                debug_assert!(turn.is_some(), "a pending burst always has a stage");
                let _ = batch.send_next(&mut writer, ids, &pace).await?;
            }
            // The game thread asked this connection to send a packet.
            // M4.1's tick sends none; the arm keeps the path ready and
            // notices the end of the queue (a quit or a kick).
            message = outbound_rx.recv() => {
                match message {
                    Some(ServerMessage::Send { id, payload }) => {
                        write_tracked(&mut writer, ProtocolState::Play, id, &payload).await?;
                    }
                    // A player picked up an item (Шаг 55a): `take_item_entity`.
                    Some(ServerMessage::TakeItem {
                        item_entity_id,
                        collector_id,
                        count,
                    }) => {
                        let packet = TakeItemEntity {
                            item_entity_id,
                            collector_id,
                            count,
                        };
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(TakeItemEntity::KEY),
                            &packet.encode_payload()?,
                        )
                        .await?;
                    }
                    // A batch of entity ids goes away (Шаг 55a item pickup).
                    Some(ServerMessage::RemoveEntities { ids: removed }) => {
                        let packet = RemoveEntities {
                            entity_ids: removed,
                        };
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(RemoveEntities::KEY),
                            &packet.encode_payload()?,
                        )
                        .await?;
                    }
                    // One set_entity_data (Шаг 55c partial item pickup).
                    Some(ServerMessage::SetEntityData {
                        entity_id,
                        metadata,
                    }) => {
                        let packet = SetEntityData {
                            entity_id,
                            metadata,
                        };
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(SetEntityData::KEY),
                            &packet.encode_payload()?,
                        )
                        .await?;
                    }
                    // A positional sound (Шаг 57a item lava death).
                    Some(ServerMessage::Sound(packet)) => {
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(Sound::KEY),
                            &packet.encode_payload()?,
                        )
                        .await?;
                    }
                    // A block changed (Шаг 13b): the connection resolves the
                    // wire id and writes `block_update`.
                    Some(ServerMessage::BlockUpdate { position, state }) => {
                        let packet = BlockUpdate { position, state };
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(BlockUpdate::KEY),
                            &packet.encode_payload(),
                        )
                        .await?;
                    }
                    // The digger's action is acknowledged (Шаг 13b): the
                    // connection writes `block_changed_ack` with the echoed
                    // sequence.
                    Some(ServerMessage::BlockChangedAck { sequence }) => {
                        let packet = BlockChangedAck { sequence };
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(BlockChangedAck::KEY),
                            &packet.encode_payload(),
                        )
                        .await?;
                    }
                    // The selected hotbar slot (Шаг 24a): `set_held_slot`. The join sends
                    // it before the inventory content.
                    Some(ServerMessage::SetHeldSlot { slot }) => {
                        let packet = SetHeldSlot { slot };
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(SetHeldSlot::KEY),
                            &packet.encode_payload(),
                        )
                        .await?;
                    }
                    // The whole player inventory (Шаг 24a): window 0, the
                    // 46-slot menu and an empty cursor.
                    Some(ServerMessage::ContainerSetContent { state_id, items, carried }) => {
                        let packet = ContainerSetContent {
                            window: 0,
                            state_id,
                            items,
                            carried,
                        };
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(ContainerSetContent::KEY),
                            &packet.encode_payload(),
                        )
                        .await?;
                    }
                    // One player-inventory slot changed (Шаг 24a): the answer
                    // to a creative pick that added an item.
                    Some(ServerMessage::ContainerSetSlot {
                        state_id,
                        slot,
                        item,
                    }) => {
                        let packet = ContainerSetSlot {
                            window: 0,
                            state_id,
                            slot,
                            item,
                        };
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(ContainerSetSlot::KEY),
                            &packet.encode_payload(),
                        )
                        .await?;
                    }
                    // A block broke (Шаг 14c): the connection writes
                    // `level_event` with the block-break effect. The trailing
                    // byte is the traced constant (its meaning is not
                    // established; see `LevelEvent`).
                    Some(ServerMessage::LevelEvent { position, state }) => {
                        let packet = LevelEvent {
                            event: LevelEvent::EVENT_BLOCK_BREAK,
                            position,
                            data: state,
                            trailing: LevelEvent::TRACED_TRAILING,
                        };
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(LevelEvent::KEY),
                            &packet.encode_payload(),
                        )
                        .await?;
                    }
                    // A dig reached a new crack stage (Шаг 16a.3): the
                    // connection writes `block_destruction` with the digger's
                    // entity id and the stage byte. Observers only.
                    Some(ServerMessage::BlockDestruction {
                        digger,
                        position,
                        stage,
                    }) => {
                        let packet = BlockDestruction {
                            entity_id: digger,
                            position,
                            stage,
                        };
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(BlockDestruction::KEY),
                            &packet.encode_payload(),
                        )
                        .await?;
                    }
                    // The player's window moved (M4.4 B, ШАГ 3): the centre
                    // goes out first, then the traced forgets (chunks that
                    // were already sent), and the entering chunks join the
                    // queue the batch arm drains.
                    Some(ServerMessage::StreamChunks {
                        center,
                        add,
                        remove,
                    }) => {
                        stream_center = (center.0, center.1);
                        if let Some(batch) = pending.as_mut() {
                            let queued =
                                write_window_move(&mut writer, ids, batch, center, &add, &remove)
                                    .await?;
                            debug!(
                                center_x = center.0,
                                center_z = center.1,
                                add = add.len(),
                                remove = remove.len(),
                                queued,
                                "window move"
                            );
                        } else {
                            // No ready world yet: the centre is tracked and
                            // the join window is built at it once the read
                            // finishes, so nothing is sent outside the new
                            // window.
                            debug!(
                                center_x = center.0,
                                center_z = center.1,
                                "window move before the world was ready"
                            );
                        }
                    }
                    // The whole window must be re-sent (Шаг 60a): the client
                    // dropped its level on `respawn`. The centre goes out,
                    // then the full window is queued.
                    Some(ServerMessage::ResyncChunks { center }) => {
                        stream_center = center;
                        if let Some(batch) = pending.as_mut() {
                            let center_packet = SetCenterChunk {
                                chunk_x: center.0,
                                chunk_z: center.1,
                            };
                            write_tracked(
                                &mut writer,
                                ProtocolState::Play,
                                ids.id(SetCenterChunk::KEY),
                                &center_packet.encode_payload(),
                            )
                            .await?;
                            batch.reset_window(center);
                            debug!(
                                center_x = center.0,
                                center_z = center.1,
                                "chunk window resync after respawn"
                            );
                        }
                    }
                    // A player became visible, stopped being visible or moved
                    // (M4.5 Шаг 3): the connection turns the event into the
                    // entity packets, in the order the trace records.
                    Some(ServerMessage::StreamEntities {
                        swings,
                        spawn,
                        states,
                        remove,
                        moves,
                        item_spawn,
                        item_remove,
                        item_moves,
                    }) => {
                        entities::write_entity_stream(
                            &mut writer,
                            ids,
                            &swings,
                            &spawn,
                            &states,
                            &remove,
                            &moves,
                            &item_spawn,
                            &item_remove,
                            &item_moves,
                        )
                        .await?;
                    }
                    // The game thread ends this session with a reason the client shows
                    // (Шаг 20a): write the play-state `disconnect` and stop
                    // reading. The queue closes right after (the player is
                    // removed), so this arm is also the last message.
                    Some(ServerMessage::Disconnect { reason }) => {
                        if let Some(packet) = disconnect_packet(reason) {
                            write_tracked(
                                &mut writer,
                                ProtocolState::Play,
                                ids.id(DisconnectPlay::KEY),
                                &packet.encode_payload()?,
                            )
                            .await?;
                            debug!(reason = reason.message(), "disconnect sent");
                        }
                        return Ok(());
                    }
                    // One chat line of the world (Шаг 25a): `player_chat` with
                    // the runtime id of its key, the same bytes for every
                    // recipient.
                    Some(ServerMessage::PlayerChat(line)) => {
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(PlayerChat::KEY),
                            &line.encode_payload()?,
                        )
                        .await?;
                    }
                    // One system line (Шаг 25a): join/leave and the command
                    // replies.
                    Some(ServerMessage::SystemChat(line)) => {
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(SystemChat::KEY),
                            &line.encode_payload()?,
                        )
                        .await?;
                    }
                    // Tab completion (Шаг 31a.2): the answer to one
                    // `command_suggestion` request.
                    Some(ServerMessage::CommandSuggestions(suggestions)) => {
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(CommandSuggestions::KEY),
                            &suggestions.encode_payload()?,
                        )
                        .await?;
                    }
                    // The abilities of the player (Шаг 25b/25c).
                    Some(ServerMessage::PlayerAbilities(abilities)) => {
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(PlayerAbilities::KEY),
                            &abilities.encode_payload(),
                        )
                        .await?;
                    }
                    // The tab-list game mode of one player (Шаг 25b).
                    Some(ServerMessage::PlayerInfoGameMode(update)) => {
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(PlayerInfoGameMode::KEY),
                            &update.encode_payload(),
                        )
                        .await?;
                    }
                    // A game event of the mode change (Шаг 25c).
                    Some(ServerMessage::GameEvent(event)) => {
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(GameEvent::KEY),
                            &event.encode_payload(),
                        )
                        .await?;
                    }
                    // A world clock update (Шаг 25b `/time set`).
                    Some(ServerMessage::SetTime(packet)) => {
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(SetTime::KEY),
                            &packet.encode_payload(),
                        )
                        .await?;
                    }
                    // Health/food/saturation of the player (Шаг 59):
                    // `set_health`.
                    Some(ServerMessage::SetHealth(packet)) => {
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(SetHealth::KEY),
                            &packet.encode_payload(),
                        )
                        .await?;
                    }
                    // The respawn reset (Шаг 59): `respawn`.
                    Some(ServerMessage::Respawn(packet)) => {
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(Respawn::KEY),
                            &packet.encode_payload()?,
                        )
                        .await?;
                    }
                    // A living-entity event (Шаг 59): `entity_event`.
                    Some(ServerMessage::EntityEvent(packet)) => {
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(EntityEvent::KEY),
                            &packet.encode_payload(),
                        )
                        .await?;
                    }
                    // A server teleport (Шаг 25b `/tp`).
                    Some(ServerMessage::PlayerPosition {
                        teleport_id,
                        x,
                        y,
                        z,
                        yaw,
                        pitch,
                    }) => {
                        let packet = SynchronizePlayerPosition {
                            teleport_id,
                            x,
                            y,
                            z,
                            velocity_x: 0.0,
                            velocity_y: 0.0,
                            velocity_z: 0.0,
                            yaw,
                            pitch,
                            flags: 0,
                        };
                        write_tracked(
                            &mut writer,
                            ProtocolState::Play,
                            ids.id(SynchronizePlayerPosition::KEY),
                            &packet.encode_payload(),
                        )
                        .await?;
                    }
                    // The game thread dropped this player (quit); the
                    // connection closes. The kick reason is read in M4.1's
                    // kick policy (see the game module).
                    None => return Ok(()),
                }
            }
            frame = frame_rx.recv() => {
                let body = match frame {
                    Some(Ok(body)) => body,
                    Some(Err(err)) => return Err(err),
                    // The reader finished without a pending error: the
                    // client is gone and the connection simply closes.
                    None => return Ok(()),
                };
                let (packet_id, mut payload) = decode_frame(&body)?;
                match packet_id {
                    id if id == ids.id(ConfirmTeleportation::KEY) => {
                        let confirm = ConfirmTeleportation::decode_payload(&mut payload)?;
                        payload.ensure_empty()?;
                        debug!(
                            teleport_id = confirm.teleport_id,
                            x = confirm.x,
                            y = confirm.y,
                            z = confirm.z,
                            "teleport confirmed"
                        );
                        // The game thread only trusts movement after this.
                        if let Err(err) = game
                            .send(ToGame::TeleportAck {
                                id: player_id,
                                teleport_id: confirm.teleport_id,
                            })
                            .await
                        {
                            warn!(%err, "the game thread is gone, teleport ack dropped");
                        }
                    }
                    id if id == ids.id(KeepAlive::SERVERBOUND_KEY) => {
                        let keep_alive = KeepAlive::decode_payload(&mut payload)?;
                        payload.ensure_empty()?;
                        debug!(keep_alive_id = keep_alive.id, "keep alive answered");
                        watch.on_acked();
                    }
                    // Step 3.3d: the client names the pace it wants the
                    // following bursts in; the connection ignores claims
                    // that are not a sane rate (chunk_pace keeps the old
                    // one instead).
                    id if id == ids.id(ChunkBatchReceived::KEY) => {
                        let ack = ChunkBatchReceived::decode_payload(&mut payload)?;
                        payload.ensure_empty()?;
                        // The pacing floats: the client names how many
                        // chunks per tick it wants in the next bursts.
                        info!(
                            chunks_per_tick = ack.chunks_per_tick,
                            "chunk_batch_received: pace chosen by the client"
                        );
                        pace.ack(ack.chunks_per_tick);
                        // A burst waiting for exactly this answer starts
                        // its tail at once (the vanilla trace sends the
                        // second flush right behind the first answer).
                        if let Some(batch) = pending.as_mut() {
                            batch.on_paced();
                        }
                    }
                    id if id == ids.id(ClientInformation::PLAY_KEY) => {
                        let info = ClientInformation::decode_payload(&mut payload)?;
                        payload.ensure_empty()?;
                        debug!(
                            locale = %info.locale,
                            view_distance = info.view_distance,
                            "client information received"
                        );
                    }
                    id if id == ids.id(PLAY_PLUGIN_MESSAGE) => {
                        // The channel name is worth logging; M2 ignores the
                        // payload of plugin messages.
                        let channel = payload.read_string(MAX_STRING_CHARS)?;
                        debug!(%channel, "plugin message received, ignored");
                    }
                    // Movement: the connection only classifies the packet
                    // (it matched the runtime id); the newest one goes into
                    // the player's slot and the game thread decodes and
                    // applies it in the tick (M4.2, ARCH-M4 §0).
                    id if id == ids.id(MOVE_PLAYER_POS) => {
                        store_move(&last_move, MoveKind::Pos, &mut payload, id)?;
                    }
                    id if id == ids.id(MOVE_PLAYER_POS_ROT) => {
                        store_move(&last_move, MoveKind::PosRot, &mut payload, id)?;
                    }
                    id if id == ids.id(MOVE_PLAYER_ROT) => {
                        store_move(&last_move, MoveKind::Rot, &mut payload, id)?;
                    }
                    id if id == ids.id(MOVE_PLAYER_STATUS_ONLY) => {
                        store_move(&last_move, MoveKind::StatusOnly, &mut payload, id)?;
                    }
                    // Input flags and swings (M4.5 step 8): the connection
                    // stores them beside the movement, and the game thread
                    // applies them in the tick. The bits named in
                    // `PlayerInput` are the step-8 report's hypothesis (0x20
                    // sneak, 0x40 sprint), not established by data.
                    id if id == ids.id(PlayerInput::KEY) => {
                        let input = PlayerInput::decode_payload(&mut payload)?;
                        payload.ensure_empty()?;
                        last_move.store_input(input.flags);
                        trace!(flags = input.flags, "player_input stored");
                    }
                    id if id == ids.id(PlayerCommand::KEY) => {
                        // Sprint toggle (Шаг 15): the r3 trace shows action 1
                        // at every sprint start and action 2 at every stop, so
                        // the action — not the `player_input` `0x40` bit — is
                        // the sprint state. Other actions are logged and
                        // ignored. SOURCE: live trace; the public action list
                        // of this client version was not available offline.
                        let command = PlayerCommand::decode_payload(&mut payload)?;
                        payload.ensure_empty()?;
                        match command.action {
                            1 => last_move.store_command(true),
                            2 => last_move.store_command(false),
                            _ => debug!(
                                entity_id = command.entity_id,
                                action = command.action,
                                data = command.data,
                                "player_command action not mapped, ignored"
                            ),
                        }
                    }
                    id if id == ids.id(Punch::KEY) => {
                        Punch::decode_payload(&mut payload)?;
                        last_move.store_swing();
                        trace!("punch stored as a swing");
                    }
                    // Block breaking (Шаг 13b): the connection classifies the
                    // packet and hands the fields to the game thread, which
                    // owns what the action means (a block write and the
                    // broadcasts). The server trusts the client here — no
                    // mining timer (docs/BLOCK-BREAKING.md §4.2).
                    id if id == ids.id(PlayerAction::KEY) => {
                        let action = PlayerAction::decode_payload(&mut payload)?;
                        payload.ensure_empty()?;
                        trace!(
                            action = action.action,
                            x = action.position.x,
                            y = action.position.y,
                            z = action.position.z,
                            face = action.face,
                            sequence = action.sequence,
                            "player_action forwarded to the game thread"
                        );
                        if let Err(err) = game
                            .send(ToGame::BlockAction(BlockAction {
                                id: player_id,
                                action: action.action,
                                position: action.position,
                                sequence: action.sequence,
                            }))
                            .await
                        {
                            warn!(%err, "the game thread is gone, block action dropped");
                        }
                    }
                    // The creative inventory (Шаг 24a): a slot write, a hotbar
                    // selection or a pick. The game thread owns the model and
                    // the answers.
                    id if id == ids.id(SetCreativeModeSlot::KEY) => {
                        let packet = SetCreativeModeSlot::decode_payload(&mut payload)?;
                        payload.ensure_empty()?;
                        if let Err(err) = game
                            .send(ToGame::SetCreativeSlot {
                                id: player_id,
                                slot: packet.slot,
                                item: packet.item,
                            })
                            .await
                        {
                            warn!(%err, "the game thread is gone, creative slot dropped");
                        }
                    }
                    id if id == ids.id(SetCarriedItem::KEY) => {
                        let packet = SetCarriedItem::decode_payload(&mut payload)?;
                        payload.ensure_empty()?;
                        if let Err(err) = game
                            .send(ToGame::SelectSlot {
                                id: player_id,
                                slot: packet.slot,
                            })
                            .await
                        {
                            warn!(%err, "the game thread is gone, hotbar selection dropped");
                        }
                    }
                    id if id == ids.id(ClientCommand::KEY) => {
                        let packet = ClientCommand::decode_payload(&mut payload)?;
                        payload.ensure_empty()?;
                        if let Err(err) = game
                            .send(ToGame::ClientCommand {
                                id: player_id,
                                action: packet.action,
                            })
                            .await
                        {
                            warn!(%err, "the game thread is gone, client command dropped");
                        }
                    }
                    id if id == ids.id(ContainerClick::KEY) => {
                        let packet = ContainerClick::decode_payload(&mut payload)?;
                        payload.ensure_empty()?;
                        if let Err(err) = game
                            .send(ToGame::ContainerClick {
                                id: player_id,
                                click: packet,
                            })
                            .await
                        {
                            warn!(%err, "the game thread is gone, container click dropped");
                        }
                    }
                    id if id == ids.id(ContainerClose::KEY) => {
                        let packet = ContainerClose::decode_payload(&mut payload)?;
                        payload.ensure_empty()?;
                        let _ = packet;
                        if let Err(err) = game
                            .send(ToGame::ContainerClose { id: player_id })
                            .await
                        {
                            warn!(%err, "the game thread is gone, container close dropped");
                        }
                    }
                    id if id == ids.id(PickItemFromBlock::KEY) => {
                        let packet = PickItemFromBlock::decode_payload(&mut payload)?;
                        payload.ensure_empty()?;
                        if let Err(err) = game
                            .send(ToGame::PickItem {
                                id: player_id,
                                position: packet.position,
                            })
                            .await
                        {
                            warn!(%err, "the game thread is gone, pick dropped");
                        }
                    }
                    // Block placing (Шаг 24b): the connection decodes every
                    // field of `use_item_on`; the tick decides what happens.
                    id if id == ids.id(UseItemOn::KEY) => {
                        let packet = UseItemOn::decode_payload(&mut payload)?;
                        payload.ensure_empty()?;
                        let action = BlockPlacement {
                            id: player_id,
                            hand: packet.hand,
                            position: packet.position,
                            face: packet.face,
                            cursor: (packet.cursor_x, packet.cursor_y, packet.cursor_z),
                            inside_block: packet.inside_block,
                            world_border: packet.world_border,
                            sequence: packet.sequence,
                        };
                        if let Err(err) = game.send(ToGame::UseItemOn(action)).await {
                            warn!(%err, "the game thread is gone, placement dropped");
                        }
                    }
                    // Chat (Шаг 25a): only the text is read; the game thread
                    // owns the broadcast to every client.
                    id if id == ids.id(ChatMessage::KEY) => {
                        let chat = ChatMessage::decode_payload(&mut payload)?;
                        if let Err(err) = game
                            .send(ToGame::Chat {
                                id: player_id,
                                message: chat.message,
                            })
                            .await
                        {
                            warn!(%err, "the game thread is gone, chat dropped");
                        }
                    }
                    // Commands (Шаг 25b): both the unsigned and the signed
                    // variants carry the text first; the game thread decides
                    // what it means.
                    id if id == ids.id(ChatCommand::KEY) => {
                        let command = ChatCommand::decode_payload(&mut payload)?;
                        if let Err(err) = game
                            .send(ToGame::Command {
                                id: player_id,
                                command: command.command,
                            })
                            .await
                        {
                            warn!(%err, "the game thread is gone, command dropped");
                        }
                    }
                    id if id == ids.id(ChatCommandSigned::KEY) => {
                        let command = ChatCommandSigned::decode_payload(&mut payload)?;
                        if let Err(err) = game
                            .send(ToGame::Command {
                                id: player_id,
                                command: command.command,
                            })
                            .await
                        {
                            warn!(%err, "the game thread is gone, command dropped");
                        }
                    }
                    // Tab completion (Шаг 31a.2): the text is a suggestion
                    // request, not a command to run.
                    id if id == ids.id(CommandSuggestion::KEY) => {
                        let request = CommandSuggestion::decode_payload(&mut payload)?;
                        if let Err(err) = game
                            .send(ToGame::Suggest {
                                id: player_id,
                                request_id: request.id,
                                text: request.text,
                            })
                            .await
                        {
                            warn!(%err, "the game thread is gone, suggestion dropped");
                        }
                    }
                    // M2 has no gameplay: unknown or not-yet-handled
                    // serverbound packets must not drop the connection.
                    id => {
                        debug!(id, "ignoring serverbound play packet");
                    }
                }
            }
        }
    }
}

/// The play-state disconnect packet for a kick reason, when the client is
/// meant to see it (Шаг 20a).
///
/// `SendQueueOverflow` is not shown: the queue that would carry the packet is
/// the full one. The duplicate login carries the vanilla translation key of
/// the S15 trace.
fn disconnect_packet(reason: KickReason) -> Option<DisconnectPlay> {
    match reason {
        KickReason::DuplicateLogin => Some(DisconnectPlay {
            reason: DisconnectPlay::DUPLICATE_LOGIN.to_owned(),
        }),
        KickReason::SendQueueOverflow => None,
    }
}

/// Unregisters the player from the game thread when the play task ends.
///
/// Dropping the guard covers every exit (return, error or panic) without
/// an unwind-safe async path. The send is best-effort (`try_send`): a full
/// game queue drops the quit, which only leaves a stale player until the
/// connection's outbound queue is observed closed.
struct PlayerGuard {
    game: GameHandle,
    id: PlayerId,
}

impl Drop for PlayerGuard {
    fn drop(&mut self) {
        self.game.quit_now(self.id);
    }
}

/// Copies the newest movement payload into the player's slot.
///
/// The connection classifies the packet and keeps the bytes; the game thread
/// decodes them in the tick (M4.2). The whole payload is copied as-is, so a
/// malformed one is caught by the decoder, not here.
fn store_move(
    slot: &MoveSlot,
    kind: MoveKind,
    payload: &mut PacketReader<'_>,
    id: u32,
) -> Result<(), ConnectionError> {
    let length = payload.remaining();
    let bytes = payload.read_bytes(length)?.to_vec();
    slot.store(MoveState {
        kind,
        payload: bytes,
    });
    trace!(id, ?kind, length, "movement stored in the last-move slot");
    Ok(())
}

/// The one-shot answer of the loader pool: the shared world store of a
/// connection or the error of its read. Both sides of the pool move the
/// same `Arc<ChunkStore>` (Шаг 13a — a connection takes a snapshot and
/// borrows the payloads, never copying them), so the branches name one
/// type instead of the full nesting.
type BatchReply = Result<Arc<ChunkStore>, LoadError>;
/// Waits for the loader's reply on its one-shot channel.
///
/// While nothing is queued the receiver is `None` and this future never
/// resolves — the `select!` arm is guarded by the same option, this only
/// keeps the branch non-empty (the same shape as `wait_for_deadline`).
async fn batch_reply(
    loading: &mut Option<oneshot::Receiver<BatchReply>>,
) -> Result<BatchReply, oneshot::error::RecvError> {
    match loading {
        Some(pending) => pending.await,
        None => std::future::pending().await,
    }
}

/// The radius this connection sends chunks in (the owner's rule, part A 6):
/// the view distance the client asked for in configuration, capped by the
/// maximum Login (play) announced — the first is the client's own
/// `client_information`, the second is the server's `view_distance`
/// (`server.toml`, default [`DEFAULT_DISTANCES`]). A client that asked for
/// nothing — or for something impossible (a negative or absurdly large
/// value) — gets the maximum the server announced, never less than nothing
/// and never more than it.
fn send_radius(client_view_distance: Option<i32>, server_view_distance: i32) -> i32 {
    client_view_distance.map_or(server_view_distance, |requested| {
        requested.clamp(0, server_view_distance)
    })
}

#[cfg(test)]
mod send_radius_tests {
    use super::{send_radius, DEFAULT_DISTANCES};

    #[test]
    fn the_radius_is_the_client_request_capped_by_the_server_maximum() {
        assert_eq!(send_radius(Some(8), 10), 8, "the bot's own request");
        assert_eq!(send_radius(Some(10), 10), 10, "the announced maximum");
        assert_eq!(send_radius(Some(16), 10), 10, "a larger request is capped");
        assert_eq!(
            send_radius(Some(32), 10),
            10,
            "the client maximum is capped"
        );
    }

    #[test]
    fn the_configured_server_view_distance_caps_its_own() {
        assert_eq!(send_radius(None, 6), 6, "no request: the configured one");
        assert_eq!(send_radius(Some(8), 6), 6, "a larger request is capped");
        assert_eq!(send_radius(Some(3), 6), 3, "a smaller one stands");
    }

    #[test]
    fn a_missing_or_impossible_request_falls_back_safely() {
        assert_eq!(
            send_radius(None, DEFAULT_DISTANCES),
            10,
            "no request: the announced maximum"
        );
        assert_eq!(
            send_radius(Some(0), 10),
            0,
            "never below what the client asks"
        );
        assert_eq!(
            send_radius(Some(-5), 10),
            0,
            "an absurd request clamps down"
        );
    }
}
