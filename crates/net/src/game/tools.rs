//! Tool kinds, mining speeds and wear (Шаг 58; tag-based tool from Шаг 63a).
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
//! → pickaxe, speed 8). Which tool a block wants comes from the
//! `minecraft:mineable/<tool>` **block tags** (`data::BlockTools`, Шаг 63a) —
//! previously a name heuristic. A block the tags do not name has no wanted tool
//! (`required = None`), exactly like vanilla; `mining` then never counts the
//! held item as the right one and the caller's `requires_tool` decides the
//! divisor.
//!
//! SOURCE: s32 tool-time cases (step 40b), the 58a wear rows (`damage +1` per
//! break; the tool breaks when the new damage reaches the item's max), and the
//! block tags of the owner's jar (63a).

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
        ("copper_", 5.0),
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

/// The [`ToolKind`] a block tag names.
fn kind_of(tag: data::ToolTag) -> ToolKind {
    match tag {
        data::ToolTag::Pickaxe => ToolKind::Pickaxe,
        data::ToolTag::Axe => ToolKind::Axe,
        data::ToolTag::Shovel => ToolKind::Shovel,
        data::ToolTag::Hoe => ToolKind::Hoe,
    }
}

/// The material tier of a tool item, from its identifier; `None` for a
/// non-tool. Wooden and golden share level 0 (vanilla material order).
pub fn tier_of(item_name: &str) -> Option<data::Tier> {
    let short = item_name.strip_prefix("minecraft:")?;
    let tiers = [
        ("netherite_", data::Tier::Netherite),
        ("diamond_", data::Tier::Diamond),
        ("iron_", data::Tier::Iron),
        ("copper_", data::Tier::Copper),
        ("golden_", data::Tier::Wood),
        ("stone_", data::Tier::Stone),
        ("wooden_", data::Tier::Wood),
    ];
    tiers
        .iter()
        .find_map(|(prefix, tier)| short.strip_prefix(prefix).map(|_| *tier))
}

/// The mining contribution of a held item on a block: the tier speed and
/// whether the item is the kind the block wants (`correct`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mining {
    /// Progress-per-tick numerator (the tier speed, `1.0` for anything else).
    pub speed: f64,
    /// Whether the held item is the tool kind and tier the block wants.
    pub correct: bool,
}

/// The mining speed and harvest flag a held item gives on a block whose wanted
/// tool is `required` and whose minimum tier is `min_tier` (from the block
/// tags): the tool's tier speed when its kind matches **and** its tier is
/// sufficient, otherwise `1.0` / not correct — vanilla's `getDestroySpeed`
/// returns 1 for a too-low tier too.
pub fn mining(
    held_name: Option<&str>,
    required: Option<data::ToolTag>,
    min_tier: Option<data::Tier>,
) -> Mining {
    let wanted = required.map(kind_of);
    let tool = held_name.and_then(tool_of);
    let tier = held_name.and_then(tier_of);
    let kind_ok = matches!(tool, Some((kind, _)) if Some(kind) == wanted);
    let tier_ok = min_tier.is_none_or(|required_tier| tier.is_some_and(|t| t >= required_tier));
    // Шаг 67c: the mining speed of a tool comes from the block being in the
    // tool's `mineable/*` tag, not from the tier gate. A wooden pickaxe on
    // obsidian is still twice as fast as a bare hand (speed 2, divisor 100)
    // and only its drops are denied; the tier gate shows in `correct` alone.
    if kind_ok {
        if let Some((_, speed)) = tool {
            return Mining {
                speed,
                correct: tier_ok,
            };
        }
    }
    Mining {
        speed: 1.0,
        correct: false,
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
    use data::ToolTag;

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
    fn mining_uses_the_tool_only_when_it_matches_the_required_tag() {
        // Stone wants a pickaxe (block tag): the diamond pickaxe gives 8 and
        // harvests, a shovel gives 1 and does not.
        assert_eq!(
            mining(
                Some("minecraft:diamond_pickaxe"),
                Some(ToolTag::Pickaxe),
                None
            ),
            Mining {
                speed: 8.0,
                correct: true
            }
        );
        assert_eq!(
            mining(
                Some("minecraft:diamond_shovel"),
                Some(ToolTag::Pickaxe),
                None
            ),
            Mining {
                speed: 1.0,
                correct: false
            }
        );
        // Dirt wants a shovel.
        assert_eq!(
            mining(Some("minecraft:iron_shovel"), Some(ToolTag::Shovel), None),
            Mining {
                speed: 6.0,
                correct: true
            }
        );
        // A block with no mineable tag wants no tool.
        assert_eq!(
            mining(Some("minecraft:diamond_pickaxe"), None, None),
            Mining {
                speed: 1.0,
                correct: false
            }
        );
        // Nothing in hand.
        assert_eq!(
            mining(None, Some(ToolTag::Pickaxe), None),
            Mining {
                speed: 1.0,
                correct: false
            }
        );
    }

    /// The tier gate (Шаг 64.0): a wooden pickaxe cannot harvest obsidian
    /// (needs diamond), a diamond pickaxe can; both are "pickaxe".
    #[test]
    fn mining_respects_the_minimum_tier() {
        assert_eq!(
            mining(
                Some("minecraft:wooden_pickaxe"),
                Some(ToolTag::Pickaxe),
                Some(data::Tier::Diamond)
            ),
            Mining {
                speed: 2.0,
                correct: false
            },
            "wood (level 0) is below the diamond requirement but still mines at 2"
        );
        assert_eq!(
            mining(
                Some("minecraft:diamond_pickaxe"),
                Some(ToolTag::Pickaxe),
                Some(data::Tier::Diamond)
            ),
            Mining {
                speed: 8.0,
                correct: true
            }
        );
        assert_eq!(
            mining(
                Some("minecraft:iron_pickaxe"),
                Some(ToolTag::Pickaxe),
                Some(data::Tier::Iron)
            ),
            Mining {
                speed: 6.0,
                correct: true
            },
            "iron meets the iron requirement"
        );
        assert_eq!(
            mining(
                Some("minecraft:wooden_pickaxe"),
                Some(ToolTag::Pickaxe),
                Some(data::Tier::Iron)
            ),
            Mining {
                speed: 2.0,
                correct: false
            }
        );
        // Шаг 67c: copper tools exist in 26.3 and sit between stone and iron.
        assert_eq!(
            mining(
                Some("minecraft:copper_pickaxe"),
                Some(ToolTag::Pickaxe),
                Some(data::Tier::Stone)
            ),
            Mining {
                speed: 5.0,
                correct: true
            }
        );
        assert_eq!(
            mining(
                Some("minecraft:copper_pickaxe"),
                Some(ToolTag::Pickaxe),
                Some(data::Tier::Iron)
            ),
            Mining {
                speed: 5.0,
                correct: false
            }
        );
        // tier_of: golden shares wood level 0; copper is its own level.
        assert_eq!(tier_of("minecraft:golden_pickaxe"), Some(data::Tier::Wood));
        assert_eq!(tier_of("minecraft:copper_axe"), Some(data::Tier::Copper));
        assert_eq!(tier_of("minecraft:stone"), None);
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
