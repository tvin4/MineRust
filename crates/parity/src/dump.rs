//! `trace-dump`: turn recorded proxy JSONL rows into named packet fields.
//!
//! The recording proxy ([`crate::proxy`]) writes one JSON object per packet:
//! `seq`, `read_ms`, `write_ms`, `dir`, `state`, `id`, `name` and the payload
//! as base64. This module decodes the payload of the packets the scenarios
//! care about (movement, block clicks, block updates, acks, teleports) so a
//! run can ask "where did the client stand / look / click" without
//! re-implementing the wire layout in PowerShell.
//!
//! Decoding never guesses: a payload that does not match its codec is
//! reported as raw hex plus its length, and a packet that leaves bytes at the
//! end reports the trailing count instead of silently dropping them.
//!
//! The ack tooling implements the `problems.md` idea "compare acks by
//! sequence, not by packet count": `use_item_on` and `player_action` carry the
//! client's sequence, and one `block_changed_ack` can cover several of them
//! sent in the same tick. An ack row therefore reports `covers` (how many
//! sequenced actions it acknowledges) and `coalesced` (`covers > 1`).

use std::path::Path;

use protocol::{
    BlockChangedAck, BlockDestruction, BlockUpdate, ConfirmTeleportation, LevelEvent, PacketReader,
    PlayerAction, SynchronizePlayerPosition, UseItemOn,
};
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::trace::{from_base64, to_hex};

/// One JSONL row written by the recording proxy.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TraceRow {
    /// Row counter inside one connection.
    #[serde(default)]
    pub seq: u64,
    /// Monotonic time the packet was read, in milliseconds.
    #[serde(default)]
    pub read_ms: f64,
    /// Monotonic time the packet was forwarded, in milliseconds.
    #[serde(default)]
    pub write_ms: f64,
    /// `serverbound` or `clientbound`.
    #[serde(default)]
    pub dir: String,
    /// Protocol state the packet belongs to.
    #[serde(default)]
    pub state: String,
    /// Numeric packet id on the wire.
    #[serde(default)]
    pub id: u32,
    /// Report name of the packet (`minecraft:...`), empty when unknown.
    #[serde(default)]
    pub name: String,
    /// Payload (packet id excluded) as standard base64.
    #[serde(default)]
    pub b64: String,
}

/// Decoded fields of one packet.
///
/// One flat struct with optional fields keeps the JSON/CSV writers trivial and
/// lets a packet fill only the fields it carries (`move_player_rot` has no
/// position, an ack only a sequence).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fields {
    /// Position; block positions are exact integers kept as `f64` (the packed
    /// position range is exactly representable).
    pub pos: Option<(f64, f64, f64)>,
    /// Clicked face (`0..=5`, see [`face_name`]).
    pub face: Option<i32>,
    /// Block state id (block updates and break effects).
    pub block_state: Option<i32>,
    /// Yaw in degrees.
    pub yaw: Option<f32>,
    /// Pitch in degrees.
    pub pitch: Option<f32>,
    /// Client action sequence (`use_item_on`, `player_action`, acks).
    pub sequence: Option<i32>,
    /// How many sequenced actions one ack covers.
    pub covers: Option<usize>,
    /// Whether one ack covers more than one action.
    pub coalesced: Option<bool>,
    /// Movement on-ground flag (bit 0 of the flags byte).
    pub on_ground: Option<bool>,
    /// Click point inside the block.
    pub cursor: Option<(f32, f32, f32)>,
    /// Whether the player's own bounding box intersects the clicked block.
    pub inside_block: Option<bool>,
    /// Whether the clicked face is at the world border.
    pub world_border: Option<bool>,
    /// Teleport id of a position sync.
    pub teleport_id: Option<i32>,
    /// Velocity of a position sync.
    pub velocity: Option<(f64, f64, f64)>,
    /// Teleport flags (`0` = fully absolute).
    pub flags: Option<i32>,
    /// Entity id (break effect).
    pub entity_id: Option<i32>,
    /// Break crack stage.
    pub stage: Option<i32>,
    /// Player action code.
    pub action: Option<i32>,
    /// Level event code.
    pub event: Option<i32>,
    /// Level event data (the removed block's state id for a break).
    pub data: Option<i32>,
    /// Tab-complete request id (`command_suggestion(s)`).
    pub suggestion_id: Option<i32>,
    /// Tab-complete typed text (`command_suggestion`).
    pub text: Option<String>,
    /// First replaced character of the completion (`command_suggestions`).
    pub start: Option<i32>,
    /// Number of replaced characters of the completion (`command_suggestions`).
    pub length: Option<i32>,
    /// Completion variants (`command_suggestions`).
    pub matches: Option<Vec<String>>,
    /// Unread bytes left after the codec (a mismatch signal, not a guess).
    pub trailing: Option<usize>,
}

/// How one ack covers the sequenced actions seen before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AckCoverage {
    /// Number of sequenced actions this ack acknowledges.
    pub covers: usize,
    /// `covers > 1`: the server coalesced several actions into one ack.
    pub coalesced: bool,
}

/// Output format of `trace-dump`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// Tab-separated text, one row per packet.
    Text,
    /// One JSON object per row.
    Json,
    /// A fixed-header CSV.
    Csv,
}

/// Filters and format of one `trace-dump` run.
#[derive(Debug, Clone)]
pub struct DumpOptions {
    /// Packet names to keep; empty keeps every packet.
    pub names: Vec<String>,
    /// Direction filter (`serverbound`/`clientbound`); `None` keeps both.
    pub direction: Option<String>,
    /// Keep rows read at or after this millisecond.
    pub from_ms: Option<f64>,
    /// Keep rows read at or before this millisecond.
    pub to_ms: Option<f64>,
    /// Decode and print fields; without it only identity and length print.
    pub fields: bool,
    /// Also print the raw hex of decoded packets.
    pub raw: bool,
    /// Output format.
    pub output: Output,
}

/// Failure of reading or decoding a JSONL trace.
#[derive(Debug, thiserror::Error)]
pub enum DumpError {
    /// The file could not be read.
    #[error("cannot read {path}: {source}")]
    Io {
        /// File involved.
        path: String,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// A non-blank line is not a JSON object.
    #[error("{path}:{line}: invalid jsonl row: {source}")]
    Json {
        /// File involved.
        path: String,
        /// 1-based line number.
        line: usize,
        /// Parser error.
        #[source]
        source: serde_json::Error,
    },
    /// The payload is not standard base64.
    #[error("{path}:{line}: invalid base64 payload")]
    Base64 {
        /// File involved.
        path: String,
        /// 1-based line number.
        line: usize,
    },
}

/// Reads one JSONL trace file into rows.
pub fn read_rows(path: &Path) -> Result<Vec<TraceRow>, DumpError> {
    let display = path.display().to_string();
    let text = std::fs::read_to_string(path).map_err(|source| DumpError::Io {
        path: display.clone(),
        source,
    })?;
    let mut rows = Vec::new();
    // A live recording (mcproxy still appending) can end in a torn line. Only
    // the last line is tolerated, and only when the file has no final newline;
    // any other unparsable line is still an error.
    let lines: Vec<&str> = text.lines().collect();
    let last = lines.len().saturating_sub(1);
    for (index, line) in lines.iter().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<TraceRow>(line) {
            Ok(row) => rows.push(row),
            Err(source) => {
                if index == last && !text.ends_with('\n') {
                    eprintln!(
                        "warning: {display}:{}: ignored a torn last line while reading a live trace",
                        index + 1
                    );
                    break;
                }
                return Err(DumpError::Json {
                    path: display.clone(),
                    line: index + 1,
                    source,
                });
            }
        }
    }
    Ok(rows)
}

/// Runs `trace-dump` over every input file and returns the rendered output.
///
/// Each file is decoded and filtered on its own: the sequence counter and the
/// direction stream belong to one connection, so ack coverage never mixes
/// two recordings.
pub fn run(paths: &[String], options: &DumpOptions) -> Result<String, DumpError> {
    let mut out = String::new();
    if options.output == Output::Csv {
        out.push_str(CSV_HEADER);
        out.push('\n');
    }
    for path in paths {
        let rows = read_rows(Path::new(path))?;
        let decoded: Vec<DumpRow> = rows
            .iter()
            .map(|row| DumpRow::decode(row, path, options))
            .collect::<Result<_, _>>()?;
        let coverage = ack_coverage(&decoded);
        for (row, coverage) in decoded.iter().zip(coverage.iter()) {
            if !options.keeps(row) {
                continue;
            }
            match options.output {
                Output::Text => out.push_str(&render_text(row, coverage.as_ref())),
                Output::Json => out.push_str(&render_json(row, coverage.as_ref(), options)),
                Output::Csv => out.push_str(&render_csv(row, coverage.as_ref(), options)),
            }
            out.push('\n');
        }
    }
    Ok(out)
}

impl DumpOptions {
    /// Whether a decoded row passes the name, direction and time filters.
    fn keeps(&self, row: &DumpRow) -> bool {
        if !self.names.is_empty()
            && !self
                .names
                .iter()
                .any(|name| name == &row.row.name || name == &row.row.state)
        {
            return false;
        }
        if let Some(direction) = &self.direction {
            if &row.row.dir != direction {
                return false;
            }
        }
        if let Some(from) = self.from_ms {
            if row.row.read_ms < from {
                return false;
            }
        }
        if let Some(to) = self.to_ms {
            if row.row.read_ms > to {
                return false;
            }
        }
        true
    }
}

/// A parsed row plus its decoded payload, ready for output.
#[derive(Debug, Clone)]
struct DumpRow {
    /// The original JSONL row.
    row: TraceRow,
    /// Raw payload bytes.
    payload: Vec<u8>,
    /// Decoded fields, when the packet has a codec and decoded cleanly.
    fields: Option<Fields>,
    /// True when the base64 payload was invalid.
    broken: bool,
}

impl DumpRow {
    /// Decodes one row's payload.
    fn decode(row: &TraceRow, path: &str, _options: &DumpOptions) -> Result<Self, DumpError> {
        let Some(payload) = from_base64(&row.b64) else {
            return Err(DumpError::Base64 {
                path: path.to_owned(),
                line: row.seq as usize,
            });
        };
        let fields = decode_fields(&row.name, &payload);
        Ok(Self {
            row: row.clone(),
            payload,
            fields,
            broken: false,
        })
    }
}

/// Decodes the payload of a named packet, or `None` when there is no codec /
/// the payload does not match it.
pub fn decode_fields(name: &str, payload: &[u8]) -> Option<Fields> {
    let mut reader = PacketReader::new(payload);
    let mut fields = match name {
        "minecraft:player_position" => {
            let packet = SynchronizePlayerPosition::decode_payload(&mut reader).ok()?;
            Fields {
                teleport_id: Some(packet.teleport_id),
                pos: Some((packet.x, packet.y, packet.z)),
                velocity: Some((packet.velocity_x, packet.velocity_y, packet.velocity_z)),
                yaw: Some(packet.yaw),
                pitch: Some(packet.pitch),
                flags: Some(packet.flags),
                ..Fields::default()
            }
        }
        "minecraft:accept_teleportation" => {
            let packet = ConfirmTeleportation::decode_payload(&mut reader).ok()?;
            Fields {
                teleport_id: Some(packet.teleport_id),
                pos: Some((packet.x, packet.y, packet.z)),
                yaw: Some(packet.yaw),
                pitch: Some(packet.pitch),
                ..Fields::default()
            }
        }
        "minecraft:use_item_on" => {
            let packet = UseItemOn::decode_payload(&mut reader).ok()?;
            Fields {
                face: Some(packet.face),
                pos: Some((
                    f64::from(packet.position.x),
                    f64::from(packet.position.y),
                    f64::from(packet.position.z),
                )),
                cursor: Some((packet.cursor_x, packet.cursor_y, packet.cursor_z)),
                inside_block: Some(packet.inside_block),
                world_border: Some(packet.world_border),
                sequence: Some(packet.sequence),
                ..Fields::default()
            }
        }
        "minecraft:block_update" => {
            let packet = BlockUpdate::decode_payload(&mut reader).ok()?;
            Fields {
                block_state: Some(packet.state),
                pos: Some((
                    f64::from(packet.position.x),
                    f64::from(packet.position.y),
                    f64::from(packet.position.z),
                )),
                ..Fields::default()
            }
        }
        "minecraft:block_changed_ack" => {
            let packet = BlockChangedAck::decode_payload(&mut reader).ok()?;
            Fields {
                sequence: Some(packet.sequence),
                ..Fields::default()
            }
        }
        "minecraft:player_action" => {
            let packet = PlayerAction::decode_payload(&mut reader).ok()?;
            Fields {
                action: Some(packet.action),
                face: Some(i32::from(packet.face)),
                pos: Some((
                    f64::from(packet.position.x),
                    f64::from(packet.position.y),
                    f64::from(packet.position.z),
                )),
                sequence: Some(packet.sequence),
                ..Fields::default()
            }
        }
        "minecraft:block_destruction" => {
            let packet = BlockDestruction::decode_payload(&mut reader).ok()?;
            Fields {
                entity_id: Some(packet.entity_id),
                pos: Some((
                    f64::from(packet.position.x),
                    f64::from(packet.position.y),
                    f64::from(packet.position.z),
                )),
                stage: Some(i32::from(packet.stage)),
                ..Fields::default()
            }
        }
        "minecraft:level_event" => {
            let packet = LevelEvent::decode_payload(&mut reader).ok()?;
            Fields {
                event: Some(packet.event),
                pos: Some((
                    f64::from(packet.position.x),
                    f64::from(packet.position.y),
                    f64::from(packet.position.z),
                )),
                data: Some(packet.data),
                ..Fields::default()
            }
        }
        "minecraft:move_player_pos" => {
            let x = reader.read_f64().ok()?;
            let y = reader.read_f64().ok()?;
            let z = reader.read_f64().ok()?;
            let flags = reader.read_u8().ok()?;
            Fields {
                pos: Some((x, y, z)),
                on_ground: Some(flags & 0x01 != 0),
                ..Fields::default()
            }
        }
        "minecraft:move_player_pos_rot" => {
            let x = reader.read_f64().ok()?;
            let y = reader.read_f64().ok()?;
            let z = reader.read_f64().ok()?;
            let yaw = reader.read_f32().ok()?;
            let pitch = reader.read_f32().ok()?;
            let flags = reader.read_u8().ok()?;
            Fields {
                pos: Some((x, y, z)),
                yaw: Some(yaw),
                pitch: Some(pitch),
                on_ground: Some(flags & 0x01 != 0),
                ..Fields::default()
            }
        }
        "minecraft:move_player_rot" => {
            let yaw = reader.read_f32().ok()?;
            let pitch = reader.read_f32().ok()?;
            let flags = reader.read_u8().ok()?;
            Fields {
                yaw: Some(yaw),
                pitch: Some(pitch),
                on_ground: Some(flags & 0x01 != 0),
                ..Fields::default()
            }
        }
        "minecraft:move_player_status_only" => {
            let flags = reader.read_u8().ok()?;
            Fields {
                on_ground: Some(flags & 0x01 != 0),
                ..Fields::default()
            }
        }
        // SOURCE: public protocol (tab-complete request): a VarInt request id
        // followed by the typed text. SOURCE: wiki, unverified until the
        // owner's S24 trace exists; `record-s24-tab.ps1` (step 28b(ii))
        // decodes it with this layout so a mismatch shows up as `trailing`.
        "minecraft:command_suggestion" => {
            let id = reader.read_varint().ok()?;
            let text = reader.read_string(32500).ok()?;
            Fields {
                suggestion_id: Some(id),
                text: Some(text),
                ..Fields::default()
            }
        }
        // SOURCE: public protocol (tab-complete response): request id, start,
        // length, then a count of { match, has_tooltip?, tooltip? } entries.
        // SOURCE: wiki, unverified until the owner's S24 trace exists.
        // `trailing` stays non-zero if a tooltip uses a layout we do not know.
        "minecraft:command_suggestions" => {
            let id = reader.read_varint().ok()?;
            let start = reader.read_varint().ok()?;
            let length = reader.read_varint().ok()?;
            let count = reader.read_varint().ok()?;
            let mut matches = Vec::new();
            for _ in 0..count.max(0) {
                let text = reader.read_string(32767).ok()?;
                matches.push(text);
                let has_tooltip = reader.read_bool().ok()?;
                if has_tooltip {
                    reader.read_nbt().ok()?;
                }
            }
            Fields {
                suggestion_id: Some(id),
                start: Some(start),
                length: Some(length),
                matches: Some(matches),
                ..Fields::default()
            }
        }
        _ => return None,
    };
    if reader.remaining() > 0 {
        fields.trailing = Some(reader.remaining());
    }
    Some(fields)
}

/// Whether a serverbound packet carries the client's action sequence and can
/// be covered by a `block_changed_ack`.
fn is_sequenced_action(name: &str) -> bool {
    matches!(name, "minecraft:use_item_on" | "minecraft:player_action")
}

/// Computes the ack coverage of every row in one connection.
///
/// An ack with sequence `s` covers every sequenced action with
/// `previous_ack < sequence <= s`; more than one such action means the server
/// coalesced them into one ack. Sequences are monotonically increasing on the
/// wire, so a single forward pass is enough.
fn ack_coverage(rows: &[DumpRow]) -> Vec<Option<AckCoverage>> {
    let mut coverage = vec![None; rows.len()];
    let actions: Vec<i32> = rows
        .iter()
        .filter(|row| is_sequenced_action(&row.row.name))
        .filter_map(|row| row.fields.as_ref().and_then(|fields| fields.sequence))
        .collect();
    let mut next_action = 0usize;
    let mut previous_ack: Option<i32> = None;
    for (index, row) in rows.iter().enumerate() {
        if row.row.name != "minecraft:block_changed_ack" {
            continue;
        }
        let Some(sequence) = row.fields.as_ref().and_then(|fields| fields.sequence) else {
            continue;
        };
        let previous = previous_ack.unwrap_or(-1);
        if sequence <= previous {
            coverage[index] = Some(AckCoverage {
                covers: 0,
                coalesced: false,
            });
            continue;
        }
        let mut covers = 0;
        while next_action < actions.len() && actions[next_action] <= sequence {
            if actions[next_action] > previous {
                covers += 1;
            }
            next_action += 1;
        }
        coverage[index] = Some(AckCoverage {
            covers,
            coalesced: covers > 1,
        });
        previous_ack = Some(sequence);
    }
    coverage
}

/// Human name of a click face (`0` = down … `5` = east, from the traced
/// `use_item_on` values documented in `crates/protocol`).
pub fn face_name(face: i32) -> &'static str {
    match face {
        0 => "down",
        1 => "up",
        2 => "north",
        3 => "south",
        4 => "west",
        5 => "east",
        _ => "unknown",
    }
}

/// Renders one text row.
fn render_text(row: &DumpRow, coverage: Option<&AckCoverage>) -> String {
    let mut line = format!(
        "{}\t{:.1}\t{}\t{}\t{}",
        row.row.seq, row.row.read_ms, row.row.dir, row.row.state, row.row.name
    );
    if row.broken {
        line.push_str("\tbase64=invalid");
    } else if let Some(fields) = &row.fields {
        line.push('\t');
        line.push_str(&render_fields(fields, coverage));
        line.push_str(&format!("\tlen={}", row.payload.len()));
    } else {
        line.push_str(&format!(
            "\thex={} len={}",
            to_hex(&row.payload),
            row.payload.len()
        ));
    }
    line
}

/// Renders decoded fields as `key=value` pairs.
fn render_fields(fields: &Fields, coverage: Option<&AckCoverage>) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(pos) = fields.pos {
        parts.push(format!("pos=({},{},{})", pos.0, pos.1, pos.2));
    }
    if let Some(face) = fields.face {
        parts.push(format!("face={}({face})", face_name(face)));
    }
    if let Some(state) = fields.block_state {
        parts.push(format!("state={state}"));
    }
    if let Some(cursor) = fields.cursor {
        parts.push(format!("cursor=({},{},{})", cursor.0, cursor.1, cursor.2));
    }
    if let Some(yaw) = fields.yaw {
        parts.push(format!("yaw={yaw}"));
    }
    if let Some(pitch) = fields.pitch {
        parts.push(format!("pitch={pitch}"));
    }
    if let Some(sequence) = fields.sequence {
        parts.push(format!("seq={sequence}"));
    }
    if let Some(coverage) = coverage {
        parts.push(format!(
            "covers={} coalesced={}",
            coverage.covers, coverage.coalesced
        ));
    }
    if let Some(on_ground) = fields.on_ground {
        parts.push(format!("on_ground={on_ground}"));
    }
    if let Some(teleport_id) = fields.teleport_id {
        parts.push(format!("teleport={teleport_id}"));
    }
    if let Some(velocity) = fields.velocity {
        parts.push(format!(
            "vel=({},{},{})",
            velocity.0, velocity.1, velocity.2
        ));
    }
    if let Some(flags) = fields.flags {
        parts.push(format!("flags={flags}"));
    }
    if let Some(inside) = fields.inside_block {
        parts.push(format!("inside={inside}"));
    }
    if let Some(border) = fields.world_border {
        parts.push(format!("world_border={border}"));
    }
    if let Some(entity_id) = fields.entity_id {
        parts.push(format!("entity={entity_id}"));
    }
    if let Some(stage) = fields.stage {
        parts.push(format!("stage={stage}"));
    }
    if let Some(action) = fields.action {
        parts.push(format!("action={action}"));
    }
    if let Some(event) = fields.event {
        parts.push(format!("event={event}"));
    }
    if let Some(data) = fields.data {
        parts.push(format!("data={data}"));
    }
    if let Some(id) = fields.suggestion_id {
        parts.push(format!("request={id}"));
    }
    if let Some(text) = &fields.text {
        parts.push(format!("text={text:?}"));
    }
    if let Some(start) = fields.start {
        parts.push(format!("start={start}"));
    }
    if let Some(length) = fields.length {
        parts.push(format!("length={length}"));
    }
    if let Some(matches) = &fields.matches {
        parts.push(format!("matches=[{}]", matches.join("|")));
    }
    if let Some(trailing) = fields.trailing {
        parts.push(format!("trailing={trailing}"));
    }
    if parts.is_empty() {
        return "fields=none".to_owned();
    }
    parts.join(" ")
}

/// Builds the JSON object of one row.
fn row_json(row: &DumpRow, coverage: Option<&AckCoverage>, options: &DumpOptions) -> Value {
    let mut object = Map::new();
    object.insert("seq".into(), Value::from(row.row.seq));
    object.insert("read_ms".into(), Value::from(row.row.read_ms));
    object.insert("write_ms".into(), Value::from(row.row.write_ms));
    object.insert("dir".into(), Value::from(row.row.dir.clone()));
    object.insert("state".into(), Value::from(row.row.state.clone()));
    object.insert("id".into(), Value::from(row.row.id));
    object.insert("name".into(), Value::from(row.row.name.clone()));
    object.insert("len".into(), Value::from(row.payload.len()));
    if let Some(fields) = &row.fields {
        let decoded = fields_json(fields, coverage);
        if options.fields {
            object.insert("fields".into(), Value::Object(decoded));
        } else {
            // Keep the decoded map available even without `--fields`, so JSON
            // consumers can opt in without a second run.
            object.insert("decoded".into(), Value::Object(decoded));
        }
        if options.raw {
            object.insert("hex".into(), Value::from(to_hex(&row.payload)));
        }
    } else {
        object.insert("hex".into(), Value::from(to_hex(&row.payload)));
    }
    Value::Object(object)
}

/// Builds the JSON object of decoded fields.
fn fields_json(fields: &Fields, coverage: Option<&AckCoverage>) -> Map<String, Value> {
    let mut object = Map::new();
    if let Some(pos) = fields.pos {
        object.insert("pos".into(), Value::from(vec![pos.0, pos.1, pos.2]));
    }
    if let Some(face) = fields.face {
        object.insert("face".into(), Value::from(face));
        object.insert("face_name".into(), Value::from(face_name(face)));
    }
    if let Some(state) = fields.block_state {
        object.insert("state_id".into(), Value::from(state));
    }
    if let Some(cursor) = fields.cursor {
        object.insert(
            "cursor".into(),
            Value::from(vec![cursor.0, cursor.1, cursor.2]),
        );
    }
    if let Some(yaw) = fields.yaw {
        object.insert("yaw".into(), Value::from(yaw));
    }
    if let Some(pitch) = fields.pitch {
        object.insert("pitch".into(), Value::from(pitch));
    }
    if let Some(sequence) = fields.sequence {
        object.insert("sequence".into(), Value::from(sequence));
    }
    if let Some(coverage) = coverage {
        object.insert("covers".into(), Value::from(coverage.covers));
        object.insert("coalesced".into(), Value::from(coverage.coalesced));
    }
    if let Some(on_ground) = fields.on_ground {
        object.insert("on_ground".into(), Value::from(on_ground));
    }
    if let Some(teleport_id) = fields.teleport_id {
        object.insert("teleport_id".into(), Value::from(teleport_id));
    }
    if let Some(velocity) = fields.velocity {
        object.insert(
            "velocity".into(),
            Value::from(vec![velocity.0, velocity.1, velocity.2]),
        );
    }
    if let Some(flags) = fields.flags {
        object.insert("flags".into(), Value::from(flags));
    }
    if let Some(inside) = fields.inside_block {
        object.insert("inside_block".into(), Value::from(inside));
    }
    if let Some(border) = fields.world_border {
        object.insert("world_border".into(), Value::from(border));
    }
    if let Some(entity_id) = fields.entity_id {
        object.insert("entity_id".into(), Value::from(entity_id));
    }
    if let Some(stage) = fields.stage {
        object.insert("stage".into(), Value::from(stage));
    }
    if let Some(action) = fields.action {
        object.insert("action".into(), Value::from(action));
    }
    if let Some(event) = fields.event {
        object.insert("event".into(), Value::from(event));
    }
    if let Some(data) = fields.data {
        object.insert("data".into(), Value::from(data));
    }
    if let Some(id) = fields.suggestion_id {
        object.insert("suggestion_id".into(), Value::from(id));
    }
    if let Some(text) = &fields.text {
        object.insert("text".into(), Value::from(text.clone()));
    }
    if let Some(start) = fields.start {
        object.insert("start".into(), Value::from(start));
    }
    if let Some(length) = fields.length {
        object.insert("length".into(), Value::from(length));
    }
    if let Some(matches) = &fields.matches {
        object.insert("matches".into(), Value::from(matches.clone()));
    }
    if let Some(trailing) = fields.trailing {
        object.insert("trailing".into(), Value::from(trailing));
    }
    object
}

/// Renders one JSON row.
fn render_json(row: &DumpRow, coverage: Option<&AckCoverage>, options: &DumpOptions) -> String {
    row_json(row, coverage, options).to_string()
}

/// CSV header; the columns do not depend on the requested packets so a
/// consumer can read any run with the same schema.
const CSV_HEADER: &str = "seq,ms,dir,state,name,len,pos_x,pos_y,pos_z,face,state_id,yaw,pitch,sequence,covers,coalesced,on_ground,teleport_id,hex";

/// Renders one CSV row.
fn render_csv(row: &DumpRow, coverage: Option<&AckCoverage>, options: &DumpOptions) -> String {
    let mut cells: Vec<String> = vec![
        row.row.seq.to_string(),
        format!("{:.3}", row.row.read_ms),
        row.row.dir.clone(),
        row.row.state.clone(),
        row.row.name.clone(),
        row.payload.len().to_string(),
    ];
    let fields = row.fields.clone().unwrap_or_default();
    cells.push(fields.pos.map(|p| p.0.to_string()).unwrap_or_default());
    cells.push(fields.pos.map(|p| p.1.to_string()).unwrap_or_default());
    cells.push(fields.pos.map(|p| p.2.to_string()).unwrap_or_default());
    cells.push(fields.face.map(|f| f.to_string()).unwrap_or_default());
    cells.push(
        fields
            .block_state
            .map(|s| s.to_string())
            .unwrap_or_default(),
    );
    cells.push(fields.yaw.map(|v| v.to_string()).unwrap_or_default());
    cells.push(fields.pitch.map(|v| v.to_string()).unwrap_or_default());
    cells.push(fields.sequence.map(|s| s.to_string()).unwrap_or_default());
    cells.push(coverage.map(|c| c.covers.to_string()).unwrap_or_default());
    cells.push(
        coverage
            .map(|c| c.coalesced.to_string())
            .unwrap_or_default(),
    );
    cells.push(fields.on_ground.map(|v| v.to_string()).unwrap_or_default());
    cells.push(
        fields
            .teleport_id
            .map(|v| v.to_string())
            .unwrap_or_default(),
    );
    let hex = if row.fields.is_none() || options.raw {
        to_hex(&row.payload)
    } else {
        String::new()
    };
    cells.push(hex);
    cells.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first S26b `use_item_on`: an `UP`-face placement at (300,201,-52)
    /// (`problems.md` records the same click). Real wire bytes.
    const USE_ITEM_ON: &str = "AAAASz///MDJAT8AAAA/gAAAPv51sgAAAQ==";
    /// A serverbound position+rotation from the same trace.
    const MOVE_POS_ROT: &str = "QHLIAAAAAABAaSAAAAAAAMBIwAAAAAAAwzQAAEGJmZoA";
    /// A `block_update` carrying state 10 at (78,127,-43).
    const BLOCK_UPDATE: &str = "AAATv//9UH8K";
    /// A `block_changed_ack` acknowledging sequence 1.
    const BLOCK_CHANGED_ACK: &str = "AQ==";
    /// A `player_position` from the S22 trace.
    const PLAYER_POSITION: &str =
        "AUBYIAAAAAAAQGIgAAAAAADAP4AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA==";

    fn payload(b64: &str) -> Vec<u8> {
        from_base64(b64).expect("valid trace base64")
    }

    #[test]
    fn decodes_a_real_use_item_on() {
        let fields = decode_fields("minecraft:use_item_on", &payload(USE_ITEM_ON))
            .expect("use_item_on has a codec");
        assert_eq!(fields.pos, Some((300.0, 201.0, -52.0)));
        assert_eq!(fields.face, Some(1));
        assert_eq!(face_name(1), "up");
        assert_eq!(fields.sequence, Some(1));
        assert_eq!(fields.inside_block, Some(false));
        assert_eq!(fields.world_border, Some(false));
        let cursor = fields.cursor.expect("cursor");
        assert!((cursor.0 - 0.5).abs() < 1e-6);
        assert!((cursor.1 - 1.0).abs() < 1e-6);
        assert!((cursor.2 - 0.496_991_7).abs() < 1e-5);
        assert_eq!(fields.trailing, None);
    }

    #[test]
    fn a_torn_last_line_is_ignored_but_an_inner_one_is_not() {
        let dir = std::env::temp_dir().join(format!("minerust-dump-torn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        // Live append: the final row is cut before its closing brace.
        let torn = dir.join("torn.jsonl");
        std::fs::write(&torn, "{\"seq\":1}\n{\"seq\":2").expect("write");
        let rows = read_rows(&torn).expect("a torn last line is tolerated");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].seq, 1);
        // A torn line that is not last is still an error.
        let inner = dir.join("inner.jsonl");
        std::fs::write(&inner, "{\"seq\":1}\n{\"seq\"\n{\"seq\":3}\n").expect("write");
        assert!(read_rows(&inner).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn decodes_a_real_move_player_pos_rot() {
        let fields = decode_fields("minecraft:move_player_pos_rot", &payload(MOVE_POS_ROT))
            .expect("move_player_pos_rot has a codec");
        assert_eq!(fields.pos, Some((300.5, 201.0, -49.5)));
        assert_eq!(fields.yaw, Some(-180.0));
        assert_eq!(fields.pitch, Some(17.2));
        assert_eq!(fields.on_ground, Some(false));
        assert_eq!(fields.trailing, None);
    }

    #[test]
    fn decodes_a_real_block_update() {
        let fields = decode_fields("minecraft:block_update", &payload(BLOCK_UPDATE))
            .expect("block_update has a codec");
        assert_eq!(fields.pos, Some((78.0, 127.0, -43.0)));
        assert_eq!(fields.block_state, Some(10));
        assert_eq!(fields.trailing, None);
    }

    #[test]
    fn decodes_a_real_block_changed_ack() {
        let fields = decode_fields("minecraft:block_changed_ack", &payload(BLOCK_CHANGED_ACK))
            .expect("block_changed_ack has a codec");
        assert_eq!(fields.sequence, Some(1));
        assert_eq!(fields.trailing, None);
    }

    #[test]
    fn decodes_a_real_player_position() {
        let fields = decode_fields("minecraft:player_position", &payload(PLAYER_POSITION))
            .expect("player_position has a codec");
        assert_eq!(fields.teleport_id, Some(1));
        assert_eq!(fields.pos, Some((96.5, 145.0, -31.5)));
        assert_eq!(fields.velocity, Some((0.0, 0.0, 0.0)));
        assert_eq!(fields.yaw, Some(0.0));
        assert_eq!(fields.pitch, Some(0.0));
        assert_eq!(fields.flags, Some(0));
        // The packet's flags are an i32, so the struct consumes the whole
        // payload: no bytes are left over.
        assert_eq!(fields.trailing, None);
    }

    #[test]
    fn decodes_a_command_suggestion_request() {
        // VarInt request id 1, then the typed text "/g".
        let fields = decode_fields("minecraft:command_suggestion", &[0x01, 0x02, b'/', b'g'])
            .expect("command_suggestion has a codec");
        assert_eq!(fields.suggestion_id, Some(1));
        assert_eq!(fields.text.as_deref(), Some("/g"));
        assert_eq!(fields.trailing, None);
    }

    #[test]
    fn decodes_a_command_suggestions_response() {
        // id 2, start 1, length 2, two variants, no tooltips.
        let mut bytes = vec![0x02, 0x01, 0x02, 0x02];
        for text in ["gamma", "give"] {
            bytes.push(text.len() as u8);
            bytes.extend_from_slice(text.as_bytes());
            bytes.push(0x00);
        }
        let fields = decode_fields("minecraft:command_suggestions", &bytes)
            .expect("command_suggestions has a codec");
        assert_eq!(fields.suggestion_id, Some(2));
        assert_eq!(fields.start, Some(1));
        assert_eq!(fields.length, Some(2));
        assert_eq!(
            fields.matches,
            Some(vec!["gamma".to_owned(), "give".to_owned()])
        );
        assert_eq!(fields.trailing, None);
    }

    #[test]
    fn a_packet_without_a_codec_is_not_decoded() {
        assert!(decode_fields("minecraft:keep_alive", &[0, 0, 0, 0]).is_none());
    }

    #[test]
    fn a_truncated_payload_falls_back_to_raw() {
        // Half of a `move_player_pos_rot` is not a payload.
        let bytes = payload(MOVE_POS_ROT);
        assert!(decode_fields("minecraft:move_player_pos_rot", &bytes[..10]).is_none());
    }

    fn row(seq: u64, name: &str, payload: &[u8]) -> DumpRow {
        DumpRow {
            row: TraceRow {
                seq,
                read_ms: seq as f64,
                write_ms: seq as f64,
                dir: "serverbound".to_owned(),
                state: "play".to_owned(),
                id: 0,
                name: name.to_owned(),
                b64: String::new(),
            },
            payload: payload.to_vec(),
            fields: decode_fields(name, payload),
            broken: false,
        }
    }

    #[test]
    fn ack_coverage_counts_coalesced_actions() {
        // Two actions (sequence 1 and 2) in one tick, then one ack for 2.
        let use_one = row(1, "minecraft:use_item_on", &payload(USE_ITEM_ON));
        let mut use_two = use_one.clone();
        use_two.row.seq = 2;
        use_two.fields.as_mut().expect("fields").sequence = Some(2);
        let ack = row(
            3,
            "minecraft:block_changed_ack",
            &payload(BLOCK_CHANGED_ACK),
        );
        let mut ack = ack;
        ack.fields.as_mut().expect("fields").sequence = Some(2);
        let coverage = ack_coverage(&[use_one, use_two, ack]);
        let ack_row = coverage[2].expect("the ack row has coverage");
        assert_eq!(ack_row.covers, 2);
        assert!(ack_row.coalesced);

        // One action, one ack: not coalesced.
        let use_one = row(1, "minecraft:use_item_on", &payload(USE_ITEM_ON));
        let mut ack = row(
            2,
            "minecraft:block_changed_ack",
            &payload(BLOCK_CHANGED_ACK),
        );
        ack.fields.as_mut().expect("fields").sequence = Some(1);
        let coverage = ack_coverage(&[use_one, ack]);
        assert_eq!(
            coverage[1],
            Some(AckCoverage {
                covers: 1,
                coalesced: false
            })
        );
    }

    #[test]
    fn text_output_reports_pos_and_face() {
        let rows = vec![row(7, "minecraft:use_item_on", &payload(USE_ITEM_ON))];
        let coverage = ack_coverage(&rows);
        let text = render_text(&rows[0], coverage[0].as_ref());
        assert!(text.contains("pos=(300,201,-52)"));
        assert!(text.contains("face=up(1)"));
        assert!(text.contains("seq=1"));
    }

    #[test]
    fn json_output_carries_fields_object() {
        let options = DumpOptions {
            names: Vec::new(),
            direction: None,
            from_ms: None,
            to_ms: None,
            fields: true,
            raw: false,
            output: Output::Json,
        };
        let rows = vec![row(7, "minecraft:block_update", &payload(BLOCK_UPDATE))];
        let coverage = ack_coverage(&rows);
        let json = render_json(&rows[0], coverage[0].as_ref(), &options);
        let value: Value = serde_json::from_str(&json).expect("valid json");
        assert_eq!(value["fields"]["state_id"], 10);
        assert_eq!(value["fields"]["pos"][0], 78.0);
    }

    #[test]
    fn filters_keep_only_the_requested_window() {
        let rows = [
            row(1, "minecraft:block_update", &payload(BLOCK_UPDATE)),
            row(9, "minecraft:block_update", &payload(BLOCK_UPDATE)),
        ];
        let options = DumpOptions {
            names: vec!["minecraft:block_update".to_owned()],
            direction: Some("serverbound".to_owned()),
            from_ms: Some(5.0),
            to_ms: Some(10.0),
            fields: true,
            raw: false,
            output: Output::Text,
        };
        assert!(!options.keeps(&rows[0]));
        assert!(options.keeps(&rows[1]));
    }
}
