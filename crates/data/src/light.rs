//! Block-light properties per state, read from `reports/lightprops.json`
//! (Шаг 30a.4, consumed by Шаг 32c).
//!
//! The stage-1 block-light recalculation needs three numbers per block state,
//! all read through public game API by the test client's `lightprops`
//! command:
//!
//! * `emission` — `BlockState.getLightEmission()`, the light a cell of the
//!   state emits (0 for everything but a few sources);
//! * `dampening` — `BlockState.getLightDampening()`, how much light is lost
//!   when the cell is entered (air 0, water/leaves 1, solid 15);
//! * `permeable` — `BlockState.isLightPermeable()`, whether light can enter
//!   the cell at all (false for solid blocks and for a glowstone cell, true
//!   for air, water, glass, leaves);
//! * `propagatesSky` — `BlockState.propagatesSkylightDown()`, whether a
//!   column of the state stays fully open to the sky (air and glass: true;
//!   water, leaves, every solid block: false). In the report this is exactly
//!   `dampening == 0` except for `tinted_glass` (false, `dampening = 15`).
//!
//! The file is generated from the user's own copy of the game and stays
//! outside the repository, like every other report; the server points at it
//! with the optional `light_report` setting.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::error::DataError;

/// Light properties of every block state, indexed by the numeric state id of
/// `reports/blocks.json`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LightProps {
    /// State id → light emitted by the cell (`getLightEmission`).
    emission: BTreeMap<i32, u8>,
    /// State id → light lost when entering the cell (`getLightDampening`).
    dampening: BTreeMap<i32, u8>,
    /// State id → whether light may enter the cell (`isLightPermeable`).
    permeable: BTreeMap<i32, bool>,
    /// State id → whether a column of the state stays open to the sky
    /// (`propagatesSkylightDown`).
    propagates_sky: BTreeMap<i32, bool>,
}

impl LightProps {
    /// Reads the report from `path`.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, DataError> {
        let path_ref = path.as_ref();
        let display = path_ref.display().to_string();
        let text = fs::read_to_string(path_ref).map_err(|source| DataError::LightReportRead {
            path: display.clone(),
            source,
        })?;
        Self::parse(&text, display)
    }

    /// Parses the JSON text of a light-properties report, naming `path` in
    /// errors.
    ///
    /// Only the `statesById` map is read. A state record without one of the
    /// three numbers is skipped for that number (the accessor then answers
    /// `None`); a report with no state at all is refused by name.
    pub fn parse(text: &str, path: String) -> Result<Self, DataError> {
        let parsed: Value = serde_json::from_str(text).map_err(|source| DataError::Json {
            path: path.clone(),
            source,
        })?;
        let Some(states) = parsed.get("statesById").and_then(Value::as_object) else {
            return Err(DataError::EmptyLightReport { path });
        };
        if states.is_empty() {
            return Err(DataError::EmptyLightReport { path });
        }
        let mut emission = BTreeMap::new();
        let mut dampening = BTreeMap::new();
        let mut permeable = BTreeMap::new();
        let mut propagates_sky = BTreeMap::new();
        for (key, value) in states {
            let Some(id) = key.parse::<i32>().ok() else {
                continue;
            };
            if let Some(level) = value.get("emission").and_then(Value::as_u64) {
                if let Ok(level) = u8::try_from(level) {
                    emission.insert(id, level);
                }
            }
            if let Some(level) = value.get("dampening").and_then(Value::as_u64) {
                if let Ok(level) = u8::try_from(level) {
                    dampening.insert(id, level);
                }
            }
            if let Some(allowed) = value.get("permeable").and_then(Value::as_bool) {
                permeable.insert(id, allowed);
            }
            if let Some(propagates) = value.get("propagatesSky").and_then(Value::as_bool) {
                propagates_sky.insert(id, propagates);
            }
        }
        if emission.is_empty() && dampening.is_empty() && permeable.is_empty() {
            return Err(DataError::EmptyLightReport { path });
        }
        Ok(Self {
            emission,
            dampening,
            permeable,
            propagates_sky,
        })
    }

    /// Light emitted by a cell of the state, or `None` when the report does
    /// not describe it. A caller in a tick treats a missing state as 0.
    pub fn emission(&self, state_id: i32) -> Option<u8> {
        self.emission.get(&state_id).copied()
    }

    /// Light lost when a cell of the state is entered, or `None` when the
    /// report does not describe it. A caller in a tick treats a missing state
    /// as fully dampening (15), the safe direction.
    pub fn dampening(&self, state_id: i32) -> Option<u8> {
        self.dampening.get(&state_id).copied()
    }

    /// Whether light may enter a cell of the state, or `None` when the report
    /// does not describe it. A caller in a tick treats a missing state as
    /// opaque, the safe direction.
    pub fn permeable(&self, state_id: i32) -> Option<bool> {
        self.permeable.get(&state_id).copied()
    }

    /// Whether a column of the state stays open to the sky
    /// (`propagatesSkylightDown`), or `None` when the report does not describe
    /// it. A caller in a tick treats a missing state as not propagating.
    pub fn propagates_sky(&self, state_id: i32) -> Option<bool> {
        self.propagates_sky.get(&state_id).copied()
    }

    /// Number of states the report describes (by the emission map, which the
    /// generator writes for every state).
    pub fn len(&self) -> usize {
        self.emission.len()
    }

    /// Whether the report describes no state at all.
    pub fn is_empty(&self) -> bool {
        self.emission.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPORT: &str = r#"{
        "source": "BlockState light properties",
        "states": 4,
        "statesById": {
            "0": {"block": "minecraft:air", "props": {}, "emission": 0, "dampening": 0, "permeable": true, "propagatesSky": true},
            "1": {"block": "minecraft:stone", "props": {}, "emission": 0, "dampening": 15, "permeable": false, "propagatesSky": false},
            "2": {"block": "minecraft:water", "props": {"level": "0"}, "emission": 0, "dampening": 1, "permeable": true, "propagatesSky": false},
            "3": {"block": "minecraft:glowstone", "props": {}, "emission": 15, "dampening": 15, "permeable": false, "propagatesSky": false}
        }
    }"#;

    fn report() -> LightProps {
        LightProps::parse(REPORT, "lightprops.json".to_owned()).expect("valid report")
    }

    #[test]
    fn reads_the_three_numbers_per_state() {
        let report = report();
        assert_eq!(report.len(), 4);
        assert_eq!(report.emission(3), Some(15));
        assert_eq!(report.emission(0), Some(0));
        assert_eq!(report.dampening(2), Some(1));
        assert_eq!(report.dampening(1), Some(15));
        assert_eq!(report.permeable(0), Some(true));
        assert_eq!(report.permeable(3), Some(false));
        assert_eq!(report.propagates_sky(0), Some(true));
        assert_eq!(
            report.propagates_sky(2),
            Some(false),
            "water stops a column"
        );
    }

    #[test]
    fn an_unknown_state_answers_none() {
        let report = report();
        assert_eq!(report.emission(99), None);
        assert_eq!(report.dampening(99), None);
        assert_eq!(report.permeable(99), None);
        assert_eq!(report.propagates_sky(99), None);
    }

    #[test]
    fn a_report_without_states_is_refused_by_name() {
        let error = LightProps::parse("{}", "lightprops.json".to_owned()).expect_err("no states");
        assert!(
            matches!(error, DataError::EmptyLightReport { ref path } if path == "lightprops.json"),
            "{error}"
        );
    }

    #[test]
    fn a_state_missing_one_number_keeps_the_others() {
        let text = r#"{"statesById": {"7": {"emission": 4}}}"#;
        let report = LightProps::parse(text, "lightprops.json".to_owned()).expect("valid report");
        assert_eq!(report.emission(7), Some(4));
        assert_eq!(report.dampening(7), None, "absent number stays unknown");
        assert_eq!(report.permeable(7), None);
    }
}
