//! Tool kinds, mining speeds and wear (Шаг 58).
//!
//! The mining-time formula is confirmed by the s32 trace (step 40b): on stone
//! (hardness 1.5, requires a tool) the six cases are hand 7465 ms, wooden 1098,
//! stone 548, iron 344, diamond 252. That is `time = hardness * 30 / speed` when
//! the item can harvest the block and `hardness * 100 / speed` when it cannot,
//! i.e. progress per tick `speed / hardness / 30` (can harvest) or
//! `speed / hardness / 100` (cannot), with the empty hand's speed of 1. `can
//! harvest` is true when the block does not require a tool **or** the held tool
//! is the kind the block wants.
//!
//! The tool **kind** and tier come from the item identifier (`diamond_pickaxe`
//! → pickaxe, speed 8). Which tool a block wants is a **heuristic** over the
//! block name here: the full `minecraft:mineable/<tool>` tags are not wired into
//! the game yet, so only the common blocks are classified and the rest is
//! treated as "any tool is wrong" (`unverified`, debt in `docs/PROGRESS.md`).
//!
//! SOURCE: s32 tool-time cases (step 40b), the 58a wear rows (`damage +1` per
//! break; the tool breaks when the new damage reaches the item's max).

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

/// The mining contribution of a held item on a block: the tier speed and
/// whether the item is the kind the block wants (`correct`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mining {
    /// Progress-per-tick numerator (the tier speed, `1.0` for anything else).
    pub speed: f64,
    /// Whether the held item is the tool kind the block wants.
    pub correct: bool,
}

/// The mining speed and harvest flag a held item gives on `block_name`: the
/// tool's tier speed when its kind matches the block's wanted tool, otherwise
/// `1.0` (a wrong tool behaves like an empty hand).
pub fn mining(held_name: Option<&str>, block_name: &str) -> Mining {
    let wanted = block_tool(block_name);
    match held_name.and_then(tool_of) {
        Some((kind, speed)) if kind == wanted => Mining {
            speed,
            correct: true,
        },
        _ => Mining {
            speed: 1.0,
            correct: false,
        },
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
    fn mining_uses_the_tool_only_when_it_matches_the_block() {
        // Stone wants a pickaxe: the diamond pickaxe gives 8 (and harvests), a
        // shovel gives 1 (and does not).
        assert_eq!(
            mining(Some("minecraft:diamond_pickaxe"), "minecraft:stone"),
            Mining {
                speed: 8.0,
                correct: true
            }
        );
        assert_eq!(
            mining(Some("minecraft:diamond_shovel"), "minecraft:stone"),
            Mining {
                speed: 1.0,
                correct: false
            }
        );
        // Dirt wants a shovel.
        assert_eq!(
            mining(Some("minecraft:iron_shovel"), "minecraft:dirt"),
            Mining {
                speed: 6.0,
                correct: true
            }
        );
        // Nothing in hand.
        assert_eq!(
            mining(None, "minecraft:stone"),
            Mining {
                speed: 1.0,
                correct: false
            }
        );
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
