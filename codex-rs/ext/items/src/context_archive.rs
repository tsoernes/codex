use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

/// User-visible notice for a reversible archive of model-visible context.
#[derive(Debug, Clone, Deserialize, Serialize, TS, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(rename_all = "camelCase")]
pub struct ContextArchiveItem {
    pub id: String,
    pub source_item_id: String,
    pub handle: String,
    pub summary: String,
    #[ts(type = "number")]
    pub position: usize,
    #[ts(type = "number")]
    pub length_bytes: usize,
    #[ts(type = "number")]
    pub estimated_tokens_saved: usize,
    #[serde(deserialize_with = "deserialize_percent_saved")]
    pub estimated_percent_saved: f64,
}

// Internally tagged enums buffer values through serde's Content. With
// serde_json's arbitrary_precision feature enabled, a fractional JSON number
// can reach the field deserializer as serde_json's private number map instead
// of a primitive float. Number understands both representations.
fn deserialize_percent_saved<'de, D>(deserializer: D) -> Result<f64, D::Error>
where
    D: Deserializer<'de>,
{
    serde_json::Number::deserialize(deserializer)?
        .as_f64()
        .filter(|value| value.is_finite())
        .ok_or_else(|| serde::de::Error::custom("expected a finite f64"))
}
