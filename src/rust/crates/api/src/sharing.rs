//! Sharing and companion flows (D-9): link requests, promotion by invite, demotion, merge,
//! sessions shared with the caller and "copy to my log", per-user privacy, link-shared lists.
//! Shared by the REST handlers and the web app's server functions.

use contracts::{
    AddPeopleDto, CompanionDto, InviteDto, LinkRequestDto, LocaleDto, LoggedSessionDto,
    OfferAnswerDto, OfferedSessionDto, ParticipantDto, PrivacyDto, ReceiveDefaultDto, ReceiveDto,
    ShareLinkDto, ShareOfferDto, SharedListDto, UserDto,
};
use domain::companion::Receive;
use domain::ids::{CompanionId, LinkRequestId, ListId, SessionId};
use domain::session::Session;
use domain::time::WireTime as _;
use domain::user::Actor;

use crate::error::ApiResult;
use crate::ops::parse_id;
use crate::{ApiState, dto};

/// Path of the public page of a link-shared list.
#[must_use]
pub fn shared_list_path(token: &str) -> String {
    format!("/shared/lists/{token}")
}

/// Path of the sign-up page that accepts an invite.
#[must_use]
pub fn invite_path(token: &str) -> String {
    format!("/invite/{token}")
}

/// Ask the user `username` to confirm that the companion stands for them.
///
/// # Errors
/// Unknown user or companion, or the link rules (see `App::request_link`).
pub async fn request_link(
    s: &ApiState,
    a: Actor,
    companion_id: &str,
    username: &str,
) -> ApiResult<LinkRequestDto> {
    let target = s
        .app
        .user_by_username(username.trim())
        .await?
        .ok_or(app::AppError::NotFound("user"))?;
    let req = s
        .app
        .request_link(a, parse_id(companion_id, CompanionId)?, target.id)
        .await?;
    link_request_dto(s, &req).await
}

async fn link_request_dto(
    s: &ApiState,
    r: &domain::companion::LinkRequest,
) -> ApiResult<LinkRequestDto> {
    let from = s.app.user(r.from).await?;
    let owner = Actor {
        user_id: from.id,
        role: from.role,
    };
    let companion = s.app.companion(owner, r.companion_id).await?;
    Ok(LinkRequestDto {
        id: r.id.0.to_string(),
        companion_id: r.companion_id.0.to_string(),
        companion_name: companion.name,
        from_name: from.display_name,
    })
}

/// Pending link requests addressed to the caller.
///
/// # Errors
/// Storage errors.
pub async fn link_requests(s: &ApiState, a: Actor) -> ApiResult<Vec<LinkRequestDto>> {
    let mut out = Vec::new();
    for r in s.app.link_requests(a).await? {
        out.push(link_request_dto(s, &r).await?);
    }
    Ok(out)
}

/// # Errors
/// Not addressed to the caller or no longer pending.
pub async fn accept_link(
    s: &ApiState,
    a: Actor,
    id: &str,
    add_to_people: bool,
) -> ApiResult<CompanionDto> {
    let c = s
        .app
        .accept_link_adding(a, parse_id(id, LinkRequestId)?, add_to_people)
        .await?;
    Ok(dto::companion(&c))
}

/// Add an account linked to the caller to the caller's People, linked (issue #15).
///
/// # Errors
/// `forbidden` when the account has no entry linked to the caller.
pub async fn add_linked_person(s: &ApiState, a: Actor, user: &str) -> ApiResult<CompanionDto> {
    let c = s
        .app
        .add_linked_person(a, parse_id(user, domain::ids::UserId)?)
        .await?;
    Ok(dto::companion(&c))
}

/// Add people to one of the caller's logged views (issue #13).
///
/// # Errors
/// Not the caller's view, or people who are not the caller's.
pub async fn add_people(
    s: &ApiState,
    a: Actor,
    event: &str,
    b: AddPeopleDto,
) -> ApiResult<LoggedSessionDto> {
    let with = b
        .companions
        .iter()
        .map(|c| parse_id(c, CompanionId))
        .collect::<Result<Vec<_>, _>>()?;
    let session = s
        .app
        .add_people_to_view(a, parse_id(event, domain::ids::EventId)?, with)
        .await?;
    session_dto(s, a, &session).await
}

fn receive_word(w: &str) -> ApiResult<Receive> {
    Receive::parse(w).ok_or_else(|| {
        crate::ApiError::new(
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            "invalid",
            "receive must be auto, ask or hide",
        )
    })
}

/// How a linked person's sessions reach the caller (issue #19); `null`: the default.
///
/// # Errors
/// Not the caller's entry, not linked, or an unknown word.
pub async fn set_receive(
    s: &ApiState,
    a: Actor,
    id: &str,
    b: ReceiveDto,
) -> ApiResult<CompanionDto> {
    let choice = b.receive.as_deref().map(receive_word).transpose()?;
    let c = s
        .app
        .set_receive(a, parse_id(id, CompanionId)?, choice)
        .await?;
    Ok(dto::companion(&c))
}

/// The caller's default for sessions of linked people (issue #19).
///
/// # Errors
/// An unknown word.
pub async fn set_receive_default(
    s: &ApiState,
    a: Actor,
    b: ReceiveDefaultDto,
) -> ApiResult<UserDto> {
    let choice = receive_word(&b.receive_default)?;
    Ok(dto::user(&s.app.set_receive_default(a, choice).await?))
}

/// Take back an automatic copy in the caller's log (the inbox Undo, issue #19).
///
/// # Errors
/// Another person's session, or not a copy.
pub async fn undo_copy(s: &ApiState, a: Actor, id: &str) -> ApiResult<()> {
    Ok(s.app.undo_copy(a, parse_id(id, SessionId)?).await?)
}

/// The caller's open offers of earlier sessions (issue #19).
///
/// # Errors
/// Storage errors.
pub async fn offers(s: &ApiState, a: Actor) -> ApiResult<Vec<ShareOfferDto>> {
    let zone = app::time_zone::zone_of(&s.app.user(a.user_id).await?);
    let mut out = Vec::new();
    for o in s.app.share_offers(a).await? {
        let mut sessions = Vec::with_capacity(o.sessions.len());
        // the items in one read (R3-07)
        let ids: Vec<domain::ids::ItemId> = o.sessions.iter().map(|x| x.item_id).collect();
        let items: std::collections::HashMap<domain::ids::ItemId, domain::catalog::CatalogItem> = s
            .app
            .repos
            .catalog
            .get_many(&ids)
            .await
            .map_err(app::AppError::from)?
            .into_iter()
            .map(|i| (i.id, i))
            .collect();
        let titles = s.app.reader_titles(a.user_id, ids.iter().copied()).await?;
        for x in &o.sessions {
            let Some(item) = items.get(&x.item_id).cloned() else {
                continue;
            };
            sessions.push(OfferedSessionDto {
                id: x.id.0.to_string(),
                item_id: x.item_id.0.to_string(),
                title: titles.get(&x.item_id).cloned().unwrap_or(item.title),
                kind: item.kind.to_string(),
                started_at: x.started_at.wire(),
                local_day: app::time_zone::local_day(x.started_at, &zone),
            });
        }
        out.push(ShareOfferDto {
            sharer_id: o.sharer.0.to_string(),
            sharer_name: o.name,
            sessions,
        });
    }
    Ok(out)
}

/// Answer an offer: copy the listed sessions (empty: dismiss it).
///
/// # Errors
/// Bad ids, storage errors.
pub async fn answer_offer(
    s: &ApiState,
    a: Actor,
    sharer: &str,
    b: OfferAnswerDto,
) -> ApiResult<Vec<LoggedSessionDto>> {
    let ids = b
        .sessions
        .iter()
        .map(|x| parse_id(x, SessionId))
        .collect::<Result<Vec<_>, _>>()?;
    let copies = s
        .app
        .answer_share_offer(a, parse_id(sharer, domain::ids::UserId)?, &ids)
        .await?;
    let mut out = Vec::with_capacity(copies.len());
    for c in &copies {
        out.push(session_dto(s, a, c).await?);
    }
    Ok(out)
}

/// # Errors
/// Not addressed to the caller or no longer pending.
pub async fn decline_link(s: &ApiState, a: Actor, id: &str) -> ApiResult<()> {
    Ok(s.app.decline_link(a, parse_id(id, LinkRequestId)?).await?)
}

/// Demote: end the link; the companion keeps a snapshot, history is unchanged.
///
/// # Errors
/// Neither owner nor linked user, or the self-companion.
pub async fn unlink(s: &ApiState, a: Actor, id: &str) -> ApiResult<CompanionDto> {
    let c = s
        .app
        .unlink_companion(a, parse_id(id, CompanionId)?)
        .await?;
    Ok(dto::companion(&c))
}

/// Merge the duplicate `remove` into `keep`.
///
/// # Errors
/// Not owned or a merge rule is violated.
pub async fn merge(s: &ApiState, a: Actor, keep: &str, remove: &str) -> ApiResult<CompanionDto> {
    let c = s
        .app
        .merge_companions(
            a,
            parse_id(keep, CompanionId)?,
            parse_id(remove, CompanionId)?,
        )
        .await?;
    Ok(dto::companion(&c))
}

/// Promote a companion: a single-use invite to create the account that it stands for.
///
/// # Errors
/// Not the owner, or a self, merged or linked companion.
pub async fn invite(
    s: &ApiState,
    a: Actor,
    id: &str,
    email: Option<String>,
) -> ApiResult<InviteDto> {
    let email = email
        .map(|e| e.trim().to_string())
        .filter(|e| !e.is_empty());
    let (invite, token) = s
        .app
        .promote_companion(a, parse_id(id, CompanionId)?, email)
        .await?;
    Ok(InviteDto {
        id: invite.id.0.to_string(),
        path: invite_path(&token),
        token,
        expires_at: invite.expires_at.wire(),
    })
}

async fn session_dto(s: &ApiState, a: Actor, session: &Session) -> ApiResult<LoggedSessionDto> {
    let names = s.app.participant_names(a, session.id).await?;
    let item = s
        .app
        .title_for(a.user_id, s.app.catalog_item(session.item_id).await?)
        .await?;
    let owner_name = s.app.user(session.owner).await?.display_name;
    Ok(LoggedSessionDto {
        id: session.id.0.to_string(),
        item_id: session.item_id.0.to_string(),
        item_title: item.title,
        owner_name,
        mine: session.owner == a.user_id,
        started_at: session.started_at.wire(),
        participants: session
            .participants
            .iter()
            .zip(names)
            .map(|(p, (name, is_me))| ParticipantDto {
                companion_id: p.companion_id.0.to_string(),
                name,
                is_me,
                score: p.score,
                winner: p.winner,
            })
            .collect(),
        progress: session
            .progress
            .as_ref()
            .and_then(|p| serde_json::to_value(p).ok()),
        event_id: session.event_id.map(|e| e.0.to_string()),
        copied_from: session.copied_from.map(|c| c.0.to_string()),
        automatic: session.copied_from.is_some() && !session.copy_kept,
    })
}

/// Sessions the caller logged, newest first.
///
/// # Errors
/// Storage errors.
pub async fn my_sessions(s: &ApiState, a: Actor) -> ApiResult<Vec<LoggedSessionDto>> {
    let mut out = Vec::new();
    for x in s.app.my_sessions(a).await? {
        out.push(session_dto(s, a, &x).await?);
    }
    Ok(out)
}

/// Sessions of other users the caller took part in (read-only).
///
/// # Errors
/// Storage errors.
pub async fn shared_sessions(s: &ApiState, a: Actor) -> ApiResult<Vec<LoggedSessionDto>> {
    let mut out = Vec::new();
    for x in s.app.shared_sessions(a).await? {
        out.push(session_dto(s, a, &x).await?);
    }
    Ok(out)
}

/// "Copy to my log" (idempotent).
///
/// # Errors
/// Not shared with the caller, or the caller's own session.
pub async fn claim(s: &ApiState, a: Actor, id: &str) -> ApiResult<LoggedSessionDto> {
    let copy = s.app.claim_session(a, parse_id(id, SessionId)?).await?;
    session_dto(s, a, &copy).await
}

/// # Errors
/// Storage errors.
pub async fn set_privacy(s: &ApiState, a: Actor, p: PrivacyDto) -> ApiResult<UserDto> {
    Ok(dto::user(&s.app.set_privacy(a, p.share_sessions).await?))
}

/// The caller's language; only locales with built-in texts (`None`: automatic, DEC-201).
///
/// # Errors
/// `invalid` for an unsupported locale; storage errors.
pub async fn set_locale(s: &ApiState, a: Actor, b: LocaleDto) -> ApiResult<UserDto> {
    if let Some(l) = &b.locale
        && !notify::template::LOCALES.contains(&l.as_str())
    {
        return Err(crate::error::ApiError::new(
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            "invalid",
            format!("locale: {l} is not supported"),
        ));
    }
    Ok(dto::user(&s.app.set_locale(a, b.locale).await?))
}

/// Share a list by link (a new link revokes the previous one).
///
/// # Errors
/// Unknown list or not the owner.
pub async fn share_list(s: &ApiState, a: Actor, id: &str) -> ApiResult<ShareLinkDto> {
    let token = s.app.share_list(a, parse_id(id, ListId)?).await?;
    Ok(ShareLinkDto {
        path: shared_list_path(&token),
        token,
    })
}

/// A link-shared list, readable without an account.
///
/// # Errors
/// Unknown or revoked token.
pub async fn shared_list(s: &ApiState, token: &str) -> ApiResult<SharedListDto> {
    let list = s.app.list_by_token(token).await?;
    let owner_name = s.app.user(list.owner).await?.display_name;
    let mut items = Vec::with_capacity(list.items.len());
    for i in &list.items {
        // a shared page is read in its owner's title language (L5)
        let item = s
            .app
            .title_for(list.owner, s.app.catalog_item(i.item_id).await?)
            .await?;
        items.push(dto::item(s, &item).await);
    }
    Ok(SharedListDto {
        optional: list.items.iter().map(|i| i.optional).collect(),
        numbered: list.numbered,
        name: list.name,
        description: list.description,
        owner_name,
        items,
    })
}

/// Set the caller's time zone (DEC-239): an IANA name, or `null` for the default (UTC).
///
/// # Errors
/// `invalid_time_zone` for a name the tz database does not know.
pub async fn set_time_zone(
    s: &ApiState,
    a: Actor,
    b: contracts::TimeZoneDto,
) -> ApiResult<UserDto> {
    let zone = match b.time_zone.as_deref().filter(|z| !z.is_empty()) {
        Some(name) => Some(app::time_zone::parse_zone(name).ok_or_else(|| {
            crate::error::ApiError::new(
                axum::http::StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_time_zone",
                format!("`{name}` is no IANA time zone (for example Europe/Berlin)"),
            )
        })?),
        None => None,
    };
    Ok(dto::user(&s.app.set_time_zone(a, zone).await?))
}

/// Use a one-time reset link (addendum-1 3.3): sets the password and ends every session.
///
/// # Errors
/// The password rules, `reset_link_invalid` for an unknown, used or expired token.
pub async fn reset_password(s: &ApiState, b: contracts::ResetPasswordDto) -> ApiResult<()> {
    match s.auth.reset_password(&b.token, &b.password).await? {
        Some(_) => Ok(()),
        None => Err(crate::error::ApiError::new(
            axum::http::StatusCode::NOT_FOUND,
            "reset_link_invalid",
            "this reset link is unknown, used or expired; ask your admin for a new one",
        )),
    }
}

#[cfg(test)]
mod content_language_tests {
    /// The settings page offers exactly the languages the episode job can ask for.
    #[test]
    fn the_offered_languages_are_the_domain_list() {
        let domain: Vec<&str> = domain::language::CONTENT_LANGUAGES
            .iter()
            .map(|(c, _)| *c)
            .collect();
        assert_eq!(contracts::CONTENT_LANGUAGES, domain.as_slice());
    }
}
