//! Block → drop item names, read from `reports/loot_tables.json` (Шаг 52a).
//!
//! SOURCE: `tools/generate-loot-tables.ps1` exports every
//! `data/minecraft/loot_table/**` of the server jar into that report (Шаг 51a).
//! The file stays outside the repository and the server points at it with the
//! optional `loot_report` setting.
//!
//! Only the **primary survival drop** of a block is taken: the first entry of
//! the first pool that is not gated on a tool a bare hand does not have
//! (`tool/can_silk_touch`, `tool/can_shear`). That is the block a player
//! without silk touch or shears leaves behind — stone → cobblestone, grass
//! block → dirt, leaves → sapling. The rare bonus drops (the flint of gravel,
//! the sapling/stick/apple rolls of leaves, the fortune bonuses of ores) are
//! **not** modelled here: they need the enchantment and the random sequence and
//! are recorded as debt (`docs/STEP40-VANILLA-TRACES.md` 7.13). Which of them
//! a step honours is decided when the drop is spawned.
//!
//! The parser reads the report's JSON shape, not a loot evaluator: `pools`,
//! `entries` and `minecraft:alternatives`/`minecraft:item`, with conditions
//! compared as text. A condition shape it does not know makes the entry
//! ineligible (it never guesses a drop).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::error::DataError;

/// Primary survival drop item of every block, keyed by block identifier
/// (`minecraft:stone` → `minecraft:cobblestone`).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LootTables {
    /// Block identifier → drop item identifier.
    by_block: BTreeMap<String, String>,
}

impl LootTables {
    /// Reads `reports/loot_tables.json` from `path`.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, DataError> {
        let path_ref = path.as_ref();
        let display = path_ref.display().to_string();
        let text = fs::read_to_string(path_ref).map_err(|source| DataError::LootReportRead {
            path: display.clone(),
            source,
        })?;
        Self::parse(&text, display)
    }

    /// Parses the report text, naming `path` in errors.
    pub fn parse(text: &str, path: String) -> Result<Self, DataError> {
        let parsed: Value = serde_json::from_str(text).map_err(|source| DataError::Json {
            path: path.clone(),
            source,
        })?;
        let Some(tables) = parsed.get("lootTables").and_then(Value::as_object) else {
            return Err(DataError::EmptyLootReport { path });
        };
        if tables.is_empty() {
            return Err(DataError::EmptyLootReport { path });
        }
        let mut by_block = BTreeMap::new();
        for (key, table) in tables {
            let Some(name) = key.strip_prefix("minecraft:blocks/") else {
                continue;
            };
            if let Some(drop) = base_drop(table) {
                by_block.insert(format!("minecraft:{name}"), drop.to_owned());
            }
        }
        Ok(Self { by_block })
    }

    /// The primary survival drop of a block, by block identifier.
    pub fn drop_item(&self, block: &str) -> Option<&str> {
        self.by_block.get(block).map(String::as_str)
    }

    /// Number of blocks the report describes.
    pub fn len(&self) -> usize {
        self.by_block.len()
    }

    /// Whether the report describes no block.
    pub fn is_empty(&self) -> bool {
        self.by_block.is_empty()
    }
}

/// The primary entry of the first pool, or `None` when the pool or its first
/// entry is tool-gated or of an unknown shape.
fn base_drop(table: &Value) -> Option<&str> {
    let pool = table.get("pools")?.as_array()?.first()?;
    if pool.get("condition").is_some_and(tool_gated) {
        return None;
    }
    pool.get("entries")?
        .as_array()?
        .iter()
        .find_map(primary_entry)
}

/// The drop of one entry: its own name for an item, the first eligible child
/// for `minecraft:alternatives`, nothing for an unknown or tool-gated entry.
fn primary_entry(entry: &Value) -> Option<&str> {
    match entry.get("type").and_then(Value::as_str)? {
        "minecraft:item" => {
            if entry.get("condition").is_some_and(tool_gated) {
                return None;
            }
            entry.get("name").and_then(Value::as_str)
        }
        "minecraft:alternatives" => entry
            .get("children")?
            .as_array()?
            .iter()
            .find_map(primary_entry),
        _ => None,
    }
}

/// Whether a condition can only be met with silk touch or shears — a tool a
/// bare-hand survival drop does not have.
///
/// `any_of`/`all_of` are read as text: a combination is tool-gated only when
/// every one of its terms is. `all_of(survives_explosion, table_bonus)` — the
/// leaves sapling roll — is therefore **not** tool-gated, which is the wanted
/// answer: it is the survival path, just a rare one.
fn tool_gated(condition: &Value) -> bool {
    match condition {
        Value::String(name) => name.starts_with("minecraft:tool/"),
        Value::Object(map) => match map.get("type").and_then(Value::as_str) {
            Some("minecraft:any_of" | "minecraft:all_of") => map
                .get("terms")
                .and_then(Value::as_array)
                .is_some_and(|terms| !terms.is_empty() && terms.iter().all(tool_gated)),
            _ => false,
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A miniature report: the shapes the real file uses for the traced
    /// blocks (`docs/STEP40-VANILLA-TRACES.md` 7.13).
    fn report() -> &'static str {
        r#"{
          "source": "data/minecraft/loot_table",
          "lootTables": {
            "minecraft:blocks/stone": {
              "type": "minecraft:block",
              "pools": [{"rolls": 1, "entries": [{
                "type": "minecraft:alternatives",
                "children": [
                  {"type": "minecraft:item", "condition": "minecraft:tool/can_silk_touch", "name": "minecraft:stone"},
                  {"type": "minecraft:item", "condition": {"type": "minecraft:survives_explosion"}, "name": "minecraft:cobblestone"}
                ]
              }]}]
            },
            "minecraft:blocks/dirt": {
              "type": "minecraft:block",
              "pools": [{"rolls": 1, "condition": {"type": "minecraft:survives_explosion"},
                "entries": [{"type": "minecraft:item", "name": "minecraft:dirt"}]}]
            },
            "minecraft:blocks/oak_leaves": {
              "type": "minecraft:block",
              "pools": [
                {"rolls": 1, "entries": [{
                  "type": "minecraft:alternatives",
                  "children": [
                    {"type": "minecraft:item",
                     "condition": {"type": "minecraft:any_of", "terms": ["minecraft:tool/can_shear", "minecraft:tool/can_silk_touch"]},
                     "name": "minecraft:oak_leaves"},
                    {"type": "minecraft:item",
                     "condition": {"type": "minecraft:all_of", "terms": [{"type": "minecraft:survives_explosion"}, {"type": "minecraft:table_bonus", "chances": [0.05]}]},
                     "name": "minecraft:oak_sapling"}
                  ]
                }]}]
            },
            "minecraft:entities/cow": {
              "type": "minecraft:entity",
              "pools": [{"rolls": 1, "entries": [{"type": "minecraft:item", "name": "minecraft:beef"}]}]
            }
          }
        }"#
    }

    #[test]
    fn primary_survival_drops_are_read_by_block() {
        let loot = LootTables::parse(report(), "test".to_owned()).expect("valid report");
        assert_eq!(
            loot.drop_item("minecraft:stone"),
            Some("minecraft:cobblestone")
        );
        assert_eq!(loot.drop_item("minecraft:dirt"), Some("minecraft:dirt"));
        assert_eq!(
            loot.drop_item("minecraft:oak_leaves"),
            Some("minecraft:oak_sapling")
        );
        // Non-block tables are not entries of the map.
        assert_eq!(loot.drop_item("minecraft:cow"), None);
        assert_eq!(loot.len(), 3);
    }

    /// The drop name resolves to the protocol id of `registries.json` through
    /// the same lookup the wire uses (`RegistryIds::entry_id`).
    #[test]
    fn the_drop_name_resolves_to_a_registry_protocol_id() {
        let loot = LootTables::parse(report(), "test".to_owned()).expect("valid report");
        let registries = crate::registries_from_json(
            r#"{
              "minecraft:item": {"entries": {
                "minecraft:cobblestone": {"protocol_id": 48},
                "minecraft:dirt": {"protocol_id": 26},
                "minecraft:oak_sapling": {"protocol_id": 41}
              }}
            }"#,
        )
        .expect("valid registries");
        let id_of = |block: &str| {
            let name = loot.drop_item(block).expect("a drop");
            registries.entry_id("minecraft:item", name)
        };
        assert_eq!(id_of("minecraft:stone"), Some(48));
        assert_eq!(id_of("minecraft:dirt"), Some(26));
        assert_eq!(id_of("minecraft:oak_leaves"), Some(41));
    }

    #[test]
    fn an_empty_or_missing_tables_map_is_rejected() {
        for text in [r#"{"lootTables": {}}"#, r#"{"source": "x"}"#] {
            let error = LootTables::parse(text, "test".to_owned())
                .expect_err("an empty report is not a valid loot report");
            assert!(matches!(error, DataError::EmptyLootReport { .. }));
        }
    }
}
