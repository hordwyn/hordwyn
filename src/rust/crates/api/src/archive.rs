//! What the export of `library-export` version 2 writes besides the entry rows (#40): the
//! person's People by name, goals, tags and reviews per row, lists in their order, and
//! sessions with their players by People name.

use std::collections::{HashMap, HashSet};

use domain::companion::Companion;
use domain::ids::{CompanionId, ItemId};
use domain::list::Visibility;
use domain::progress::Progress;
use domain::time::WireTime as _;
use domain::user::Actor;
use importers::archive::{
    Archive, ArchiveGoal, ArchiveList, ArchiveListItem, ArchivePerson, ArchivePlayer,
    ArchiveReview, ArchiveSession, ArchiveSessionSheet, ArchiveSheet, ArchiveSheetVersion,
    EntryExtras,
};

use crate::ApiState;
use crate::error::ApiResult;

/// The name a session shows for a companion: merged ones by the entry they were merged into.
fn name_of(all: &HashMap<CompanionId, Companion>, id: CompanionId) -> Option<String> {
    let mut c = all.get(&id)?;
    for _ in 0..32 {
        match c.merged_into.and_then(|m| all.get(&m)) {
            Some(next) => c = next,
            None => break,
        }
    }
    Some(c.name.clone())
}

/// The archive of `a` around the entry rows `rows` (their `source_id` is the entry id).
///
/// # Errors
/// Storage errors.
pub(crate) async fn collect(
    s: &ApiState,
    a: Actor,
    rows: &[importers::ImportRow],
) -> ApiResult<Archive> {
    let library = s.app.library(a).await?;
    let entry_of: HashMap<ItemId, String> = library
        .iter()
        .map(|e| (e.item_id, e.id.0.to_string()))
        .collect();
    let mut people: Vec<ArchivePerson> = s
        .app
        .companions(a)
        .await?
        .into_iter()
        .filter(|c| !c.is_self)
        .map(|c| ArchivePerson {
            name: c.name,
            notes: c.notes,
        })
        .collect();
    people.sort_by(|x, y| x.name.cmp(&y.name));
    let mut goals: Vec<ArchiveGoal> = s
        .app
        .goals(a)
        .await?
        .into_iter()
        .map(|g| ArchiveGoal {
            year: g.goal.year,
            group: g.goal.group.map(|k| k.as_str().to_string()),
            metric: g.goal.metric.as_str().to_string(),
            target: g.goal.target,
        })
        .collect();
    goals.sort_by(|x, y| (x.year, &x.group, &x.metric).cmp(&(y.year, &y.group, &y.metric)));
    let sessions = sessions(s, a, rows, &entry_of).await?;
    let sheets = sheets_of(s, &sessions, &entry_of).await?;
    Ok(Archive {
        entries: entries(s, a, &library).await?,
        people,
        goals,
        lists: lists(s, a, &entry_of).await?,
        sheets,
        sessions,
    })
}

/// Tags and review per entry row, by its `source_id`.
async fn entries(
    s: &ApiState,
    a: Actor,
    library: &[domain::library::LibraryEntry],
) -> ApiResult<std::collections::BTreeMap<String, EntryExtras>> {
    let repos = &s.app.repos;
    let ids: Vec<_> = library.iter().map(|e| e.id).collect();
    let mut tags: HashMap<String, Vec<String>> = HashMap::new();
    for (entry, tag) in repos
        .library
        .tags_of(&ids)
        .await
        .map_err(app::AppError::from)?
    {
        tags.entry(entry.0.to_string()).or_default().push(tag);
    }
    let mut out = std::collections::BTreeMap::new();
    for e in library {
        let id = e.id.0.to_string();
        let review = repos
            .reviews
            .get(a.user_id, e.item_id)
            .await
            .map_err(app::AppError::from)?
            .map(|r| ArchiveReview {
                body: r.body,
                contains_spoilers: r.contains_spoilers,
                visibility: Some(
                    match r.visibility {
                        Visibility::Instance => "instance",
                        _ => "private",
                    }
                    .into(),
                ),
            });
        let extras = EntryExtras {
            tags: tags.remove(&id).unwrap_or_default(),
            review,
        };
        if !extras.is_empty() {
            out.insert(id, extras);
        }
    }
    Ok(out)
}

/// The lists in their order, each item with its entry row when it is in the library.
async fn lists(
    s: &ApiState,
    a: Actor,
    entry_of: &HashMap<ItemId, String>,
) -> ApiResult<Vec<ArchiveList>> {
    let mut out = Vec::new();
    for l in s.app.lists(a).await? {
        let mut items = Vec::with_capacity(l.items.len() + l.unresolved.len());
        for i in &l.items {
            let Ok(item) = s.app.catalog_item(i.item_id).await else {
                continue;
            };
            items.push(ArchiveListItem {
                entry: entry_of.get(&i.item_id).cloned(),
                item: domain::list::ListFileItem {
                    ids: item
                        .external_ids
                        .iter()
                        .map(|e| format!("{}:{}", e.namespace, e.value))
                        .collect(),
                    kind: item.kind.to_string(),
                    title: item.title.clone(),
                    year: item.year,
                    note: i.note.clone(),
                    optional: i.optional,
                },
            });
        }
        items.extend(l.unresolved.iter().map(|u| ArchiveListItem {
            entry: None,
            item: domain::list::ListFileItem {
                ids: u.ids.clone(),
                kind: u.kind.clone(),
                title: u.title.clone(),
                year: u.year,
                note: u.note.clone(),
                optional: u.optional,
            },
        }));
        out.push(ArchiveList {
            name: l.name,
            description: l.description,
            numbered: l.numbered,
            items,
        });
    }
    Ok(out)
}

/// The sessions of items in the library, players by People name; a view names its history
/// entry by the event id.
async fn sessions(
    s: &ApiState,
    a: Actor,
    rows: &[importers::ImportRow],
    entry_of: &HashMap<ItemId, String>,
) -> ApiResult<Vec<ArchiveSession>> {
    let repos = &s.app.repos;
    // every People entry, merged and removed ones too: a session may name them
    let all: HashMap<CompanionId, Companion> = repos
        .companions
        .by_owner(a.user_id)
        .await
        .map_err(app::AppError::from)?
        .into_iter()
        .map(|c| (c.id, c))
        .collect();
    let mut out = Vec::new();
    let events: HashSet<&str> = rows
        .iter()
        .flat_map(|r| r.history.iter())
        .filter_map(|h| h.event_id.as_deref())
        .collect();
    let me = s.app.user(a.user_id).await?.self_companion;
    let mut sessions = repos
        .sessions
        .by_owner(a.user_id)
        .await
        .map_err(app::AppError::from)?;
    sessions.sort_by_key(|x| (x.started_at, x.id.0));
    for session in sessions {
        let Some(entry) = entry_of.get(&session.item_id) else {
            continue;
        };
        let players = session
            .participants
            .iter()
            .map(|p| {
                let mine =
                    p.companion_id == me || all.get(&p.companion_id).is_some_and(|c| c.is_self);
                ArchivePlayer {
                    name: (!mine).then(|| name_of(&all, p.companion_id)).flatten(),
                    me: mine,
                    score: p.score,
                    winner: p.winner,
                    rank: p.rank,
                    team: p.team.clone(),
                    faction: p.faction.clone(),
                    starting_player: p.starting_player,
                    first_play: p.first_play,
                }
            })
            .collect();
        let event = session
            .event_id
            .map(|e| e.0.to_string())
            .filter(|e| events.contains(e.as_str()));
        out.push(ArchiveSession {
            id: session.id.0.to_string(),
            entry: entry.clone(),
            started_at: session.started_at.wire(),
            duration_minutes: session.duration_minutes,
            location: session.location,
            notes: session.notes,
            players,
            coop: session.coop_outcome.map(|c| c.as_str().to_string()),
            incomplete: session.incomplete,
            // a play is its own step: the import logs it from the session
            progress: session
                .progress
                .filter(|p| !matches!(p, Progress::Session { .. }))
                .and_then(|p| serde_json::to_value(p).ok()),
            event,
            sheet: session.sheet.as_ref().map(|x| {
                // players by their position in `players`
                let at = |k: &str| {
                    session
                        .participants
                        .iter()
                        .position(|p| p.companion_id.0.to_string() == k)
                        .map(|n| n.to_string())
                };
                let (inputs, scored) = domain::sheet::rekey(&x.inputs, &x.scored, at);
                serde_json::to_value(ArchiveSessionSheet {
                    sheet: x.sheet_id.0.to_string(),
                    version: x.version,
                    inputs: serde_json::to_value(inputs).unwrap_or_default(),
                    scored: serde_json::to_value(scored).unwrap_or_default(),
                })
                .unwrap_or_default()
            }),
        });
    }
    Ok(out)
}

/// The score sheets the sessions used (#28, DEC-982), with the versions used, each sheet
/// once, before the sessions in the file.
async fn sheets_of(
    s: &ApiState,
    sessions: &[ArchiveSession],
    entry_of: &HashMap<ItemId, String>,
) -> ApiResult<Vec<ArchiveSheet>> {
    let mut used: std::collections::BTreeMap<String, std::collections::BTreeSet<u32>> =
        std::collections::BTreeMap::new();
    for x in sessions.iter().filter_map(|x| x.sheet.as_ref()) {
        if let Ok(v) = serde_json::from_value::<ArchiveSessionSheet>(x.clone()) {
            used.entry(v.sheet).or_default().insert(v.version);
        }
    }
    let mut out = Vec::new();
    for (id, versions) in used {
        let Ok(uuid) = uuid::Uuid::parse_str(&id) else {
            continue;
        };
        let sheet_id = domain::ids::ScoreSheetId(uuid);
        let repos = &s.app.repos;
        let Some(sheet) = repos
            .sheets
            .sheet(sheet_id)
            .await
            .map_err(app::AppError::from)?
        else {
            continue;
        };
        let Some(entry) = entry_of.get(&sheet.item_id) else {
            continue;
        };
        let mut list = Vec::new();
        for v in versions {
            if let Some(x) = repos
                .sheets
                .version(sheet_id, v)
                .await
                .map_err(app::AppError::from)?
            {
                list.push(ArchiveSheetVersion {
                    version: v,
                    definition: serde_json::to_value(&x.definition).unwrap_or_default(),
                });
            }
        }
        out.push(ArchiveSheet {
            id,
            entry: entry.clone(),
            versions: list,
        });
    }
    Ok(out)
}
