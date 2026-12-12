//! Messages crossing the game-thread boundary (ARCH-M4 §0).
//!
//! Upward (`ToGame`) the reliable messages travel with `send().await`: a
//! stalled network task only stalls itself. Downward each connection has
//! its own bounded queue (`ServerMessage`); the tick never blocks on it
//! (see the kick policy in [`Region::deliver`](super::Region::deliver)).
//! Movement is not a message but the [`MoveSlot`] of the player: the newest
//! packet wins and the old one is dropped.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use protocol::{ItemStack, Position};
use tokio::sync::mpsc;

use super::entities::{
    EntityMove, EntityRemove, EntitySpawn, EntityStateUpdate, ItemMove, ItemSpawn,
};
use super::region::PlayerPos;
use playerdata::SavedItem;

/// Position of a player inside the game thread.
///
/// It is also the entity id of Login (play) for the first player of a
/// server: the counter starts at one, so a single connection keeps the id
/// the join always announced.
pub type PlayerId = i32;

/// Connection → game thread.
///
/// Sent with `send().await`: the message is never lost, and only the
/// sending connection task waits when the queue is full.
#[derive(Debug)]
pub enum ToGame {
    /// A connection reached the play state and registers its player.
    Join(Box<PlayerJoin>),
    /// The client confirmed the server teleport that carried this id.
    TeleportAck {
        /// Player whose teleport was confirmed.
        id: PlayerId,
        /// Teleport id echoed by the client.
        teleport_id: i32,
    },
    /// The connection ended; the player leaves the world.
    Quit {
        /// Player that is leaving.
        id: PlayerId,
    },
    /// A `player_action` (41) that reached the game thread (Шаг 13b).
    ///
    /// The connection classifies the packet by its runtime id and keeps the
    /// fields verbatim; the tick decides what the action means (which is game
    /// state, `apply` in `mod.rs` + `block_action.rs`).
    BlockAction(BlockAction),
    /// A creative-mode client wrote one player-inventory slot (Шаг 24a).
    SetCreativeSlot {
        /// Player that wrote the slot.
        id: PlayerId,
        /// Player-inventory menu slot (`0..=45`).
        slot: i16,
        /// The new stack (possibly empty).
        item: ItemStack,
    },
    /// The client selected a hotbar slot (Шаг 24a); no answer is sent.
    SelectSlot {
        /// Player that selected.
        id: PlayerId,
        /// Hotbar slot (`0..=8`).
        slot: i16,
    },
    /// A player clicked a slot in the player inventory window (Шаг 41).
    ContainerClick {
        /// Player that clicked.
        id: PlayerId,
        /// The decoded click (window, state, slot, button, mode, predictions).
        click: protocol::ContainerClick,
    },
    /// A player closed the player inventory window (Шаг 41).
    ContainerClose {
        /// Player that closed.
        id: PlayerId,
    },
    /// Creative "pick block" (Шаг 24a): the block, not its state.
    PickItem {
        /// Player that picked.
        id: PlayerId,
        /// Clicked block.
        position: Position,
    },
    /// Right click on a block (Шаг 24b): the placement request.
    UseItemOn(BlockPlacement),
    /// A player typed a chat line (Шаг 25a). The tick broadcasts it as
    /// `player_chat` to every client, the sender included.
    Chat {
        /// Player that typed.
        id: PlayerId,
        /// The line, already capped to the protocol's 256 characters.
        message: String,
    },
    /// A player sent a command (Шаг 25b): `chat_command` or
    /// `chat_command_signed`, the leading `/` already removed.
    ///
    /// The game thread owns what the command means; the connection only
    /// decodes the text.
    Command {
        /// Player that sent it.
        id: PlayerId,
        /// Command text without the slash, capped to 256 characters.
        command: String,
    },
    /// A player sent a `client_command` (Шаг 59): the death-screen respawn is
    /// action 0. The game thread decides what the action means.
    ClientCommand {
        /// Player that sent it.
        id: PlayerId,
        /// Action id (`0` = perform respawn).
        action: i32,
    },
    /// A client asked for tab completion (Шаг 31a.2): the text it typed, the
    /// leading `/` included. The tick answers with `command_suggestions`
    /// computed from the player's operator-trimmed tree.
    Suggest {
        /// Player that asked.
        id: PlayerId,
        /// Request id the answer must echo.
        request_id: i32,
        /// Text as typed, the leading `/` included.
        text: String,
    },
}

/// One `use_item_on` (66) as the game thread receives it (Шаг 24b).
///
/// The connection only decodes the fields; the tick decides whether the
/// placement is allowed, which block and which state it leaves behind, and
/// what the actor and the observers see back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlockPlacement {
    /// Player that clicked.
    pub id: PlayerId,
    /// Hand: `0` main, `1` off hand.
    pub hand: i32,
    /// Clicked block.
    pub position: Position,
    /// Clicked face (`0` down, `1` up, `2` north, `3` south, `4` west,
    /// `5` east; [`protocol::UseItemOn`] constants).
    pub face: i32,
    /// Hit point inside the clicked block, `0.0..=1.0` per axis.
    pub cursor: (f32, f32, f32),
    /// Whether the player's own box intersects the clicked block.
    pub inside_block: bool,
    /// Whether the interaction crosses the world border.
    pub world_border: bool,
    /// The client's own counter, echoed in `block_changed_ack`.
    pub sequence: i32,
}

/// The fields of one `player_action` (41) as the game thread receives them
/// (Шаг 13b).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockAction {
    /// Player that acted.
    pub id: PlayerId,
    /// Action varint ([`protocol::PlayerAction`] constants: `0x00` start,
    /// `0x02` abort, `0x03` finish).
    pub action: i32,
    /// Target block.
    pub position: Position,
    /// The client's own counter, echoed back in `block_changed_ack`.
    pub sequence: i32,
}

/// Registration of a joining player: who they are and how to reach them.
#[derive(Debug)]
pub struct PlayerJoin {
    /// Player id (from the game thread's counter).
    pub id: PlayerId,
    /// Name of Login Start.
    pub name: String,
    /// View distance the client asked for, in chunks.
    pub view_distance: i32,
    /// Block the player joins at (the save's spawn).
    pub spawn: Position,
    /// Game mode the join announces (M4.5 Шаг 7.3); from
    /// [`GameConfig::default_game_mode`](super::GameConfig), or the saved
    /// `playerGameType` when `force_gamemode` is off (Шаг 18a).
    pub game_mode: i32,
    /// Operator level of the joining player (Шаг 25b): 0 or
    /// [`super::OP_LEVEL`], from the configured ops list.
    pub op_level: i32,
    /// Where the player enters the world (Шаг 18a): the saved pose of a
    /// returning player, already resolved against the spawn override and the
    /// dimension check, or `None` for a fresh player (the spawn block's
    /// centre, [`PlayerPos::entry`]).
    pub pose: Option<PlayerPos>,
    /// Health the join announces (Шаг 18a); the fresh player's is 20.
    pub health: f32,
    /// Food level the join announces (Шаг 18a); the fresh player's is 20.
    pub food: i32,
    /// Food saturation the join announces (Шаг 18a); a fresh player's is 5.
    pub saturation: f32,
    /// Hotbar the player file carried (Шаг 24d), in the player-file slot
    /// space. The game thread turns it into the inventory model; the
    /// connection has no item registry.
    pub saved_inventory: Vec<SavedItem>,
    /// How the game thread reaches this connection.
    pub connection: PlayerConnection,
}

/// The game thread's handle on one connection.
#[derive(Debug)]
pub struct PlayerConnection {
    /// Bounded queue of packets the connection must send. A full queue
    /// means the client is too slow (the kick policy acts on it).
    pub outbound: mpsc::Sender<ServerMessage>,
    /// Raised when the game thread kicks the connection.
    pub kick: Arc<KickFlag>,
    /// The movement slot the connection writes and the tick reads.
    pub last_move: Arc<MoveSlot>,
}

/// Game thread → connection.
#[derive(Debug)]
pub enum ServerMessage {
    /// A packet the connection encodes and sends now. M4.1's tick produces
    /// none yet; M4.4's streaming uses the same path.
    Send {
        /// Numeric packet id.
        id: u32,
        /// Payload (packet id excluded).
        payload: Vec<u8>,
    },
    /// The player's chunk window moved (M4.4 B, ШАГ 2): the tick's centre
    /// change for one player. The connection turns it into
    /// `set_chunk_cache_center`, `forget_level_chunk` and new chunk
    /// batches (Шаг 3). `add` and `remove` are the window difference around
    /// `center`, already in wire order.
    StreamChunks {
        /// New cache centre, in chunks.
        center: (i32, i32),
        /// Chunks entering the window, in window send order.
        add: Vec<(i32, i32)>,
        /// Chunks leaving the window, ascending `(x, z)` (the traced order).
        remove: Vec<(i32, i32)>,
    },
    /// Re-send the whole chunk window (Шаг 60a): after a respawn the client
    /// has dropped its level, so the server must push the window around
    /// `center` again. The connection clears its streaming bookkeeping and
    /// queues the full window.
    ResyncChunks {
        /// The new cache centre, in chunks.
        center: (i32, i32),
    },
    /// The entities a viewer starts or stops seeing, plus their movement
    /// (M4.5 Шаг 3; items added in Шаг 53a). The connection turns each list
    /// into the entity packets (spawn order per the trace); delivery uses the
    /// same `try_send` policy as every other tick → connection message.
    StreamEntities {
        /// Entities to spawn, in ascending id.
        spawn: Vec<EntitySpawn>,
        /// Metadata-state transitions, in ascending entity id.
        states: Vec<EntityStateUpdate>,
        /// Entities to remove, in ascending id.
        remove: Vec<EntityRemove>,
        /// Movement updates, in ascending id.
        moves: Vec<EntityMove>,
        /// This tick's swing broadcasts (M4.5 Шаг 11): one entry per packet,
        /// in ascending subject id.
        swings: Vec<PlayerId>,
        /// Dropped items to spawn, in ascending id (Шаг 53a). Each becomes
        /// `add_entity` (type 72) + `set_entity_data` — never tab, `player_info`
        /// or `update_attributes`.
        item_spawn: Vec<ItemSpawn>,
        /// Dropped item ids to remove, in ascending id (Шаг 53a); one
        /// `remove_entities` for the batch.
        item_remove: Vec<i32>,
        /// Dropped-item movement updates, in ascending id (Шаг 54d): each is a
        /// `set_entity_motion` and, when the delta fits, a `move_entity_pos`.
        item_moves: Vec<ItemMove>,
    },
    /// A player picked up an item (Шаг 55a): every viewer writes
    /// `take_item_entity` (`TakeItemEntity::KEY`), then the collector writes
    /// `container_set_slot`, then the item is removed (a separate
    /// [`ServerMessage::RemoveEntities`]).
    TakeItem {
        /// Item entity id.
        item_entity_id: i32,
        /// Collecting player id.
        collector_id: i32,
        /// Size of the picked-up stack.
        count: i32,
    },
    /// One `remove_entities` for a batch of entity ids (Шаг 55a item pickup).
    RemoveEntities {
        /// Entity ids to remove, ascending.
        ids: Vec<i32>,
    },
    /// One `set_entity_data` for an entity (Шаг 55c partial item pickup: the
    /// item's reduced count).
    SetEntityData {
        /// Entity id.
        entity_id: i32,
        /// Raw metadata bytes (the `0xFF` terminator included).
        metadata: Vec<u8>,
    },
    /// One positional sound (Шаг 57a: an item dying in lava plays the traced
    /// sound after its removal).
    Sound(protocol::Sound),
    /// One block changed this tick (Шаг 13b): the connection writes
    /// `block_update` (id resolved at runtime from `BlockUpdate::KEY`). Sent
    /// to every observer, the digger included.
    BlockUpdate {
        /// Block that changed.
        position: Position,
        /// New block state id (`0` = air).
        state: i32,
    },
    /// Echo of a `player_action` sequence (Шаг 13b): the connection writes
    /// `block_changed_ack` (`BlockChangedAck::KEY`). Sent to the digger only.
    BlockChangedAck {
        /// Sequence echoed back from the action.
        sequence: i32,
    },
    /// The selected hotbar slot (Шаг 24a): `set_held_slot`. The join sends it
    /// before the inventory content, as the vanilla S24a trace does.
    SetHeldSlot {
        /// Hotbar slot (`0..=8`).
        slot: i32,
    },
    /// The whole player-inventory window (Шаг 24a/41): `container_set_content`
    /// with window `0`, 46 slots and the carried stack.
    ContainerSetContent {
        /// Window state id (the join carries `1`).
        state_id: i32,
        /// Every menu slot, in menu order.
        items: Vec<ItemStack>,
        /// The stack held on the cursor.
        carried: ItemStack,
    },
    /// One player-inventory slot changed (Шаг 24a): `container_set_slot`,
    /// the answer to a creative pick that added an item.
    ContainerSetSlot {
        /// Window state id after the change.
        state_id: i32,
        /// Player-inventory menu slot.
        slot: i16,
        /// New stack of the slot.
        item: ItemStack,
    },
    /// A block broke (Шаг 14c): the connection writes `level_event` with the
    /// block-break effect (`LevelEvent::EVENT_BLOCK_BREAK`) and `data` =
    /// the state id the broken block had (`LevelEvent::KEY`). Sent to the
    /// observers of the break — the digger excluded, per the S3/S9 traces.
    LevelEvent {
        /// Block that broke.
        position: Position,
        /// The removed block's state id.
        state: i32,
    },
    /// A dig reached a new crack stage (Шаг 16a.3): the connection writes
    /// `block_destruction` with the digger's entity id and the stage byte
    /// (`BlockDestruction::KEY`). Sent to the observers of the dig only — the
    /// digger draws its own cracks, and the traces show none coming back to
    /// it.
    BlockDestruction {
        /// Entity id of the player digging.
        digger: PlayerId,
        /// Block being dug.
        position: Position,
        /// Crack stage byte (`0xFF` resets).
        stage: u8,
    },
    /// The game thread ends this connection with a reason the client shows
    /// (Шаг 20a): the duplicate-login kick. Sent right before the player is
    /// removed, so the queue closes after it; the connection writes the
    /// play-state `disconnect` and returns.
    Disconnect {
        /// Why the connection ends.
        reason: KickReason,
    },
    /// One chat line of the world (Шаг 25a): the connection writes
    /// `player_chat` with the runtime id of [`protocol::PlayerChat::KEY`].
    /// Sent to every client, the sender included.
    PlayerChat(protocol::PlayerChat),
    /// One system line (Шаг 25a): the connection writes `system_chat` for the
    /// join/leave lines and the command replies.
    SystemChat(protocol::SystemChat),
    /// The abilities of one player (Шаг 25b/25c): the connection writes
    /// `player_abilities`. A game-mode change sends it twice around the
    /// `game_event`, exactly as the S21 l2 trace does.
    PlayerAbilities(protocol::PlayerAbilities),
    /// The tab-list game mode of one player (Шаг 25b): `player_info_update`
    /// carrying only the game-mode action (19 bytes in the trace). Sent to
    /// every client on a `/gamemode` change.
    PlayerInfoGameMode(protocol::PlayerInfoGameMode),
    /// A game event (Шаг 25c): `game_event`. The mode change is event 3 with
    /// the new mode as its float value.
    GameEvent(protocol::GameEvent),
    /// A world clock update (Шаг 25b `/time set`): `set_time`, sent to every
    /// client of the world.
    SetTime(protocol::SetTime),
    /// The answer to a `command_suggestion` request (Шаг 31a.2): the
    /// connection writes `command_suggestions` with the runtime id of
    /// [`protocol::CommandSuggestions::KEY`].
    CommandSuggestions(protocol::CommandSuggestions),
    /// A server teleport (Шаг 25b `/tp`): `player_position` with a fresh
    /// teleport id the client confirms. The entity stream moves the
    /// observers.
    PlayerPosition {
        /// Teleport id the client must echo.
        teleport_id: i32,
        /// Target X position.
        x: f64,
        /// Target Y position.
        y: f64,
        /// Target Z position.
        z: f64,
        /// Target yaw in degrees.
        yaw: f32,
        /// Target pitch in degrees.
        pitch: f32,
    },
    /// Health, food and saturation of one player (Шаг 59): `set_health`. Health
    /// is player-private — the traces send it only to the affected client.
    SetHealth(protocol::SetHealth),
    /// The respawn resets the client to a dimension/game mode (Шаг 59):
    /// `respawn`. Sent to the respawning player only.
    Respawn(protocol::Respawn),
    /// A living-entity event (Шаг 59): `entity_event`. The death animation is
    /// event [`protocol::EntityEvent::EVENT_DEATH`].
    EntityEvent(protocol::EntityEvent),
}

/// Why the game thread closes a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KickReason {
    /// The connection's outbound queue stayed full: the client is slow.
    SendQueueOverflow,
    /// Another connection logged in with the same account (Шаг 20a); the
    /// vanilla server drops the older one ("You logged in from another
    /// location", S15 trace).
    DuplicateLogin,
}

impl KickReason {
    /// Stable text of the reason, for logs and (later) the kick packet.
    pub fn message(self) -> &'static str {
        match self {
            Self::SendQueueOverflow => "send queue overflow",
            Self::DuplicateLogin => "duplicate login",
        }
    }

    /// Wire code stored in [`KickFlag`]; zero means "not kicked".
    fn code(self) -> u8 {
        match self {
            Self::SendQueueOverflow => 1,
            Self::DuplicateLogin => 2,
        }
    }

    /// Inverse of [`KickReason::code`].
    fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::SendQueueOverflow),
            2 => Some(Self::DuplicateLogin),
            _ => None,
        }
    }
}

/// Lock-free record of "this connection was kicked, for this reason".
///
/// The game thread raises it once and closes the queue; the connection
/// reads it when its queue reports the end. No lock is needed.
#[derive(Debug, Default)]
pub struct KickFlag(AtomicU8);

impl KickFlag {
    /// Raises the flag. Never clears it.
    pub fn raise(&self, reason: KickReason) {
        self.0.store(reason.code(), Ordering::Release);
    }

    /// The reason the connection was kicked, if it was.
    pub fn reason(&self) -> Option<KickReason> {
        KickReason::from_code(self.0.load(Ordering::Acquire))
    }
}

/// Which movement packet filled a [`MoveSlot`] entry (M4.2).
///
/// The connection already matched the numeric id against the runtime packet
/// ids, so it knows the kind; parsing the payload itself happens on the game
/// thread ([`MoveState::decode`](super::MoveState::decode)), keeping movement
/// semantics off the network task (ARCH-M4 §0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveKind {
    /// `minecraft:move_player_pos`: absolute position, no rotation.
    Pos,
    /// `minecraft:move_player_pos_rot`: absolute position and rotation.
    PosRot,
    /// `minecraft:move_player_rot`: rotation only.
    Rot,
    /// `minecraft:move_player_status_only`: the flags byte only.
    StatusOnly,
}

impl MoveKind {
    /// Whether the packet carries yaw and pitch (Шаг 19a).
    ///
    /// The tick keeps such a packet in a second slot so a rotation-only packet
    /// is not lost when a position-only packet arrives before the tick: the
    /// vanilla client sends `move_player_rot` and `move_player_pos` as
    /// separate packets in one tick, and "newest wins" on a single slot threw
    /// the angles away (the saved `Rotation` was 0,0).
    pub fn carries_rotation(self) -> bool {
        matches!(self, Self::PosRot | Self::Rot)
    }
}

/// The newest movement packet of one player: its kind and raw payload.
///
/// M4.1 only stored the newest packet; M4.2 decodes it in the tick and
/// applies the position. Keeping the payload raw here means the connection
/// touches no movement semantics at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveState {
    /// Which movement packet this is.
    pub kind: MoveKind,
    /// Payload of the movement packet (packet id excluded).
    pub payload: Vec<u8>,
}

/// Everything the connection last saw for one player (M4.5 Шаг 8).
///
/// Movement keeps its "newest wins" rule; the input flags byte, the
/// `player_command` sprint toggle and the swing events are independent slots,
/// so a `player_input` arriving between two movement packets cannot swallow the
/// movement (and vice versa). `swings` counts the `punch` packets since the
/// last [`MoveSlot::take_swings`]; the tick drains it and the count feeds the
/// swing rule (M4.5 Шаг 11), whose accepted punches become `swing_animation`
/// broadcasts to the observers.
#[derive(Debug, Default)]
struct SlotValue {
    /// The newest movement packet, if any.
    movement: Option<MoveState>,
    /// The newest packet that carried yaw/pitch (Шаг 19a), if any. A
    /// rotation-only packet here is not overwritten by a later position-only
    /// one, so the tick can apply both in their arrival order.
    rotation: Option<MoveState>,
    /// The newest `player_input` flags byte, if any.
    input: Option<u8>,
    /// The newest `player_command` sprint toggle: `Some(true)` after an action
    /// 1 (start), `Some(false)` after an action 2 (stop). Шаг 15: the r3 trace
    /// shows the `player_input` sprint bit (`0x40`) is only the held key, while
    /// these actions are what the vanilla server tracks — the flag survives the
    /// key release until the stop action arrives.
    command: Option<bool>,
    /// `punch` packets since the last drain.
    swings: u32,
}

/// The movement slot of one player: a single latest value per category, not
/// a queue.
///
/// The connection overwrites the movement and input entries as packets
/// arrive; the tick takes the newest value once per tick. The lock is
/// uncontended (one writer, one reader, a trivial copy) and is the
/// documented exception of M4.1 — see `docs/DECISIONS.md`. Step 8 added the
/// input and swing entries to the same slot rather than a second lock.
#[derive(Debug, Default)]
pub struct MoveSlot(Mutex<SlotValue>);

impl MoveSlot {
    /// Stores the newest movement packet, dropping whatever was unread.
    ///
    /// A packet with angles is also kept in the rotation slot (Шаг 19a): the
    /// movement slot stays "newest of any kind", while the rotation slot keeps
    /// the newest angles until the tick drains it.
    pub fn store(&self, state: MoveState) {
        let mut slot = self.lock();
        if state.kind.carries_rotation() {
            slot.rotation = Some(state.clone());
        }
        slot.movement = Some(state);
    }

    /// Stores the newest `player_input` flags byte (M4.5 Шаг 8).
    pub fn store_input(&self, flags: u8) {
        self.lock().input = Some(flags);
    }

    /// Stores the newest `player_command` sprint toggle (Шаг 15).
    ///
    /// `true` is the start action (1), `false` the stop action (2); the caller
    /// maps the action id, so the slot stays protocol-agnostic.
    pub fn store_command(&self, sprint: bool) {
        self.lock().command = Some(sprint);
    }

    /// Records one `punch` (swing) event (M4.5 Шаг 8).
    pub fn store_swing(&self) {
        let mut slot = self.lock();
        slot.swings = slot.swings.saturating_add(1);
    }

    /// Takes the newest movement packet, leaving the slot empty.
    pub fn take(&self) -> Option<MoveState> {
        self.lock().movement.take()
    }

    /// Takes the newest packet that carried angles, leaving the entry empty
    /// (Шаг 19a). It may be the same packet [`Self::take`] returns (a
    /// `pos_rot`); the tick applies it first, then the movement packet.
    pub fn take_rotation(&self) -> Option<MoveState> {
        self.lock().rotation.take()
    }

    /// Takes the newest input flags byte, leaving the entry empty.
    pub fn take_input(&self) -> Option<u8> {
        self.lock().input.take()
    }

    /// Takes the newest `player_command` sprint toggle, leaving the entry
    /// empty (Шаг 15).
    pub fn take_command(&self) -> Option<bool> {
        self.lock().command.take()
    }

    /// Takes and resets the swing count.
    pub fn take_swings(&self) -> u32 {
        std::mem::take(&mut self.lock().swings)
    }

    /// Locks the slot, recovering from a poisoned lock: the value is a
    /// plain copy and never observed half-updated.
    fn lock(&self) -> std::sync::MutexGuard<'_, SlotValue> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
