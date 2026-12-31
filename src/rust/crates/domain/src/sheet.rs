//! Score sheets (#28, DEC-952): a sheet is its own record, linked to one game and shared with
//! every member of the instance; its maker and admins change it, every saved change of a
//! sheet a play used is a new version (a used version is frozen). The format, the formulas
//! and the scoring live in the `score-sheet` crate, which the browser runs too.

use serde::{Deserialize, Serialize};

pub use score_sheet::*;

use crate::Timestamp;
use crate::ids::{ItemId, ScoreSheetId, UserId};

/// Where a sheet came from.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SheetOrigin {
    /// Made on this instance.
    #[default]
    Made,
    /// "Make my own version" of another sheet of the instance.
    Copy { sheet: ScoreSheetId, version: u32 },
    /// Imported from a sheet file; the id and version the file named.
    File {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<u32>,
    },
    /// Restored from a personal archive (`library-export` version 2).
    Archive,
}

/// A sheet record. The definition is in its versions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreSheet {
    pub id: ScoreSheetId,
    pub item_id: ItemId,
    /// The maker; kept as none when they leave (admins still change it).
    pub owner: Option<UserId>,
    pub kind: SheetKind,
    /// The current version's name, for lists.
    pub name: Labels,
    pub default_language: String,
    pub current_version: u32,
    pub origin: SheetOrigin,
    /// When the maker agreed that the sheet is public domain (DEC-952 S8).
    pub cc0_agreed_at: Timestamp,
    /// Hidden from the lists; plays keep it.
    pub removed_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// One version of a sheet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SheetVersion {
    pub sheet_id: ScoreSheetId,
    pub version: u32,
    pub definition: SheetDef,
    pub note: Option<String>,
    /// A play used it: frozen (never cleared, also not after the play's undo).
    pub used: bool,
    pub created_by: Option<UserId>,
    pub created_at: Timestamp,
}

/// The longest change note of a version.
pub const MAX_NOTE: usize = 200;

/// A play scored with a sheet: the version, what was typed (players keyed by the play's
/// People entry ids) and the result stored when it was scored. A copy keeps the stored
/// result and never recomputes it (S9, review I-1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSheet {
    pub sheet_id: ScoreSheetId,
    pub version: u32,
    pub inputs: Inputs,
    pub scored: Scored,
}

/// What a session row stores in `sheet_values`: the inputs and the stored result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredSheetValues {
    pub inputs: Inputs,
    pub scored: Scored,
}

/// A campaign (part 2 of #28, DEC-978): one of the person's game groups follows a campaign
/// sheet over the plays of a per-game sheet from `started_on` (to `ended_on`). Its state is
/// computed from those plays ([`campaign::progress`]); only the steps placed and the
/// achievements ticked by hand are kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Campaign {
    pub id: crate::ids::CampaignId,
    pub owner: UserId,
    pub sheet_id: ScoreSheetId,
    /// The campaign sheet's version it follows (frozen when the campaign starts).
    pub sheet_version: u32,
    pub game_sheet_id: ScoreSheetId,
    pub game_group_id: crate::ids::GameGroupId,
    pub name: String,
    pub started_on: chrono::NaiveDate,
    pub ended_on: Option<chrono::NaiveDate>,
    /// The steps the group placed on the track, per play (session id), in order.
    pub placements: std::collections::BTreeMap<String, Vec<campaign::Dot>>,
    /// Checklist items ticked by hand (achievements), with the number of plays logged when
    /// they were ticked: they apply from the next play on.
    pub ticked: std::collections::BTreeMap<String, u32>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
