use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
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
    pub estimated_percent_saved: f64,
}
