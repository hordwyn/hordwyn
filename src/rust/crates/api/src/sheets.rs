//! Score sheets over REST (#28, DEC-952, DEC-981): the sheets of a game, made, changed,
//! copied, removed, downloaded as a file (maker and admins) and imported; a logged play
//! scored with a sheet afterwards (S6); the stats per category.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use contracts::{
    CopySheetDto, FieldStatDto, GroupStatDto, ImportSheetDto, PlaySheetDto, SaveSheetDto,
    ScorePlayDto, SheetDto, SheetInputDto, SheetStatsDto, SheetSummaryDto,
};
use domain::ids::{ItemId, ScoreSheetId, SessionId};
use domain::sheet::{ScoreSheet, SheetDef, SheetOrigin, Stat};
use domain::time::WireTime as _;
use domain::user::Actor;
use serde::Deserialize;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::error::ApiResult;
use crate::ops::parse_id;
use crate::{ApiError, ApiState, Authed};

fn invalid(field: &'static str, e: impl std::fmt::Display) -> ApiError {
    app::AppError::from(domain::DomainError::invalid(field, e.to_string())).into()
}

fn origin_word(o: &SheetOrigin) -> &'static str {
    match o {
        SheetOrigin::Made => "made",
        SheetOrigin::Copy { .. } => "copy",
        SheetOrigin::File { .. } => "file",
        SheetOrigin::Archive => "archive",
    }
}

fn kind_word(k: domain::sheet::SheetKind) -> &'static str {
    match k {
        domain::sheet::SheetKind::Game => "game",
        domain::sheet::SheetKind::Campaign => "campaign",
    }
}

const fn stat_word(s: Stat) -> &'static str {
    match s {
        Stat::None => "none",
        Stat::Max => "max",
        Stat::Min => "min",
        Stat::Sum => "sum",
        Stat::Average => "average",
    }
}

async fn summary(s: &ApiState, a: Actor, x: &ScoreSheet) -> ApiResult<SheetSummaryDto> {
    let maker = match x.owner {
        Some(o) => s.app.user_opt(o).await?.map(|u| u.display_name),
        None => None,
    };
    Ok(SheetSummaryDto {
        id: x.id.0.to_string(),
        item_id: x.item_id.0.to_string(),
        kind: kind_word(x.kind).into(),
        name: x.name.clone(),
        default_language: x.default_language.clone(),
        current_version: x.current_version,
        maker,
        can_change: a.is_admin() || x.owner == Some(a.user_id),
        removed: x.removed_at.is_some(),
        origin: origin_word(&x.origin).into(),
    })
}

async fn sheet_dto(s: &ApiState, a: Actor, v: app::SheetView) -> ApiResult<SheetDto> {
    let versions = s
        .app
        .sheet_versions(a, v.sheet.id)
        .await?
        .iter()
        .map(|x| x.version)
        .collect();
    Ok(SheetDto {
        summary: summary(s, a, &v.sheet).await?,
        version: v.version.version,
        definition: serde_json::to_value(&v.version.definition).unwrap_or_default(),
        note: v.version.note,
        used: v.version.used,
        versions,
    })
}

fn definition(v: serde_json::Value) -> ApiResult<SheetDef> {
    serde_json::from_value(v).map_err(|e| invalid("definition", e))
}

/// The input of a play scored with a sheet.
///
/// # Errors
/// An id or values that are not the format.
pub fn sheet_input(d: SheetInputDto) -> ApiResult<app::SheetInput> {
    Ok(app::SheetInput {
        sheet_id: parse_id(&d.sheet_id, ScoreSheetId)?,
        version: d.version,
        inputs: serde_json::from_value(d.inputs).map_err(|e| invalid("sheet.inputs", e))?,
    })
}

/// A play's sheet as the item page shows it.
#[must_use]
pub fn play_sheet(x: &domain::sheet::SessionSheet) -> PlaySheetDto {
    PlaySheetDto {
        sheet_id: x.sheet_id.0.to_string(),
        version: x.version,
        inputs: serde_json::to_value(&x.inputs).unwrap_or_default(),
        scored: serde_json::to_value(&x.scored).unwrap_or_default(),
    }
}

/// `item_sheets` of the score sheets, as the REST route and the server function use it.
///
/// # Errors
/// An id that is not one, values that are not the format, and the use-case's errors.
pub async fn item_sheets(s: &ApiState, a: Actor, item: &str) -> ApiResult<Vec<SheetSummaryDto>> {
    let item = parse_id(item, ItemId)?;
    let mut out = Vec::new();
    for x in s.app.item_sheets(a, item).await? {
        out.push(summary(s, a, &x).await?);
    }
    Ok(out)
}

/// `get` of the score sheets, as the REST route and the server function use it.
///
/// # Errors
/// An id that is not one, values that are not the format, and the use-case's errors.
pub async fn get(s: &ApiState, a: Actor, id: &str, version: Option<u32>) -> ApiResult<SheetDto> {
    let id = parse_id(id, ScoreSheetId)?;
    let v = s.app.sheet_view(a, id, version).await?;
    sheet_dto(s, a, v).await
}

/// `create` of the score sheets, as the REST route and the server function use it.
///
/// # Errors
/// An id that is not one, values that are not the format, and the use-case's errors.
pub async fn create(s: &ApiState, a: Actor, b: SaveSheetDto) -> ApiResult<SheetDto> {
    let item = parse_id(
        b.item_id
            .as_deref()
            .ok_or_else(|| ApiError::bad_request("item_id is needed").with_field("item_id"))?,
        ItemId,
    )?;
    let x = s
        .app
        .create_sheet(a, item, definition(b.definition)?, b.note, b.cc0)
        .await?;
    get(s, a, &x.id.0.to_string(), None).await
}

/// `change` of the score sheets, as the REST route and the server function use it.
///
/// # Errors
/// An id that is not one, values that are not the format, and the use-case's errors.
pub async fn change(s: &ApiState, a: Actor, id: &str, b: SaveSheetDto) -> ApiResult<SheetDto> {
    let id = parse_id(id, ScoreSheetId)?;
    let v = s
        .app
        .change_sheet(a, id, definition(b.definition)?, b.note)
        .await?;
    sheet_dto(s, a, v).await
}

/// `copy` of the score sheets, as the REST route and the server function use it.
///
/// # Errors
/// An id that is not one, values that are not the format, and the use-case's errors.
pub async fn copy(s: &ApiState, a: Actor, id: &str, b: CopySheetDto) -> ApiResult<SheetDto> {
    let id = parse_id(id, ScoreSheetId)?;
    let x = s.app.copy_sheet(a, id, b.cc0).await?;
    get(s, a, &x.id.0.to_string(), None).await
}

/// `remove` of the score sheets, as the REST route and the server function use it.
///
/// # Errors
/// An id that is not one, values that are not the format, and the use-case's errors.
pub async fn remove(s: &ApiState, a: Actor, id: &str, removed: bool) -> ApiResult<SheetDto> {
    let id = parse_id(id, ScoreSheetId)?;
    s.app.remove_sheet(a, id, removed).await?;
    get(s, a, &id.0.to_string(), None).await
}

/// `file` of the score sheets, as the REST route and the server function use it.
///
/// # Errors
/// An id that is not one, values that are not the format, and the use-case's errors.
pub async fn file(s: &ApiState, a: Actor, id: &str) -> ApiResult<domain::sheet::SheetFile> {
    let id = parse_id(id, ScoreSheetId)?;
    Ok(s.app.sheet_file(a, id).await?)
}

/// `import` of the score sheets, as the REST route and the server function use it.
///
/// # Errors
/// An id that is not one, values that are not the format, and the use-case's errors.
pub async fn import(s: &ApiState, a: Actor, b: ImportSheetDto) -> ApiResult<SheetDto> {
    let item = b
        .item_id
        .as_deref()
        .map(|i| parse_id(i, ItemId))
        .transpose()?;
    let text = b.file.to_string();
    let x = s.app.import_sheet_file(a, item, &text).await?;
    get(s, a, &x.id.0.to_string(), None).await
}

/// `score_play` of the score sheets, as the REST route and the server function use it.
///
/// # Errors
/// An id that is not one, values that are not the format, and the use-case's errors.
pub async fn score_play(s: &ApiState, a: Actor, session: &str, b: ScorePlayDto) -> ApiResult<()> {
    let id = parse_id(session, SessionId)?;
    let coop = match b.coop.as_deref() {
        None | Some("") => None,
        Some(w) => Some(
            domain::session::CoopOutcome::parse(w)
                .ok_or_else(|| ApiError::bad_request("coop must be `won`, `lost` or `none`"))?,
        ),
    };
    s.app
        .score_session(a, id, sheet_input(b.sheet)?, coop)
        .await?;
    Ok(())
}

/// `stats` of the score sheets, as the REST route and the server function use it.
///
/// # Errors
/// An id that is not one, values that are not the format, and the use-case's errors.
pub async fn stats(s: &ApiState, a: Actor, item: &str) -> ApiResult<Vec<SheetStatsDto>> {
    let item = parse_id(item, ItemId)?;
    let mut out = Vec::new();
    for st in s.app.sheet_stats(a, item).await? {
        out.push(SheetStatsDto {
            summary: summary(s, a, &st.sheet).await?,
            definition: serde_json::to_value(&st.definition).unwrap_or_default(),
            plays: st.plays,
            best_total: st.best_total.map(domain::sheet::Num::to_f64),
            average_total: st.average_total.map(domain::sheet::Num::to_f64),
            best_at: st.best_at.map(|t| t.wire()),
            fields: st
                .fields
                .iter()
                .map(|f| FieldStatDto {
                    key: f.key.clone(),
                    stat: stat_word(f.stat).into(),
                    value: f.value.to_f64(),
                    average: f.average.to_f64(),
                    plays: f.plays,
                    best_at: f.best_at.map(|t| t.wire()),
                })
                .collect(),
            groups: st
                .groups
                .iter()
                .map(|g| GroupStatDto {
                    group_id: g.group.0.to_string(),
                    name: g.name.clone(),
                    plays: g.plays,
                    best_total: g.best_total.to_f64(),
                    sum_total: g.sum_total.to_f64(),
                })
                .collect(),
        });
    }
    Ok(out)
}

// ---------------------------------------------------------------- routes

pub(crate) fn routes() -> OpenApiRouter<ApiState> {
    OpenApiRouter::new()
        .routes(routes!(list_item_sheets))
        .routes(routes!(create_sheet))
        .routes(routes!(get_sheet, change_sheet, remove_sheet))
        .routes(routes!(restore_sheet))
        .routes(routes!(copy_sheet))
        .routes(routes!(sheet_file))
        .routes(routes!(import_sheet))
        .routes(routes!(score_session))
        .routes(routes!(sheet_stats))
}

/// The sheets of a game that are not removed, oldest first.
#[utoipa::path(get, path = "/items/{id}/score-sheets", tag = "score-sheets",
    params(("id" = String, Path)), responses((status = 200, body = Vec<SheetSummaryDto>)))]
async fn list_item_sheets(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<SheetSummaryDto>>> {
    Ok(Json(item_sheets(&s, a, &id).await?))
}

/// Make a sheet for a board game (`cc0` must be true: the maker agrees to CC0).
#[utoipa::path(post, path = "/score-sheets", tag = "score-sheets", request_body = SaveSheetDto,
    responses((status = 201, body = SheetDto), (status = 422, body = contracts::ErrorDto)))]
async fn create_sheet(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Json(b): Json<SaveSheetDto>,
) -> ApiResult<(StatusCode, Json<SheetDto>)> {
    Ok((StatusCode::CREATED, Json(create(&s, a, b).await?)))
}

#[derive(Deserialize, utoipa::IntoParams)]
struct VersionQuery {
    /// A version number; absent: the current one.
    version: Option<u32>,
}

/// A sheet with its current version (or `version`).
#[utoipa::path(get, path = "/score-sheets/{id}", tag = "score-sheets",
    params(("id" = String, Path), VersionQuery), responses((status = 200, body = SheetDto)))]
async fn get_sheet(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
    Query(q): Query<VersionQuery>,
) -> ApiResult<Json<SheetDto>> {
    Ok(Json(get(&s, a, &id, q.version).await?))
}

/// Save a change (maker or admin): a used current version stays, the change is the next.
#[utoipa::path(put, path = "/score-sheets/{id}", tag = "score-sheets", params(("id" = String, Path)),
    request_body = SaveSheetDto,
    responses((status = 200, body = SheetDto), (status = 403, body = contracts::ErrorDto)))]
async fn change_sheet(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
    Json(b): Json<SaveSheetDto>,
) -> ApiResult<Json<SheetDto>> {
    Ok(Json(change(&s, a, &id, b).await?))
}

/// Remove a sheet from the lists (maker or admin); plays keep it.
#[utoipa::path(delete, path = "/score-sheets/{id}", tag = "score-sheets",
    params(("id" = String, Path)), responses((status = 200, body = SheetDto)))]
async fn remove_sheet(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
) -> ApiResult<Json<SheetDto>> {
    Ok(Json(remove(&s, a, &id, true).await?))
}

/// Show a removed sheet again.
#[utoipa::path(post, path = "/score-sheets/{id}/restore", tag = "score-sheets",
    params(("id" = String, Path)), responses((status = 200, body = SheetDto)))]
async fn restore_sheet(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
) -> ApiResult<Json<SheetDto>> {
    Ok(Json(remove(&s, a, &id, false).await?))
}

/// "Make my own version": a copy the caller makes.
#[utoipa::path(post, path = "/score-sheets/{id}/copy", tag = "score-sheets",
    params(("id" = String, Path)), request_body = CopySheetDto,
    responses((status = 201, body = SheetDto)))]
async fn copy_sheet(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
    Json(b): Json<CopySheetDto>,
) -> ApiResult<(StatusCode, Json<SheetDto>)> {
    Ok((StatusCode::CREATED, Json(copy(&s, a, &id, b).await?)))
}

/// The sheet file (format `score-sheet`, version 1, CC0); maker and admins only.
#[utoipa::path(get, path = "/score-sheets/{id}/file", tag = "score-sheets",
    params(("id" = String, Path)),
    responses((status = 200, description = "a score-sheet file"), (status = 403, body = contracts::ErrorDto)))]
async fn sheet_file(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let f = file(&s, a, &id).await?;
    let name: String = f
        .sheet
        .name_in(&f.sheet.default_language)
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let name = name
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let disposition = format!("attachment; filename=\"score-sheet-{name}.json\"");
    Ok((
        [
            (CONTENT_TYPE, "application/json".to_string()),
            (CONTENT_DISPOSITION, disposition),
        ],
        Json(f),
    )
        .into_response())
}

/// Import a sheet file for a game (or the one its Wikidata id names).
#[utoipa::path(post, path = "/score-sheets/import", tag = "score-sheets",
    request_body = ImportSheetDto,
    responses((status = 201, body = SheetDto), (status = 422, body = contracts::ErrorDto)))]
async fn import_sheet(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Json(b): Json<ImportSheetDto>,
) -> ApiResult<(StatusCode, Json<SheetDto>)> {
    Ok((StatusCode::CREATED, Json(import(&s, a, b).await?)))
}

/// Score a logged play of the caller with a sheet; its totals replace the plain scores.
#[utoipa::path(post, path = "/sessions/{id}/sheet", tag = "score-sheets",
    params(("id" = String, Path)), request_body = ScorePlayDto,
    responses((status = 204), (status = 422, body = contracts::ErrorDto)))]
async fn score_session(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
    Json(b): Json<ScorePlayDto>,
) -> ApiResult<StatusCode> {
    score_play(&s, a, &id, b).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The stats per category of each sheet the caller's plays of a game used.
#[utoipa::path(get, path = "/items/{id}/score-sheet-stats", tag = "score-sheets",
    params(("id" = String, Path)), responses((status = 200, body = Vec<SheetStatsDto>)))]
async fn sheet_stats(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<SheetStatsDto>>> {
    Ok(Json(stats(&s, a, &id).await?))
}

// ---------------------------------------------------------------- campaigns (part 2)

fn day(s: &str, field: &'static str) -> ApiResult<chrono::NaiveDate> {
    chrono::NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").map_err(|e| invalid(field, e))
}

async fn campaign_dto(
    s: &ApiState,
    a: Actor,
    v: app::CampaignView,
) -> ApiResult<contracts::CampaignDto> {
    let zone = app::time_zone::zone_of(&s.app.user(a.user_id).await?);
    let (next_number, next_modules) = v.next();
    Ok(contracts::CampaignDto {
        id: v.campaign.id.0.to_string(),
        name: v.campaign.name.clone(),
        item_id: v.item_id.0.to_string(),
        sheet_id: v.campaign.sheet_id.0.to_string(),
        sheet_version: v.campaign.sheet_version,
        game_sheet_id: v.campaign.game_sheet_id.0.to_string(),
        group_id: v.campaign.game_group_id.0.to_string(),
        group_name: v.group_name.clone(),
        started_on: v.campaign.started_on.to_string(),
        ended_on: v.campaign.ended_on.map(|d| d.to_string()),
        definition: serde_json::to_value(&v.definition).unwrap_or_default(),
        state: serde_json::to_value(&v.state).unwrap_or_default(),
        plays: v
            .plays
            .iter()
            .zip(&v.state.plays)
            .map(|(p, st)| contracts::CampaignPlayDto {
                session_id: p.session.id.0.to_string(),
                number: p.number,
                day: app::time_zone::local_day(p.session.started_at, &zone),
                result: p.result.to_f64(),
                steps: st.steps,
            })
            .collect(),
        ticked: v.campaign.ticked.keys().cloned().collect(),
        next_number,
        next_modules: next_modules.into_iter().collect(),
    })
}

/// The caller's campaigns of a game.
///
/// # Errors
/// An id that is not one; storage errors.
pub async fn item_campaigns(
    s: &ApiState,
    a: Actor,
    item: &str,
) -> ApiResult<Vec<contracts::CampaignDto>> {
    let item = parse_id(item, ItemId)?;
    let mut out = Vec::new();
    for v in s.app.item_campaigns(a, item).await? {
        out.push(campaign_dto(s, a, v).await?);
    }
    Ok(out)
}

/// A campaign of the caller.
///
/// # Errors
/// Unknown or someone else's campaign.
pub async fn campaign(s: &ApiState, a: Actor, id: &str) -> ApiResult<contracts::CampaignDto> {
    let id = parse_id(id, domain::ids::CampaignId)?;
    let v = s.app.campaign(a, id).await?;
    campaign_dto(s, a, v).await
}

/// Start a campaign.
///
/// # Errors
/// Ids or dates that are not ones, and the use-case's errors.
pub async fn create_campaign(
    s: &ApiState,
    a: Actor,
    b: contracts::NewCampaignDto,
) -> ApiResult<contracts::CampaignDto> {
    let c = s
        .app
        .create_campaign(
            a,
            app::NewCampaign {
                sheet_id: parse_id(&b.sheet_id, ScoreSheetId)?,
                game_sheet_id: parse_id(&b.game_sheet_id, ScoreSheetId)?,
                group: parse_id(&b.group_id, domain::ids::GameGroupId)?,
                name: b.name,
                started_on: day(&b.started_on, "started_on")?,
                ended_on: b
                    .ended_on
                    .as_deref()
                    .filter(|d| !d.trim().is_empty())
                    .map(|d| day(d, "ended_on"))
                    .transpose()?,
            },
        )
        .await?;
    campaign(s, a, &c.id.0.to_string()).await
}

/// A step placed or taken back, an achievement ticked by hand, the end date.
///
/// # Errors
/// As [`App::change_campaign`](app::App::change_campaign).
pub async fn change_campaign(
    s: &ApiState,
    a: Actor,
    id: &str,
    b: contracts::CampaignChangeDto,
) -> ApiResult<contracts::CampaignDto> {
    let id = parse_id(id, domain::ids::CampaignId)?;
    let change = match (
        b.path,
        b.step,
        b.unplace,
        b.item,
        b.ticked,
        b.ended_on.as_deref(),
    ) {
        (Some(p), Some(st), false, None, None, None) => {
            app::CampaignChange::Place(domain::sheet::campaign::Dot {
                path: usize::try_from(p).unwrap_or(usize::MAX),
                step: st,
            })
        }
        (None, None, true, None, None, None) => app::CampaignChange::Unplace,
        (None, None, false, Some(i), Some(on), None) => app::CampaignChange::Tick(i, on),
        (None, None, false, None, None, Some(d)) if d.trim().is_empty() => {
            app::CampaignChange::End(None)
        }
        (None, None, false, None, None, Some(d)) => {
            app::CampaignChange::End(Some(day(d, "ended_on")?))
        }
        _ => {
            return Err(ApiError::bad_request(
                "one change: `path` and `step`, `unplace`, `item` and `ticked`, or `ended_on`",
            ));
        }
    };
    let v = s.app.change_campaign(a, id, change).await?;
    campaign_dto(s, a, v).await
}

/// Delete a campaign (its plays stay).
///
/// # Errors
/// Someone else's campaign.
pub async fn delete_campaign(s: &ApiState, a: Actor, id: &str) -> ApiResult<()> {
    let id = parse_id(id, domain::ids::CampaignId)?;
    s.app.delete_campaign(a, id).await?;
    Ok(())
}

pub(crate) fn campaign_routes() -> OpenApiRouter<ApiState> {
    OpenApiRouter::new()
        .routes(routes!(list_item_campaigns))
        .routes(routes!(post_campaign))
        .routes(routes!(get_campaign, patch_campaign, remove_campaign))
}

/// The caller's campaigns of a game.
#[utoipa::path(get, path = "/items/{id}/campaigns", tag = "score-sheets",
    params(("id" = String, Path)), responses((status = 200, body = Vec<contracts::CampaignDto>)))]
async fn list_item_campaigns(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<contracts::CampaignDto>>> {
    Ok(Json(item_campaigns(&s, a, &id).await?))
}

/// Start a campaign: a campaign sheet, the per-game sheet whose plays count, a game group.
#[utoipa::path(post, path = "/campaigns", tag = "score-sheets", request_body = contracts::NewCampaignDto,
    responses((status = 201, body = contracts::CampaignDto), (status = 422, body = contracts::ErrorDto)))]
async fn post_campaign(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Json(b): Json<contracts::NewCampaignDto>,
) -> ApiResult<(StatusCode, Json<contracts::CampaignDto>)> {
    Ok((StatusCode::CREATED, Json(create_campaign(&s, a, b).await?)))
}

/// A campaign with its state, computed from its plays.
#[utoipa::path(get, path = "/campaigns/{id}", tag = "score-sheets", params(("id" = String, Path)),
    responses((status = 200, body = contracts::CampaignDto)))]
async fn get_campaign(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
) -> ApiResult<Json<contracts::CampaignDto>> {
    Ok(Json(campaign(&s, a, &id).await?))
}

/// A step placed or taken back, an achievement ticked by hand, the end date.
#[utoipa::path(patch, path = "/campaigns/{id}", tag = "score-sheets", params(("id" = String, Path)),
    request_body = contracts::CampaignChangeDto, responses((status = 200, body = contracts::CampaignDto)))]
async fn patch_campaign(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
    Json(b): Json<contracts::CampaignChangeDto>,
) -> ApiResult<Json<contracts::CampaignDto>> {
    Ok(Json(change_campaign(&s, a, &id, b).await?))
}

/// Delete a campaign; its plays stay.
#[utoipa::path(delete, path = "/campaigns/{id}", tag = "score-sheets", params(("id" = String, Path)),
    responses((status = 204)))]
async fn remove_campaign(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    delete_campaign(&s, a, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}
