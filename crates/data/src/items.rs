//! Item stack limits and durability, read from `reports/items.json`.
//!
//! The click rules (Шаг 41) need two per-item numbers the other reports do not
//! carry: the maximum stack size (64/16/1) and the maximum damage. The test
//! client's `items_report` command writes them from the public item API
//! (`Item.getDefaultMaxStackSize`, `ItemStack.getMaxDamage`); the file stays
//! outside the repository and the server points at it with the optional
//! `items_report` setting.
//!
//! Without the report the server uses vanilla's default of 64 and no damage,
//! which keeps the click rules working (a report is only needed for the 16/1
//! items and durability).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::error::DataError;

/// One item's stack size and durability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemStats {
    /// Namespaced item id.
    pub name: String,
    /// Maximum stack size (64/16/1).
    pub max_stack: i32,
    /// Maximum damage (durability); 0 when the item cannot be damaged.
    pub max_damage: i32,
}

/// Item stats keyed by the protocol id of `reports/registries.json`.
#[derive(Debug, Default, Clone)]
pub struct ItemInfo {
    by_id: BTreeMap<i32, ItemStats>,
}

impl ItemInfo {
    /// Reads `reports/items.json` from `path`.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, DataError> {
        let path_ref = path.as_ref();
        let display = path_ref.display().to_string();
        let text = fs::read_to_string(path_ref).map_err(|source| DataError::ItemsReportRead {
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
        let Some(entries) = parsed.get("entries").and_then(Value::as_object) else {
            return Err(DataError::EmptyItemsReport { path });
        };
        if entries.is_empty() {
            return Err(DataError::EmptyItemsReport { path });
        }
        let mut by_id = BTreeMap::new();
        for (name, value) in entries {
            let Some(id) = value.get("id").and_then(Value::as_i64) else {
                continue;
            };
            let Some(id) = i32::try_from(id).ok() else {
                continue;
            };
            let max_stack = value
                .get("max_stack")
                .and_then(Value::as_i64)
                .and_then(|count| i32::try_from(count).ok())
                .unwrap_or(64)
                .clamp(1, 64);
            let max_damage = value
                .get("max_damage")
                .and_then(Value::as_i64)
                .and_then(|damage| i32::try_from(damage).ok())
                .unwrap_or(0)
                .max(0);
            by_id.insert(
                id,
                ItemStats {
                    name: name.clone(),
                    max_stack,
                    max_damage,
                },
            );
        }
        Ok(Self { by_id })
    }

    /// Maximum stack size of the item; vanilla's 64 when the report does not
    /// describe it.
    pub fn max_stack(&self, item: i32) -> i32 {
        self.by_id
            .get(&item)
            .map(|stats| stats.max_stack)
            .unwrap_or(64)
    }

    /// Maximum damage of the item; 0 when it cannot be damaged or is unknown.
    pub fn max_damage(&self, item: i32) -> i32 {
        self.by_id
            .get(&item)
            .map(|stats| stats.max_damage)
            .unwrap_or(0)
    }

    /// The stats of one item, if the report describes it.
    pub fn stats(&self, item: i32) -> Option<&ItemStats> {
        self.by_id.get(&item)
    }

    /// Number of items in the report.
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    /// Whether the report is empty.
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report() -> &'static str {
        r#"{
          "source": "BuiltInRegistries.ITEM",
          "count": 3,
          "entries": {
            "minecraft:stone": {"id": 1, "max_stack": 64, "max_damage": 0},
            "minecraft:ender_pearl": {"id": 20, "max_stack": 16, "max_damage": 0},
            "minecraft:wooden_pickaxe": {"id": 30, "max_stack": 1, "max_damage": 59}
          }
        }"#
    }

    #[test]
    fn stats_are_read_per_protocol_id() {
        let items = ItemInfo::parse(report(), "test".to_owned()).expect("valid report");
        assert_eq!(items.max_stack(1), 64);
        assert_eq!(items.max_stack(20), 16);
        assert_eq!(items.max_stack(30), 1);
        assert_eq!(items.max_damage(30), 59);
        assert_eq!(items.max_damage(1), 0);
        assert_eq!(items.len(), 3);
    }

    #[test]
    fn an_unknown_item_uses_the_vanilla_defaults() {
        let items = ItemInfo::parse(report(), "test".to_owned()).expect("valid report");
        assert_eq!(items.max_stack(9999), 64);
        assert_eq!(items.max_damage(9999), 0);
        assert!(items.stats(9999).is_none());
    }

    #[test]
    fn an_empty_or_missing_entries_map_is_rejected() {
        for text in [r#"{"entries": {}}"#, r#"{"count": 1}"#] {
            let error = ItemInfo::parse(text, "test".to_owned())
                .expect_err("an empty report is not a valid items report");
            assert!(matches!(error, DataError::EmptyItemsReport { .. }));
        }
    }
}
