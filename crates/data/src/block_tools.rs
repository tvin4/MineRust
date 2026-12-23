//! Block tags: which tool a block wants (Шаг 63a).
//!
//! `reports/block_tags.json` carries the block tag files of the server jar
//! verbatim (`data/minecraft/tags/block/*.json`). The `minecraft:mineable/*`
//! tags name the blocks each tool can harvest; the entries may reference other
//! block tags with `#`, which are expanded here by name.
//!
//! The map replaces the earlier name heuristic in `net::game::tools`. The
//! report is generated from the owner's jar by
//! `tools/generate-block-tags.ps1` and lives under `$env:MINERUST_DATA\reports`
//! (never committed). The report is data, not code.
//!
//! The `minecraft:needs_*_tool` tags (Шаг 64.0) give the **minimum tier** the
//! block wants: `min_tier` returns `Stone`/`Iron`/`Diamond`, and
//! `net::game::tools::mining` requires both the right kind and a sufficient
//! tier (a wooden pickaxe does not harvest `minecraft:obsidian`). The tier
//! levels are the vanilla material order (wood/gold = 0 .. netherite = 4).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::DataError;

/// The tool kinds the block tags name, in the order a block is looked up.
const TOOL_TAGS: [(ToolTag, &str); 4] = [
    (ToolTag::Pickaxe, "minecraft:mineable/pickaxe"),
    (ToolTag::Axe, "minecraft:mineable/axe"),
    (ToolTag::Shovel, "minecraft:mineable/shovel"),
    (ToolTag::Hoe, "minecraft:mineable/hoe"),
];

/// The minimum tool tier the `minecraft:needs_*_tool` block tags impose, in
/// the order a block is looked up (a block in several takes the maximum).
const TIER_TAGS: [(Tier, &str); 3] = [
    (Tier::Stone, "minecraft:needs_stone_tool"),
    (Tier::Iron, "minecraft:needs_iron_tool"),
    (Tier::Diamond, "minecraft:needs_diamond_tool"),
];

/// The material tier a tool has, and the minimum tier a block needs.
///
/// The numeric order matches vanilla's tier levels (wood/gold = 0, stone = 1,
/// iron = 2, diamond = 3, netherite = 4). SOURCE: the `needs_*_tool` block
/// tags of the owner's jar (Шаг 64.0) name the blocks; the tier levels are the
/// vanilla material order the tags are built around.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    /// Wood, gold (level 0).
    Wood = 0,
    /// Stone (level 1); `minecraft:needs_stone_tool`.
    Stone = 1,
    /// Copper (level 2, Шаг 67c): the copper tools of 26.3 sit between
    /// stone and iron (speed 5, durability 190).
    Copper = 2,
    /// Iron (level 3); `minecraft:needs_iron_tool`.
    Iron = 3,
    /// Diamond (level 4); `minecraft:needs_diamond_tool`.
    Diamond = 4,
    /// Netherite (level 5).
    Netherite = 5,
}

/// One tool kind from the `minecraft:mineable/<kind>` tags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolTag {
    /// `minecraft:mineable/pickaxe`.
    Pickaxe,
    /// `minecraft:mineable/axe`.
    Axe,
    /// `minecraft:mineable/shovel`.
    Shovel,
    /// `minecraft:mineable/hoe`.
    Hoe,
}

impl ToolTag {
    /// The tag name this kind is defined by.
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Pickaxe => "minecraft:mineable/pickaxe",
            Self::Axe => "minecraft:mineable/axe",
            Self::Shovel => "minecraft:mineable/shovel",
            Self::Hoe => "minecraft:mineable/hoe",
        }
    }
}

/// The parsed block → tool tags.
#[derive(Debug, Default)]
pub struct BlockTools {
    /// One entry per block name its `minecraft:mineable/*` tag names.
    by_block: BTreeMap<String, ToolTag>,
    /// The minimum tier the `minecraft:needs_*_tool` tags impose per block.
    tier: BTreeMap<String, Tier>,
    /// Every tag of the report, resolved to its block names (Шаг 77c: the
    /// shape rules ask for `fences`, `wooden_fences`, `fence_gates`, …).
    tags: BTreeMap<String, BTreeSet<String>>,
}

/// One raw tag: its listed entries (names or `#` references).
struct RawTag {
    values: Vec<String>,
    /// Parallel to `values`: whether a missing referenced tag is fatal.
    required: Vec<bool>,
}

impl BlockTools {
    /// Loads the report from a file.
    pub fn load(path: &str) -> Result<Self, DataError> {
        let text = std::fs::read_to_string(path).map_err(|source| DataError::ReportRead {
            path: path.to_owned(),
            source,
        })?;
        Self::parse(&text, path.to_owned())
    }

    /// Parses the `block_tags.json` report.
    pub fn parse(text: &str, source: String) -> Result<Self, DataError> {
        let root: Value = serde_json::from_str(text).map_err(|err| DataError::Json {
            path: source.clone(),
            source: err,
        })?;
        let tags_value =
            root.get("tags")
                .and_then(Value::as_object)
                .ok_or_else(|| DataError::Malformed {
                    report: "block_tags".to_owned(),
                    reason: "missing `tags` object".to_owned(),
                })?;
        let mut raw: BTreeMap<String, RawTag> = BTreeMap::new();
        for (name, file) in tags_value {
            let values = file
                .get("values")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut names = Vec::with_capacity(values.len());
            let mut required = Vec::with_capacity(values.len());
            for value in values {
                match value {
                    Value::String(name) => {
                        names.push(name);
                        required.push(true);
                    }
                    Value::Object(entry) => {
                        let id = entry
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        let is_required = entry
                            .get("required")
                            .and_then(Value::as_bool)
                            .unwrap_or(true);
                        names.push(id);
                        required.push(is_required);
                    }
                    _ => {}
                }
            }
            raw.insert(
                name.clone(),
                RawTag {
                    values: names,
                    required,
                },
            );
        }

        let mut resolved: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut by_block = BTreeMap::new();
        for (tool, tag) in TOOL_TAGS {
            // A data pack may omit a mineable tag (the tests use small
            // fixtures); a missing top-level tag means "no block wants it".
            if !raw.contains_key(tag) {
                continue;
            }
            let blocks =
                resolve_tag(tag, &raw, &mut resolved).map_err(|reason| DataError::Malformed {
                    report: "block_tags".to_owned(),
                    reason,
                })?;
            for block in blocks {
                by_block.entry(block).or_insert(tool);
            }
        }

        // Шаг 77c: the whole tag set (resolved), so a mechanic can ask for any
        // tag; a tag that only exists as a reference resolves to empty, like
        // the tool tags above.
        let mut tags: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let names: Vec<String> = raw.keys().cloned().collect();
        for name in names {
            if let Ok(blocks) = resolve_tag(&name, &raw, &mut resolved) {
                tags.insert(name, blocks);
            }
        }

        let mut tier = BTreeMap::new();
        for (minimum, tag) in TIER_TAGS {
            if !raw.contains_key(tag) {
                continue;
            }
            let blocks =
                resolve_tag(tag, &raw, &mut resolved).map_err(|reason| DataError::Malformed {
                    report: "block_tags".to_owned(),
                    reason,
                })?;
            for block in blocks {
                let entry = tier.entry(block).or_insert(minimum);
                if minimum > *entry {
                    *entry = minimum;
                }
            }
        }
        Ok(Self {
            by_block,
            tier,
            tags,
        })
    }

    /// The tool `block_name` wants, if the tags name one.
    pub fn tool(&self, block_name: &str) -> Option<ToolTag> {
        self.by_block.get(block_name).copied()
    }

    /// The minimum tier `block_name` needs, if the tags name one.
    pub fn min_tier(&self, block_name: &str) -> Option<Tier> {
        self.tier.get(block_name).copied()
    }

    /// Whether the report describes no block.
    pub fn is_empty(&self) -> bool {
        self.by_block.is_empty()
    }

    /// Number of blocks whose wanted tool is known.
    pub fn len(&self) -> usize {
        self.by_block.len()
    }

    /// Whether `block_name` is in `tag` (Шаг 77c: fence/wall shape rules).
    pub fn tag_contains(&self, tag: &str, block_name: &str) -> bool {
        self.tags
            .get(tag)
            .is_some_and(|blocks| blocks.contains(block_name))
    }

    /// The blocks of one tag, if the report carries it.
    pub fn tag(&self, tag: &str) -> Option<&BTreeSet<String>> {
        self.tags.get(tag)
    }
}

/// Expands one tag (and, recursively, the tags it references) into block names.
fn resolve_tag(
    tag: &str,
    raw: &BTreeMap<String, RawTag>,
    cache: &mut BTreeMap<String, BTreeSet<String>>,
) -> Result<BTreeSet<String>, String> {
    if let Some(hit) = cache.get(tag) {
        return Ok(hit.clone());
    }
    let Some(entry) = raw.get(tag) else {
        return Err(format!("tag `{tag}` is referenced but not in the report"));
    };
    let mut out = BTreeSet::new();
    for (value, required) in entry.values.iter().zip(entry.required.iter()) {
        if let Some(referenced) = value.strip_prefix('#') {
            match resolve_tag(referenced, raw, cache) {
                Ok(blocks) => out.extend(blocks),
                Err(err) => {
                    if *required {
                        return Err(err);
                    }
                }
            }
        } else {
            out.insert(value.clone());
        }
    }
    cache.insert(tag.to_owned(), out.clone());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = r##"{
      "source": "test",
      "tags": {
        "minecraft:logs": { "values": ["minecraft:oak_log", "minecraft:birch_log"] },
        "minecraft:mineable/axe": { "values": ["#minecraft:logs", "minecraft:crafting_table"] },
        "minecraft:mineable/pickaxe": { "values": ["minecraft:stone", "minecraft:obsidian"] },
        "minecraft:needs_diamond_tool": { "values": ["minecraft:obsidian"] },
        "minecraft:mineable/shovel": { "values": ["minecraft:dirt", {"id": "#minecraft:missing", "required": false}] }
      }
    }"##;

    fn fixture() -> BlockTools {
        BlockTools::parse(FIXTURE, "test".to_owned()).expect("valid report")
    }

    /// The mineable tags give the tool kind; referenced tags expand.
    #[test]
    fn the_tool_comes_from_the_mineable_tags() {
        let tools = fixture();
        assert_eq!(tools.tool("minecraft:stone"), Some(ToolTag::Pickaxe));
        // Glass has no mineable tag in the vanilla data pack: no tool wanted
        // (a pickaxe on glass does not harvest, only the hardness divisor 30
        // applies because glass needs no tool).
        assert_eq!(tools.tool("minecraft:glass"), None);
        // The reference `#minecraft:logs` expands to both logs.
        assert_eq!(tools.tool("minecraft:oak_log"), Some(ToolTag::Axe));
        assert_eq!(tools.tool("minecraft:birch_log"), Some(ToolTag::Axe));
        assert_eq!(tools.tool("minecraft:crafting_table"), Some(ToolTag::Axe));
        assert_eq!(tools.tool("minecraft:dirt"), Some(ToolTag::Shovel));
        // A block in no mineable tag: null, not a guessed tool.
        assert_eq!(tools.tool("minecraft:diamond"), None);
    }

    /// The minimum tier comes from the `needs_*_tool` tags (Шаг 64.0).
    #[test]
    fn the_minimum_tier_comes_from_the_needs_tags() {
        let tools = fixture();
        assert_eq!(tools.tool("minecraft:obsidian"), Some(ToolTag::Pickaxe));
        assert_eq!(tools.min_tier("minecraft:obsidian"), Some(Tier::Diamond));
        assert_eq!(tools.min_tier("minecraft:stone"), None);
    }

    /// An optional reference to a missing tag is skipped, not fatal.
    #[test]
    fn an_optional_missing_reference_is_skipped() {
        let tools = fixture();
        assert_eq!(tools.tool("minecraft:dirt"), Some(ToolTag::Shovel));
    }

    /// A required reference to a missing tag fails the load.
    #[test]
    fn a_required_missing_reference_fails() {
        let text =
            r##"{"tags": {"minecraft:mineable/pickaxe": {"values": ["#minecraft:missing"]}}}"##;
        assert!(BlockTools::parse(text, "test".to_owned()).is_err());
    }
}
