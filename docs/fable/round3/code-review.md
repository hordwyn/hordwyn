# 1.1.0 code review, round 3 (2026-12-25)

Independent read-only review of release 1.1.0: book editions (migration 0002,
DEC-871..886), episode names and counts (0003, DEC-887..895) as they are on `main`, and
package C, sharing with linked people (0004, DEC-896..911), on `release/1.1.0-sharing` at
d525452 (merge base with `main`: 23e05f1). Nothing was built, started or run: every
statement rests on the files named. A finding is a reading of the code, so each one should
first be confirmed by the failing test proposed for it (rule: every fix comes with a test
that reproduces the finding).

Paths are relative to `src/rust/crates/` unless they start with `src/` or `docs/`. Line
numbers are those of `release/1.1.0-sharing` at d525452.

Severity: **must** = fix before the `v1.1.0` tag (a stated guarantee is broken);
**should** = a real defect or risk with a concrete scenario, fix in 1.1.0 or say why not;
**could** = rare, cosmetic, or a cheap hardening.

## 0. Summary

- **Counts: 1 must, 11 should, 13 could.**
- The one must is a privacy gap: an open offer of earlier sessions can still be answered
  (and the sessions copied) after the sharer switched "Share sessions" off (R3-01).
- The largest group of should findings is about sharing being written in several steps
  without a transaction or a way to repair a half-done step (R3-03, R3-04), and about cost
  that grows with the number of shared sessions (R3-07, R3-08).
- The episode-name job has a rule that makes a season due for ever once a language is no
  longer in use, and a sweep that can be starved by shows that cannot be fetched (R3-02).
- No data-loss risk was found in migrations 0002 to 0004: all three are additive, the
  release notes describe each one and the way back. The upgrade risks are behaviour, not
  data: existing links receive automatically from the upgrade on, and copies made by 1.0
  carry no origin (section 5, R3-13).
- What reads sound is listed in section 6, so nobody checks it twice.

## 1. Must

### R3-01 (must, privacy) An offer can be answered after sharing was switched off

- Evidence: `app/src/sharing.rs:549-581` (`answer_share_offer`) reads the offer and calls
  `offer_candidates` (`:476-509`); neither checks the sharer's `share_sessions`. The read
  side does (`share_offers`, `:522-526`), and so do `auto_copy` through `deliver_session`
  (`:168-171`) and "Copy to my log" (`app/src/sessions.rs:325-333`).
- Scenario: the receiver opens People and sees the offer (the page now knows the session
  ids). The sharer switches "Share sessions" off. The receiver, in a tab still open or with
  `POST /sharing/offers/{sharer_id}` and the ids, answers: every listed session is copied
  with its step, time, duration, result and the sharer's own score. DEC-903 says "Nothing
  leaves while the sharer's Share sessions is off: no copy, no shared row, no notice".
- Fix: in `answer_share_offer`, treat an offer whose sharer does not share (or whose
  receiver chose "Don't show") as closed: copy nothing, keep the row so it shows again when
  sharing is on. One shared helper for "may this receiver read this sharer's sessions now"
  used by `share_offers`, `answer_share_offer` and `claim_session` keeps the three equal.
- Test: `app/tests/sharing.rs`: offer made, `set_privacy(sharer, false)`, then
  `answer_share_offer` with the ids returns no copies and the receiver has no session and
  no view; the same over REST in `api/tests/rest.rs`.

## 2. Should

### R3-02 (should, outbound requests) Episode names: an unused language keeps its shows due for ever; dead shows can starve the sweep

- Evidence, part 1: `app/src/episodes.rs:94` (`season_needs_fetch`: any stored language
  older than 150 days makes the season due) and `store-pg/src/repos/catalog.rs:779-782`
  (the sweep's SQL says the same). A fetch asks only the languages in use, and
  `merged` keeps the names of the other languages **with their old time**
  (`app/src/episodes.rs:187-203`). So the old time is never renewed.
- Scenario: a member changes "Language for titles and names" from Russian to German (or
  leaves, or gets another language at the next sign-in through DEC-908). 150 days after the
  last Russian fetch every season that still holds Russian names is due. The job fetches
  it in the languages in use, stores the Russian rows with the old time again, and the
  season is due again at once: every hourly sweep refetches up to 50 shows, each season
  once per language in use, for ever (`catalog-core/src/refresh.rs:173-213`, `:221`).
  The stored names of that language are also older than the six months TMDB allows.
- Evidence, part 2: the sweep takes the 50 longest-unfetched shows
  (`catalog.rs:790-792`). A show that cannot make progress keeps its old time and stays at
  the head: its source is switched off or lost its key (`refresh.rs:159-164` answers
  `Ok(0)`), every language fails because the source dropped the show
  (`refresh.rs:191-193`), or a stored season is no longer in the item's `seasons`
  (`app/src/episodes.rs:256-266` then queues nothing). With 50 such shows no other show is
  ever swept; with fewer, each is asked again every hour.
- Fix: (a) drop the names of a language that is neither in use nor the original when the
  season is fetched (or leave such languages out of both age rules); (b) record a failed or
  empty attempt (a `checked_at` on the season, or `fetched_at` moved on with a note) so the
  sweep orders by the last attempt and retries a dead show with a growing pause; (c) fetch
  only the languages that are missing or old for a season, not all of them.
- Tests: `app/src/episodes.rs` unit test: a season with names in `en`, `de`, `ru`, only
  `en` and `de` in use, `ru` older than 150 days, is not due after one fetch.
  `apps/server/tests/it/episode_names.rs`: 51 library shows whose source answers 404 and one
  healthy show; after two sweeps the healthy show has names and the dead shows were asked
  once.

### R3-03 (should, correctness) Follow-on undo and delete cannot be repeated after a failure

- Evidence: `app/src/library.rs:587-592` answers the stored undo at once when the event is
  already undone; the sessions and their copies are removed only after the first append
  (`:597-630`). `app/src/sessions.rs:378-380` deletes the session first and withdraws the
  copies after it.
- Scenario: the sharer undoes a view watched with two linked people. The undo event is
  stored, the session deleted, `withdraw_copies` removes the first copy and fails on the
  second (a database error, a restart in between). The sharer sees an error and tries
  again: the undo is "already done", nothing else runs. The second person keeps the
  automatic copy and its view for ever, although DEC-900 says it follows. The same for
  `DELETE /sessions/{id}`: the retry answers "not found".
- Fix: make the follow-on part repeatable: on a replay of an undo still run the session
  and copy cleanup (it is idempotent: `copies_of` by `copied_from` needs no original row);
  in `delete_session` withdraw first, delete last. Better: one job per original
  ("withdraw copies of X") with the copy ids as its key, so a restart finishes it.
- Test: `app/tests/sharing.rs` with a store that fails the second `sessions.delete` once:
  after a second `undo_progress` (and a second `delete_session`) no automatic copy is left.

### R3-04 (should, correctness) A copy is written in three steps; a failure between them leaves a view without its copy

- Evidence: `app/src/sharing.rs:342-351`: the step is logged for the receiver
  (`copy_progress`), then the session is inserted, then the notice is sent by the caller
  (`:186-189`). `auto_copy` treats an existing event with the copy's op id as "was copied
  once, never again" (`:262-266`).
- Scenario: the event is appended, the session insert fails. The receiver now has a view
  (and a moved status) with no copy session and no notice: no Undo in the inbox, the
  sharer's undo finds no copy to withdraw (`copies_of` reads sessions), and a retry of the
  delivery skips the receiver because the op id exists.
- Related: `deliver_session` returns errors of its own reads to the caller
  (`:168`, `:174`, `:185`), and `log_view_with` calls it through `log_session` **before**
  the owner's view is logged (`app/src/sessions.rs:115-118`). A failure there leaves the
  session (and the copies already made) without the owner's view; a replay returns the
  stored session and never delivers to the people that were missed
  (`app/src/sessions.rs:254-264`).
- Fix: write event, status and session of a copy in one transaction (a store method
  `insert_copy`), or insert the session first and log the step second so a retry completes
  it; let `deliver_session` log and swallow every error (its comment already says "the
  owner's log stands whatever happens to a copy") and deliver after the owner's view is
  stored; a replay of a log should deliver to linked people who have neither a copy nor an
  event with the copy's op id.
- Test: store double that fails `sessions.insert` once for the copy id: after a replay of
  the sharer's log the receiver has exactly one view, one copy and one notice.

### R3-05 (should, correctness) "Same as the app language" does not last past the next sign-in

- Evidence: `app/src/users.rs:108-123` adopts the browser's language whenever
  `content_language` is empty; it runs at every password sign-in and every sign-in through
  the provider (`api/src/routes.rs:228`, `api/src/sso_routes.rs:173`,
  `api/src/oidc_routes.rs:255`, `apps/server/src/web_backend.rs:133-137`). The first
  choice of Settings > Account stores exactly that empty value
  (`web/src/account.rs:271-274`, `app/src/users.rs:136-137`).
- Scenario: a member with the app in German and an English browser picks "Same as the app
  language". After the next sign-in the stored language is `en`; episode names switch to
  English and the job starts fetching English for every library show. The same happens
  once to every existing member at the first sign-in after the upgrade, also to one who set
  the app language by hand (DEC-890 said such a member reads in the app language).
- Also: any REST client that signs in with an `Accept-Language` of its own sets the
  member's language.
- Fix: adopt only when the member never chose: at sign-up, an accepted invite and the
  first provider sign-in (as the design text of Q9 says), and for existing members once,
  guarded by a stored mark (for example a nullable `content_language_set_at`, or the value
  `auto` for "same as the app language"); skip it when `locale` is set.
- Test: `app/tests/sharing.rs`: adopt, then `set_content_language(None)`, then adopt again
  leaves it empty; `api/tests/rest.rs`: sign-in twice with different `Accept-Language`.

### R3-06 (should, correctness) "Copy to my log" a third time stores a copy whose step is undone

- Evidence: `app/src/sharing.rs:368-372`: after an undone copy the step is logged under
  the fixed op id `v5(copy id, "claim")`. `store-pg/src/repos/library.rs:523` keeps one
  event per `(user, client_op_id)`, so a second use of that op id answers the first event.
- Scenario: copy (automatic or by hand), Undo, "Copy to my log", Undo, "Copy to my log".
  The third copy gets the undone event as its `event_id` (`sharing.rs:343-346`); the
  session shows in the History, the episode is not watched and the play is not counted.
  The inbox notice of the first copy shows its Undo again for it (`copy_exists`,
  `sharing.rs:428-435`).
- Fix: pick the first op id of the series `copy id`, `claim:1`, `claim:2`, ... that has no
  undone event (one read of the item's history, already done by `op_state`).
- Test: `app/tests/sharing.rs`: three claims with two undos in between end with one
  effective view and one session.

### R3-07 (should, performance) An open offer makes the People page read each offered session singly

- Evidence: `api/src/people.rs:155` calls `sharing::offers` for every People page;
  `app/src/sharing.rs:491` reads **all** sessions of all owners with the receiver
  (`with_participants`, no limit), then per session one `sessions.get` (two statements) and
  `op_state`, which reads the receiver's whole history of that item (`:499-506`,
  `:248`); `api/src/sharing.rs:191` adds one item read per session. The offer stays until
  it is answered, so this runs on every visit. The answer copies every ticked session in
  one request, each copy about twenty statements (`sharing.rs:571-574`, `write_copy`).
- Scenario: two people who logged 600 episodes and plays together link late (the case the
  offer exists for). Each People page: about 600 x 4 statements and 600 history reads of a
  few shows (hundreds of events each). "Add to my log" with all ticked runs about 12 000
  statements in one request and can pass the read timeout; the page then reports an error
  although part was copied.
- Fix: one read for the candidates (the copy ids are derived: `get_many` of all, one
  `client_op_id = ANY(...)` read of the receiver's events), item titles from one
  `get_many`; show the count and the newest N with "show all"; copy in a job (or in
  batches of 50 with progress) and close the offer when the job ends.
- Test: `apps/server/tests/it/load.rs` style: 500 offered sessions, the People page stays
  under a statement budget; answering all of them ends with 500 copies and a closed offer.

### R3-08 (should, performance) The feed asks per shared session whether it copies an own one

- Evidence: `app/src/sessions.rs:562-585` (`copies_of_own`): one `by_owner_window` read
  (two statements) per distinct start time of the shared sessions; called for every feed
  window (`app/src/activity.rs:442`, Home and History) and for the person page
  (`app/src/activity/person.rs:240`). `drop_received` then reads the receive choice per
  owner (`app/src/sharing.rs:603-613`, each a `by_owner` and a user read).
- Scenario: with "Add automatically" the originals are still read and dropped afterwards,
  so a History page with 40 sessions logged by a partner costs about 80 extra statements,
  on Home as well.
- Fix: migration 0004 stores `copied_from`: a shared session is a copy of an own one when
  its `copied_from` names a session the viewer owns (one `get_many`). This needs the
  backfill of R3-13 for copies made by 1.0. The originals that an owner's automatic copies
  replace can be found the same way: one read of the viewer's sessions whose `copied_from`
  is among the page's shared ids, and the receive choices read once per page, not once per
  owner and window.
- Test: statement count of `activity_feed` with 50 shared rows (the latency tests of
  `apps/server/tests/it/latency.rs` have the pattern).

### R3-09 (should, Leptos) `Ui::report` runs a callback after an await; the new offer and "Add" actions reach it on a page that may be gone

- Evidence: `web/src/people_dialogs.rs:126-129`: `self.refresh.run(())`. New callers after
  an await: `web/src/people.rs:213` (OneWay) and `:274` (Offer); also `:135` (Requests).
  The callback is made by the People page; an action's future is not stopped when its
  owner is disposed, and `run` on a disposed callback panics (the case of DEC-870 and
  DEC-882).
- Scenario: "Add to my log" on an offer with many sessions takes seconds (R3-07). The
  person opens another page meanwhile. When the answer arrives, `report` panics in the
  browser and the app stops reacting until a reload.
- Fix: `try_run` in `Ui::report` (and `try_set` for the outcome), as `AddPeopleDialog`
  already does (`web/src/add_people.rs:106-114`).
- Test: native test as for DEC-870: dispose the owner before `report` runs; it must not
  panic. An xtask or clippy-style check for `.run(` after `.await` in `web/src` would catch
  the next one.

### R3-10 (should, Leptos) Settings > Privacy shows the old default again after it was saved

- Evidence: `web/src/sharing.rs:101-133` (`ReceiveDefault`): the field is filled from the
  shared user resource (`:104-108`); the save (`:111-120`) neither refetches that resource
  nor takes the answer. `PersonReceive` reads the same resource untracked for the label of
  its first choice (`:146-151`).
- Scenario: save "Ask me", open another page, come back: the field says "Add to my log
  automatically" again while the server has "Ask me"; pressing Save now writes the old
  value back (and can start offers, `app/src/sharing.rs:120-124`). A linked person's page
  says "As in Settings (Add automatically)". This is the rule of DEC-848: never a value on
  screen that the server does not have. The "Share sessions" switch has the same gap after
  a page change (`:33-73`, older).
- Fix: refetch the user resource after the three saves (or reload as the language form
  does, `web/src/account.rs:291`); make the default label of `PersonReceive` follow the
  resource.
- Test: Playwright in `src/web/tests/sharing-linked.spec.ts`: change the default, go to
  People and back without a reload, the field and a person's first choice show the new
  value.

### R3-11 (should, editions) An ISBN stored with the wrong book cannot be corrected and blocks the right edition

- Evidence: one edition per id (`store-pg/migrations/0002_book_editions.sql:25-29`).
  "Enter by hand" takes any valid ISBN for the book it is entered on
  (`app/src/editions.rs:259-275`); an import does the same with the ids of its file
  (`importers/src/runner.rs:695-737`). `store_edition` refuses an edition whose id belongs
  to another book (`app/src/editions.rs:206-211`), and the search only logs that
  (`catalog-core/src/search.rs:222-225`). There is no way to delete an edition or to move
  an id.
- Scenario: a book exists twice (a hand-entered item and the source's work), or an ISBN is
  typed on the wrong book. Later the ISBN search finds the right work but its edition is
  refused; picking that edition in the picker fails with "the edition belongs to another
  book" for everybody, for good. On a hosted instance any member can do this to any ISBN.
- Fix: let a person who may edit items (`may_edit_items`) remove an edition that no entry
  names, or move an id to the edition a source answers for it; when the source answers an
  ISBN for another work than the stored hand-entered one, prefer the source and keep the
  hand-entered edition without that id.
- Test: `app/tests/editions.rs`: ISBN entered by hand on book A, then `store_edition` from
  a source for book B with the same ISBN succeeds and both readers keep an edition.

### R3-12 (should, export) The export keys history by position; copies dated in the past and withdrawn copies shift it

- Evidence: `api/src/ops.rs:807` writes `event_id: None` for every history entry;
  `importers/src/lib.rs:424-433` then keys an entry by its index in the row; the history is
  the effective one in `(occurred_at, id)` order (`store-pg/src/repos/library.rs:564`).
- Scenario: export, import into another instance, keep using the first one. An offer is
  answered (copies dated years back), or a sharer's undo withdraws a copy of any age
  (`app/src/sharing.rs:392-401`). Every later entry of that item moves by one. Importing a
  newer export into the second instance logs all moved entries again: episodes count
  twice. The format documents "re-importing a newer file adds only new events" for files
  with `event_id`, and the app's own export has none. Older than 1.1.0, but 1.1.0 adds the
  two ways events appear and disappear in the past.
- Fix: write the event's id as `event_id` (the field is in format version 1; a 1.0 build
  reads it). For data imported from an older file, the import can treat an entry as known
  when an event with the positional op id and the same date and progress exists.
- Test: `apps/server/tests/it/imports.rs`: export, import elsewhere, add a backdated view,
  export and import again: every view exists once.
- Docs: the known gap (DEC-909: a session's players, scores, duration and copy origin are
  not in the file) is in the decisions only. `docs/modules/ROOT/pages/import-format.adoc`
  and the "Known issues" of `releases/v1.1.0.adoc` should say it in one sentence: a play
  comes back as a play without people and scores.

## 3. Could

### R3-13 (could, upgrade) Copies made by 1.0 have no origin after migration 0004

- Evidence: 1.0 made "Copy to my log" copies with the same derived id but without a mark;
  0004 adds `copied_from` empty and `copy_kept` false
  (`store-pg/migrations/0004_sharing.sql:9-10`). The rule "a copy never travels on"
  tests `copied_from` (`app/src/sharing.rs:165`), and a new session made by "Add people"
  for the view of such a copy gets an id the "copy of your own" check does not know
  (`app/src/sessions.rs:419-455`, `:579`).
- Scenario: a movie copied in 1.0. After the upgrade the copier uses "Add people" on that
  view and adds the original owner: a new session is made and delivered, and the owner gets
  an automatic copy of their own evening: the movie counts twice. Also: such a copied row
  stays visible as a shared row under "Add automatically" (`sharing.rs:630`).
- Fix: a one-off backfill at start (or `cli`): for every session whose id is
  `copy_id(other session, its owner)` set `copied_from` and `copy_kept = true`. The pairing
  is exact (same item, same start time, derived id), no guessing.
- Test: upgrade seed with one 1.0 copy; after the upgrade it has its origin, stays when the
  original is deleted, and "Add people" with the original owner sends nothing back.

### R3-14 (could, correctness) A page copied from a reader of another edition

- Evidence: DEC-902 keeps the sharer's edition on the copied page
  (`app/src/sharing.rs:321`, `:645-651` with `Source::Import`). The receiver's summary then
  stands on a page of an edition their entry does not name
  (`domain/src/progress.rs:251-258`); their next own page is "another edition" and reads
  nothing; `reaches_end` compares the copied page with the receiver's total
  (`app/src/library.rs:528-533`, `app/src/next_step.rs:243-247`).
- Scenario: the sharer reads a 600-page hardcover, the receiver a 240-page paperback and is
  reading it again. "Read to page 250 with ..." arrives: the receiver stands on "250 of
  240", and an open read-again run is finished by it.
- Fix (owner decision, see section 8): carry the position over by share of the book when
  both totals are known, else copy the session without a page.
- Test: `app/tests/sharing.rs` with two editions of different length.

### R3-15 (could, input) The edition named by a logged page is not checked

`app/src/library.rs:491-493` stamps a page without an edition and keeps one the client
names; nothing checks that the id exists and belongs to the item
(`domain/src/progress.rs:90-102`). A client can store any id; the person's own pages then
stop counting ("another edition"). Fix: unknown or foreign edition is `invalid`. Test in
`api/tests/rest.rs`.

### R3-16 (could, performance) Two indexes are missing for editions

`book_edition_ids` is read by `edition_id` for every edition load
(`store-pg/src/repos/editions.rs:74-75`) and has only the key `(source, value)`;
`library_entries.edition_id` has no index, so every deleted edition (the retention sweep
deletes search results with their ISBN editions, DEC-874) scans all entries for `SET
NULL`. Add both in a 1.1.0 migration; small on a home instance, real on a hosted one.

### R3-17 (could, performance) Reading the seasons of a show compares every episode with every name

`store-pg/src/repos/catalog.rs:643-667`: for each episode all title rows of the item are
filtered. A show with 5 000 episodes and three languages is 75 million comparisons per item
page and per job run. Group the titles by `(season, number)` once. The hourly
`names_due` statement (`:775-792`) probes every episode of every library show in every
language in use; fine for a household, worth a look for a hosted instance.

### R3-18 (could, performance) More single reads per row

- The inbox reads one session per "copied" notice (`api/src/notifications.rs:84-97`,
  `:126`): one `get_many` for the page.
- `one_way_links` reads the actor's People once per linked entry
  (`app/src/companions.rs:362-378`).
- `my_sessions` and `shared_sessions` build each row with about ten reads
  (`api/src/sharing.rs:295-350`, older); automatic copies make these lists longer.
- A delivery runs inside the sharer's log request: about thirty statements per receiver
  (`app/src/sharing.rs:159-219`, `:286-353`). A job per session would also give R3-03 and
  R3-04 their retry.

### R3-19 (could, races) Three read-modify-write windows

- Two "Add people" on the same view at once: the later write drops the people of the
  earlier one (`app/src/sessions.rs:432-478`, `store-pg/src/repos/sessions.rs:121-147`).
- "Copy to my log" on an automatic copy while the sharer deletes the original: the copy
  just kept is removed (`app/src/sharing.rs:360-365` against `:379-387`).
- Two "Add" on "Linked with you, not in your people": two linked entries for one account
  (`app/src/companions.rs:322-355`, no unique rule on `(owner, linked_user)`).
Fix: lock the session row (`SELECT ... FOR UPDATE`) in the two session paths, a partial
unique index for active linked entries per owner and account. Tests with two tasks.

### R3-20 (could, correctness) What follows an accepted link is lost when it fails

`app/src/companions.rs:287-312`: the link and the request are stored first; a failure of
`add_linked_person` or `make_offer` returns an error, and a retry answers "no longer
pending". The way back can be added later from People; the offer is only made again by
switching the choice. Fix: log and continue (as for the notice), or make the offer when
the People page finds a linked sharer with candidates and no answer yet.

### R3-21 (could, notices) Every switch makes a new offer notice

`app/src/sharing.rs:463`: the dedupe key holds the time, so each "Share sessions" off and
on (`app/src/users.rs:93-96`) and each change of the choice sends `social.share_offer`
again to every receiver with open candidates. Key it by sharer and receiver while the
offer is open.

### R3-22 (could, outbound) All languages are asked again when one is missing; a hosted member can multiply that

`catalog-core/src/refresh.rs:169-188` asks a due season in every language in use, also
when one language is missing. Each new language of any member (41 are offered, set by
`PUT /auth/me/content-language` or by the browser header at sign-up) makes every library
show due in all languages. On a hosted instance one member cycling through languages
causes seasons x languages requests per show each time. Fix: ask only the missing or old
languages (part of R3-02 c) and cap the languages in use per instance with a setting.
TheTVDB's translated list is read from page 0 for every season
(`connectors/src/tvdb.rs:234-271`); check that the HTTP cache answers the repeated pages.

### R3-23 (could, hosted) Automatic copies have no limit and no bulk way back

An accepted link lets the sharer write views, status moves and library entries into the
receiver's account, one notice each, without a limit; the receiver takes them back one by
one in the inbox. Fine in a household. For a hosted instance: a default of "Ask me" there,
a rate limit per sharer and receiver, and "remove everything added automatically from
this person" on the person's page (copies with `copy_kept` false of that owner).

### R3-24 (could, correctness) Smaller points

- A withdrawn copy leaves the item in the receiver's library as Planned
  (`app/src/sharing.rs:392-401`; the entry was made by the copy, `library.rs:488`).
- `PUT /library/{item}/earlier-passes` adds the item to the library when it is not there
  (`app/src/library.rs:305`).
- The sign-in writes the whole user row (`app/src/users.rs:112-121`,
  `store-pg/src/repos/people.rs:205-218`): a role or e-mail changed by an admin in the
  same moment is written back. A statement that sets one column would end this class.
- A copy names the sharer as a participant also when the sharer was not in the original's
  participants (`app/src/sharing.rs:304-314`).
- An empty answer of a source for a stored season (not an error) drops the names of every
  language of that season, because the season's episodes are replaced
  (`store-pg/src/repos/catalog.rs:702-709`, `app/src/episodes.rs:177-196`).

### R3-25 (could, Leptos) The first choice of "Their sessions with you" is read once

`web/src/sharing.rs:146-151` reads the user resource untracked while the person page is
built. On a server render the resource can still be empty there ("auto") while the browser
has the value: the label of the first option then differs between the two renders. The
number of options is the same, so this is not the case of DEC-906, but the label can be
wrong until a reload. Covered by the fix and the test of R3-10.

## 4. Test gaps (behaviour that no test would catch when it breaks)

1. Answering an offer after sharing was switched off (R3-01); an offer after an unlink.
2. A language that falls out of use; a show whose source answers 404 for ever; a sweep with
   more than 50 shows that cannot be fetched (R3-02).
3. A failure in the middle of undo, delete and copy (R3-03, R3-04): no test uses a failing
   store for sharing.
4. The title language after "Same as the app language" and a second sign-in (R3-05).
5. Copy, undo, copy, undo, copy (R3-06).
6. A page copied between two editions; a position (audiobook) and a finish (movie) as
   automatic copies; today's tests copy an episode, a play and a view before a rewatch run
   (`app/tests/sharing.rs:194-316`).
7. A copy made by 1.0 in the upgrade seed (R3-13): the seed has a 1.1.0 copy only
   (DEC-910).
8. Two requests at once: two deliveries of one session, two "Add people" (R3-19).
9. Statement budgets for the People page with an offer, the feed with shared rows and the
   inbox with copy notices (R3-07, R3-08, R3-18).
10. Navigation away while an offer answer or "Add" is on its way (R3-09); the saved
    default after a page change (R3-10).
11. Export, import, backdated copy, export, import (R3-12).
12. "Don't show" for the person page's "Their sessions with you" list and the shared list
    are tested in the app; no REST test reads `GET /sharing/offers` as a third account
    (it must be empty) or `POST /sessions/{id}/undo-copy` for another person's copy
    (must be 404).
13. An ISBN entered on the wrong book (R3-11); a page logged with an unknown edition id
    (R3-15).

## 5. Migrations and upgrade

- 0002, 0003, 0004 are additive (new tables, nullable columns or columns with a constant
  default); no statement rewrites or deletes rows. The foreign keys added on existing
  tables start with every row empty. The release notes
  (`docs/modules/ROOT/pages/releases/v1.1.0.adoc`) describe each one, the way back with the
  dump and the manual reverse. No data-loss risk was found.
- Behaviour that changes with the upgrade and is worth one more look by the owner:
  existing links receive automatically from the first start (`0004_sharing.sql:17`;
  the notes say so); no offer is made for links that exist already, so the notes' "no
  earlier session is copied without their answer to the offer" has no offer behind it
  until somebody switches a choice; every member gets the browser's language for titles at
  the next sign-in (R3-05).
- Sessions from before 1.1.0 have no step, so an offer copies a show session without its
  episode (known issue in the notes). For views logged "watched with" the step can be
  found exactly: the session id is derived from the view's op id
  (`app/src/sessions.rs:57-70`), the same rule `cli sessions orphaned` uses. A one-off
  backfill of `sessions.progress` and `event_id` from that rule would let offers and
  "Copy to my log" carry the episode for old sessions too (section 8).

## 6. What was checked and reads sound

- Pages per edition: the summary, `app::month_amounts` and the three SQL statements
  (`stats_cache.rs:257-287`, `library.rs:432-457`, `goals_groups.rs:247-270` under
  `store-pg/src/repos/`) apply the same rules: forward moves only, nothing across a change
  of edition, a new baseline at a read-again start. Earlier times are in no statistics
  statement.
- Every new REST route takes the signed-in actor and checks ownership in the use-case: the
  event of "Add people" and its people, the entry of the receive choice, the copy of
  `undo-copy`, the link behind `POST /people/linked/{user_id}` (no difference between an
  unknown and an unlinked account). Correcting an edition's pages follows `may_edit_items`.
- A picked source edition is read again from the source on the server
  (`api/src/editions.rs:123-141`); the client's fields are not trusted. The picker's list is
  bounded (5 pages of 200).
- Episode names on Home, Library and History are one read per page
  (`api/src/browse.rs:688-733`); editions of library rows are one read per page
  (`app/src/browse.rs:345-356`).
- A copy never travels on for copies made by 1.1.0 (`sharing.rs:165`), a copy of an own
  session is not shown or copied back, and the receiver's undo is final for automatic
  delivery (`sharing.rs:262-266`).
- The new web code after an await uses `try_set` and `try_run` in the edition dialog and
  the "Add people" dialog (`web/src/editions.rs:337-346`, `web/src/add_people.rs:106-114`);
  the exception is R3-09.

## 7. Quick wins

1. R3-01: one check in `answer_share_offer`, one test.
2. R3-09: `try_run` in `Ui::report`.
3. R3-06: a free op id for a repeated claim.
4. R3-16: two indexes.
5. R3-21: the dedupe key of the offer notice.
6. R3-10: refetch the user after the three saves.
7. R3-12 docs: one sentence about sessions in the import format page and the release
   notes.
8. R3-04, first half: `deliver_session` never fails its caller and runs after the owner's
   view is stored.
9. R3-18, inbox: one read for the copies of a page.
10. R3-15: refuse an unknown edition id.

## 8. Needs an owner decision

1. **Existing links and the default.** Keep "Add automatically" for links accepted before
   1.1.0 (as the release notes say), or start existing members on "Ask me" and only new
   links on automatic? Recommended: keep it for a home instance, "Ask me" as the default of
   a hosted one (R3-23).
2. **An offer at the upgrade.** Make one offer per existing link at the first start of
   1.1.0, so the earlier sessions are offered as the notes imply? Recommended: yes, after
   the backfill of point 3.
3. **Backfill old sessions.** Fill the step and the view of "watched with" sessions from
   before 1.1.0 (exact, by the derived id) and the origin of 1.0 copies (R3-13)?
   Recommended: yes, as a start-up task with a dry run in `cli`.
4. **Both people log the same evening.** Today the copy counts as a further view
   (DEC-902): an episode both logged reads "2x" for the receiver. Skip an automatic copy
   when the receiver already has the same step within a few hours (and join the two
   instead)? Recommended: yes for episodes and finishes.
5. **Pages across editions** (R3-14): carry over by share of the book, or copy without the
   page.
6. **Title language** (R3-05): adopt the browser's language once only, and never over an
   app language set by hand?
7. **Editions entered by hand** (R3-11, DEC-880): who may remove or correct one, and a cap
   per book on a hosted instance.
8. **Sessions in the export** (DEC-909): format version 2 with a session section (people
   by name, scores, duration, step) in 1.2, or stay with the documented gap.
9. **Delivery in a job** (R3-03, R3-04, R3-18): move copying and withdrawing to the job
   queue for 1.1.0, or accept the in-request path with the smaller fixes.
