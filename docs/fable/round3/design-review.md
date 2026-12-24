# Design review, round 3 (2026-12-25)

Read-only review of the decisions and designs after v1.0.0. Nothing was built, run or
committed. Every statement rests on the files named.

Read:

- `docs/DECISIONS.md` DEC-853 to DEC-896 on `docs/1.2.0-designs` (053e087), DEC-897 to
  DEC-911 on `release/1.1.0-sharing` (d525452), and the older lines they touch.
- The agreed designs: `docs/design/book-editions.md`, `episodes-and-counts.md`, `sharing.md`.
- The 1.2.0 drafts: `integrations-1.2.md`, `language-and-search-1.2.md`,
  `lists-and-recommendations-1.2.md`, `score-sheets-1.2.md`, `task-executor.md`,
  `docs/handoff/maintenance-1.2-plan.md`, `docs/handoff/1.2.0-plan.md`.
- `docs/handoff/v2-notes.md`, `docs/handoff/owner-test-2026-11-15.md`.
- Code only where a gap had to be confirmed. Those findings say "checked in code" and mean
  `release/1.1.0-sharing` at d525452.

Not read: the two research files, the hub design beyond a search for lists and sheets, the
web crate beyond a few searches. Source APIs were not called. An untracked
`docs/design/hub.md` appeared in the worktree while this review was written; it is not
covered, and X-6, H-6 and the hub parts of I should be read against it.

Severity: High = decide before the next build step or release. Medium = a real risk or a
contradiction with a way around. Low = wording, records, rare cases.

## 0. Summary

- 1.1.0 is not done. Package C sits on its release branch, not on main. The #34 design (E)
  is still a draft. Two findings should be settled before the 1.1.0 candidate: B-1 (every
  existing link switches to "Add automatically" at the upgrade) and B-2 (a session cannot
  be deleted by anybody, though the notes say copies follow a delete).
- The DEC lines since DEC-853 hold no hard contradiction that breaks data. They hold three
  language rules that do not agree (D-1), two rules for editions and copies that collide
  (D-6), and a count rule that makes "2x" out of one evening (D-7).
- The 1.2.0 drafts are sound one by one. The weak spots are between them. Thirteen points
  should be decided once, before any 1.2.0 build (section 2.1). The biggest: one language
  model (X-1, X-2), one rule for the export format (X-3), one rule for what a shared copy
  carries (X-4), one identity rule across sources and kinds (X-5).
- Options I would not take as recommended: F Q13 (Netflix rows by episode number), F Q8
  (numbering podcasts by date), F Q7 (automatic "Listen again"), H Q4 (versions and "Take
  changes"), H Q12 (source calls on page open), I Q5 (rounds in the first cut), I Q12a ("no
  question" for copies), I Q13 (CC0 said in the download dialog), task executor Q7 (dry runs
  in maintenance mode), maintenance #31 part 1 in 1.2.0.
- 1.2.0 is about twice the size of 1.1.0: five packages plus the task executor, six or more
  migrations. Recommended: keep all four themes, ship the core of each, cut by the list in
  section 4.
- Order: finish 1.1.0, one "decide once" round with the owner, M (#33 rest, #32, #23), the
  Jellyfin template, G, Audiobookshelf audiobooks, H core, I core, then the rest.

## 1. Decisions: contradictions and supersessions

Each item: the DEC numbers, what does not fit, a recommended resolution.

**D-1 (Medium). Three rules for "which language". DEC-858, DEC-890, DEC-908.**
DEC-858: a search asks the sources in the app language, else the browser's, else the
instance language. DEC-890: names show in the title language, else the app language, else
the instance language, never the browser's. DEC-908: the browser's language is stored as
the title language at sign-in. After DEC-908 nearly every member has a title language, so
the browser step of DEC-858 and the note in DEC-890 are mostly dead, yet search still
ignores the title language. The 1.1.0 release notes still list "automatic reads names in
the instance language" as a known issue. Resolution: one function "the languages of a
person" (app language, title language), used by search, titles, names and notifications.
Draft G Q10 does this for search; record it as amending DEC-858 and DEC-890. Fix the
known-issue line. See X-1.

**D-2 (Low). Two ways to find the session of a view. DEC-853, DEC-897, DEC-899.**
DEC-853 chose the derived id and rejected a stored link. DEC-897 adds `sessions.event_id`.
DEC-899 and the undo path use both (checked in code: undo looks up the derived id and then
the event). Resolution: say in one line that `event_id` is the rule from 1.1.0 on and the
derived id stays only for sessions before it. Check that `cli sessions orphaned` (DEC-853)
still tells an orphan from a session made by "Add people".

**D-3 (Low). "Copied from" now exists, the old derivation still runs. DEC-867, DEC-900.**
DEC-867 rejected a stored "copied from" and derived "a copy of my own session" from equal
start times. DEC-900 stores `copied_from`. `copies_of_own` still compares instants (checked
in code). Resolution: read `copied_from`; keep the derived check for copies before 1.1.0,
or fill `copied_from` for them (the copy id is derivable). Note DEC-867 as amended.

**D-4 (Low). "One copy, idempotent" is no longer always true. DEC-900, DEC-901.**
DEC-900: the copy's step uses the copy id as its op id, so every copy is one copy. DEC-901:
after an undone automatic copy, "Copy to my log" logs under a new op id. Behaviour is fine.
The sentence in DEC-900 is too strong. Resolution: one clause in DEC-900 ("except after an
undo, DEC-901").

**D-5 (Low). The "one-time" offer is not one-time. DEC-896 Q7, DEC-897, DEC-904.**
Design and migration say "one-time". DEC-904 makes a new offer on every switch back to
"Add automatically" and when the sharer switches sharing on again. Resolution: keep the
behaviour, change the word to "one open offer per person".

**D-6 (Medium). A copied page keeps the sharer's edition. DEC-902, DEC-873, DEC-876.**
DEC-902: a page copy stays a page of the sharer's edition. DEC-873: pages count only
between two pages of the same edition. DEC-876: totals come from the reader's own entry.
The receiver's entry is added without an edition (checked in code: the copy logs as an
import, so it is not stamped, and the entry is created with none). Result: the receiver
sees page N against the wrong total, and each change between a copied page and an own page
counts no pages. Resolution: when a copy creates the entry, or the entry has no edition,
set the sharer's edition on it. When the receiver has another edition, carry the position
over by percent, as DEC-879 does.

**D-7 (Medium). A copy counts again what the receiver logged. DEC-902, DEC-887.**
DEC-887: "one watch is once". DEC-902: a copied episode the receiver already has is a
further view. A household that still logs each for themselves gets "2x" for one evening,
now by default (B-1). Resolution, owner question: when the receiver has a live view of the
same step within some hours of the original, join that view instead of logging one more.

**D-8 (Low). Who keeps episode data fresh for shows nobody has. DEC-887, DEC-889, DEC-453,
DEC-864.** DEC-887 says library shows. DEC-889 says every show at 150 days, and "shows
nobody has keep the retention sweep". That sweep covers TMDB ids only (DEC-453). A TheTVDB
show nobody added is not swept. Resolution: say so in DEC-889, or add `tvdb` to the sweep.

**D-9 (Low). Editions are stored before anybody picks them. DEC-871 Q4, DEC-874.**
The design stores an edition "only when someone picks one". DEC-874 stores the edition of
every ISBN search result. Nothing removes unused rows. Resolution: accept and say so, or let
the retention sweep drop editions no entry and no event names.

**D-10 (Medium). Edition covers are loaded from the source by the reader's browser.
DEC-871 Q2, DEC-876, DEC-736.** The design says "same cover rules as items". DEC-876 shows
the edition cover from the source's address and does not fetch it. Every library page of a
reader with an edition then calls the source's cover host from the member's browser. That
is a privacy change for a self-hosted app, and the cover is missing offline. Resolution:
owner call; recommended: fetch edition covers into the asset store like item covers.

**D-11 (Low now, Medium with package G). Two sets of language codes. DEC-875, DEC-888.**
Editions store a three-letter code (`eng`). Titles and names use two-letter codes from a
list of 41. Package G wants a language per view for books too. Resolution: X-1.

**D-12 (Medium). One title for everybody, or one per reader. DEC-869, DEC-871 A9, draft G
Q9.** DEC-869 rejected a per-person title ("a second title everywhere"). DEC-871 kept the
work title everywhere and rejected the edition title per reader, because shared views would
show two names. G Q9 now gives each reader their own title for shows and movies. All three
can stand, but only with a stated rule. Resolution: X-2.

**D-13 (Low). An old REST call does more. DEC-898, DEC-907, 1.1.0 plan.**
Accepting a link request with an empty body now also adds a People entry. The plan says no
breaking REST change in a minor. This is not breaking, but it is a changed default.
Resolution: one line in the release notes under REST.

**D-14 (Medium). Owner's calls taken by default. DEC-867, DEC-868, DEC-869, DEC-880.**
Four lines say "owner's call, recommended default". The maintenance plan does the same
("no owner decisions expected") for points the owner marked "open for the talk" in the v2
notes (#23). Resolution: one short confirmation list before the 1.1.0 tag, one for M.

**D-15 (Medium). "No migration in a patch" and new CHECK lists. DEC-852, DEC-860, DEC-897.**
DEC-860 could add the state "sending" in a patch only because `state` is free text.
Migrations 0002 and 0004 add CHECK lists (`format`, `receive`), and every 1.2.0 draft adds
more. A new value then needs a migration, so it cannot ship in a patch. Resolution: X-8.

**D-16 (Medium). The export format grows inside "version 1". DEC-852, DEC-883, DEC-894,
DEC-909.** DEC-852: a breaking export change is 2.0.0. DEC-883 and DEC-894 add optional
keys that an older build refuses. DEC-909 says sessions do not travel and names "a later
format version". Drafts G Q6 and I Q14 add more keys, and I Q14 adds session data after
all. Resolution: X-3.

**D-17 (Medium). The CI stall was treated before it was explained. DEC-911, OT-39,
maintenance plan #33.** The plan says: diagnose, then mitigate, then three green
pipelines. DEC-911 switched disk syncing off for `test`, `upgrade-test` and `e2e` from one
server log. The exact 10.000 s commit of OT-39 is not explained (the plan itself suspects a
timer). The designs branch adds an operations page on btrfs hosts, with no DEC and no link
to #33. The runner shares the production host, so slow commits are a production finding
too. Resolution: one DEC that records the diagnosis (host disk, copy-on-write), keeps
`log_lock_waits`, and names the production step. Update the plan text. Keep one job with
durable settings so a real commit race can still show.

**D-18 (Low). Some security bumps have a DEC, some do not. DEC-857.**
DEC-857 records a `lettre` bump. Three later dependency commits (url and
curve25519-dalek; pin-project-lite; `lettre` again and `serde_json`) have none. Resolution:
pick one rule. Recommended: CHANGELOG only, a DEC only when a choice was made.

**D-19 (Low). Older lines amended without a mark.** DEC-446 (no episode names) by DEC-887
and DEC-888. DEC-448 (when a season is asked again) by DEC-889. DEC-590 (run markers for
episodes only) by DEC-892. DEC-591 (a view before a run is refused) by DEC-902. DEC-149
by DEC-169, while the user docs still say the old rule (draft F notes it). DEC-143
(release events not sent) will be amended by H Q11. DEC-191 (the list of gated actions)
will be amended by the task executor and #23. Resolution: add "amends DEC-n" to the new
lines and refresh `docs/fable/decisions-current-state.md`.

**D-20 (Low). Five fixes of one class. DEC-863, DEC-865, DEC-870, DEC-882, DEC-906.**
Four are reads of a value whose owner was disposed, one is a server and browser render
that differ. Each was found by a flaky test. Resolution: one written rule for the web crate
(callbacks made in a handler use the `try_` forms; lists that depend on the member fill in
the browser) and a check in the gate that searches for the unsafe forms.

**D-21 (Low). DEC numbers on two branches.** The designs branch ends at DEC-896, the
release branch at DEC-911. DEC-911 cites `docs/handoff/maintenance-1.2-plan.md`, which is
only on the designs branch. The 1.2.0 scope (owner, 2026-12-24) has no DEC, unlike 1.1.0
(DEC-866). Resolution: merge package C first; then record the 1.2.0 scope as the next DEC.

## 2. The 1.2.0 drafts

### 2.1 Decide once, across packages

**X-1. One language model.** Today there are: the app language, the title language, the
instance language, the edition language (three letters), a show's original language. The
drafts add: the language of a view (G), the instance language as a setting (G), label
languages on a sheet (I). Decide: (a) one code set, two-letter codes, with a map from
Open Library's three-letter codes; (b) what happens to a language outside the 41, since
that list comes from two video sources and books and audio have more; (c) regions: TMDB
translations come as language plus country (`pt-BR`, `zh-TW`), the list has no region;
(d) which setting a feature reads: sheet labels and list names are content, so the title
language, not the app language. Russian is a title language but not an app language, so
this matters in the owner's household.

**X-2. Titles per reader.** If G Q9 is taken, state the rule for every place a title
shows: library and its A to Z sort, history, search rows, shared rows, notifications and
mail, the export. Recommended: every view is rendered for its viewer, so two names never
stand on one screen. Then revisit DEC-871 A9 for books: a German reader of "Der Hobbit"
would see the film in German and the book in English. Say which wins when a person
corrected the title (DEC-869): recommended, the correction replaces the instance-language
title only.

**X-3. The export format.** Three packages have added or will add optional keys that an
older build refuses (`deny_unknown_fields`). Decide once: (a) the file names the version
that wrote it, and an older build answers "written by a newer version, upgrade first";
(b) new file formats (`list-export`, `score-sheet`) ignore unknown keys from day one,
because the hub will add some; (c) sessions in the library export (people, scores, "with",
copy origin, sheet values) are one design, not a side effect of score sheets.

**X-4. What a shared copy carries.** DEC-896 says: the step, the receiver's own score and
result; notes, place and other people stay. The drafts add data per view and per play.
Decide: the view language (G) travels, since people in one room hear one language; sheet
values (I) are covered in I-1; a view that arrived from an integration (F) can get people
added like any view.

**X-5. Identity across sources and kinds.** DEC-854 says hits of one show from two
sources are not merged. This now bites four drafts: Jellyfin sends provider ids (F Q11),
list files hold source ids (H Q7), recommendations must leave out what is in the library
(H Q12), the Netflix import matches by title (F Q13). Decide whether an item stores the
other sources' ids that its own source reports, as matching keys, with the care of
DEC-805. Also: a book and its audiobook are two items (DEC-871 A2). A numbered list of
books (H Q1) then shows "0 of 7" to the person who listens. Decide a light "same work"
link, or name the limit. Also: an `isbn` id must only match inside one kind.

**X-6. One envelope for shareable objects.** The sheet file has an id, an object version,
a licence, `forked_from`, labels per language. The list file has none of these. Both drafts
call their object the hub's second type. Decide one envelope now: format, format version,
id, object version, licence, origin, fork link, text per language, unknown keys ignored.

**X-7. Who may change a shared record.** Items and editions follow `may_edit_items`
(DEC-869, DEC-880): everybody on a home instance, admins on a hosted one. Sheets (I Q1)
say "the maker and admins". Shared alternative titles (G option C) say "like a page
total". Pick one rule for shared records.

**X-8. Value lists in the schema.** Either keep CHECK lists and accept that a new value
needs a minor release, or validate in the application and keep the column free text, as
`state` in DEC-860. Recommended: free text plus a domain type for lists that will grow
(connection kinds, title types, receive choices); CHECK only for lists that are closed.
`CHECK (licence = 'CC0-1.0')` is a constant, not a column; drop it.

**X-9. One "match by hand" queue.** The importer has an unmatched list (DEC-357). F adds a
waiting list, H an unresolved list for list files, I "finds the game or asks", the Netflix
import another. Build one component and one store shape.

**X-10. What "tracked" means, and when it is refreshed.** DEC-864: tracked = in a library.
Refresh rules today: 150 days (DEC-453, DEC-889), an hourly names sweep. Drafts add a
weekly refresh (H Q10), a refresh on a language change (G Q8), a poll every 15 minutes
(F Q2). H Q8 also wants dates for collection parts that are in a list but in no library.
Decide one table: which items, which cadence, which lane.

**X-11. New job kinds.** Every job kind added in 1.2.0 (connection sync, release notices,
weekly refresh, `admin.task`) must be safe to run twice, pause in maintenance mode, and be
in the listing test of #32. This is why M goes first.

**X-12. Migration numbers and the seed.** See 2.8.

**X-13. Hosted instances.** Three drafts show one member's data to an admin or store text
from a remote server: task logs with titles and user names (the dry run of DEC-885 prints
both), connection errors and "what the server said" (F), sheet files from elsewhere (I).
DEC-861 kept remote text off the page. Decide the rule for a hosted instance, even if the
owner's instance is a home instance.

### 2.2 Package F: integrations

Weak spots and options I would change:

- **F-1 (Medium). Q13, Netflix rows by season and episode number.** This is OT-30 again:
  the service cuts seasons differently and skips episodes. DEC-887 ruled "design for the
  data that is available". Match a row by the episode name inside the show first (names
  are stored since DEC-888, in the profile's language), by number only as a fallback, and
  show the match before it is logged. The show itself is found by a season name or another
  title, which is #12 in package G. So the Netflix import comes after G.
- **F-2 (Medium). Q8, numbering podcast episodes by date.** Podcast Index returns at most
  1000 episodes and feeds drop old ones. "Oldest = 1" then changes when an older episode
  appears. Progress stores season and number, so a renumbering rewrites history. Numbers
  must be given once and never change. The draft also adds a third episode table
  (`podcast_episode_keys`) beside `catalog_episodes` and `catalog_episode_titles`. Put
  podcast episodes into the existing tables, with their names, so "Find an episode", the
  counts and "Coming up" (H) work for podcasts too; keep only the key columns extra.
- **F-3 (Medium). Q7, automatic "Listen again".** A tap on play after a finish would move
  a Completed audiobook back to In progress (DEC-892). Start a run only after real
  listening (for example ten minutes past the start), or ask in the inbox.
- **F-4 (Medium). Q5, audiobook items made from a member's server.** The item is shared,
  has no source, and carries an ISBN or ASIN that others match on. On a hosted instance the
  first writer decides what everybody sees for that ISBN. This is the class DEC-153 closed.
  Treat such an item like one entered by hand (X-7), and keep the link per connection.
- **F-5 (Medium). Q7, ebook pages.** Polled progress goes through the import path, which
  does not stamp the entry's edition (checked in code: only live logs are stamped). The
  sync must name the edition itself, or pages stop counting when the person also logs by
  hand. It must never change an edition that is set (DEC-879 asks first).
- **F-6 (Medium). Q4, home network.** The recommendation matches DEC-776 only in part.
  State that the implied hosts (connector base addresses, the mail host from the file) do
  not count for a member's connection, that redirects are refused or checked again, and
  that "Test" shows categories, not the remote text. A member-entered address with a test
  button is a probe.
- **F-7 (Low). Q2.** A poll every 15 minutes per connection is fine for a household. Say
  how the op id of a polled step is built (connection, remote id, `lastUpdate`), as
  DEC-159 did for the webhook; the draft does not.
- **F-8 (Low). Q3.** A member's password for another service is stored so the server can
  read it. Say on the form that the operator can read it too.

Missing questions:

- Covers. An Audiobookshelf cover sits behind the member's token on a private server. The
  address must never become a shared item's cover (it would tell every member where that
  server is). No cover, or a copy into the asset store through the connection?
- The same book read and listened to (X-5).
- A view from Jellyfin: does it get a language (G)? The webhook refuses unknown fields
  today; add an optional `language`, and do not inherit "the last language" silently.
- A first-time import of years of finished audiobooks lands in the Stats of past years and
  in goals (DEC-725). Say so in the preview.
- What "Disconnect, do not keep" removes, and whether the import undo covers it.

Dependencies: nearly every answer waits for the member who asked, a real server, or a
sample file. The Jellyfin template and `episode_ids` (Q11) wait for nobody but one real
call, and need no migration. Build that part first.

### 2.3 Package G: language and search

- **G-1 (Medium). Q9 is the centre of the package, Q7 and Q8 are not.** With titles per
  reader and DEC-908, the instance language only decides descriptions and the fallback.
  Q8 (a change at run time, a refresh of every library item) is then a large mechanism for
  a small effect. Build Q9 first; let Q7 apply at the next refresh, or at a restart.
- **G-2 (Medium). Q9, the table.** `title` is part of the primary key, so a changed
  translation leaves the old row unless a refresh replaces all rows of that source; say
  so. TheTVDB is asked once per language and has no "asked, none" marker here (DEC-888
  has one). The retention purge (DEC-453, DEC-734) must also clear these rows and the
  season names; the draft does not say so. Decide whether all translations are stored for
  every item, search results nobody added included, or only for library items.
- **G-3 (Medium). Q9, "other kinds keep one title".** Board games come from Wikidata, whose
  labels per language are in the same answer and CC0. A German household wants German
  game names. Add them; it is cheap.
- **G-4 (Medium). Q1 to Q3, books.** The language of a book read is the language of its
  edition (DEC-875 stores it). Asking in the log dialog is double work. Take it from the
  edition; show the field only without one. Needs the code map of X-1.
- **G-5 (Low). Q1, where the language is stored.** A column on the event is easy for
  Stats. But a copy is built from `sessions.progress`, the export from history entries, the
  offline queue from the step. Each path must then carry the language by hand. Either store
  it in the step JSON like `edition`, or list the paths in the design.
- **G-6 (Medium). #12, options A and B.** The draft says the premise (is "Indigo League"
  an alternative title at TMDB?) must still be checked; do that before the talk. B finds a
  season only for shows already stored. OT-28 was a show not yet added. A plus B does not
  solve that case; some form of D (ask the source for the shorter text, then match the
  season name) is needed with B. Season names should also show in the season list, not
  only in search.
- **G-7 (Low). Q5.** A table by language in Stats needs a new dimension in the stats
  queries or cache. It is the first thing to cut.
- **G-8 (Low). Q10** amends DEC-858. Say what REST `GET /search` does.

Missing questions: the order of fallbacks for a title (reader's language, then which?);
which country wins for `pt` and `zh`; whether a `user` title (option C) has a language.

### 2.4 Package H: lists, recommendations, upcoming

- **H-1 (Medium). Q4, versions and "Take changes".** A change log per list, version
  numbers and a merge dialog are a small sync engine. On one household instance the
  original is one click away. Recommended: a plain copy that remembers its origin; the
  page compares the two lists when it is read and offers the difference to tick. No
  `list_changes` table. Versions belong to the file and the hub (X-6).
- **H-2 (Medium). Q12, source calls when the page opens.** Up to ten requests on a page
  view breaks the rule that pages never wait on providers (the latency test of DEC-849).
  Fetch in a job or stream like search. Results are not stored items; "Add as Planned" and
  "Not interested" need an identity. A show that is in the library through TheTVDB has no
  TMDB id, so it is offered again (X-5).
- **H-3 (Medium). Q8 and Q10, collection parts.** "Make a list" stores the parts as items
  in no library. Q10 refreshes library items only. Upcoming parts of a started collection
  then have stale dates. Scope "tracked" (X-10) to include items of a person's own lists.
- **H-4 (Medium). Q11, one message per episode.** A season released in one day sends ten
  notices. Collapse per show and day ("8 new episodes"). Say what existing members get
  after the upgrade, not only new members. The sender is a daily job over stored dates,
  not a refresh diff as DEC-143 assumed; it joins the list of X-11.
- **H-5 (Low). Q8, movie dates.** The stored date is the first release anywhere. "Released"
  on that day is wrong for most households. Name the limit in the UI, or add a country
  setting later.
- **H-6 (Low). Q7.** The file holds titles "not source data". A title is source data in
  the strict reading the hub design uses. Fine for a file between friends; the hub form
  needs its own answer.
- **H-7 (Low). Q6.** A list made from a collection is a snapshot. Offer "update from the
  source" through `origin`.

Missing questions: the same work as book and audiobook (X-5); list names and notes in
several languages (X-1, X-6); who may copy a list opened by a link token.

Smallest useful cut: numbered and optional (Q1, Q2), the checklist (Q3), collections (Q6),
"Next in order" (Q12 first half), "Coming up" with the new-episode notice (Q8 to Q11).

### 2.5 Package I: score sheets

- **I-1 (High for this package). Q12a, copies to linked people.** The draft says "no
  question". There are several. A copy holds only the receiver and the sharer; the other
  players stay with the sharer (DEC-896 Q5). Sheet values are keyed by the sharer's People
  entries, which the receiver does not have. The copy has no game group (checked in code:
  "the group is the owner's"), so "best per group" and the running group total (Q8, Q10)
  are empty for every receiver. The server "recomputes and refuses"; on a copy with one
  player it would name the receiver the winner. A sheet added to an old play (Q12) does
  not reach copies, since only undo and delete travel (DEC-900). Recommended: a copy
  carries the sheet version, the table values and the receiver's own values, with the
  stored result, not a recomputed one; a co-op record counts for everybody who took part;
  correcting own values makes the copy "changed" (DEC-900).
- **I-2 (Medium). The first cut is too wide.** Six field types, three scopes, two shapes,
  winner rules, tie-breakers, teams, co-op, modules, versions, translations, two exports,
  a builder with live preview, offline scoring. The owner's example needs: categories,
  table and player scope, points, count, check, info, co-op, modules, frozen versions,
  records, the file. Move rounds, teams, tie-breakers and the translation editor out of
  the first cut. Keep their places in the format so version 1 need not change.
- **I-3 (Medium). Q13, the licence.** Sheets are shared with every member and any member
  may download. The CC0 notice shows in the download dialog, so the person who agrees is
  not the person who wrote the sheet. Ask the maker when the sheet is made, or let only the
  maker and admins export.
- **I-4 (Medium). Q9, "else the first one".** Label maps are stored as jsonb, which does
  not keep key order. "The first" is undefined. Add a default language to the sheet. Decide
  which of the member's languages picks the label (X-1).
- **I-5 (Low). Names.** `table` is both a field type and a scope. Rename one before the
  format is frozen.
- **I-6 (Medium). Q14, the export.** A `play` object with players by name is the session
  export DEC-909 put off. Decide it once (X-3). The import must say how a name finds a
  People entry; DEC-867 refused to create entries by name.
- **I-7 (Low). The migration.** `score_sheets.item_id` has no delete rule; say what
  happens when a game entered by hand is deleted or two items are merged. `used` is never
  cleared after an undo; say that this is meant.
- **I-8 (Low). Q1.** The permission rule differs from the rest (X-7).

Missing questions: games without a Wikidata id (card games and house variants, the
owner's v2 item 2) can only be matched by title in a file; whether a hosted instance may
import sheet files at all (X-13).

### 2.6 Task executor (#34)

- **T-1 (Medium). Q7 contradicts the maintenance plan.** Q7 allows dry runs in maintenance
  mode. The plan's step 2 lets no job be claimed while it is on, and a dry run is a job.
  Starting one is also a write. Both files say "dry runs allowed"; the mechanism says no.
  Take the alternative: no tasks in maintenance mode.
- **T-2 (Medium). It has no place in the 1.2.0 plan.** The draft recommends 1.2.0 after
  #23 and #32. The plan's scope table does not list the build, and the migration has no
  slot. Decide: in 1.2.0 after M, or 1.3.0.
- **T-3 (Low). Q1, six tasks.** `sessions orphaned` repairs data from before 1.0.1. A new
  instance never has such rows. Leave it in the shell.
- **T-4 (Medium). Q9, the log.** Lines may hold titles, and the dry run of DEC-885 prints
  the member with the title. On a hosted instance the admin then reads members' libraries,
  kept 90 days. Print counts and ids in the panel; keep names for the shell (X-13).
- **T-5 (Low). Q5, one run at a time, for the shell too.** The shell is the break-glass.
  A dead panel run must not block it. Give `cli` a way to override, with an audit row.
- **T-6 (Low). Q3.** For `match-books` the apply can match other books than the dry run
  showed. Show the difference after the apply, and stop when it changes more than shown.
- **T-7 (Low).** Packages F to I will add repair commands (titles again after a language
  change, a sync now). If the executor comes last, each is shell-only once more. The task
  interface (step 2 of the draft) is worth building early even if the page comes later.

### 2.7 Maintenance plan (M)

- **M-1 (Medium). #33 is out of date** (D-17). Rewrite it to what is left: record the
  diagnosis, keep lock logging, name the production step, decide whether `test` keeps
  durable settings.
- **M-2 (Medium). #31 part 1 does not pay in 1.2.0.** chrono stays in the build either
  way. Part 1 adds a second date library and bridges in `app` and `notify` while four
  feature packages change the same crates. The review date in `deny.toml` is a comment,
  not a gate. Recommended for 1.2.0: only the pinning tests (step 1) and the UTC marker
  tests (rule 4). They are cheap and protect the wire. New date code in H (day bounds for
  "Coming up") should get such tests from the start.
- **M-3 (Low). #23, sign-in during maintenance.** A sign-in now writes a title language
  (DEC-908) and an audit row (DEC-862), and a first provider sign-in creates an account.
  List these in the allowlist, and refuse sign-up and invites.
- **M-4 (Low). #23, the cheap alternative is not named.** Stopping the app before the dump
  gives the same safety with no code. Maintenance mode adds the banner and a clean answer
  to sync clients. That is worth it, but if time is short the first cut is: the flag, the
  job pause, the refusal at the edge and the CLI; the admin switch and the banner later.
- **M-5 (Low). "No owner decisions expected"** (D-14).
- #32 is sound. It should land before any package that adds a job kind (X-11).

### 2.8 The 1.2.0 plan and the migrations

- **P-1 (Medium). Order.** The plan builds F right after M. F is the package that waits
  most on other people (the member's setup, a real server, a sample file), and its Netflix
  part needs G. G serves the owner's household directly and feeds F, H and I (titles,
  season names, label language). Put G before the bulk of F. See section 4.
- **P-2 (Medium). Size.** 1.1.0 has three feature packages and is in its sixth week. 1.2.0
  has four feature packages, each wider, plus M and the executor. Plan for cuts now.
- **P-3 (Medium). Migration numbers.** Main has 0001 to 0003. 0004 is on the release
  branch. Draft G prints 0005, draft H prints 0006, draft I says "0005 or later", F and the
  executor say "at build time", M has two changes "in one file if they land together". By
  the plan's own order G would be 0007. Rule: no draft prints a number; the number, the
  schema fixture and the upgrade seed are taken at the rebase before the merge; one
  package merges at a time. Package C changed 1771 lines of the seed file, so two packages
  in parallel will always conflict there.
- **P-4 (Low). Dependencies between the migrations.** None is hard. M and G both add
  columns to `instance_settings`. I adds columns to `sessions` after 0004. G's season
  names hang on `catalog_episode_seasons`. F should reuse the episode tables (F-2). The
  content order is: F's Netflix part after G; I's copy rules after package C; the executor
  after M.
- **P-5 (Low). Which upgrades are tested.** The 1.1.0 notes say the upgrade from 1.0.0
  goes in one step. Every 1.2.0 draft says "upgrade-test from 1.1.0". Decide whether
  1.0.1 straight to 1.2.0 stays tested; recommended: yes, while it is cheap.

## 3. Gaps between the agreed 1.1.0 designs and what was built

- **B-1 (High). Sharing Q4: "default for new links".** The design and DEC-896 say "Add
  automatically" is the default for new links. Migration 0004 gives every account
  `receive_default = 'auto'`, and an entry without a choice follows it. So every link that
  exists at the upgrade starts copying by itself. The draft release notes say so ("every
  person receives automatically until they choose otherwise"), but that is not what was
  agreed. No offer is made for existing links at the upgrade either (checked in code:
  offers are made on accept, on a switch to automatic, and when sharing is switched on).
  Resolution, owner call: either set existing accounts to "Ask me" in the migration and
  keep "auto" for new ones, or confirm "automatic for everybody" and make the offer of
  earlier sessions once at the upgrade.
- **B-2 (High). Sharing Q6: "undoes or deletes".** DEC-900, the CHANGELOG and the release
  notes say a copy goes when the sharer deletes the original. `App::delete_session` has no
  caller outside tests (checked in code): no REST route, no page. Undo works for 24 hours.
  After that a mistaken session stays in every log, which is the outcome Q6 was chosen to
  avoid. DEC-853 put a delete action off "with OT-24"; OT-24 is built, the action is not.
  Resolution: add the action (History row menu, REST) or take "delete" out of the notes.
- **B-3 (Medium). Sharing step 6: export and import.** The design lists "a session's
  progress, additive". DEC-909 exports nothing of sessions. A reasoned change, but a
  change. It should be a known issue, and it is the open point behind X-3 and I-6.
- **B-4 (Medium). Copies and editions** (D-6), and **copies and counts** (D-7).
- **B-5 (Medium). Sharing Q6: "unless the receiver changed it".** DEC-900 counts two
  changes: adding people and claiming. If a copy's score or duration can be edited, that
  should count too. Not checked in code.
- **B-6 (Low). Sharing Q9.** Members get the browser's language "at their next sign-in".
  A member with a long session does not sign in for weeks. Apply it at the first request
  after the upgrade, or say so.
- **B-7 (Medium). Episodes: TheTVDB translations.** The release notes say the translated
  list was built from the API description only, with no key at hand. It has not run
  against the real service. Test it on staging before the tag.
- **B-8 (Low). Episodes: stale known issue.** "Automatic reads names in the instance
  language" is no longer true after DEC-908 (D-1).
- **B-9 (Low). Episodes: "every place".** Section 7 says every place that shows an
  episode shows its name. The offline queue shows none (DEC-891). Fine, but not listed as
  a known issue.
- **B-10 (Low). Editions Q8.** The design left open "a per-read edition comes with #11 and
  #14 if the owner wants it". Package B (DEC-892) built "Read again" and did not ask.
  It works through the entry's edition and the stamp on each page. Close the question.
- **B-11 (Low). Editions Q11.** The design shows "Edition: not set - Choose" on the item
  page and the log sheet. The log sheet has no edition line (checked in code).
- **B-12 (Low). Editions Q13.** The exported edition has no edition name and no language.
  A "Collector's Edition" entered by hand loses its name in an export and import. The
  language will matter for G-4.
- **B-13 (Low). Editions Q2 and Q4** (D-9, D-10): editions stored before a pick; covers
  not in the asset store.
- **B-14 (Low). Status lines.** `sharing.md` and `episodes-and-counts.md` still say
  "Nothing is built yet". `book-editions.md` is up to date.
- **B-15 (Low). 1.1.0 scope item E.** The #34 design is a draft on the designs branch.
  DEC-866 makes its agreement part of 1.1.0.

## 4. Recommended order for 1.2.0, and what to cut

Order:

1. **Finish 1.1.0.** Settle B-1 and B-2, test B-7 on staging, confirm the defaults of
   D-14, agree the #34 design, merge package C, candidate, release.
2. **One "decide once" round with the owner** on section 2.1, above all X-1 to X-5. One
   sitting. It removes most of the questions the four drafts ask one by one.
3. **M, first half:** the rest of #33 (a record, not a build), then #32. Every later
   package adds jobs.
4. **The Jellyfin template and `episode_ids`** (F Q11). Small, no migration, a real gain
   for the people who use it. Ask the member who wants #36 and #37 the one question now.
5. **G:** titles per reader (Q9, with board game labels), search in the title language
   (Q10), other titles and season names in search (#12 A and B), then the language of a
   view (Q1 to Q4, Q6).
6. **M, second half:** #23 maintenance mode. Before the first 1.2.0 candidate, so the
   upgrade to 1.2.0 can use it.
7. **F, core:** connections, Audiobookshelf audiobooks and podcasts, the waiting list.
   When the answers are there.
8. **H, core:** the cut named in 2.4.
9. **I, core:** the cut named in I-2, with I-1 decided first.
10. **Then, as time allows:** gPodder, the Netflix import (after G), TMDB suggestions, the
    task executor page.

Cut first, in this order, if time is short:

1. #31 beyond the pinning tests (M-2).
2. F: the Netflix import, the "this is an audiobook" switch for feeds (Q9), ebooks from
   Audiobookshelf, listening sessions as history. Then gPodder as a whole until the
   member's answer is known.
3. H: "Because you rated" and the For you page; list versions and "Take changes"; the
   list file.
4. I: rounds, teams, tie-breakers, the translation editor, a sheet on an old play, plays
   in the library export.
5. G: Stats by language and the History filter; the instance language at run time (#17
   can apply at a restart, or wait: Q9 already serves the household); options C and D.
6. The task executor page (keep the task interface, T-7).
7. #23: the admin switch and the banner (M-4).

Do not cut: #32, the decisions of section 2.1, G Q9, the Jellyfin template, the core of I
(the owner's top item since 2026-11-14).

## 5. Questions to add to the owner's lists

1. Existing links at the upgrade to 1.1.0: automatic, or "Ask me" until chosen? (B-1)
2. A session logged by mistake two days ago: should its owner be able to delete it? (B-2)
3. Two people log the same episode and one adds the other: once or twice? (D-7)
4. May the browser load edition covers from the source directly? (D-10)
5. Should the same film and the same book show under each reader's own title? (X-2)
6. A book and its audiobook: one line in a series list, or two? (X-5)
7. A play copied to a linked person: which sheet values do they get, and does a group
   record count for them? (I-1)
8. Sheets are public domain: asked when the sheet is made, or when it leaves? (I-3)
9. On a hosted instance, may an admin see titles from members' libraries in a task log?
   (T-4)
10. The task executor: in 1.2.0 or after? (T-2)
