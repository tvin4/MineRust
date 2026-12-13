//! Crafting recipes for the player's 2×2 grid, read from `reports/recipes.json`.
//!
//! The recipe and item-tag JSON are *data* from the owner's server jar
//! (`data/minecraft/recipe/*.json`, `data/minecraft/tags/item/*.json`),
//! extracted to one report by `tools/generate-recipes.ps1`; nothing is copied
//! into the repository and the server points at the report with the optional
//! `recipes_report` setting.
//!
//! Only recipes that fit the player's 2×2 grid are kept: shaped patterns up to
//! 2×2 and shapeless recipes with at most 4 ingredients (Шаг 41: the 3×3
//! crafting table is out of scope). Ingredients are resolved to item protocol
//! ids through `reports/registries.json`, including nested item tags.
//!
//! `[гипотеза]` for one edge: a shapeless recipe whose ingredient is a stack
//! with count > 1 in a single grid slot is matched by slot, not by the stacked
//! count. The traced 2×2 recipes (one log → planks, planks → sticks) do not
//! exercise that case; it is marked here rather than inferred from memory.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::error::DataError;
use crate::registry_ids::RegistryIds;

/// Item registry key used to resolve names to protocol ids.
const ITEM_REGISTRY: &str = "minecraft:item";

/// One recipe ingredient: the item ids it accepts (a single item or a tag).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ingredient {
    /// Acceptable item protocol ids, ascending and without duplicates.
    pub ids: Vec<i32>,
}

impl Ingredient {
    /// Whether the ingredient accepts the item id.
    pub fn accepts(&self, item: i32) -> bool {
        self.ids.binary_search(&item).is_ok()
    }
}

/// A shaped recipe that fits 2×2: the pattern and its key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shaped {
    /// Pattern width (`1..=2`).
    pub width: usize,
    /// Pattern height (`1..=2`).
    pub height: usize,
    /// `width * height` cells in row-major order; `None` is a space.
    pub cells: Vec<Option<Ingredient>>,
}

/// A shapeless recipe that fits 2×2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shapeless {
    /// One ingredient per non-empty grid slot (at most 4).
    pub ingredients: Vec<Ingredient>,
}

/// The shape of a 2×2 recipe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// A patterned recipe.
    Shaped(Shaped),
    /// An order-free recipe.
    Shapeless(Shapeless),
}

/// One crafting recipe that fits the player's 2×2 grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CraftingRecipe {
    /// Recipe identifier, e.g. `minecraft:oak_planks`.
    pub id: String,
    /// Recipe shape.
    pub kind: Kind,
    /// Result item protocol id.
    pub result_item: i32,
    /// Result count.
    pub result_count: i32,
}

/// All 2×2 crafting recipes from the report.
#[derive(Debug, Default, Clone)]
pub struct Recipes {
    recipes: Vec<CraftingRecipe>,
}

impl Recipes {
    /// Reads `reports/recipes.json` from `path`, resolving names through `ids`.
    pub fn load(path: impl AsRef<Path>, ids: &RegistryIds) -> Result<Self, DataError> {
        let path_ref = path.as_ref();
        let display = path_ref.display().to_string();
        let text = fs::read_to_string(path_ref).map_err(|source| DataError::RecipesReportRead {
            path: display.clone(),
            source,
        })?;
        Self::parse(&text, display, ids)
    }

    /// Parses the report text, resolving ingredient names through `ids`.
    pub fn parse(text: &str, path: String, ids: &RegistryIds) -> Result<Self, DataError> {
        let parsed: Value = serde_json::from_str(text).map_err(|source| DataError::Json {
            path: path.clone(),
            source,
        })?;
        let Some(recipe_map) = parsed.get("recipes").and_then(Value::as_object) else {
            return Err(DataError::EmptyRecipesReport { path });
        };
        if recipe_map.is_empty() {
            return Err(DataError::EmptyRecipesReport { path });
        }
        let tags = resolve_tags(parsed.get("tags").and_then(Value::as_object), ids, &path)?;
        let mut recipes = Vec::new();
        for (name, recipe) in recipe_map {
            let Some(entry) = parse_recipe(name, recipe, ids, &tags) else {
                continue;
            };
            recipes.push(entry);
        }
        Ok(Self { recipes })
    }

    /// The first recipe that matches the four grid slots (`1,2` top row and
    /// `3,4` bottom row of the player menu).
    pub fn matching(&self, grid: &[Option<i32>; 4]) -> Option<&CraftingRecipe> {
        self.recipes.iter().find(|recipe| recipe.matches(grid))
    }

    /// Number of 2×2 recipes.
    pub fn len(&self) -> usize {
        self.recipes.len()
    }

    /// Whether the report has no 2×2 recipe.
    pub fn is_empty(&self) -> bool {
        self.recipes.is_empty()
    }
}

impl CraftingRecipe {
    /// Whether the recipe matches the four grid slots.
    pub fn matches(&self, grid: &[Option<i32>; 4]) -> bool {
        match &self.kind {
            Kind::Shaped(shaped) => shaped.matches(grid),
            Kind::Shapeless(shapeless) => shapeless.matches(grid),
        }
    }
}

impl Shaped {
    fn matches(&self, grid: &[Option<i32>; 4]) -> bool {
        if self.width == 0 || self.height == 0 {
            return false;
        }
        if self.width > 2 || self.height > 2 {
            return false;
        }
        // Шаг 70c: vanilla tries the mirrored pattern too (unless the pattern
        // is symmetrical), so a shaped recipe crafts in both orientations.
        for (offset_x, offset_y) in
            (0..=(2 - self.width)).flat_map(|x| (0..=(2 - self.height)).map(move |y| (x, y)))
        {
            if self.matches_at(grid, offset_x, offset_y, false)
                || self.matches_at(grid, offset_x, offset_y, true)
            {
                return true;
            }
        }
        false
    }

    fn matches_at(
        &self,
        grid: &[Option<i32>; 4],
        offset_x: usize,
        offset_y: usize,
        mirrored: bool,
    ) -> bool {
        for y in 0..2 {
            for x in 0..2 {
                let item = grid[y * 2 + x];
                let pattern: Option<&Ingredient> = if x >= offset_x
                    && x < offset_x + self.width
                    && y >= offset_y
                    && y < offset_y + self.height
                {
                    let cell = if mirrored {
                        self.width - 1 - (x - offset_x)
                    } else {
                        x - offset_x
                    };
                    self.cells
                        .get((y - offset_y) * self.width + cell)
                        .and_then(|cell| cell.as_ref())
                } else {
                    None
                };
                match (pattern, item) {
                    (Some(ingredient), Some(item)) if ingredient.accepts(item) => {}
                    (None, None) => {}
                    _ => return false,
                }
            }
        }
        true
    }
}

impl Shapeless {
    fn matches(&self, grid: &[Option<i32>; 4]) -> bool {
        let items: Vec<i32> = grid.iter().flatten().copied().collect();
        if items.len() != self.ingredients.len() {
            return false;
        }
        // Backtracking assignment of items to ingredients; recipes have at
        // most four ingredients, so this is cheap.
        let mut used = vec![false; items.len()];
        assign(&self.ingredients, &items, &mut used, 0)
    }
}

fn assign(ingredients: &[Ingredient], items: &[i32], used: &mut [bool], index: usize) -> bool {
    if index == ingredients.len() {
        return true;
    }
    for (item_index, item) in items.iter().enumerate() {
        if used[item_index] || !ingredients[index].accepts(*item) {
            continue;
        }
        used[item_index] = true;
        if assign(ingredients, items, used, index + 1) {
            return true;
        }
        used[item_index] = false;
    }
    false
}

/// Resolves the item tags into item id lists, following `#tag` references.
fn resolve_tags(
    tags: Option<&serde_json::Map<String, Value>>,
    ids: &RegistryIds,
    path: &str,
) -> Result<BTreeMap<String, Vec<i32>>, DataError> {
    let mut resolved: BTreeMap<String, Vec<i32>> = BTreeMap::new();
    let empty = serde_json::Map::new();
    let tags = tags.unwrap_or(&empty);
    // Recursion depth is tiny in the vanilla data; a few passes settle nested
    // tags (a tag may refer to another tag defined later in the file).
    for _ in 0..8 {
        let mut changed = false;
        for (name, value) in tags {
            if resolved.contains_key(name) {
                continue;
            }
            let Some(values) = value.get("values").and_then(Value::as_array) else {
                continue;
            };
            let mut list = Vec::new();
            let mut complete = true;
            for entry in values {
                let Some(text) = entry.as_str() else {
                    continue;
                };
                if let Some(tag) = text.strip_prefix('#') {
                    match resolved.get(tag) {
                        Some(members) => list.extend_from_slice(members),
                        None => complete = false,
                    }
                } else if let Some(id) = ids.entry_id(ITEM_REGISTRY, text) {
                    list.push(id);
                }
            }
            if complete {
                list.sort_unstable();
                list.dedup();
                resolved.insert(name.clone(), list);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    if resolved.is_empty() && !tags.is_empty() {
        return Err(DataError::EmptyRecipesReport {
            path: path.to_owned(),
        });
    }
    Ok(resolved)
}

/// Parses one recipe entry; `None` for a recipe that is not a 2×2 crafting
/// recipe (other recipe types and 3×3 patterns are skipped).
fn parse_recipe(
    name: &str,
    recipe: &Value,
    ids: &RegistryIds,
    tags: &BTreeMap<String, Vec<i32>>,
) -> Option<CraftingRecipe> {
    let kind_name = recipe.get("type").and_then(Value::as_str)?;
    let result = recipe.get("result")?;
    let result_name = result.get("id").and_then(Value::as_str)?;
    let result_item = ids.entry_id(ITEM_REGISTRY, result_name)?;
    let result_count = result
        .get("count")
        .and_then(Value::as_i64)
        .and_then(|count| i32::try_from(count).ok())
        .unwrap_or(1);
    let kind = match kind_name {
        "minecraft:crafting_shaped" => Kind::Shaped(parse_shaped(recipe, ids, tags)?),
        "minecraft:crafting_shapeless" => Kind::Shapeless(parse_shapeless(recipe, ids, tags)?),
        _ => return None,
    };
    Some(CraftingRecipe {
        id: name.to_owned(),
        kind,
        result_item,
        result_count,
    })
}

fn parse_shaped(
    recipe: &Value,
    ids: &RegistryIds,
    tags: &BTreeMap<String, Vec<i32>>,
) -> Option<Shaped> {
    let pattern = recipe.get("pattern").and_then(Value::as_array)?;
    let key = recipe.get("key").and_then(Value::as_object)?;
    let height = pattern.len();
    if height == 0 || height > 2 {
        return None;
    }
    let width = pattern
        .iter()
        .filter_map(Value::as_str)
        .map(str::len)
        .max()?;
    if width == 0 || width > 2 {
        return None;
    }
    let mut cells = Vec::with_capacity(width * height);
    for row in pattern {
        let row = row.as_str()?;
        if row.len() != width {
            return None;
        }
        for symbol in row.chars() {
            if symbol == ' ' {
                cells.push(None);
                continue;
            }
            let ingredient = key.get(&symbol.to_string())?;
            cells.push(Some(parse_ingredient(ingredient, ids, tags)?));
        }
    }
    Some(Shaped {
        width,
        height,
        cells,
    })
}

fn parse_shapeless(
    recipe: &Value,
    ids: &RegistryIds,
    tags: &BTreeMap<String, Vec<i32>>,
) -> Option<Shapeless> {
    let list = recipe.get("ingredients").and_then(Value::as_array)?;
    if list.is_empty() || list.len() > 4 {
        return None;
    }
    let mut ingredients = Vec::with_capacity(list.len());
    for entry in list {
        ingredients.push(parse_ingredient(entry, ids, tags)?);
    }
    Some(Shapeless { ingredients })
}

fn parse_ingredient(
    value: &Value,
    ids: &RegistryIds,
    tags: &BTreeMap<String, Vec<i32>>,
) -> Option<Ingredient> {
    let mut list = Vec::new();
    match value {
        Value::String(text) => add_ingredient_text(text, ids, tags, &mut list),
        Value::Array(entries) => {
            for entry in entries {
                add_ingredient_text(entry.as_str()?, ids, tags, &mut list);
            }
        }
        _ => return None,
    }
    if list.is_empty() {
        return None;
    }
    list.sort_unstable();
    list.dedup();
    Some(Ingredient { ids: list })
}

fn add_ingredient_text(
    text: &str,
    ids: &RegistryIds,
    tags: &BTreeMap<String, Vec<i32>>,
    list: &mut Vec<i32>,
) {
    if let Some(tag) = text.strip_prefix('#') {
        if let Some(members) = tags.get(tag) {
            list.extend_from_slice(members);
        }
        return;
    }
    if let Some(id) = ids.entry_id(ITEM_REGISTRY, text) {
        list.push(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> RegistryIds {
        crate::registries_from_json(
            r#"{"minecraft:item": {"entries": {
                "minecraft:oak_log": {"protocol_id": 163},
                "minecraft:oak_planks": {"protocol_id": 63},
                "minecraft:birch_planks": {"protocol_id": 64},
                "minecraft:stick": {"protocol_id": 1060},
                "minecraft:crafting_table": {"protocol_id": 300}
            }}}"#,
        )
        .expect("valid registries")
    }

    fn report() -> &'static str {
        r####"{
          "source": "test",
          "tags": {
            "minecraft:oak_logs": {"values": ["minecraft:oak_log"]},
            "minecraft:planks": {"values": ["minecraft:oak_planks", "minecraft:birch_planks"]}
          },
          "recipes": {
            "minecraft:oak_planks": {
              "type": "minecraft:crafting_shapeless",
              "ingredients": ["#minecraft:oak_logs"],
              "result": {"count": 4, "id": "minecraft:oak_planks"}
            },
            "minecraft:stick": {
              "type": "minecraft:crafting_shaped",
              "key": {"#": "#minecraft:planks"},
              "pattern": ["#", "#"],
              "result": {"count": 4, "id": "minecraft:stick"}
            },
            "minecraft:crafting_table": {
              "type": "minecraft:crafting_shaped",
              "key": {"#": "#minecraft:planks"},
              "pattern": ["##", "##"],
              "result": {"id": "minecraft:crafting_table"}
            },
            "minecraft:birch_planks": {
              "type": "minecraft:crafting_shaped",
              "key": {"#": "minecraft:oak_planks", "%": "minecraft:stick"},
              "pattern": ["#%"],
              "result": {"id": "minecraft:birch_planks"}
            },
            "minecraft:oak_slab": {
              "type": "minecraft:crafting_shaped",
              "key": {"#": "minecraft:oak_planks"},
              "pattern": ["###"],
              "result": {"count": 6, "id": "minecraft:stick"}
            },
            "minecraft:furnace": {
              "type": "minecraft:smelting",
              "ingredient": "minecraft:oak_log",
              "result": {"id": "minecraft:stick"}
            }
          }
        }"####
    }

    fn recipes() -> Recipes {
        Recipes::parse(report(), "test".to_owned(), &ids()).expect("valid report")
    }

    #[test]
    fn only_two_by_two_crafting_recipes_are_kept() {
        let recipes = recipes();
        assert_eq!(recipes.len(), 4, "smelting and the 3-wide slab are skipped");
        assert!(!recipes.is_empty());
    }

    #[test]
    fn a_shapeless_log_makes_four_planks_in_any_corner() {
        let recipes = recipes();
        let grid = [Some(163), None, None, None];
        let recipe = recipes.matching(&grid).expect("one log crafts planks");
        assert_eq!(recipe.id, "minecraft:oak_planks");
        assert_eq!(recipe.result_item, 63);
        assert_eq!(recipe.result_count, 4);
    }

    #[test]
    fn a_shaped_two_tall_stick_recipe_matches_both_columns() {
        let recipes = recipes();
        let left = [Some(63), None, Some(63), None];
        assert_eq!(
            recipes.matching(&left).map(|recipe| recipe.id.as_str()),
            Some("minecraft:stick")
        );
        let right = [None, Some(63), None, Some(63)];
        assert_eq!(
            recipes.matching(&right).map(|recipe| recipe.id.as_str()),
            Some("minecraft:stick")
        );
        // The tag also accepts birch planks.
        let birch = [Some(64), None, Some(64), None];
        assert_eq!(
            recipes.matching(&birch).map(|recipe| recipe.id.as_str()),
            Some("minecraft:stick")
        );
    }

    #[test]
    fn the_two_by_two_table_needs_all_four_cells() {
        let recipes = recipes();
        let full = [Some(63), Some(63), Some(63), Some(63)];
        assert_eq!(
            recipes.matching(&full).map(|recipe| recipe.id.as_str()),
            Some("minecraft:crafting_table")
        );
        let three = [Some(63), Some(63), Some(63), None];
        assert_ne!(
            recipes.matching(&three).map(|recipe| recipe.id.as_str()),
            Some("minecraft:crafting_table")
        );
    }

    #[test]
    fn an_unrelated_grid_matches_nothing() {
        let recipes = recipes();
        assert!(recipes.matching(&[Some(1060), None, None, None]).is_none());
        assert!(recipes.matching(&[None, None, None, None]).is_none());
    }

    /// Шаг 70c: a shaped recipe matches its mirror too (vanilla tries the
    /// mirrored pattern when the pattern is not symmetrical).
    #[test]
    fn a_shaped_recipe_matches_mirrored() {
        let recipes = recipes();
        let planks = 63;
        let stick = 1060;
        let straight = recipes
            .matching(&[Some(planks), Some(stick), None, None])
            .map(|recipe| recipe.id.as_str());
        assert_eq!(straight, Some("minecraft:birch_planks"));
        let mirrored = recipes
            .matching(&[Some(stick), Some(planks), None, None])
            .map(|recipe| recipe.id.as_str());
        assert_eq!(mirrored, Some("minecraft:birch_planks"));
    }
}
