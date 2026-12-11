//! Tool kinds, mining speeds and wear (Шаг 58).
//!
//! The mining-time formula is confirmed by the s32 trace (step 40b): on stone
//! (hardness 1.5, requires a tool) the six cases are hand 7.5 s, wooden 1.125,
//! stone 0.5625, iron 0.375, diamond 0.28125. That is
//! `time = hardness * 1.5 / speed` for the correct tool and `hardness * 5` for a
//! wrong one, i.e. progress per tick `speed / hardness / 30` (correct) or
//! `1 / hardness / 100` (wrong), the model [`super::dig`] already uses with the
//! empty-hand speed.
//!
//! The tool **kind** and tier come from the item identifier (`diamond_pickaxe`
//! → pickaxe, speed 8). Which tool a block wants is a **heuristic** over the
//! block name here: the full `minecraft:mineable/<tool>` tags are not wired into
//! the game yet, so only the common blocks are classified and the rest is
//! treated as "any tool is wrong" (`unverified`, debt in `docs/PROGRESS.md`).
//!
//! SOURCE: s32 tool-time cases (step 40b), the 58a wear rows (`damage +1` per
//! break; the tool breaks when the new damage reaches the item's max).

use data::ItemInfo;

/// What kind of tool an item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    /// Pickaxe.
    Pickaxe,
    /// Shovel.
    Shovel,
    /// Axe.
    Axe,
    /// Hoe.
    Hoe,
    /// Sword.
    Sword,
    /// Shears.
    Shears,
    /// Not a tool (or unknown).
    Other,
}

/// The tier speed of a tool item, from its identifier (`diamond_pickaxe` →
/// 8.0). `None` for a non-tool item.
pub fn tool_of(item_name: &str) -> Option<(ToolKind, f64)> {
    let short = item_name.strip_prefix("minecraft:")?;
    let tiers = [
        ("netherite_", 9.0),
        ("diamond_", 8.0),
        ("golden_", 12.0),
        ("iron_", 6.0),
        ("stone_", 4.0),
        ("wooden_", 2.0),
    ];
    let (speed, rest) = tiers
        .iter()
        .find_map(|(prefix, speed)| short.strip_prefix(prefix).map(|rest| (*speed, rest)))?;
    let kind = match rest {
        "pickaxe" => ToolKind::Pickaxe,
        "shovel" => ToolKind::Shovel,
        "axe" => ToolKind::Axe,
        "hoe" => ToolKind::Hoe,
        "sword" => ToolKind::Sword,
        _ => return None,
    };
    Some((kind, speed))
}

/// The tool a block wants, by a name heuristic (**unverified**, see the module
/// docs). [`ToolKind::Other`] means "not classified": any tool is treated as the
/// wrong one there.
pub fn block_tool(block_name: &str) -> ToolKind {
    let name = block_name.strip_prefix("minecraft:").unwrap_or(block_name);
    let pickaxe = [
        "ore",
        "stone",
        "deepslate",
        "cobble",
        "granite",
        "diorite",
        "andesite",
        "obsidian",
        "netherite",
        "basalt",
        "blackstone",
        "terracotta",
        "brick",
        "concrete",
        "quartz",
        "amethyst",
        "iron_block",
        "gold_block",
        "diamond_block",
        "emerald_block",
        "lapis_block",
        "redstone_block",
        "coal_block",
        "copper_block",
    ];
    let shovel = [
        "dirt",
        "grass",
        "sand",
        "gravel",
        "clay",
        "snow",
        "podzol",
        "mycelium",
        "path",
        "farmland",
        "mud",
        "soul_soil",
        "rooted_dirt",
        "coarse_dirt",
    ];
    let axe = [
        "log",
        "wood",
        "planks",
        "fence",
        "stem",
        "hyphae",
        "barrel",
        "chest",
        "crafting_table",
        "bookshelf",
        "ladder",
        "bamboo",
    ];
    if pickaxe.iter().any(|needle| name.contains(needle)) {
        ToolKind::Pickaxe
    } else if shovel.iter().any(|needle| name.contains(needle)) {
        ToolKind::Shovel
    } else if axe.iter().any(|needle| name.contains(needle)) {
        ToolKind::Axe
    } else if name.contains("leaves") || name.contains("wool") {
        ToolKind::Shears
    } else {
        ToolKind::Other
    }
}

/// The mining speed a held item gives on `block_name`: the tool's tier speed
/// when its kind matches the block's wanted tool, otherwise `1.0` (the wrong
/// tool behaves like an empty hand).
pub fn mining_speed(held_name: Option<&str>, block_name: &str) -> f64 {
    let Some(held) = held_name else {
        return 1.0;
    };
    match tool_of(held) {
        Some((kind, speed)) if kind == block_tool(block_name) => speed,
        _ => 1.0,
    }
}

/// The stack after one use: `(new_damage, breaks)`; `damage` is the current
/// `minecraft:damage`, `max` the item's max damage (0 = not damageable).
pub fn wear(damage: i32, max: i32) -> Option<(i32, bool)> {
    if max <= 0 {
        return None;
    }
    let next = damage.saturating_add(1);
    Some((next, next >= max))
}

/// The item id of a non-damageable or normal item; used by the tests.
pub fn _unused(_: &ItemInfo) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_kind_and_tier_come_from_the_identifier() {
        assert_eq!(
            tool_of("minecraft:diamond_pickaxe"),
            Some((ToolKind::Pickaxe, 8.0))
        );
        assert_eq!(
            tool_of("minecraft:wooden_shovel"),
            Some((ToolKind::Shovel, 2.0))
        );
        assert_eq!(
            tool_of("minecraft:netherite_axe"),
            Some((ToolKind::Axe, 9.0))
        );
        assert_eq!(tool_of("minecraft:stone"), None);
    }

    #[test]
    fn mining_speed_uses_the_tool_only_when_it_matches_the_block() {
        // Stone wants a pickaxe: the diamond pickaxe gives 8, a shovel 1.
        assert_eq!(
            mining_speed(Some("minecraft:diamond_pickaxe"), "minecraft:stone"),
            8.0
        );
        assert_eq!(
            mining_speed(Some("minecraft:diamond_shovel"), "minecraft:stone"),
            1.0
        );
        // Dirt wants a shovel.
        assert_eq!(
            mining_speed(Some("minecraft:iron_shovel"), "minecraft:dirt"),
            6.0
        );
        // Nothing in hand.
        assert_eq!(mining_speed(None, "minecraft:stone"), 1.0);
    }

    #[test]
    fn wear_adds_one_and_breaks_at_max() {
        assert_eq!(wear(0, 59), Some((1, false)));
        assert_eq!(wear(57, 59), Some((58, false)));
        assert_eq!(wear(58, 59), Some((59, true)));
        assert_eq!(wear(1560, 1561), Some((1561, true)));
        assert_eq!(wear(0, 0), None);
    }
}
