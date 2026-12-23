//! Commands of step 25b/25c: the join command tree and the small set of
//! vanilla commands this server implements.
//!
//! The trace facts come from `2026-11-18_s21-*-vanilla-step25-r*`:
//!
//! * a non-operator's `/gamemode`, `/tp`, `/time`, `/say` are unknown
//!   commands (two `system_chat` lines: `command.unknown.command` and the
//!   context line); the tree only declares `/help`;
//! * an operator level 2 gets `/gamemode`, `/tp`, `/time set` and `/say`;
//!   `/op` is level 3 and therefore still unknown at level 2;
//! * a successful `/gamemode` sends, to the actor,
//!   `player_abilities`, `player_info_update` (action `0x04`),
//!   `game_event` 3 (value = new mode), `player_abilities` again, then the
//!   success line `commands.gamemode.success.self`; the other clients get the
//!   `player_info_update` only, and the spectator visibility change is the
//!   entity stream's business (remove/add, see `entities::visibility_pass`);
//! * `/tp` moves the actor (`player_position` to it, the entity stream syncs
//!   the observers) and replies `commands.teleport.success.*`;
//! * `/time set` sends `set_time` to **both** clients and the actor gets
//!   `commands.time.set.time_marker`;
//! * `/say` is an ordinary `player_chat` from the actor (the S21 l2 trace
//!   carries a serverbound `chat_command_signed` and a clientbound
//!   `player_chat`);
//! * `/help` of vanilla prints ~73 individual `system_chat` lines; this
//!   server prints the usage of its own commands only (short help, the
//!   accepted subset noted in `docs/MECHANICS.md` 25.0c).
//!
//! Unknown or unimplemented commands are not imitated beyond the two-line
//! denial; the full vanilla set stays a debt.
//!
//! Step 28b decoded the whole S21 operator tree (2333 nodes) and compared the
//! nodes this server declares against it (`parity/examples/command_tree.rs`).
//! The expectations that `/gamemode creative` and `/time set day` would be
//! **literal** children did not hold for 26.3: the client offers those values
//! from the parser ids (`minecraft:gamemode` 42, `minecraft:time` 43) and the
//! tree carries no such literals, so none are added here. Step 30b adds the
//! vanilla `/tp` alias: `tp` is a literal with the redirect flag pointing at
//! the `teleport` node, whose `destination`/`location` arguments match the
//! vanilla node bytes. The differences that remain are children the server
//! does not implement (`gamemode`'s `target`, `teleport`'s `targets` subtree
//! and the other `time` branches), recorded as debt in `docs/PROGRESS.md`.
//! `suggestions_type` (`minecraft:ask_server`, `minecraft:available_sounds`)
//! appears only on commands this server does not declare, so the encoder
//! supports it (step 28b) but the tree sets none.

use std::collections::BTreeMap;

use protocol::{
    ArgumentParser, CommandNode, CommandNodeKind, CommandSuggestionMatch, CommandSuggestions,
    CommandTree, GameEvent, NbtTag, PlayerAbilities, PlayerChat, PlayerInfoGameMode, SetTime,
    StringKind, SystemChat,
};
use tracing::warn;

use super::messages::{PlayerId, ServerMessage};
use super::scheduler::Scheduler;
use super::OP_LEVEL;

/// Game-mode change event id of `game_event`.
///
/// SOURCE: 2026-11-18_s21-l2-vanilla-step25-r2, conn-1 seq 78585: event `03`,
/// value = the new mode as `f32` (`1.0` creative, `2.0` adventure, `3.0`
/// spectator, `0.0` survival).
const GAME_MODE_EVENT: u8 = 3;

/// Total ticks `/time set day` carries in the S21 l2 trace.
///
/// SOURCE: 2026-11-18_s21-l2-vanilla-step25-r2, conn-1 seq 106749:
/// `01 00 a8 c3 01` = one clock, id 0, 25000 ticks.
const DAY_TICKS: i32 = 25_000;

/// Entity selectors vanilla offers for an `entity` argument, in trace order.
///
/// SOURCE: 2026-12-01_s24-tab-vanilla-step32-r2, the `/tp ` answer:
/// `@a @e @n @p @r @s` come before the online names.
const ENTITY_SELECTORS: [&str; 6] = ["@a", "@e", "@n", "@p", "@r", "@s"];

/// Relative-coordinate examples vanilla offers for a `vec3` argument.
///
/// SOURCE: the same `/tp ` answer: `~`, `~ ~`, `~ ~ ~` follow the names,
/// contributed by the `location` child of `teleport`.
const VEC3_EXAMPLES: [&str; 3] = ["~", "~ ~", "~ ~ ~"];

/// The command tree this server declares for an operator level.
///
/// The tree is ours, not the vanilla one: it contains exactly the commands
/// [`apply`] answers, so the client does not offer what the server would
/// deny. The vanilla non-operator tree (26 nodes, 265 bytes) and operator
/// tree (34 KB) are **not** reproduced — see the module documentation.
pub(crate) fn tree(op_level: i32) -> CommandTree {
    let mut nodes = vec![CommandNode {
        kind: CommandNodeKind::Root,
        executable: false,
        children: Vec::new(),
        redirect: None,
        suggestions: None,
    }];
    let mut root_children = Vec::new();

    // Children always get a higher index than their parent, like the vanilla
    // tree: the literals are pushed first, then their arguments.
    let help = push(&mut nodes, CommandNode::literal("help").executable());
    root_children.push(help);
    let help_arg = push(
        &mut nodes,
        CommandNode::argument("command", ArgumentParser::String(StringKind::GreedyPhrase))
            .executable(),
    );
    nodes[help as usize].children.push(help_arg);

    if op_level >= OP_LEVEL {
        // /gamemode <mode>
        let gamemode = push(&mut nodes, CommandNode::literal("gamemode"));
        root_children.push(gamemode);
        let mode = push(
            &mut nodes,
            CommandNode::argument("gamemode", ArgumentParser::GameMode).executable(),
        );
        nodes[gamemode as usize].children.push(mode);

        // /teleport <destination> | /teleport <location>, alias /tp
        //
        // SOURCE: S21 operator tree (2026-11-18_s21-l2-vanilla-step25-r2),
        // decoded with `parity/examples/command_tree.rs --dump`:
        //   node 64  `teleport`    21 03 b7 02 b8 02 b9 02 08 "teleport"
        //   node 65  `tp`          29 00 40 02 74 70  (redirects to node 64)
        //   node 311 `destination` 06 00 0b "destination" 06 01
        //   node 312 `location`    06 00 08 "location" 0a
        // `tp` is an alias: a literal carrying the redirect flag, no children,
        // pointing at the `teleport` node. This server implements the
        // `destination` and `location` forms; vanilla's third child `targets`
        // (node 313 subtree) stays debt, so our `teleport` declares two
        // children where vanilla has three. The `destination` argument matches
        // the vanilla node (entity flags 0x01, any single entity); the `/tp`
        // handler still resolves exact player names only.
        let teleport = push(&mut nodes, CommandNode::literal("teleport"));
        root_children.push(teleport);
        let destination = push(
            &mut nodes,
            CommandNode::argument("destination", ArgumentParser::Entity { flags: 0x01 })
                .executable(),
        );
        let location = push(
            &mut nodes,
            CommandNode::argument("location", ArgumentParser::Vec3).executable(),
        );
        // Vanilla child order: destination (node 311), then location (312).
        nodes[teleport as usize]
            .children
            .extend([destination, location]);
        let mut tp = CommandNode::literal("tp");
        tp.redirect = Some(teleport);
        let tp = push(&mut nodes, tp);
        root_children.push(tp);

        // /time set <day|noon|night|midnight>
        let time = push(&mut nodes, CommandNode::literal("time"));
        root_children.push(time);
        let set = push(&mut nodes, CommandNode::literal("set"));
        nodes[time as usize].children.push(set);
        let time_value = push(
            &mut nodes,
            CommandNode::argument("time", ArgumentParser::Time { min: 0 }).executable(),
        );
        nodes[set as usize].children.push(time_value);
        // /time add <time>
        let add = push(&mut nodes, CommandNode::literal("add"));
        nodes[time as usize].children.push(add);
        let add_value = push(
            &mut nodes,
            CommandNode::argument("time", ArgumentParser::Time { min: 0 }).executable(),
        );
        nodes[add as usize].children.push(add_value);
        // /time query gametime|time
        let query = push(&mut nodes, CommandNode::literal("query"));
        nodes[time as usize].children.push(query);
        let gametime = push(&mut nodes, CommandNode::literal("gametime").executable());
        nodes[query as usize].children.push(gametime);
        let daytime = push(&mut nodes, CommandNode::literal("time").executable());
        nodes[query as usize].children.push(daytime);

        // /say <message>
        let say = push(&mut nodes, CommandNode::literal("say"));
        root_children.push(say);
        let message = push(
            &mut nodes,
            CommandNode::argument("message", ArgumentParser::Message).executable(),
        );
        nodes[say as usize].children.push(message);

        // /tick query | freeze | unfreeze | step <n> (Шаг 61d).
        //
        // The exact vanilla reply strings are not in a captured trace (the
        // server was driven through RCON, not the client tree), so the texts
        // below are `unverified`; the behaviour (freeze, N ticks, query) is
        // ours and covered by the scheduler tests.
        let tick = push(&mut nodes, CommandNode::literal("tick"));
        root_children.push(tick);
        let tick_query = push(&mut nodes, CommandNode::literal("query").executable());
        let tick_freeze = push(&mut nodes, CommandNode::literal("freeze").executable());
        let tick_unfreeze = push(&mut nodes, CommandNode::literal("unfreeze").executable());
        let tick_step = push(
            &mut nodes,
            CommandNode::argument("time", ArgumentParser::String(StringKind::SingleWord))
                .executable(),
        );
        nodes[tick as usize]
            .children
            .extend([tick_query, tick_freeze, tick_unfreeze, tick_step]);
    }

    nodes[0].children = root_children;
    CommandTree { nodes }
}

/// Appends a node and returns its index.
fn push(nodes: &mut Vec<CommandNode>, node: CommandNode) -> u32 {
    let index = nodes.len() as u32;
    nodes.push(node);
    index
}

/// Answers one `command_suggestion` request (Шаг 31a.2).
///
/// The tree is rebuilt for the player's operator level, so walking it already
/// enforces permissions: a non-operator's tree has no `/time`, and the answer
/// never names a command the player cannot run.
pub fn suggest(scheduler: &mut Scheduler, id: PlayerId, request_id: i32, text: &str) {
    let level = scheduler.player(id).map_or(0, |player| player.op_level());
    let tree = tree(level);
    let names: Vec<String> = scheduler
        .players()
        .map(|player| player.name().to_owned())
        .collect();
    let answer = suggest_for(&tree, &names, request_id, text);
    scheduler.deliver(id, ServerMessage::CommandSuggestions(answer));
}

/// Computes the `command_suggestions` answer for one request.
///
/// `text` is what the client sent (the leading `/` included). `start` is the
/// character offset where the token being completed begins and `length` its
/// character count, both into that text — the S24 trace sends `/time set `
/// and expects `start=10, length=0`.
///
/// SOURCE: 2026-12-01_s24-tab-vanilla-step28-r1, conn-1 seq 125580: at the
/// `time` argument node the four markers are `minecraft:day`,
/// `minecraft:midnight`, `minecraft:night`, `minecraft:noon` (the `minecraft:`
/// namespace included, alphabetical order). The `/tp` first-argument answer
/// (2026-12-01_s24-tab-vanilla-step32-r2) adds the six entity selectors, every
/// online player and the `~`/`~ ~`/`~ ~ ~` vec3 examples; see
/// [`argument_suggestions`]. Literal-prefix suggestions are our own walk.
pub(crate) fn suggest_for(
    tree: &CommandTree,
    players: &[String],
    request_id: i32,
    text: &str,
) -> CommandSuggestions {
    let text_chars = text.chars().count() as i32;
    let body = text.strip_prefix('/').unwrap_or(text);
    let partial_start = body.rfind(' ').map_or(0, |index| index + 1);
    let partial = &body[partial_start..];
    let length = partial.chars().count() as i32;
    let start = text_chars - length;

    let mut node = 0u32;
    for token in body[..partial_start].split_whitespace() {
        match descend(tree, node, token) {
            Some(next) => node = next,
            None => return empty_answer(request_id),
        }
    }

    let mut matches = Vec::new();
    for child in &tree.nodes[node as usize].children {
        match &tree.nodes[*child as usize].kind {
            CommandNodeKind::Literal { name } => {
                if starts_with_ignore_case(name, partial) {
                    matches.push(CommandSuggestionMatch {
                        text: name.clone(),
                        tooltip: None,
                    });
                }
            }
            CommandNodeKind::Argument { parser, .. } => {
                matches.extend(argument_suggestions(parser, partial, players));
            }
            CommandNodeKind::Root => {}
        }
    }
    if matches.is_empty() {
        return empty_answer(request_id);
    }
    CommandSuggestions {
        id: request_id,
        start,
        length,
        matches,
    }
}

/// The answer for a position where nothing matches.
///
/// Brigadier sends `Suggestions.empty()`, whose range is zero, and vanilla
/// 26.3 does the same: the `/tp TabB ` request in the two-player S24 run is
/// answered with `start=0, length=0, matches=[]`.
///
/// SOURCE: 2026-12-01_s24-tab2-vanilla-step33-r2, the `/tp TabB ` answer.
fn empty_answer(request_id: i32) -> CommandSuggestions {
    CommandSuggestions {
        id: request_id,
        start: 0,
        length: 0,
        matches: Vec::new(),
    }
}

/// Descends one complete token: a literal of that name first, otherwise the
/// first argument child (its parser consumes the token either way).
fn descend(tree: &CommandTree, from: u32, token: &str) -> Option<u32> {
    let mut argument = None;
    for child in &tree.nodes[from as usize].children {
        match &tree.nodes[*child as usize].kind {
            CommandNodeKind::Literal { name } if name.eq_ignore_ascii_case(token) => {
                return Some(follow_redirect(tree, *child))
            }
            CommandNodeKind::Argument { .. } => argument = Some(*child),
            _ => {}
        }
    }
    argument
}

/// Follows a redirect chain (`/tp` points at the `teleport` node) to the node
/// whose children actually serve the rest of the command.
fn follow_redirect(tree: &CommandTree, from: u32) -> u32 {
    let mut node = from;
    while let Some(next) = tree.nodes[node as usize].redirect {
        node = next;
    }
    node
}

/// The values one argument parser offers for `partial`.
fn argument_suggestions(
    parser: &ArgumentParser,
    partial: &str,
    players: &[String],
) -> Vec<CommandSuggestionMatch> {
    let values: Vec<String> = match parser {
        // SOURCE: the S24 trace, see [`suggest_for`].
        ArgumentParser::Time { .. } => ["day", "midnight", "night", "noon"]
            .iter()
            .filter(|name| starts_with_ignore_case(name, partial))
            .map(|name| format!("minecraft:{name}"))
            .collect(),
        // Online players for the `destination` of `/tp`, behind the selectors
        // vanilla lists first (Шаг 33a).
        //
        // SOURCE: 2026-12-01_s24-tab-vanilla-step32-r2, the `/tp ` answer:
        // `@a @e @n @p @r @s` then every online player name.
        ArgumentParser::Entity { .. } => {
            let mut values: Vec<String> = ENTITY_SELECTORS
                .iter()
                .filter(|name| starts_with_ignore_case(name, partial))
                .map(|name| (*name).to_owned())
                .collect();
            values.extend(
                players
                    .iter()
                    .filter(|name| starts_with_ignore_case(name, partial))
                    .cloned(),
            );
            values
        }
        // The relative-coordinate examples of a `vec3` argument.
        //
        // SOURCE: the same `/tp ` answer (`location` child): `~`, `~ ~`,
        // `~ ~ ~`.
        ArgumentParser::Vec3 => VEC3_EXAMPLES
            .iter()
            .filter(|name| starts_with_ignore_case(name, partial))
            .map(|name| (*name).to_owned())
            .collect(),
        // SOURCE: wiki, unverified — the four vanilla mode names.
        ArgumentParser::GameMode => ["survival", "creative", "adventure", "spectator"]
            .iter()
            .filter(|name| starts_with_ignore_case(name, partial))
            .map(|name| (*name).to_owned())
            .collect(),
        _ => Vec::new(),
    };
    values
        .into_iter()
        .map(|text| CommandSuggestionMatch {
            text,
            tooltip: None,
        })
        .collect()
}

/// Case-insensitive `starts_with`.
fn starts_with_ignore_case(value: &str, prefix: &str) -> bool {
    value
        .to_ascii_lowercase()
        .starts_with(&prefix.to_ascii_lowercase())
}

/// What one command does to the world.
pub fn apply(scheduler: &mut Scheduler, tick: u64, id: PlayerId, text: &str) {
    let Some(player) = scheduler.player(id) else {
        warn!(
            player = id,
            "command from a player that is not in the world"
        );
        return;
    };
    let level = player.op_level();
    let actor = Actor {
        name: player.name().to_owned(),
        uuid: player.uuid(),
    };
    let text = text.trim();
    let text = text.strip_prefix('/').unwrap_or(text).trim();
    if text.is_empty() {
        return;
    }
    let mut parts = text.split_whitespace();
    let Some(name) = parts.next() else {
        return;
    };
    let args: Vec<&str> = parts.collect();

    match name {
        "help" => help(scheduler, id, &args),
        "gamemode" if level >= OP_LEVEL => gamemode(scheduler, id, &actor, text, &args),
        // `tp` is the vanilla alias of `teleport`; the client sends whichever
        // literal the player typed, so both names reach the same handler.
        "tp" | "teleport" if level >= OP_LEVEL => {
            teleport(scheduler, id, &actor, text, &args, tick)
        }
        "time" if level >= OP_LEVEL => time(scheduler, id, text, &args, tick),
        "say" if level >= OP_LEVEL => say(scheduler, id, &args),
        "tick" if level >= OP_LEVEL => tick_command(scheduler, id, text, &args),
        "give" if level >= OP_LEVEL => give(scheduler, id, &actor, &args),
        // Шаг 76c: the world-oracle dev commands (op only, not in the tree):
        // edit blocks and write the canonical snapshot of a range.
        "setblock" if level >= OP_LEVEL => setblock(scheduler, id, &args),
        "fill" if level >= OP_LEVEL => fill(scheduler, id, &args),
        "snapshot" if level >= OP_LEVEL => snapshot_command(scheduler, id, &args),
        // Vanilla hides commands above the player's level from the tree and
        // answers them exactly like a misspelt command (S21 non-op, `/op` at
        // level 2).
        _ => unknown(scheduler, id, text),
    }
}

/// The identity of the command's actor, read before the player is mutated.
struct Actor {
    name: String,
    uuid: protocol::Uuid,
}

/// The two `system_chat` lines of an unknown command.
///
/// SOURCE: S21 non-op seq 68464/68465 (and every other unknown command).
fn unknown(scheduler: &mut Scheduler, id: PlayerId, text: &str) {
    reply(scheduler, id, tagged("command.unknown.command", None));
    reply(scheduler, id, context(text));
}

/// `/help [command]`: one plain component per line.
fn help(scheduler: &mut Scheduler, id: PlayerId, args: &[&str]) {
    let Some(level) = scheduler.player(id).map(|player| player.op_level()) else {
        return;
    };
    let mut usages: Vec<(&str, &str)> = vec![("/help [command]", "/help")];
    if level >= OP_LEVEL {
        usages.extend([
            (
                "/gamemode <survival|creative|adventure|spectator>",
                "/gamemode",
            ),
            ("/tp <x> <y> <z> or /tp <player>", "/tp"),
            ("/time set <day|noon|night|midnight>", "/time"),
            ("/say <message>", "/say"),
        ]);
    }
    let filter = args.first().map(|arg| arg.trim_start_matches('/'));
    let mut printed = 0;
    for (usage, command) in usages {
        if let Some(filter) = filter {
            if !command.trim_start_matches('/').eq_ignore_ascii_case(filter) {
                continue;
            }
            printed += 1;
        }
        reply(scheduler, id, NbtTag::String(usage.to_owned()));
    }
    if filter.is_some() && printed == 0 {
        // SOURCE: S21 non-op seq 75509 (`/help gamemode` without the
        // permission): the server answers `commands.help.failed`.
        reply(scheduler, id, tagged("commands.help.failed", None));
    }
}

/// `/gamemode <mode>`: the S21 l2 packet order and the success line.
fn gamemode(scheduler: &mut Scheduler, id: PlayerId, actor: &Actor, text: &str, args: &[&str]) {
    let Some(arg) = args.first() else {
        // SOURCE: wiki, unverified — the usage key was not traced.
        reply(scheduler, id, tagged("commands.gamemode.usage", None));
        reply(scheduler, id, context(text));
        return;
    };
    let Some(mode) = parse_mode(arg) else {
        // SOURCE: S21 l2 seq 113873/113874.
        reply(
            scheduler,
            id,
            tagged(
                "argument.gamemode.invalid",
                Some(vec![NbtTag::String((*arg).to_owned())]),
            ),
        );
        reply(scheduler, id, context(text));
        return;
    };
    if scheduler
        .player_mut(id)
        .is_none_or(|player| !player.set_game_mode(mode))
    {
        // A repeated mode still gets the vanilla sequence: the trace changes
        // between different modes only, so this branch is a hypothesis.
        // SOURCE: wiki, unverified.
    }
    let abilities = PlayerAbilities::for_mode(mode);
    scheduler.deliver(id, ServerMessage::PlayerAbilities(abilities));
    let recipients: Vec<PlayerId> = scheduler.players().map(|player| player.id()).collect();
    for recipient in recipients {
        scheduler.deliver(
            recipient,
            ServerMessage::PlayerInfoGameMode(PlayerInfoGameMode {
                uuid: actor.uuid,
                game_mode: mode,
            }),
        );
    }
    scheduler.deliver(
        id,
        ServerMessage::GameEvent(GameEvent {
            event: GAME_MODE_EVENT,
            value: mode as f32,
        }),
    );
    scheduler.deliver(id, ServerMessage::PlayerAbilities(abilities));
    // SOURCE: S21 l2 seq 78587 (`commands.gamemode.success.self` with the
    // `gameMode.<name>` translation as its only argument).
    reply(
        scheduler,
        id,
        tagged(
            "commands.gamemode.success.self",
            Some(vec![tagged(&format!("gameMode.{}", mode_name(mode)), None)]),
        ),
    );
}

/// `/tp <x> <y> <z>` or `/tp <player>`.
fn teleport(
    scheduler: &mut Scheduler,
    id: PlayerId,
    actor: &Actor,
    text: &str,
    args: &[&str],
    tick: u64,
) {
    let (x, y, z, target_name) = match args.len() {
        3 => match (
            parse_coord(args[0]),
            parse_coord(args[1]),
            parse_coord(args[2]),
        ) {
            (Some(x), Some(y), Some(z)) => (
                // A whole-number x/z is a block coordinate and vanilla
                // centres it (S21 l2: `/tp 8 64 8` lands at 8.5, 64, 8.5).
                centre(args[0], x),
                y,
                centre(args[2], z),
                None,
            ),
            _ => {
                // SOURCE: wiki, unverified — the invalid-position key was not
                // traced.
                reply(scheduler, id, tagged("argument.pos.invalid", None));
                reply(scheduler, id, context(text));
                return;
            }
        },
        1 => {
            let name = args[0];
            let Some(target) = scheduler
                .players()
                .find(|player| player.name().eq_ignore_ascii_case(name))
            else {
                // SOURCE: wiki, unverified.
                reply(
                    scheduler,
                    id,
                    tagged("argument.entity.notfound.player", None),
                );
                reply(scheduler, id, context(text));
                return;
            };
            let position = target.position();
            (
                position.x,
                position.y,
                position.z,
                Some(target.name().to_owned()),
            )
        }
        _ => {
            // SOURCE: wiki, unverified.
            reply(scheduler, id, tagged("commands.teleport.usage", None));
            reply(scheduler, id, context(text));
            return;
        }
    };

    let orientation = match scheduler.player_mut(id) {
        Some(player) => {
            player.teleport(x, y, z);
            (player.position().yaw, player.position().pitch)
        }
        None => return,
    };
    let teleport_id = scheduler.next_teleport_id();
    scheduler.deliver(
        id,
        ServerMessage::PlayerPosition {
            teleport_id,
            x,
            y,
            z,
            yaw: orientation.0,
            pitch: orientation.1,
        },
    );
    // SOURCE: S21 l2 seq 95828: the location variant carries the actor's name
    // component and three `{ "": "%.6f" }` components; seq 104598: the entity
    // variant carries the actor and the target components. The actor's copy
    // is the only one (the observer's trace has no such line).
    let component = match target_name {
        Some(target) => tagged(
            "commands.teleport.success.entity.single",
            Some(vec![name_component(actor), name_component_by_name(&target)]),
        ),
        None => tagged(
            "commands.teleport.success.location.single",
            Some(vec![
                name_component(actor),
                coordinate(x),
                coordinate(y),
                coordinate(z),
            ]),
        ),
    };
    reply(scheduler, id, component);
    // The tick counter is not part of the reply; it only documents which
    // tick the command was applied in for the replay journal.
    let _ = tick;
}

/// `/time set|add|query`.
///
/// SOURCE: verified against the owner's vanilla 26.3 S21-time trace
/// (step 38b.2, `scenarios/s21-time.json`): a named `set` marker answers
/// `commands.time.set.time_marker`, a numeric `set`/`add` answers
/// `commands.time.set.absolute`, `query gametime` answers
/// `commands.time.query.gametime`, and an unknown `query` argument answers
/// `argument.resource.not_found` for `minecraft:timeline`.
fn time(scheduler: &mut Scheduler, id: PlayerId, text: &str, args: &[&str], _tick: u64) {
    let op = args
        .first()
        .map(|value| value.to_ascii_lowercase())
        .unwrap_or_default();
    match op.as_str() {
        "set" | "add" => time_move(scheduler, id, text, args, &op),
        "query" => time_query(scheduler, id, text, args),
        _ => {
            reply(scheduler, id, tagged("commands.time.set.usage", None));
            reply(scheduler, id, context(text));
        }
    }
}

/// `/time set <value>` and `/time add <value>`: move the shared day clock.
fn time_move(scheduler: &mut Scheduler, id: PlayerId, text: &str, args: &[&str], op: &str) {
    let Some(marker) = args.get(1) else {
        reply(scheduler, id, tagged("commands.time.set.usage", None));
        reply(scheduler, id, context(text));
        return;
    };
    // SOURCE: vanilla S21-time trace (step 38b.2): `/time add 1 day` carries a
    // second token that Brigadier rejects as an unknown argument.
    if args.len() > 2 {
        reply(
            scheduler,
            id,
            failure(tagged("command.unknown.argument", None)),
        );
        reply(scheduler, id, context(text));
        return;
    }
    let Some(ticks) = parse_time(marker) else {
        reply(scheduler, id, tagged("argument.time.invalid_unit", None));
        reply(scheduler, id, context(text));
        return;
    };
    // Шаг 37b: move the shared day clock and send its new value. The world
    // age (`game_time`) comes from the clock, not the raw tick counter.
    let (game_time, total, rate) = {
        let clock = scheduler.clock();
        if op == "add" {
            clock.add_day_ticks(i64::from(ticks));
        } else {
            clock.set_day_ticks(i64::from(ticks));
        }
        let rate = if clock.advance_time() { 1.0 } else { 0.0 };
        (clock.game_time(), clock.day_ticks(), rate)
    };
    let packet = SetTime {
        game_time,
        clocks: vec![protocol::ClockUpdate {
            id: 0,
            total_ticks: i32::try_from(total).unwrap_or(i32::MAX),
            partial_tick: 0.0,
            rate,
        }],
    };
    let recipients: Vec<PlayerId> = scheduler.players().map(|player| player.id()).collect();
    for recipient in recipients {
        scheduler.deliver(recipient, ServerMessage::SetTime(packet.clone()));
    }
    // SOURCE: vanilla S21-time trace (step 38b.2). A named marker (set) answers
    // `commands.time.set.time_marker`; a numeric value (set or add) answers
    // `commands.time.set.absolute` with the dimension and the resulting
    // absolute day time, each wrapped as the `{"": value}` component vanilla
    // sends.
    let marker_name = marker.to_ascii_lowercase();
    let named = matches!(marker_name.as_str(), "day" | "noon" | "night" | "midnight");
    if op == "set" && named {
        reply(
            scheduler,
            id,
            tagged(
                "commands.time.set.time_marker",
                Some(vec![
                    NbtTag::String("minecraft:overworld".to_owned()),
                    NbtTag::String(format!("minecraft:{marker_name}")),
                ]),
            ),
        );
    } else {
        reply(
            scheduler,
            id,
            tagged(
                "commands.time.set.absolute",
                Some(vec![
                    wrapped(NbtTag::String("minecraft:overworld".to_owned())),
                    wrapped(NbtTag::Int(i32::try_from(total).unwrap_or(i32::MAX))),
                ]),
            ),
        );
    }
}

/// `/time query gametime|time`: answer without moving the clock.
fn time_query(scheduler: &mut Scheduler, id: PlayerId, text: &str, args: &[&str]) {
    let Some(what) = args.get(1) else {
        reply(scheduler, id, tagged("commands.time.set.usage", None));
        reply(scheduler, id, context(text));
        return;
    };
    if args.len() > 2 {
        reply(
            scheduler,
            id,
            failure(tagged("command.unknown.argument", None)),
        );
        reply(scheduler, id, context(text));
        return;
    }
    let (game_time, day_ticks) = {
        let clock = scheduler.clock();
        (clock.game_time(), clock.day_ticks())
    };
    match what.to_ascii_lowercase().as_str() {
        "gametime" => reply(
            scheduler,
            id,
            tagged(
                "commands.time.query.gametime",
                Some(vec![NbtTag::Int(
                    i32::try_from(game_time).unwrap_or(i32::MAX),
                )]),
            ),
        ),
        "time" => {
            // The time of day, not the accumulated day count.
            let of_day = day_ticks.rem_euclid(24_000);
            reply(
                scheduler,
                id,
                tagged(
                    "commands.time.query.time",
                    Some(vec![NbtTag::Int(i32::try_from(of_day).unwrap_or(0))]),
                ),
            );
        }
        _ => {
            // SOURCE: vanilla S21-time trace (step 38b.2): an unknown query
            // argument is parsed as a `minecraft:timeline` resource and answers
            // `argument.resource.not_found` with the missing name and registry.
            reply(
                scheduler,
                id,
                failure(tagged(
                    "argument.resource.not_found",
                    Some(vec![
                        NbtTag::String(format!("minecraft:{}", what.to_ascii_lowercase())),
                        NbtTag::String("minecraft:timeline".to_owned()),
                    ]),
                )),
            );
            reply(scheduler, id, context(text));
        }
    }
}

/// `/say <message>`: an ordinary chat line from the actor.
fn say(scheduler: &mut Scheduler, id: PlayerId, args: &[&str]) {
    if args.is_empty() {
        // SOURCE: wiki, unverified.
        reply(scheduler, id, tagged("commands.say.usage", None));
        return;
    }
    let message = args.join(" ");
    super::chat::broadcast(scheduler, id, &message);
}

/// `/tick query|freeze|unfreeze|step <n>` (Шаг 61d).
///
/// The behaviour is the server's own test control; the reply strings are
/// `unverified` (the vanilla `/tick` was driven through RCON, not a captured
/// client command tree), so they are plain text, not translation keys.
fn tick_command(scheduler: &mut Scheduler, id: PlayerId, text: &str, args: &[&str]) {
    let Some(sub) = args.first().map(|value| value.to_ascii_lowercase()) else {
        reply(scheduler, id, context(text));
        return;
    };
    match sub.as_str() {
        "query" => {
            let message = if scheduler.is_frozen() {
                let queued = scheduler.step_budget();
                if queued > 0 {
                    format!("The game is frozen ({queued} tick(s) queued)")
                } else {
                    "The game is frozen".to_owned()
                }
            } else {
                "The game is running normally".to_owned()
            };
            reply(scheduler, id, NbtTag::String(message));
        }
        "freeze" => {
            scheduler.set_frozen(true);
            reply(scheduler, id, NbtTag::String("Froze the game".to_owned()));
        }
        "unfreeze" => {
            scheduler.set_frozen(false);
            reply(scheduler, id, NbtTag::String("Unfroze the game".to_owned()));
        }
        "step" => {
            let Some(ticks) = args
                .get(1)
                .and_then(|value| value.parse::<u32>().ok())
                .filter(|n| *n > 0)
            else {
                reply(scheduler, id, context(text));
                return;
            };
            if !scheduler.is_frozen() {
                reply(
                    scheduler,
                    id,
                    NbtTag::String("The game is not frozen".to_owned()),
                );
                return;
            }
            scheduler.step_ticks(ticks);
            reply(
                scheduler,
                id,
                NbtTag::String(format!("Stepped the game {ticks} time(s)")),
            );
        }
        _ => reply(scheduler, id, context(text)),
    }
}

/// `/give <target> <item>[<components>]` (Шаг 58c).
///
/// Minimal form: one item (default namespace `minecraft:`) with an optional
/// `minecraft:damage=N` (or `damage=N`) component. The stack goes into the
/// target's inventory and the target receives `container_set_slot`. SOURCE: the
/// s32 trace used vanilla `/give minecraft:wooden_pickaxe[minecraft:damage=57]`
/// and the item then carried `01 00 03 <value>`.
fn give(scheduler: &mut Scheduler, id: PlayerId, actor: &Actor, args: &[&str]) {
    let (Some(target_name), Some(spec)) = (args.first(), args.get(1)) else {
        return;
    };
    let target = if *target_name == "@s" || *target_name == actor.name {
        id
    } else {
        let Some(player) = scheduler
            .players()
            .find(|player| player.name() == *target_name)
        else {
            return;
        };
        player.id()
    };
    let Some((name, damage)) = parse_give_spec(spec) else {
        return;
    };
    let Some(item_id) = scheduler.item_id(&name) else {
        return;
    };
    let mut stack = protocol::ItemStack::new(item_id, 1);
    if let Some(damage) = damage {
        stack.components = super::inventory::damage_components(damage);
    }
    let max = scheduler.item_max_stack(item_id);
    let Some(player) = scheduler.player_mut(target) else {
        return;
    };
    let Some((slot, state_id)) = player.inventory_mut().add_stack(&stack, max) else {
        return;
    };
    let item = player.inventory().stack(slot).cloned().unwrap_or(stack);
    let _ = scheduler.deliver(
        target,
        ServerMessage::ContainerSetSlot {
            state_id,
            slot,
            item,
        },
    );
}

/// Parses `/give`'s item spec: the name (default namespace) and the optional
/// `minecraft:damage=N` component.
fn parse_give_spec(spec: &str) -> Option<(String, Option<i32>)> {
    let (name, rest) = match spec.split_once('[') {
        Some((name, rest)) => (name, Some(rest.trim_end_matches(']'))),
        None => (spec, None),
    };
    if name.is_empty() {
        return None;
    }
    let name = if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    };
    let mut damage = None;
    if let Some(rest) = rest {
        for component in rest.split(',') {
            let component = component.trim();
            if let Some(value) = component
                .strip_prefix("minecraft:damage=")
                .or_else(|| component.strip_prefix("damage="))
            {
                damage = value.parse::<i32>().ok();
            }
        }
    }
    Some((name, damage))
}

/// Parses the four game-mode names.
fn parse_mode(text: &str) -> Option<i32> {
    match text.to_ascii_lowercase().as_str() {
        "survival" => Some(0),
        "creative" => Some(1),
        "adventure" => Some(2),
        "spectator" => Some(3),
        _ => None,
    }
}

/// The `gameMode.<name>` translation suffix of a mode.
fn mode_name(mode: i32) -> &'static str {
    match mode {
        0 => "survival",
        1 => "creative",
        2 => "adventure",
        3 => "spectator",
        _ => "survival",
    }
}

/// `/time set` markers this server knows, in ticks.
///
/// SOURCE: `day` is the S21 l2 trace (25000). The other three markers use the
/// vanilla-memory tick values and are unverified: `docs/MECHANICS.md` 25.0c.
fn parse_time(text: &str) -> Option<i32> {
    let lower = text.to_ascii_lowercase();
    match lower.as_str() {
        "day" => return Some(DAY_TICKS),
        "noon" => return Some(6_000),
        "night" => return Some(13_000),
        "midnight" => return Some(18_000),
        _ => {}
    }
    // The `minecraft:time` argument also takes `<n>`, `<n>t`, `<n>s`, `<n>d`.
    let (number, scale) = if let Some(n) = lower.strip_suffix('s') {
        (n, 20_i64)
    } else if let Some(n) = lower.strip_suffix('t') {
        (n, 1_i64)
    } else if let Some(n) = lower.strip_suffix('d') {
        (n, 24_000_i64)
    } else {
        (lower.as_str(), 1_i64)
    };
    let value: i64 = number.parse().ok()?;
    i32::try_from(value.checked_mul(scale)?).ok()
}

/// Parses one coordinate of `/tp`; vanilla also accepts `~` deltas, which are
/// not implemented (debt).
fn parse_coord(text: &str) -> Option<f64> {
    text.parse::<f64>().ok()
}

/// Centres a whole-number block coordinate of `/tp`.
fn centre(text: &str, value: f64) -> f64 {
    if text.contains(['.', 'e', 'E']) {
        value
    } else {
        value + 0.5
    }
}

/// `/setblock <x> <y> <z> <block[name=value,...]>` (Шаг 76c, op only).
///
/// The world-oracle series needs a way to change the world through the server;
/// vanilla's own `/setblock` has the same job. The block spec is a registry
/// name, optionally with `[key=value,...]` overrides laid over the default
/// state (the same resolution `/setblock` uses elsewhere). Every player gets
/// the `block_update`, exactly as a break writes one.
fn setblock(scheduler: &mut Scheduler, id: PlayerId, args: &[&str]) {
    if args.len() < 4 {
        reply(
            scheduler,
            id,
            NbtTag::String("/setblock <x> <y> <z> <block>".into()),
        );
        return;
    }
    let (Some(x), Some(y), Some(z)) = (
        args[0].parse::<i32>().ok(),
        args[1].parse::<i32>().ok(),
        args[2].parse::<i32>().ok(),
    ) else {
        reply(
            scheduler,
            id,
            NbtTag::String("/setblock needs three integer coordinates".into()),
        );
        return;
    };
    let spec = args[3..].join(" ");
    let Some(store) = scheduler.chunk_store().cloned() else {
        reply(scheduler, id, NbtTag::String("no world".into()));
        return;
    };
    let Some(state) = resolve_state(store.blocks(), &spec) else {
        reply(
            scheduler,
            id,
            NbtTag::String(format!("unknown block state {spec}")),
        );
        return;
    };
    let position = protocol::Position { x, y, z };
    if store.set_block(x, y, z, state).is_err() {
        reply(scheduler, id, NbtTag::String("outside the world".into()));
        return;
    }
    announce_block(scheduler, position, state);
    super::neighbors::after_edit(scheduler, &store, position);
    reply(
        scheduler,
        id,
        NbtTag::String(format!("setblock {x} {y} {z} {spec}")),
    );
}

/// `/fill <x1> <y1> <z1> <x2> <y2> <z2> <block>` (Шаг 76c, op only).
///
/// The volume is capped at 32768 cells (vanilla's limit for a command fill);
/// a larger box is refused instead of silently filling part of it.
fn fill(scheduler: &mut Scheduler, id: PlayerId, args: &[&str]) {
    if args.len() < 7 {
        reply(
            scheduler,
            id,
            NbtTag::String("/fill <x1> <y1> <z1> <x2> <y2> <z2> <block>".into()),
        );
        return;
    }
    let mut values = [0_i32; 6];
    for (slot, text) in args[..6].iter().enumerate() {
        let Ok(value) = text.parse::<i32>() else {
            reply(
                scheduler,
                id,
                NbtTag::String("/fill needs integer coordinates".into()),
            );
            return;
        };
        values[slot] = value;
    }
    let spec = args[6..].join(" ");
    let volume = (i64::from(values[3] - values[0]) + 1)
        * (i64::from(values[4] - values[1]) + 1)
        * (i64::from(values[5] - values[2]) + 1);
    if volume.abs() > 32_768 {
        reply(
            scheduler,
            id,
            NbtTag::String("fill volume is too large".into()),
        );
        return;
    }
    let Some(store) = scheduler.chunk_store().cloned() else {
        reply(scheduler, id, NbtTag::String("no world".into()));
        return;
    };
    let Some(state) = resolve_state(store.blocks(), &spec) else {
        reply(
            scheduler,
            id,
            NbtTag::String(format!("unknown block state {spec}")),
        );
        return;
    };
    let (x1, y1, z1, x2, y2, z2) = (
        values[0].min(values[3]),
        values[1].min(values[4]),
        values[2].min(values[5]),
        values[0].max(values[3]),
        values[1].max(values[4]),
        values[2].max(values[5]),
    );
    let mut filled = 0_u32;
    for x in x1..=x2 {
        for y in y1..=y2 {
            for z in z1..=z2 {
                if store.set_block(x, y, z, state).is_ok() {
                    filled += 1;
                    announce_block(scheduler, protocol::Position { x, y, z }, state);
                }
            }
        }
    }
    for x in x1..=x2 {
        for y in y1..=y2 {
            for z in z1..=z2 {
                super::neighbors::after_edit(scheduler, &store, protocol::Position { x, y, z });
            }
        }
    }
    reply(
        scheduler,
        id,
        NbtTag::String(format!("filled {filled} block(s) with {spec}")),
    );
}

/// `/snapshot <x1> <y1> <z1> <x2> <y2> <z2> <path>` (Шаг 76c, op only).
///
/// Builds the canonical world-state snapshot of every loaded chunk that
/// contains the box from the **live** store (blocks, effective light,
/// heightmaps, block entities), writes it zlib-compressed and answers with the
/// canonical SHA-256, so two runs are compared by hash or by `world-snapshot
/// diff`.
fn snapshot_command(scheduler: &mut Scheduler, id: PlayerId, args: &[&str]) {
    if args.len() < 7 {
        reply(
            scheduler,
            id,
            NbtTag::String("/snapshot <x1> <y1> <z1> <x2> <y2> <z2> <path>".into()),
        );
        return;
    }
    let mut values = [0_i32; 6];
    for (slot, text) in args[..6].iter().enumerate() {
        let Ok(value) = text.parse::<i32>() else {
            reply(
                scheduler,
                id,
                NbtTag::String("/snapshot needs integer coordinates".into()),
            );
            return;
        };
        values[slot] = value;
    }
    let path = args[6..].join(" ");
    let Some(store) = scheduler.chunk_store().cloned() else {
        reply(scheduler, id, NbtTag::String("no world".into()));
        return;
    };
    let registries = scheduler.registries().cloned();
    let chunks = match build_snapshot(&store, registries.as_deref(), &values) {
        Ok(chunks) => chunks,
        Err(detail) => {
            reply(
                scheduler,
                id,
                NbtTag::String(format!("snapshot failed: {detail}")),
            );
            return;
        }
    };
    let snapshot = world::Snapshot::from_parts(chunks);
    let hash = snapshot.hash();
    match snapshot.write_zlib(&path) {
        Ok(()) => reply(
            scheduler,
            id,
            NbtTag::String(format!(
                "snapshot chunks={} cells={} hash={} path={}",
                snapshot.chunks.len(),
                snapshot
                    .chunks
                    .iter()
                    .flat_map(|chunk| chunk.sections.iter())
                    .map(|section| section.cells.len())
                    .sum::<usize>(),
                hex_hash(&hash),
                path
            )),
        ),
        Err(error) => reply(
            scheduler,
            id,
            NbtTag::String(format!("snapshot write failed: {error}")),
        ),
    }
}

/// The chunk snapshots of the box's chunk range, from the live store.
fn build_snapshot(
    store: &crate::store::ChunkStore,
    registries: Option<&data::RegistryIds>,
    values: &[i32; 6],
) -> Result<Vec<world::ChunkSnapshot>, String> {
    let (x1, z1) = (values[0].min(values[3]) >> 4, values[2].min(values[5]) >> 4);
    let (x2, z2) = (values[0].max(values[3]) >> 4, values[2].max(values[5]) >> 4);
    let arc = store.snapshot();
    let blocks = store.blocks();
    let mut state_cache: BTreeMap<i32, String> = BTreeMap::new();
    let mut chunks = Vec::new();
    for chunk_x in x1..=x2 {
        for chunk_z in z1..=z2 {
            let Some(position) = store.position(chunk_x, chunk_z) else {
                continue;
            };
            let Some(chunk) = arc.chunks().get(position) else {
                continue;
            };
            let mut sections = Vec::with_capacity(chunk.sections.len());
            for (slot, section) in chunk.sections.iter().enumerate() {
                let y = (crate::store::MIN_SECTION_Y + slot as i32) as i8;
                let mut cells = Vec::with_capacity(4096);
                for cell in 0..4096 {
                    let state = crate::store::container_state(&section.blocks, cell).unwrap_or(0);
                    let text = state_cache
                        .entry(state)
                        .or_insert_with(|| state_text(blocks, state))
                        .clone();
                    cells.push(text);
                }
                sections.push(world::SectionSnapshot {
                    y,
                    cells,
                    sky_light: Some(crate::light::sky_light_bytes(chunk, slot)),
                    block_light: Some(crate::light::block_light_bytes(chunk, slot)),
                });
            }
            let heightmaps = chunk
                .heightmaps
                .iter()
                .map(|record| (heightmap_name(record.id), record.words.clone()))
                .collect();
            let mut block_entities = Vec::new();
            for entity in &chunk.block_entities {
                let id = registries
                    .and_then(|ids| ids.entry_name("minecraft:block_entity_type", entity.type_id))
                    .unwrap_or("minecraft:unknown")
                    .to_owned();
                let nbt_hash = protocol::NbtTag::decode_network(&entity.nbt)
                    .ok()
                    .map(|(tag, _)| world::entity_nbt_hash(&tag))
                    .unwrap_or([0u8; 32]);
                block_entities.push(world::BlockEntitySnapshot {
                    x: chunk_x * 16 + i32::from(entity.local_x),
                    y: i32::from(entity.y),
                    z: chunk_z * 16 + i32::from(entity.local_z),
                    id,
                    nbt_hash,
                });
            }
            chunks.push(world::ChunkSnapshot {
                x: chunk_x,
                z: chunk_z,
                sections,
                heightmaps,
                block_entities,
            });
        }
    }
    Ok(chunks)
}

/// The canonical text of a state id: `name` or `name[key=value,...]` with the
/// **full** property set (Шаг 76e: the disk palette stores only some
/// properties, so the snapshot bin resolves the stored entries through the same
/// report and prints the full set too).
fn state_text(blocks: &data::BlockStates, state: i32) -> String {
    let Some(name) = blocks.block_name(state) else {
        return "minecraft:unknown".to_owned();
    };
    let mut text = name.to_owned();
    if let Some(properties) = blocks.properties(state) {
        if !properties.is_empty() {
            text.push('{');
            text.push_str(
                &properties
                    .iter()
                    .map(|(key, value)| format!("{key}={value}"))
                    .collect::<Vec<_>>()
                    .join(","),
            );
            text.push('}');
        }
    }
    text
}

/// The canonical heightmap name of a wire record id.
fn heightmap_name(id: i32) -> String {
    match id {
        1 => "WORLD_SURFACE".to_owned(),
        4 => "MOTION_BLOCKING".to_owned(),
        5 => "MOTION_BLOCKING_NO_LEAVES".to_owned(),
        other => format!("id:{other}"),
    }
}

/// A block spec `name[key=value,...]` as a state id, resolved through the
/// report (the default state when no properties are given).
fn resolve_state(blocks: &data::BlockStates, spec: &str) -> Option<i32> {
    let spec = spec.trim();
    if spec.is_empty() {
        return None;
    }
    let (name, overrides) = match spec.split_once('[') {
        Some((name, rest)) => {
            let rest = rest.strip_suffix(']').unwrap_or(rest);
            let mut properties = data::Properties::new();
            for pair in rest.split(',') {
                let (key, value) = pair.split_once('=')?;
                properties.insert(key.trim().to_owned(), value.trim().to_owned());
            }
            (name.trim().to_owned(), properties)
        }
        None => (spec.to_owned(), data::Properties::new()),
    };
    let name = if name.contains(':') {
        name
    } else {
        format!("minecraft:{name}")
    };
    blocks.state_id_with_overrides(&name, &overrides)
}

/// Sends the `block_update` of a dev edit to every player.
fn announce_block(scheduler: &mut Scheduler, position: protocol::Position, state: i32) {
    let ids: Vec<PlayerId> = scheduler
        .regions()
        .iter()
        .flat_map(|region| region.player_ids())
        .collect();
    for id in ids {
        let _ = scheduler.deliver(id, ServerMessage::BlockUpdate { position, state });
    }
}

/// Lower-case hex of a hash.
fn hex_hash(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Sends one `system_chat` line to a player.
fn reply(scheduler: &mut Scheduler, id: PlayerId, component: NbtTag) {
    scheduler.deliver(
        id,
        ServerMessage::SystemChat(SystemChat {
            component,
            overlay: false,
        }),
    );
}

/// Wraps one translatable argument the way vanilla sends it in
/// `commands.time.set.absolute`: a compound with a single empty-string key.
///
/// SOURCE: vanilla S21-time trace (step 38b.2), `set.absolute` payload
/// `{"with":[{"":"minecraft:overworld"},{"":1000}], ...}`.
fn wrapped(value: NbtTag) -> NbtTag {
    let mut map = BTreeMap::new();
    map.insert(String::new(), value);
    NbtTag::Compound(map)
}

/// Wraps a red failure line the way vanilla sends it:
/// `{color:"red", extra:[<inner>], text:""}`.
///
/// SOURCE: vanilla S21-time trace (step 38b.2), `command.unknown.argument` and
/// `argument.resource.not_found` payloads.
fn failure(inner: NbtTag) -> NbtTag {
    let mut root = BTreeMap::new();
    root.insert("color".to_owned(), NbtTag::String("red".to_owned()));
    root.insert("extra".to_owned(), NbtTag::List(vec![inner]));
    root.insert("text".to_owned(), NbtTag::String(String::new()));
    NbtTag::Compound(root)
}

/// Builds `{ translate: key }` or `{ translate: key, with: [...] }`.
///
/// The compound keys are written sorted by our NBT map; NBT does not define
/// an order (the trace's insertion order differs, lengths and decoding do
/// not).
fn tagged(key: &str, with: Option<Vec<NbtTag>>) -> NbtTag {
    let mut root = BTreeMap::new();
    root.insert("translate".to_owned(), NbtTag::String(key.to_owned()));
    if let Some(with) = with {
        root.insert("with".to_owned(), NbtTag::List(with));
    }
    NbtTag::Compound(root)
}

/// The red two-line denial of an unknown or unparsable command.
///
/// SOURCE: S21 non-op seq 68464/68465 and the l2 variants: line one is
/// `{color:"red", extra:[{translate:"command.unknown.command"}], text:""}`,
/// line two carries the typed command as a clickable suggestion with the
/// underlined text and the italic `command.context.here` marker.
fn context(text: &str) -> NbtTag {
    let mut click = BTreeMap::new();
    click.insert(
        "action".to_owned(),
        NbtTag::String("suggest_command".to_owned()),
    );
    click.insert("command".to_owned(), NbtTag::String(format!("/{text}")));

    let mut typed = BTreeMap::new();
    typed.insert("color".to_owned(), NbtTag::String("red".to_owned()));
    typed.insert("text".to_owned(), NbtTag::String(text.to_owned()));
    typed.insert("underlined".to_owned(), NbtTag::Byte(1));

    let mut here = BTreeMap::new();
    here.insert("color".to_owned(), NbtTag::String("red".to_owned()));
    here.insert("italic".to_owned(), NbtTag::Byte(1));
    here.insert(
        "translate".to_owned(),
        NbtTag::String("command.context.here".to_owned()),
    );

    let mut inner = BTreeMap::new();
    inner.insert("click_event".to_owned(), NbtTag::Compound(click));
    inner.insert("color".to_owned(), NbtTag::String("gray".to_owned()));
    inner.insert(
        "extra".to_owned(),
        NbtTag::List(vec![NbtTag::Compound(typed), NbtTag::Compound(here)]),
    );
    inner.insert("text".to_owned(), NbtTag::String(String::new()));

    let mut root = BTreeMap::new();
    root.insert("color".to_owned(), NbtTag::String("red".to_owned()));
    root.insert(
        "extra".to_owned(),
        NbtTag::List(vec![NbtTag::Compound(inner)]),
    );
    root.insert("text".to_owned(), NbtTag::String(String::new()));
    NbtTag::Compound(root)
}

/// The name component of the actor, as the S21 success lines carry it.
fn name_component(actor: &Actor) -> NbtTag {
    PlayerChat::name_component(&actor.name, actor.uuid)
}

/// The name component of a player known only by name (the `/tp` target).
fn name_component_by_name(name: &str) -> NbtTag {
    PlayerChat::name_component(name, protocol::offline_uuid(name))
}

/// A `{ "": "%.6f" }` coordinate component of the teleport success line.
fn coordinate(value: f64) -> NbtTag {
    let mut root = BTreeMap::new();
    root.insert(String::new(), NbtTag::String(format!("{value:.6}")));
    NbtTag::Compound(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::messages::{KickFlag, MoveSlot, PlayerConnection};
    use crate::game::region::PlayerPos;
    use crate::game::test_support::pos_move;
    use crate::game::{PlayerJoin, Region, SINGLE_REGION};
    use protocol::Position;
    use std::sync::Arc;
    use tokio::sync::mpsc;

    /// A scheduler with one player at the spawn, returning its receiver and
    /// the movement slot the connection writes into (Шаг 26a needs to queue
    /// a stale `move_player_pos` by hand).
    fn one_player_with_slot(
        name: &str,
        op_level: i32,
    ) -> (Scheduler, mpsc::Receiver<ServerMessage>, Arc<MoveSlot>) {
        let (outbound, receiver) = mpsc::channel(64);
        let slot = Arc::new(MoveSlot::default());
        let join = PlayerJoin {
            id: 1,
            name: name.to_owned(),
            view_distance: 10,
            spawn: Position { x: 8, y: 64, z: 8 },
            game_mode: 0,
            op_level,
            pose: Some(PlayerPos::entry(Position { x: 8, y: 64, z: 8 })),
            health: 20.0,
            food: 20,
            saturation: 5.0,
            saved_inventory: Vec::new(),
            connection: PlayerConnection {
                outbound,
                kick: Arc::new(KickFlag::default()),
                last_move: slot.clone(),
            },
        };
        let mut scheduler = Scheduler::new(vec![Region::new(SINGLE_REGION)]);
        scheduler.insert_player(join);
        (scheduler, receiver, slot)
    }

    /// A scheduler with one player at the spawn, returning its receiver.
    fn one_player(name: &str, op_level: i32) -> (Scheduler, mpsc::Receiver<ServerMessage>) {
        let (scheduler, receiver, _slot) = one_player_with_slot(name, op_level);
        (scheduler, receiver)
    }

    /// Drains the queue.
    fn drain(receiver: &mut mpsc::Receiver<ServerMessage>) -> Vec<ServerMessage> {
        let mut out = Vec::new();
        while let Ok(message) = receiver.try_recv() {
            out.push(message);
        }
        out
    }

    /// Ticks the scheduler once and delivers that tick's window moves exactly
    /// like the live loop does ([`super::deliver_streams`]), returning what
    /// the connection was handed.
    fn tick_and_drain(
        scheduler: &mut Scheduler,
        receiver: &mut mpsc::Receiver<ServerMessage>,
    ) -> Vec<ServerMessage> {
        let outcome = scheduler.tick(0, std::time::Instant::now());
        super::super::deliver_streams(scheduler, &outcome.streams);
        drain(receiver)
    }

    /// Every system-chat component of a drained batch.
    fn lines(messages: &[ServerMessage]) -> Vec<NbtTag> {
        messages
            .iter()
            .filter_map(|message| match message {
                ServerMessage::SystemChat(line) => Some(line.component.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_literal_and_an_argument_close_the_help_tree() {
        let tree = tree(0);
        assert_eq!(tree.nodes.len(), 3, "root, help literal, command argument");
        assert_eq!(tree.nodes[0].children, vec![1]);
        assert!(tree.nodes[1].executable);
        assert_eq!(tree.nodes[1].children, vec![2]);
        assert!(tree.encode_payload().expect("encodable").len() > 10);
    }

    #[test]
    fn an_operator_tree_declares_the_commands() {
        let tree = tree(2);
        assert_eq!(
            tree.nodes[0].children.len(),
            7,
            "help, gamemode, teleport, tp, time, say, tick"
        );
        assert!(tree.nodes.len() > 10);
        tree.encode_payload().expect("encodable");
    }

    #[test]
    fn the_declared_arguments_match_the_vanilla_node_bytes() {
        // SOURCE: S21 operator tree (2026-11-18_s21-l2-vanilla-step25-r2),
        // decoded with `parity/examples/command_tree.rs --dump`: a childless
        // executable argument encodes to the same bytes wherever it sits, so
        // the raw vanilla node bytes must appear in our payload too. The
        // parser ids and properties are the vanilla ones:
        //   command     06 00 07 "command"  05 02   (brigadier:string greedy)
        //   message     06 00 07 "message"  14      (minecraft:message)
        //   gamemode    06 00 08 "gamemode" 2a      (minecraft:gamemode, id 42)
        //   location    06 00 08 "location" 0a      (minecraft:vec3, id 10)
        //   destination 06 00 0b "destination" 06 01 (minecraft:entity, any)
        //   time        06 00 04 "time"     2b 00 00 00 00 (time, min 0)
        let payload = tree(2).encode_payload().expect("encodable");
        let contains = |needle: &[u8]| payload.windows(needle.len()).any(|window| window == needle);
        for (name, node) in [
            ("command", b"\x06\x00\x07command\x05\x02".as_slice()),
            ("message", b"\x06\x00\x07message\x14".as_slice()),
            ("gamemode", b"\x06\x00\x08gamemode\x2a".as_slice()),
            ("location", b"\x06\x00\x08location\x0a".as_slice()),
            ("destination", b"\x06\x00\x0bdestination\x06\x01".as_slice()),
            ("time", b"\x06\x00\x04time\x2b\x00\x00\x00\x00".as_slice()),
        ] {
            assert!(contains(node), "node `{name}` is not the vanilla header");
        }
    }

    #[test]
    fn the_tp_alias_redirects_to_the_teleport_literal() {
        // SOURCE: S21 operator tree nodes 64/65/311/312 (dump above): vanilla
        // declares `teleport` with the `destination` and `location` children
        // and aliases `tp` to it with a redirect. Our `tp` must be a literal
        // with the redirect flag and no children, and `teleport` must carry
        // exactly those two arguments in the vanilla order.
        let tree = tree(2);
        let teleport = tree
            .nodes
            .iter()
            .position(|node| matches!(&node.kind, CommandNodeKind::Literal { name } if name == "teleport"))
            .expect("the teleport literal");
        assert!(!tree.nodes[teleport].executable);
        assert!(tree.nodes[teleport].redirect.is_none());
        let child_shapes: Vec<(String, ArgumentParser)> = tree.nodes[teleport]
            .children
            .iter()
            .map(|index| match &tree.nodes[*index as usize].kind {
                CommandNodeKind::Argument { name, parser } => (name.clone(), parser.clone()),
                other => panic!("teleport child is not an argument: {other:?}"),
            })
            .collect();
        assert_eq!(
            child_shapes,
            vec![
                (
                    "destination".to_owned(),
                    ArgumentParser::Entity { flags: 0x01 }
                ),
                ("location".to_owned(), ArgumentParser::Vec3),
            ],
            "vanilla child order: destination (311), location (312)"
        );
        for index in &tree.nodes[teleport].children {
            assert!(
                tree.nodes[*index as usize].executable,
                "the destination/location arguments are executable"
            );
        }

        let tp = tree
            .nodes
            .iter()
            .position(
                |node| matches!(&node.kind, CommandNodeKind::Literal { name } if name == "tp"),
            )
            .expect("the tp alias");
        assert_eq!(
            tree.nodes[tp].redirect,
            Some(teleport as u32),
            "tp redirects to the teleport node"
        );
        assert!(
            tree.nodes[tp].children.is_empty(),
            "a redirect carries no children"
        );
        assert!(!tree.nodes[tp].executable);
        assert!(tree.nodes[0].children.contains(&(tp as u32)));
        assert!(tree.nodes[0].children.contains(&(teleport as u32)));

        // The alias bytes: literal|redirect (0x09), no children, the redirect
        // index, then the two-character name. Vanilla node 65 is
        // `29 00 40 02 74 70` (the extra 0x20 flag is not established, see the
        // module note).
        let payload = tree.encode_payload().expect("encodable");
        let alias = [0x09, 0x00, teleport as u8, 0x02, b't', b'p'];
        assert!(
            payload.windows(alias.len()).any(|window| window == alias),
            "the tp node is not the redirect bytes {alias:02x?}"
        );
    }

    #[test]
    fn the_teleport_name_reaches_the_same_handler_as_tp() {
        let (mut scheduler, mut receiver) = one_player("CmdA", 2);
        apply(&mut scheduler, 1, 1, "teleport 8 64 8");
        let messages = drain(&mut receiver);
        assert!(
            matches!(
                &messages[..],
                [
                    ServerMessage::PlayerPosition { .. },
                    ServerMessage::SystemChat(_)
                ]
            ),
            "expected the teleport and its success line, got {messages:?}"
        );
        let player = scheduler.player(1).expect("player");
        assert_eq!((player.position().x, player.position().z), (8.5, 8.5));
    }

    #[test]
    fn a_non_operator_gets_the_two_unknown_lines() {
        let (mut scheduler, mut receiver) = one_player("CmdA", 0);
        apply(&mut scheduler, 1, 1, "gamemode creative");
        let messages = drain(&mut receiver);
        let lines = lines(&messages);
        assert_eq!(lines.len(), 2);
        assert!(format!("{lines:?}").contains("command.unknown.command"));
        assert!(format!("{lines:?}").contains("command.context.here"));
    }

    #[test]
    fn an_operator_gamemode_sends_the_s21_sequence() {
        let (mut scheduler, mut receiver) = one_player("CmdA", 2);
        apply(&mut scheduler, 1, 1, "gamemode creative");
        let messages = drain(&mut receiver);
        let kinds: Vec<&str> = messages
            .iter()
            .map(|message| match message {
                ServerMessage::PlayerAbilities(_) => "abilities",
                ServerMessage::PlayerInfoGameMode(_) => "info",
                ServerMessage::GameEvent(_) => "event",
                ServerMessage::SystemChat(_) => "chat",
                _ => "other",
            })
            .collect();
        assert_eq!(kinds, ["abilities", "info", "event", "abilities", "chat"]);
        assert_eq!(scheduler.player(1).expect("player").game_mode(), 1);
    }

    #[test]
    fn an_invalid_gamemode_is_rejected_with_two_lines_and_keeps_the_mode() {
        let (mut scheduler, mut receiver) = one_player("CmdA", 2);
        apply(&mut scheduler, 1, 1, "gamemode banana");
        let messages = drain(&mut receiver);
        let lines = lines(&messages);
        assert_eq!(lines.len(), 2);
        assert!(format!("{lines:?}").contains("argument.gamemode.invalid"));
        assert_eq!(scheduler.player(1).expect("player").game_mode(), 0);
    }

    #[test]
    fn say_broadcasts_a_player_chat() {
        let (mut scheduler, mut receiver) = one_player("CmdA", 2);
        apply(&mut scheduler, 1, 1, "say hello world");
        let messages = drain(&mut receiver);
        match &messages[..] {
            [ServerMessage::PlayerChat(line)] => assert_eq!(line.content, "hello world"),
            other => panic!("expected one player_chat, got {other:?}"),
        }
    }

    #[test]
    fn teleport_moves_the_player_and_replies_with_the_location_line() {
        let (mut scheduler, mut receiver) = one_player("CmdA", 2);
        apply(&mut scheduler, 1, 1, "tp 8 64 8");
        let messages = drain(&mut receiver);
        match &messages[..] {
            [ServerMessage::PlayerPosition { x, y, z, .. }, ServerMessage::SystemChat(line)] => {
                assert_eq!((*x, *y, *z), (8.5, 64.0, 8.5), "whole blocks centre");
                assert!(format!("{:?}", line.component)
                    .contains("commands.teleport.success.location.single"));
            }
            other => panic!("expected the teleport and its line, got {other:?}"),
        }
        let player = scheduler.player(1).expect("player");
        assert_eq!((player.position().x, player.position().z), (8.5, 8.5));
    }

    /// Шаг 26a: a `/tp` far away has to move the client's chunk cache too.
    /// The command itself carries `player_position` and the success line (the
    /// S21 sequence); the window event belongs to the tick, because the centre
    /// may only change where a `StreamChunks` is emitted — the connection
    /// applies window moves from the centre it currently has.
    #[test]
    fn a_far_teleport_streams_the_new_window_centre_on_the_next_tick() {
        let (mut scheduler, mut receiver) = one_player("CmdA", 2);
        scheduler.confirm_teleport(1);
        // (500.5, -499.5) → floor(500.5/16) = 31, floor(-499.5/16) = -32.
        apply(&mut scheduler, 1, 1, "tp 500 64 -500");
        let command = drain(&mut receiver);
        assert_eq!(command.len(), 2, "position and line only, got {command:?}");

        let messages = tick_and_drain(&mut scheduler, &mut receiver);
        match &messages[..] {
            [ServerMessage::StreamChunks {
                center,
                add,
                remove,
            }] => {
                assert_eq!(*center, (31, -32), "the chunk of the destination");
                let (want_add, want_remove) = crate::window_difference((0, 0), (31, -32), 10);
                assert_eq!(add, &want_add, "the difference from the join centre");
                assert_eq!(remove, &want_remove);
            }
            other => panic!("expected one window move, got {other:?}"),
        }
    }

    /// Шаг 26a: two `/tp`s in a row, before the client walked anywhere. Each
    /// window event has to start from the centre the previous one ended at,
    /// otherwise the connection computes its difference from a base it no
    /// longer has (the ours r4 panic: `debug_assert!` in `batch.rs`).
    #[test]
    fn consecutive_teleports_chain_their_window_bases() {
        let (mut scheduler, mut receiver) = one_player("CmdA", 2);
        scheduler.confirm_teleport(1);
        apply(&mut scheduler, 1, 1, "tp 500 64 -500");
        drain(&mut receiver);
        let first = tick_and_drain(&mut scheduler, &mut receiver);
        match &first[..] {
            [ServerMessage::StreamChunks { center, .. }] => {
                assert_eq!(*center, (31, -32), "the first destination");
            }
            other => panic!("expected the first window move, got {other:?}"),
        }

        // (-299.5, 700.5) → floor(-299.5/16) = -19, floor(700.5/16) = 43.
        apply(&mut scheduler, 1, 1, "tp -300 64 700");
        drain(&mut receiver);
        let second = tick_and_drain(&mut scheduler, &mut receiver);
        match &second[..] {
            [ServerMessage::StreamChunks {
                center,
                add,
                remove,
            }] => {
                assert_eq!(*center, (-19, 43), "the second destination");
                let (want_add, want_remove) = crate::window_difference((31, -32), (-19, 43), 10);
                assert_eq!(add, &want_add, "the base is the previous centre");
                assert_eq!(remove, &want_remove);
            }
            other => panic!("expected the second window move, got {other:?}"),
        }
    }

    /// Шаг 26a: a `move_player_pos` that arrived **before** the `/tp` must
    /// not be applied after it. Vanilla keeps movement untrusted until the
    /// client sends `accept_teleportation` for the new position; without
    /// that gate the tick applies the queued pre-teleport move, rolls the
    /// pose back and drags the chunk window with it (the ours r5 bounce:
    /// centre `(19,-4)` → `(6,-2)` right after the teleport event).
    #[test]
    fn a_teleport_drops_a_queued_move_until_the_client_acks() {
        let (mut scheduler, mut receiver, slot) = one_player_with_slot("CmdA", 2);
        scheduler.confirm_teleport(1);
        // The client's newest packet predates the command: it still carries
        // the old position near the spawn.
        slot.store(pos_move(9.5, 64.0, 9.5));
        apply(&mut scheduler, 1, 1, "tp 500 64 -500");
        drain(&mut receiver);

        let messages = tick_and_drain(&mut scheduler, &mut receiver);
        let windows: Vec<(i32, i32)> = messages
            .iter()
            .filter_map(|message| match message {
                ServerMessage::StreamChunks { center, .. } => Some(*center),
                _ => None,
            })
            .collect();
        assert_eq!(
            windows,
            [(31, -32)],
            "one window event, to the destination; the stale move must not \
             bounce the centre back to the spawn"
        );
        let player = scheduler.player(1).expect("player");
        assert_eq!(
            (
                player.position().x,
                player.position().y,
                player.position().z
            ),
            (500.5, 64.0, -499.5),
            "the queued pre-teleport move did not roll the pose back"
        );
        assert!(
            !player.teleport_confirmed(),
            "movement stays untrusted until accept_teleportation"
        );

        // The ack re-arms movement: the client's post-teleport packet
        // applies and, staying inside chunk (31, -32), moves no window.
        scheduler.confirm_teleport(1);
        slot.store(pos_move(501.5, 64.0, -498.5));
        let after = tick_and_drain(&mut scheduler, &mut receiver);
        assert!(
            !after
                .iter()
                .any(|message| matches!(message, ServerMessage::StreamChunks { .. })),
            "the post-ack move stays in the destination chunk, got {after:?}"
        );
        let player = scheduler.player(1).expect("player");
        assert_eq!(
            (player.position().x, player.position().z),
            (501.5, -498.5),
            "the acknowledged move applies"
        );
    }

    #[test]
    fn time_set_sends_set_time_and_the_marker_line() {
        let (mut scheduler, mut receiver) = one_player("CmdA", 2);
        apply(&mut scheduler, 42, 1, "time set day");
        let messages = drain(&mut receiver);
        let mut saw_time = false;
        let mut saw_line = false;
        for message in &messages {
            match message {
                ServerMessage::SetTime(packet) => {
                    saw_time = true;
                    assert_eq!(packet.clocks.len(), 1);
                    assert_eq!(packet.clocks[0].total_ticks, DAY_TICKS);
                }
                ServerMessage::SystemChat(line) => {
                    saw_line = true;
                    assert!(
                        format!("{:?}", line.component).contains("commands.time.set.time_marker")
                    );
                }
                _ => {}
            }
        }
        assert!(saw_time && saw_line);
    }

    #[test]
    fn time_add_moves_the_clock_and_query_answers() {
        let (mut scheduler, mut receiver) = one_player("CmdA", 2);
        apply(&mut scheduler, 42, 1, "time add 1000");
        let messages = drain(&mut receiver);
        let mut total = None;
        for message in &messages {
            if let ServerMessage::SetTime(packet) = message {
                assert_eq!(packet.clocks.len(), 1);
                total = Some(packet.clocks[0].total_ticks);
            }
        }
        assert_eq!(total, Some(1000), "the day clock moved by 1000");

        apply(&mut scheduler, 43, 1, "time query gametime");
        let messages = drain(&mut receiver);
        assert!(
            messages.iter().any(|message| matches!(
                message,
                ServerMessage::SystemChat(line)
                    if format!("{:?}", line.component).contains("commands.time.query.gametime")
            )),
            "query gametime answers with its key"
        );

        apply(&mut scheduler, 44, 1, "time query time");
        let messages = drain(&mut receiver);
        assert!(
            messages.iter().any(|message| matches!(
                message,
                ServerMessage::SystemChat(line)
                    if format!("{:?}", line.component).contains("commands.time.query.time")
            )),
            "query time answers with its key"
        );
    }

    #[test]
    fn time_add_and_unknown_query_use_the_vanilla_keys() {
        // SOURCE: vanilla S21-time trace (step 38b.2).
        let (mut scheduler, mut receiver) = one_player("CmdA", 2);
        for (id, command, expected) in [
            (42, "time add 1000", "commands.time.set.absolute"),
            (43, "time set 5000", "commands.time.set.absolute"),
            (44, "time add 1 day", "command.unknown.argument"),
            (45, "time query daytime", "argument.resource.not_found"),
        ] {
            apply(&mut scheduler, id, 1, command);
            let messages = drain(&mut receiver);
            assert!(
                messages.iter().any(|message| matches!(
                    message,
                    ServerMessage::SystemChat(line)
                        if format!("{:?}", line.component).contains(expected)
                )),
                "{command} answers with {expected}"
            );
        }
    }

    #[test]
    fn help_without_a_command_prints_the_short_list() {
        let (mut scheduler, mut receiver) = one_player("CmdA", 2);
        apply(&mut scheduler, 1, 1, "help");
        let messages = drain(&mut receiver);
        let lines = lines(&messages);
        assert_eq!(lines.len(), 5, "help plus the four operator usages");
    }

    #[test]
    fn help_of_a_hidden_command_fails_like_the_non_operator_trace() {
        let (mut scheduler, mut receiver) = one_player("CmdA", 0);
        apply(&mut scheduler, 1, 1, "help gamemode");
        let lines = lines(&drain(&mut receiver));
        assert_eq!(lines.len(), 1);
        assert!(format!("{lines:?}").contains("commands.help.failed"));
    }

    /// The four `time` markers of the S24 trace, in wire order.
    fn time_markers() -> Vec<String> {
        ["day", "midnight", "night", "noon"]
            .iter()
            .map(|name| format!("minecraft:{name}"))
            .collect()
    }

    /// Parses a hex string into bytes (test only).
    fn hex(text: &str) -> Vec<u8> {
        let digits: Vec<u8> = text
            .chars()
            .filter(|c| c.is_ascii_hexdigit())
            .map(|c| c as u8)
            .collect();
        digits
            .chunks(2)
            .map(|pair| {
                let text = std::str::from_utf8(pair).expect("hex pair");
                u8::from_str_radix(text, 16).expect("hex pair")
            })
            .collect()
    }

    #[test]
    fn the_s24_tab_request_answers_with_the_traced_bytes() {
        // SOURCE: 2026-12-01_s24-tab-vanilla-step28-r1, conn-1 seq 125580.
        let answer = suggest_for(&tree(2), &[], 0, "/time set ");
        assert_eq!(answer.id, 0);
        assert_eq!(answer.start, 10);
        assert_eq!(answer.length, 0);
        let texts: Vec<String> = answer
            .matches
            .iter()
            .map(|item| item.text.clone())
            .collect();
        assert_eq!(texts, time_markers());
        let bytes = answer.encode_payload().expect("encodable");
        assert_eq!(
            bytes,
            hex(
                "000a00040d6d696e6563726166743a64617900126d696e6563726166743a6d69646e6967687400\
                 0f6d696e6563726166743a6e69676874000e6d696e6563726166743a6e6f6f6e00"
            )
        );
    }

    #[test]
    fn the_time_argument_node_matches_the_vanilla_tree_bytes() {
        // SOURCE: 2026-11-18_s21-l2-vanilla-step25-r2, `command_tree --dump`,
        // path `time/set/time`: `06 00 04 "time" 2b 00000000` — flags 0x06
        // (argument + executable), no children, parser 43 (`minecraft:time`)
        // with the i32 minimum 0, and NO suggestions provider (flag 0x10
        // absent). The client still asks the server for `/time set `: in
        // brigadier an absent provider is the default ask-server behaviour,
        // which is why the S24 trace carries that request. Step 32a.2 checks
        // ours against this exact node, so no flag is added.
        let bytes = tree(2).encode_payload().expect("encodable");
        let needle = hex("06000474696d652b00000000");
        let hits = bytes
            .windows(needle.len())
            .filter(|window| *window == needle.as_slice())
            .count();
        assert_eq!(
            hits, 2,
            "the vanilla time argument node is reused by /time set and /time add"
        );
    }

    #[test]
    fn a_non_operator_tree_never_suggests_a_hidden_command() {
        // The non-operator tree has no `time` literal, so the walk stops and
        // the answer is empty.
        let answer = suggest_for(&tree(0), &[], 0, "/time set ");
        assert!(answer.matches.is_empty());
    }

    #[test]
    fn the_destination_argument_suggests_online_players() {
        let players = vec!["Steve".to_owned(), "Alex".to_owned()];
        let answer = suggest_for(&tree(2), &players, 7, "/tp Al");
        assert_eq!(answer.id, 7);
        assert_eq!(answer.start, 4);
        assert_eq!(answer.length, 2);
        let texts: Vec<String> = answer
            .matches
            .iter()
            .map(|item| item.text.clone())
            .collect();
        assert_eq!(texts, vec!["Alex".to_owned()]);
    }

    #[test]
    fn the_empty_teleport_answer_carries_selectors_players_and_coordinates() {
        let players = vec!["TabA".to_owned(), "TabB".to_owned()];
        let answer = suggest_for(&tree(2), &players, 9, "/tp ");
        assert_eq!(answer.start, 4);
        assert_eq!(answer.length, 0);
        let mut texts: Vec<String> = answer
            .matches
            .iter()
            .map(|item| item.text.clone())
            .collect();
        texts.sort();
        let mut want: Vec<String> = [
            "@a", "@e", "@n", "@p", "@r", "@s", "TabA", "TabB", "~", "~ ~", "~ ~ ~",
        ]
        .iter()
        .map(|text| (*text).to_owned())
        .collect();
        want.sort();
        assert_eq!(texts, want);
    }

    #[test]
    fn the_teleport_selector_prefix_answers_only_the_selectors() {
        let players = vec!["TabA".to_owned()];
        let answer = suggest_for(&tree(2), &players, 9, "/tp @");
        let texts: Vec<String> = answer
            .matches
            .iter()
            .map(|item| item.text.clone())
            .collect();
        assert_eq!(texts, vec!["@a", "@e", "@n", "@p", "@r", "@s"]);
    }

    #[test]
    fn the_teleport_player_prefix_is_case_insensitive() {
        let players = vec!["TabA".to_owned(), "TabB".to_owned()];
        for text in ["/tp t", "/tp TAB"] {
            let answer = suggest_for(&tree(2), &players, 9, text);
            let mut texts: Vec<String> = answer
                .matches
                .iter()
                .map(|item| item.text.clone())
                .collect();
            texts.sort();
            assert_eq!(texts, vec!["TabA".to_owned(), "TabB".to_owned()], "{text}");
        }
    }

    #[test]
    fn the_teleport_relative_prefix_answers_the_vec3_examples() {
        let answer = suggest_for(&tree(2), &[], 9, "/tp ~");
        let texts: Vec<String> = answer
            .matches
            .iter()
            .map(|item| item.text.clone())
            .collect();
        assert_eq!(texts, vec!["~", "~ ~", "~ ~ ~"]);
    }

    #[test]
    fn a_command_prefix_completes_to_the_literals() {
        let answer = suggest_for(&tree(2), &[], 3, "/ga");
        assert_eq!(answer.start, 1);
        assert_eq!(answer.length, 2);
        let texts: Vec<String> = answer
            .matches
            .iter()
            .map(|item| item.text.clone())
            .collect();
        assert_eq!(texts, vec!["gamemode".to_owned()]);
    }

    #[test]
    fn an_unknown_command_prefix_answers_nothing() {
        let answer = suggest_for(&tree(2), &[], 0, "/zzz");
        assert!(answer.matches.is_empty());
        // Brigadier's empty `Suggestions` carries a zero range.
        assert_eq!(answer.start, 0);
        assert_eq!(answer.length, 0);
    }

    #[test]
    fn a_terminal_teleport_destination_answers_an_empty_suggestion_at_zero() {
        let players = vec!["TabA".to_owned(), "TabB".to_owned()];
        let answer = suggest_for(&tree(2), &players, 9, "/tp TabB ");
        assert!(answer.matches.is_empty());
        // SOURCE: 2026-12-01_s24-tab2-vanilla-step33-r2, `/tp TabB `.
        assert_eq!(answer.start, 0);
        assert_eq!(answer.length, 0);
    }
    /// `/give` writes the item (with the damage component) and sends the slot
    /// (Шаг 58c).
    #[test]
    fn give_adds_an_item_with_a_damage_component() {
        let (mut scheduler, mut receiver) = one_player("CmdA", 2);
        let registries = std::sync::Arc::new(
            data::registries_from_json(
                r#"{"minecraft:item": {"entries": {"minecraft:wooden_pickaxe": {"protocol_id": 1027}}}}"#,
            )
            .expect("valid registries"),
        );
        let items = std::sync::Arc::new(
            data::ItemInfo::parse(
                r#"{"entries": {"minecraft:wooden_pickaxe": {"id": 1027, "max_stack": 1, "max_damage": 59}}}"#,
                "test".to_owned(),
            )
            .expect("valid items"),
        );
        scheduler.set_registries(Some(registries));
        scheduler.set_items(Some(items));

        apply(
            &mut scheduler,
            1,
            1,
            "give @s minecraft:wooden_pickaxe[minecraft:damage=57]",
        );

        let mut saw = false;
        for message in drain(&mut receiver) {
            if let ServerMessage::ContainerSetSlot { slot, item, .. } = message {
                if slot == 36 {
                    assert_eq!(item.item, 1027);
                    assert_eq!(super::super::inventory::stack_damage(&item), Some(57));
                    saw = true;
                }
            }
        }
        assert!(saw, "the item slot is sent");
    }
    /// `/tick freeze|step|query|unfreeze` (Шаг 61d): the world pauses, a step
    /// consumes exactly N ticks and then pauses again, and unfreeze runs.
    #[test]
    fn tick_freeze_step_and_unfreeze() {
        let (mut scheduler, _receiver) = one_player("CmdA", 2);

        apply(&mut scheduler, 1, 1, "tick freeze");
        assert!(scheduler.is_frozen());
        assert!(scheduler.tick_paused(), "a frozen world is idle");

        apply(&mut scheduler, 2, 1, "tick step 3");
        assert!(scheduler.is_frozen());
        assert_eq!(scheduler.step_budget(), 3);
        assert!(!scheduler.tick_paused(), "a queued step runs");
        for _ in 0..3 {
            scheduler.tick(1, std::time::Instant::now());
        }
        assert_eq!(scheduler.step_budget(), 0);
        assert!(scheduler.tick_paused(), "the step budget is spent");

        apply(&mut scheduler, 3, 1, "tick unfreeze");
        assert!(!scheduler.is_frozen());
        assert!(!scheduler.tick_paused());
    }
}
