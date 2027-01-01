# Changelog

All notable changes of each release are listed here, newest first. The format is based on
[Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/); version numbers follow
[Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html). Each release also has
release notes with its upgrade steps in the documentation
(`docs/modules/ROOT/pages/releases/`), and `operations.adoc` describes the routine upgrade.

Every change that is merged after v1 adds its line under "Unreleased" in the same commit.

## [Unreleased]

## [1.2.0] - 2027-01-01

A minor release (GitLab milestone 1.2.0): connected Audiobookshelf and Jellyfin servers and
a TV Time import (#25, #36, #41, #42), podcast sync for AntennaPod (#37), titles in each
person's language, finding a show by another title and the language of each view (#12, #17,
#22), lists with an order, Coming up, a calendar feed and suggestions (#29, #30, #39), tasks
in the admin panel and the backfill of older sessions (#34, #43), personal access tokens
(#38), the complete personal archive in the export (#40), score sheets and campaigns for
board games (#28), maintenance mode (#23) and background jobs that are safe to run twice
(#32). Seven database migrations, 0005 to 0011, all additive; the search index is rebuilt
once after the upgrade.

### Added

- Connected servers in Settings > Integrations (#36, #42, DEC-940): each person connects
  their own Audiobookshelf or Jellyfin server with its address and an API key. The key is
  tested with one read, stored encrypted (secrets registry) and never shown again; a
  connection can be paused, synced now or removed (what it recorded stays). A server in a
  home network works only when the operator lists it in `outbound.allow_private_hosts`;
  redirects are not followed; problems are named by category. REST: `GET`/`POST
  /connections`, `DELETE /connections/{id}`, `POST /connections/{id}/pause|sync|history`,
  `POST /connections/{id}/waiting/match|add|ignore`. Migration 0006.
- Audiobookshelf (#36, DEC-941): polled every 15 minutes; audiobook positions and finishes
  are recorded with Audiobookshelf's own dates, "Listen again" starts only after about ten
  minutes of listening past a finish; books are found by ISBN or ASIN, the others wait on
  the connection's list with Find it, Add by hand and Ignore. No covers, ebooks or podcasts
  are read (DEC-938).
- "Bring in your history" for Audiobookshelf and Jellyfin: a preview on the imports page
  first, then the real run (formats `audiobookshelf-json`, `jellyfin-json`, DEC-942).
- Jellyfin (#25, DEC-943): a ready template for the Webhook plugin in Settings >
  Integrations; the watched webhook takes an optional `episode_ids`, and an episode without
  series ids finds its show by title in the person's library.
- TV Time import (#41, DEC-944): the data export zip (or one of its CSV files) with a
  preview; watched episodes per show by TVDB id, followed shows as Planned, rows without an
  id on the unmatched list. The format comes from public descriptions; a real export must
  confirm it.
- The notification `integration.connection_refused` when a connected server refuses the key.
- Titles in other languages (L5, DEC-953): the refresh of a show or movie now also keeps its
  titles in the 41 title languages and its alternative titles (TMDB in the same request,
  TheTVDB with the extended record). Migration 0007.
- Season names and other titles are searchable (#12, DEC-954): "Haus des Geldes" finds
  "Money Heist", "Indigo League" finds Pokemon and offers its season 1. After the upgrade run
  `cli reindex` once.
- Titles per reader (L5, DEC-955): each person sees shows and movies in their "Language for
  titles and names" where the source has it: item page, library (also sorted A to Z by it),
  Home, History, lists, the palette and the notices of shared sessions. The palette now asks
  the sources in that language too.
- Your own "also known as" titles on an item, optionally for a season (#12, DEC-956): private,
  and the palette finds the item by them. REST `POST`/`DELETE /items/{id}/titles`.
- A "Language" field on each logged view (#22, DEC-957), filled with the language of your last
  view of the item: History says "..., in German", the item page "Watched in German, English",
  Stats has a "By language" table. Counting does not change. The library export writes the
  language inside each history step; REST `language` on progress (optional).
- Admin > Instance "Language of this instance" (#17, DEC-958): any of the 41 title languages;
  it applies at once, titles are fetched in it, pages and mails use it for people without a
  language when the app has texts in it (English, German), else the brand's language.
- Lists with an order (#29, DEC-959): a list can be "numbered" (a watch, reading or play
  order) and shows each reader "You: 3 of 7 done, next: ..."; an item can be marked
  "optional". "Add to my library" is a checklist: every item is ticked but the optional
  ones and those in your library, and the ticked ones are added as Planned. "Save to my lists"
  makes your own copy that remembers its original; while you can read the original, the
  copy's page shows what the original added or removed since, to tick and take. "Export
  list" and "Import list" use a small JSON file (`list-export` version 1: source ids and
  titles); rows that match nothing stay on the list to be found by hand. REST:
  `PATCH /lists/{id}` (`numbered`),
  `PUT /lists/{id}/items/{item}/optional`, `POST /lists/{id}/library` (`item_ids`),
  `POST /lists/{id}/copy`, `POST /lists/{id}/take`, `GET /lists/{id}/export`,
  `POST /lists/import`, `DELETE /lists/{id}/unresolved/{index}`, and the same for link-shared
  lists under `/shared/lists/{token}/`. Migration 0008.
- Film series (#29, DEC-960): a movie of a TMDB collection says "Part of ..." on its page with
  "Make a list of this series": a numbered list of its films in release order, films not out
  yet last. REST `POST /items/{id}/series-list`.
- Coming up (#30, DEC-961): a block on Home (the next 7 days) and an Upcoming page (90 days,
  by week, filter by kind) with the episodes, new seasons and release dates of everything in
  your library that is not Dropped and of the items of your own lists. Shows still airing and
  movies not out yet are refreshed about once a week. REST `GET /upcoming`.
- Release notices (#30, DEC-962): "new episode" lands in your inbox for shows In progress,
  Planned or Paused, one notice per show and day ("8 new episodes of ..."), on for everybody
  unless you turn it off on the Upcoming page; "item released" and "release date changed"
  for those who subscribe to them. REST `PUT /upcoming/episode-notices`.
- Calendar feed (#39, DEC-963): a secret iCalendar address of your Upcoming page to subscribe
  to in a calendar app (no sign-in needed for the feed); a new address replaces the old one,
  and it can be turned off. REST `POST`/`DELETE /calendar-feed`, `GET /calendar/{token}.ics`.
- For you (#30, DEC-964): "Next in order" (the next part of a numbered list you started) and
  "Because you rated ..." (TMDB recommendations for your movies and shows rated 7/10 or more,
  fetched in the background with the title's id only), with "Add as Planned" and "Not
  interested"; a page in the account menu and three rows on Home. REST `GET /for-you`,
  `POST`/`DELETE /for-you/{item}/dismissed`.
- Podcast sync for AntennaPod (#37, DEC-939, DEC-965..968): this server answers the part of the
  gpodder.net API AntennaPod uses (`/api/2`: login and logout, devices, subscriptions, episode
  actions). Settings > Integrations has a "Podcast sync (AntennaPod)" card with the server
  address and user name to enter and device passwords (shown once, revocable, audited; the
  account password never works). Subscriptions are matched to podcasts through Podcast Index
  by feed address; one never played becomes Planned when it is not in your library, an
  unsubscribe changes nothing; feeds without a match wait on the card with Find it and Ignore.
  A play at 90 % or two minutes before the end logs the episode once, dated by the app;
  podcast episodes are fetched from the feed into the episode tables with numbers that never
  change. Your other devices get the plays back. Rate limited, throttled like sign-ins, and
  uploads wait during maintenance mode. The reverse proxy must pass `/api/2/`. REST:
  `GET /podcast-sync`, `POST /podcast-sync/passwords`, `DELETE /podcast-sync/passwords/{id}`,
  `POST /podcast-sync/feeds/match|ignore`, `POST /podcast-sync/episodes/ignore`. Migration
  0009.
- Admin > Tasks (#34, DEC-969, DEC-970): the six repair commands of `cli` (refresh failed
  titles, refresh one source, match books, match editions, orphaned sessions, rebuild the
  search index) as tasks in the panel. A dry run is free and also runs in maintenance mode;
  its run page offers the apply for 24 hours, which asks for the password again (and the dry
  run's number for the two that delete or empty something) and is refused in maintenance
  mode. One run at a time on the instance, panel and `cli` alike (`--force` ends a stuck run
  from the shell); a run page with progress, log (titles, no member names), result, the
  refreshes it queued, and cancel. Audit rows `task.started`, `task.finished`,
  `task.cancelled` (and `task.forced`), from the shell too; runs are kept 90 days. REST:
  `GET /admin/tasks`, `POST /admin/tasks/{task}/dry-run`, `POST /admin/tasks/{task}/apply`,
  `GET /admin/tasks/runs/{id}`, `POST /admin/tasks/runs/{id}/cancel`. Migration 0010.
- Fill in older sessions (#43, DEC-971): a seventh task on Admin > Tasks and `cli sessions
  backfill [--apply]` (a dry run unless asked) record, once, the step and the view of sessions
  "watched with" people from before 1.1.0, the play event of older plays, and the origin of
  copies made with "Copy to my log" by 1.0, only where the pair is exact (the derived session
  and copy ids), never by date or title. What stays without a step is listed with its reason
  (undone view, 1.0 copy without a view of its own, no view). Running it again fills nothing.
- Personal access tokens (#38, DEC-972): Settings > Integrations > "Access tokens" makes named
  keys for scripts, dashboards and apps (with the password again, like other credentials),
  read only or read and write, optionally expiring in 30, 90 or 365 days; the value starts
  with `pat_`, is shown once and only its hash is kept; each row says when it was last used
  and revokes it. A token is sent as `Authorization: Bearer` on the REST API and acts as its
  person (as a member, never as an admin, own data only); admin, account and credential
  routes, server functions and pages refuse it. 120 calls a minute per token; audit rows
  `token.created` and `token.revoked`. REST: `GET`/`POST /access-tokens`,
  `DELETE /access-tokens/{id}`. Migration 0010.
- The complete personal archive in the export (#40, R2, DEC-973): the JSON Lines export
  writes `library-export` version 2 with the person's tags and review on each entry row, and
  one line per People entry (by name), goal, list (in its order, with notes and optional
  parts) and session (who played by People name or `"self"`, scores, winner, rank, team,
  duration, place, co-op result, the step of a view "watched with" and its view; `sheet` kept
  for score sheets). History entries carry their `event_id`; a play is written once, as its
  session. The import of version 2 finds people by name (trimmed, without case, the oldest of
  several) and creates the missing ones only when the person ticks "Create the missing
  people" in the preview (`create_people=true` on `POST /imports` and
  `POST /imports/{id}/run`; a retry keeps the choice); without it the names are reported and
  left out of the sessions. Sessions are keyed by their exported id, so a second import adds
  nothing; imported sessions are never delivered to linked people. The preview and the result
  say what the archive part holds and did. Version rule: a reader refuses a newer version as
  a whole ("written by a newer version, upgrade first") and, from version 2 on, ignores keys
  and record types it does not know; version 1 files import as before.
- Score sheets (#28, DEC-952, DEC-976, DEC-977, DEC-979): a board game can have score sheets,
  shared with everybody on the instance and changed by their maker and admins. A sheet lays
  out its fields as a list or as a grid of rows and columns with sums per row and column,
  per player or for the whole table (co-op), with number, count times points, yes/no times
  points, info (stats only) and formula fields, optional modules a play ticks, and labels in
  several languages with a default language. Formulas are our own small language (`max(length
  - 2, 0)`, `if(all_done, 10, 0)`, comparisons, rounding); a cycle is refused when the sheet
  is saved. A play scored with a sheet stores its values; the server computes the totals
  into the players' scores and the winners by the sheet's rule, so the win rate and the
  Plays tab keep working. A version a play used is frozen; a change becomes the next
  version. Migration 0011.
- Score sheets in the app (#28, DEC-981, DEC-982): the builder (`/sheets/new?item=`,
  `/sheets/{id}`) with rows, columns, modules, fields, labels per language, the sheet as JSON
  and a live preview; "Score sheet" in the play dialog of a board game; on the Plays tab the
  game's sheets, "Records with ..." per sheet (best and average per field, per game group) and
  "Score a logged play with a sheet" (its totals replace the plain scores after a confirm).
  Plays copied to linked people carry the sheet, their own values and the stored totals. The
  sheet file (`score-sheet` version 1, CC0) is downloaded by its maker and admins and imported
  on any instance; the archive export (version 2) adds `score_sheet` records and each
  session's `sheet`. REST: `GET /items/{id}/score-sheets`, `POST /score-sheets`,
  `GET`/`PUT`/`DELETE /score-sheets/{id}`, `POST /score-sheets/{id}/restore`,
  `POST /score-sheets/{id}/copy`, `GET /score-sheets/{id}/file`, `POST /score-sheets/import`,
  `POST /sessions/{id}/sheet`, `GET /items/{id}/score-sheet-stats`; `sheet` on
  `POST /items/{id}/plays`. An example sheet file is in the user guide.
- Campaigns (#28 part 2, DEC-978, DEC-980, DEC-983, DEC-984): a campaign sheet of generic
  blocks (a ladder from results to steps that logs the game numbers per row, a track of
  stations joined by paths of steps where the group places each play's steps freely, with
  step rewards and unlocks, a checklist of achievements that may unlock too), followed by one
  game group from a start date, several side by side; its state is computed from the group's
  plays and the steps placed (undo moves back); the play dialog fills in the game number and the
  unlocked modules; the campaign page shows the ladder, the track, the checklist and the
  plays. REST: `GET /items/{id}/campaigns`, `POST /campaigns`, `GET`/`PATCH`/`DELETE
  /campaigns/{id}`.
- Maintenance mode before an upgrade or a backup (#23, DEC-929): `cli maintenance on
  [--note <text>] [--wait] | off | status` or the switch in Admin > Instance (fresh proof,
  audited). While it is on, no background job starts, every change is refused with `503`
  and `Retry-After` (REST, server functions, the sync push, the watched webhook), pages can
  be read and people can sign in; every page shows a notice, a one-click log waits in the
  browser and is sent afterwards, and Admin > Overview has an attention row. It survives a
  restart, so a new version starts in it. Operations > Upgrade switches it on before the
  dump and off after the check. REST: `GET` and `PUT /admin/maintenance`; the admin overview
  carries `maintenance`. Migration 0005.
- CI: a scheduled job scans the pinned database, search and storage images and the
  application image for known vulnerabilities (Trivy) and fails on a critical one with a fix;
  it runs only from a pipeline schedule with `SCAN_IMAGES=1`, never on a push or merge
  request, and never blocks; a scheduled pipeline runs no other job (DEC-934 follow-up,
  DEC-974). Operations > Image scan says how to set up the schedule and what to do with a
  finding.

### Changed

- CI: the test databases log lock waits, the browser-test job also slow statements,
  checkpoints and I/O pressure; the two big build jobs (`leptos-build`, `docker-image`) no
  longer run at the same time on the shared runner (#33, DEC-927).
- Time zones come from the tz database built into the release (jiff) instead of chrono-tz,
  so local days, statistics buckets, goals, quiet hours and digest times no longer depend
  on the container image; tests pin the rules across clock changes, and timestamps on the
  REST API keep their spelling (#31 part 1, DEC-931). The chrono-tz advisory exception is
  gone; chrono's stays while sign-in through an identity provider needs it.
- The messages of a page read outside their provider now name the line that read them in
  the panic (the one server panic of #49 named only the reader); a test renders every page
  while browsers leave mid-stream. The cause of #49 was not found (DEC-975).
- CI and `cargo xtask` refuse a `Cargo.lock` that needs an update (`--locked`), so the
  tagged tree is the one that was built (DEC-987).

### Fixed

- Background jobs are safe to run twice (a job runs again when its worker is slow or
  crashed): the daily usage summary is logged once per day and catches up on days the worker
  was down; the nightly re-encryption writes its audit row only when it moved a value; two
  runs of one import no longer both work through the file (the second waits and finishes
  what is left); a refresh run twice no longer pins a cover for ever. Migration 0005 (#32,
  DEC-928).
- Episode names: a show whose source cannot answer (switched off, without its key, or the
  show is gone there) is asked about after 6 hours, then 12, up to once a month, instead of
  every hour at the head of the sweep, so it no longer keeps other shows from getting their
  names (code review round 3, R3-02 part 2, DEC-930, migration 0005).

## [1.1.1] - 2026-12-26

A patch release: newer database and search images after a container scan of 1.1.0. No
database migration; the search index is rebuilt once (release notes, upgrade steps).

### Security

- The compose file and CI use `postgres:18.7-alpine` (was 18.6) and
  `getmeili/meilisearch:v1.60.2` (was v1.56.1): the old images carried known
  vulnerabilities in their system libraries (Go standard library, krb5, zlib, busybox,
  OpenSSL, libxml2, libxslt) and in PostgreSQL 18.6 (DEC-934).

## [1.1.0] - 2026-12-25

A minor release (GitLab milestone 1.1.0): book editions (#20), episode names in each
person's language and how often each item and episode was gone through (#10, #11, #14),
sharing with linked people (#13, #15, #19), the version and an About page (#18), a corrected
year and title for items from a source (#16) and feedback for "Copy to my log" (#35), plus
security updates of libraries. Three database migrations, 0002, 0003 and 0004, all additive.

### Added

- Sessions with linked people arrive in their log by themselves (#19, DEC-896, DEC-900..905):
  when you log a play or "watched with" a linked person, they get it with the full step (the
  episode, the page, the finish, the play with their own score), the item in their library,
  and an inbox notice with Undo. A copy follows when you undo the original (within the 24
  hours of Undo; sessions cannot be deleted, DEC-915), unless they changed it; the copies
  they made by hand always stay. A session now records the step it consumed and its view
  (migration 0004). A step they logged themselves within 3 hours of yours is not counted
  twice: the copy joins their view (DEC-913).
- How sessions of linked people reach you, per person on their page ("Their sessions with
  you": Add to my log automatically, Ask me, Don't show) and as a default in Settings >
  Privacy (#19, DEC-903); links from before the upgrade start on Ask me (DEC-912). The
  inbox notice of an automatic copy has Undo (DEC-901). After a late link (or a switch to
  automatic) the People page offers the earlier sessions once, to untick from (DEC-904).
- Accepting a link request adds the requester to your People, linked ("Add <name> to your
  people", ticked); links accepted one way show on People as "Linked with you, not in your
  people" with Add (#15, DEC-898).
- "Add people" on a logged view (a History row, the item page's History tab, "Watched
  with..." on a watched episode) adds people to that view without logging it again (#13,
  DEC-899).
- REST: `POST /people/linked/{user_id}`, `POST /progress/{event_id}/people`,
  `PUT /companions/{id}/receive`, `PUT /auth/me/receive`, `POST /sessions/{id}/undo-copy`,
  `GET /sharing/offers`, `POST /sharing/offers/{sharer_id}`; the accept of a link request
  takes an optional `{"add_to_people": bool}`; sessions carry `progress`, `event_id`,
  `copied_from` and `automatic`, the user `receive_default`, companions and people cards
  `receive`, inbox items `undo_copy`, the people page `one_way` and `offers` (DEC-907).
- A new member's "Language for titles and names" is the first browser language the sources
  offer: at sign-up, an accepted invite and the first sign-in through the identity provider;
  members who never chose one get it at their next sign-in; "Same as the app language" is a
  choice and stays. The app language stays automatic (DEC-908, DEC-917).
- The running version is shown under the account menu and on the You page, and a new About
  page (account menu) shows version and commit, source, release
  notes, documentation, how to report a security problem, the licence, the third-party
  licence notices (`/about/notices.txt`) and the data sources (#18, DEC-868). New optional
  brand fields `source_url`, `docs_url`, `release_notes_url`, `security_url`; new setting
  `server.notices_path`.
- "Edit details" also corrects the title and the year of an item a source answers for; the
  correction stays when the source updates the item, and "Use the source's title and year"
  gives it back to the source (#16, DEC-869).
- Book editions (#20, DEC-871..881): a book in your library can name the edition you read
  ("Edition: Collector's Edition, Hardcover, Bloomsbury YA 2019, 433 pages", or "Edition: not
  set - Choose"). The picker lists the readable editions Open Library knows, with filters for
  format and language and a box for an ISBN or a publisher, "Enter by hand" and "No specific
  edition". With an edition your page total is the edition's last numbered page (no
  estimate) and its cover is yours; "Change" corrects the edition's pages; the edition's
  year stands beside the first publication. Changing the edition while reading offers
  "Continue on page N" (the same share of the book), and that step counts no pages read.
  An ISBN search row is that edition, and adding it sets it.
- The export carries the edition of a book (an optional `edition` on a row, format version 1)
  and the import sets it again (#20, DEC-883). A 1.0 build refuses such a file.
- REST: `GET /items/{id}/editions`, `PUT /library/{item}/edition` and
  `PUT /editions/{id}/pages`; the entry, item and item page DTOs have optional edition
  fields (#20, DEC-884).
- `cli editions match [--apply]` sets the edition of every book entry that was added through
  its ISBN; without `--apply` it lists what it would set and the page totals that stay on
  the work (#20, DEC-885).
- Episode names (#10, DEC-887..891): episode rows read "5 - The Fog Bell", and the log dialog,
  the History, the next step and the toasts name the episode too ("Watched S1 E5 - The Fog
  Bell"). Each person reads the names in their own "Language for titles and names" (Settings
  > Account; any of 41 languages the sources offer, also one the app is not translated into;
  default the app language), else in the show's original language, else "Episode N". Names
  come from TMDB and TheTVDB, are fetched again within five months, and fill in for every
  show in a library within hours after the upgrade.
- "Find an episode" above the episode list finds episodes by a part of the name, by number
  or as "S2E5", across all seasons (#10).
- REST: `PUT /auth/me/content-language`; optional `title` on the item page's episodes,
  `episode_title` on activity rows and next steps, `content_language` on the user (#10).
- "Read again" and "Listen again" (#11, DEC-892): a Completed book, comic, manga, audiobook or
  album is gone through again from the beginning (action bar); its pages count in Stats,
  and finishing it counts once more ("Read 2 times, last on ...").
- Counts (#11, DEC-893): the library card and list row say "2x", "3x", ... for an item gone
  through more than once, an episode row "2x" for an episode seen more than once.
- "Earlier times (not logged)" on the History tab of an item (#14, DEC-893): times you went
  through it before you logged it here, 0 to 999; they add to the count ("Watched 4 times: 1
  logged, 3 earlier") and never to Stats, goals or the history.
- REST: `PUT /library/{item_id}/earlier-passes`; optional `earlier_passes` on the entry,
  `times` on library rows, `episode_views` on the item page; `{"type": "rewatch"}` and
  `{"type": "rewatch_stop"}` are accepted for paged and timed items (#11, #14).
- The export carries an entry's earlier times (an optional `earlier_passes` on a row and a last
  CSV column, format version 1) and the import sets them (#14, DEC-894). A 1.0 build refuses
  such a row.
- Database migration 0002: the tables `book_editions` and `book_edition_ids` and the column
  `library_entries.edition_id` (additive; existing entries keep no edition, #20).

### Fixed

- A Completed book, comic, manga, audiobook or album offers "Read again" / "Listen again" in
  the action bar instead of the page field and "Finished", which only set Completed again and
  counted nothing; the entry in the "..." menu moved there (#11, DEC-932).
- Security updates of two libraries: `lettre` 0.11.26 (RUSTSEC-2026-0665..0669: header and SMTP
  command injection through line breaks, a path traversal of its file transport, quadratic line
  ending conversion, predictable MIME boundaries on wasm) and `serde_json` 1.0.157
  (RUSTSEC-2026-0649, 0650, 0659); `serde` 1.0.230 and `ecdsa` 0.17.1 replace yanked versions.
- The notifications page no longer stops with "This page did not start properly" for a member
  who has people in People (DEC-906).
- Security updates of two libraries: `url` 2.5.9 (RUSTSEC-2026-0592, a stack overflow on nested
  `blob:` addresses) and `curve25519-dalek` 5.1.0 (RUSTSEC-2026-0620; its AVX-512 backend,
  which this build does not enable).
- "Finished" on a book could again stop after logging the last page on a slow host, without
  marking the book Completed (DEC-882).
- "Finished" on a book could stop after logging the last page, without marking the book
  Completed, when the page was slow to answer (DEC-870).
- "Copy to my log" on a shared row now turns the row into "In your log" and offers no second
  copy, also after a reload; the copy is with the person who logged it when you have them in
  People, with their score and result, and it is not shared back to them (#35, DEC-867).

## [1.0.1] - 2026-11-19

A patch release: nine fixes found in the first days of use (GitLab milestone 1.0.1, issues 1
to 9) and a security update of the mail library. No database migration.

### Added

- "Send a test" (Admin > Instance > Mail) writes one info line with the relay's answer when the
  relay took the message, such as its queue id, without addresses (#7, DEC-861).
- Sign-ins through the identity provider write an audit row `auth.provider_sign_in` with the
  username and the client address, like break-glass sign-ins (#8, DEC-862).
- The image carries the licence notices of its third-party parts (Rust crates, icons, fonts,
  Tailwind CSS) in `/usr/share/doc/app/THIRD-PARTY-NOTICES.txt`, generated at build time;
  the build and the CI job `notices` fail when they cannot be made (#9, DEC-855).

### Fixed

- Undo of a view logged "Watched with ..." also deletes its session with those people, so the
  person card and "History with ..." no longer count it; `cli sessions orphaned [--apply]`
  removes the sessions an earlier Undo left behind (#1, DEC-853).
- A click on a menu at the moment its page refreshes no longer stops the page with an error
  (DEC-865).
- Shows from TheTVDB list all their seasons and episodes: the connector reads the episode
  count and first air date of each season from the aired-order episode list; `cli
  refresh-source tvdb --apply` refreshes the shows in a library stored before (#3, DEC-854,
  DEC-864).
- People: "Merge with..." is offered only when there is another person to merge with, and Swap
  in the merge dialog is disabled until a person to keep is chosen (#2, DEC-856).
- With the language on "automatic", the sources are searched in the language the page shows
  (the browser's), not in the instance language; REST searches use the first language of
  `Accept-Language` (#4, DEC-858).
- Books from Open Library: one edition with a wrong date no longer sets the year; the year
  comes from the work's editions, leaving out impossible and lone outlier dates (#5, DEC-859).
- A notification is sent once even when two workers (or a lapsed job lease) run its delivery
  or digest: each run claims it first, and the delivery log shows "Sending" meanwhile (#6,
  DEC-860).

### Security

- lettre 0.11.24 for the mail it sends (notifications, test mail, password resets): fixes
  RUSTSEC-2026-0560 to RUSTSEC-2026-0565 (STARTTLS reply injection, dot-stuffing after a
  bare line ending, a panic on a blank EHLO line, quoted local parts and others; DEC-857).

## [1.0.0] - 2026-11-17

The first release: a home instance for one household, one web process behind a reverse
proxy with TLS, reachable from the internet. The documentation page "What v1 covers"
(`docs/modules/ROOT/pages/v1-scope.adoc`) is the full statement of scope; its "Limits to
know" and the known issues of the release notes (`releases/v1.0.0.adoc`) say what v1 does
not do yet.

### Added

- The container image is published to the project's GitLab registry: `main` and the short commit
  from the default branch, `X.Y.Z`, `X.Y` and `latest` from a release tag, `X.Y.Z-rc.N` from a
  candidate (DEC-843, DEC-846).
- Tracking of movies, shows, video games, podcasts, books and board games with a data source
  for each: TMDB for movies and shows (TheTVDB for shows when the instance has a key), IGDB
  for video games, Podcast Index for podcasts, Open Library for books, Wikidata for board
  games (once the admin has entered the operator contact).
- The kinds anime, manga, comic, audiobook, music and visual novel without a source:
  statuses, progress, lists, statistics and sharing work for them; items get in by hand or
  with an import file.
- Adding a title by hand in every kind that is turned on, from the last row of the search,
  with "Already here" for titles of that kind the instance has; "Edit details" (title, year,
  picture address) for items no source answers for.
- Library with statuses, ratings, notes and reviews; progress by episode, page, position or
  play; rewatch runs; game sessions with players, scores, winner, co-op result and duration.
- History by day and year in the member's time zone; statistics by kind and year; yearly
  goals; lists that hold items of every kind and can be shared.
- People: an address book of companions, link requests and invitations, game groups;
  linked accounts see the sessions they took part in.
- Import from Trakt (its JSON files), from the legacy JSON export and from this
  application's own format (CSV or JSON Lines); export of the library in that format.
- Notifications in an inbox, with copies by e-mail, ntfy, Gotify, Discord, Matrix, Apprise
  or webhook.
- Integrations: a watched webhook for media servers and scripts, and a REST API.
- Accounts: several users per instance, invitations, two-factor sign-in (TOTP with recovery
  codes), single sign-on with OpenID Connect, an admin area.
- Light and dark theme, English and German, built to WCAG 2.2 AA and usable from the
  keyboard.
- White-label: name, colours, font and wording from a brand directory.
- Operation: a container image with the admin CLI (`cli migrate --dry-run`, `cli reindex`,
  key rotation, storage report), a compose file without default passwords that publishes on
  loopback, backup and restore with a rehearsal beside the live instance, a storage budget
  for pictures and cached responses, Postgres or Meilisearch search.

### Fixed before the release

Found while the release candidate was checked on a production host and on the CI runner.

- Settings > Privacy: the "Linked participants see the sessions I log" switch says "Saved." once
  the server has the change; a save that fails puts the switch back and says so (DEC-848).
- Background jobs: a worker whose job lease lapsed can no longer overwrite the state of the
  worker that took the job over; jobs stay at-least-once (DEC-844).
- Data sources: a source the admin switched off showed as working to members, and the search
  footer then left out that its kind group has no source (DEC-850).

### Security

- Security headers and a content security policy that allows the cover hosts of the data
  sources; sign-in throttling per account and client address; outbound requests confined to
  the hosts of the data sources (private addresses only where allowed); time limits for
  request heads and bodies; secrets at rest encrypted with a key file kept outside the blob
  directory, with an admin reminder until its backup is confirmed.
