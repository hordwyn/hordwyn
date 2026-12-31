//! Score sheets (#28): the REST routes `/score-sheets`, the sheet of a play and the stats per
//! category. A sheet's definition, a play's values and its stored result travel as JSON in
//! the `score-sheet` format (version 1; `docs/modules/ROOT/pages/score-sheets.adoc`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
#[cfg(feature = "openapi")]
use utoipa::ToSchema;

/// A sheet as lists show it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct SheetSummaryDto {
    pub id: String,
    pub item_id: String,
    /// `game` (a `campaign` kind follows).
    pub kind: String,
    /// The name per language.
    pub name: BTreeMap<String, String>,
    pub default_language: String,
    pub current_version: u32,
    /// The maker's display name; none when they left.
    pub maker: Option<String>,
    /// The caller made it or is an admin: may change, remove and download it.
    pub can_change: bool,
    pub removed: bool,
    /// `made`, `copy`, `file` or `archive`.
    pub origin: String,
}

/// A sheet with one of its versions.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct SheetDto {
    pub summary: SheetSummaryDto,
    pub version: u32,
    /// The `sheet` part of the format.
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub definition: serde_json::Value,
    pub note: Option<String>,
    /// A play used this version: it is frozen.
    pub used: bool,
    /// Every version number, oldest first.
    pub versions: Vec<u32>,
}

/// Body of `POST /score-sheets` (with `item_id`) and `PUT /score-sheets/{id}`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct SaveSheetDto {
    pub item_id: Option<String>,
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub definition: serde_json::Value,
    /// A one-line change note of the version.
    pub note: Option<String>,
    /// The maker agrees that the sheet is public domain (CC0); needed to make one.
    pub cc0: bool,
}

/// Body of `POST /score-sheets/{id}/copy`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct CopySheetDto {
    pub cc0: bool,
}

/// Body of `POST /score-sheets/import`: a sheet file, for a game (else the one its
/// Wikidata id names).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct ImportSheetDto {
    pub item_id: Option<String>,
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub file: serde_json::Value,
}

/// What a play types into a sheet: the version and the values (`modules`, `table`, `players`
/// keyed by the play's People entry ids, `game_number`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct SheetInputDto {
    pub sheet_id: String,
    pub version: u32,
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub inputs: serde_json::Value,
}

/// Body of `POST /sessions/{id}/sheet`: score a logged play with a sheet (its totals replace
/// the plain scores).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct ScorePlayDto {
    pub sheet: SheetInputDto,
    /// Co-op: `won`, `lost` or `none`; absent keeps the play's result.
    pub coop: Option<String>,
}

/// The sheet of a logged play: version, values and the stored result.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct PlaySheetDto {
    pub sheet_id: String,
    pub version: u32,
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub inputs: serde_json::Value,
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub scored: serde_json::Value,
}

/// One field's figures over the caller's plays.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct FieldStatDto {
    pub key: String,
    /// `max`, `min`, `sum` or `average`.
    pub stat: String,
    pub value: f64,
    pub average: f64,
    pub plays: u32,
    /// RFC 3339: the play of the best value.
    pub best_at: Option<String>,
}

/// One game group's figures with a sheet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct GroupStatDto {
    pub group_id: String,
    pub name: String,
    pub plays: u32,
    pub best_total: f64,
    pub sum_total: f64,
}

/// The stats per category of one sheet over the caller's own plays of a game.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct SheetStatsDto {
    pub summary: SheetSummaryDto,
    /// The current version's definition (its labels name the fields).
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub definition: serde_json::Value,
    pub plays: u32,
    pub best_total: Option<f64>,
    pub average_total: Option<f64>,
    pub best_at: Option<String>,
    pub fields: Vec<FieldStatDto>,
    pub groups: Vec<GroupStatDto>,
}

/// A play of a campaign.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct CampaignPlayDto {
    pub session_id: String,
    /// The play's number in the campaign.
    pub number: u32,
    /// The day in the caller's time zone (`2026-03-01`).
    pub day: String,
    pub result: f64,
    pub steps: u32,
}

/// A campaign (part 2 of #28): a campaign sheet followed by one of the caller's game groups.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct CampaignDto {
    pub id: String,
    pub name: String,
    pub item_id: String,
    pub sheet_id: String,
    pub sheet_version: u32,
    pub game_sheet_id: String,
    pub group_id: String,
    pub group_name: String,
    /// `2026-01-01`.
    pub started_on: String,
    pub ended_on: Option<String>,
    /// The campaign sheet's definition (its `campaign` blocks).
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub definition: serde_json::Value,
    /// The state computed from the plays: ladder ticks, position, stations reached, modules
    /// unlocked (with the first play they count in), checklist, a fork waiting for a choice.
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub state: serde_json::Value,
    pub plays: Vec<CampaignPlayDto>,
    /// Checklist items ticked by hand.
    pub ticked: Vec<String>,
    /// The number the next play gets and the modules it may count.
    pub next_number: u32,
    pub next_modules: Vec<String>,
}

/// Body of `POST /campaigns`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct NewCampaignDto {
    pub sheet_id: String,
    pub game_sheet_id: String,
    pub group_id: String,
    pub name: String,
    pub started_on: String,
    pub ended_on: Option<String>,
}

/// Body of `PATCH /campaigns/{id}`, one change: a step placed for the oldest play with steps
/// to place (`path`, `step`), the newest step taken back (`unplace`), an achievement ticked
/// by hand (`item`, `ticked`), or the end date (`ended_on`, empty: open).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct CampaignChangeDto {
    pub path: Option<u32>,
    pub step: Option<u32>,
    pub unplace: bool,
    pub item: Option<String>,
    pub ticked: Option<bool>,
    pub ended_on: Option<String>,
}
