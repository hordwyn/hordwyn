# Feature research, round 3: ideas that are not planned yet

Written 2026-12-25. Read-only research: nothing was built, no code was changed. All web
sources were read on 2026-12-25 and are listed in section 9 as [n].

## 0. Method and limits

**What was read in the repository:** `README.md`, the user and operator pages under
`docs/modules/ROOT/pages/`, the designs in `docs/design/` (agreed and draft), the plan
`docs/handoff/1.2.0-plan.md`, the owner's list `docs/handoff/v2-notes.md`, the 37 GitLab
issues (#1 to #37), the routes of the web app, and the domain modules for goals, tags,
reviews, lists and sessions.

**What was read outside:** the public issue trackers of three self-hosted trackers (sorted
by thumbs-up on the opening post), public roadmaps with vote counts, store listings, help
and forum pages. No source code of any other tracker was read; only READMEs, issue threads
and public pages.

**Limits, stated plainly:**

- r/selfhosted could not be read: the site refuses the tools used here. Self-hosting
  voices come from a Lemmy thread (through a mirror) [20][21], a player forum [19] and the
  issue trackers [1][2][3] instead.
- These pages refused a direct read or did not render: the Letterboxd import page (403),
  the Hardcover pricing page (403), the Goodreads help page, the Trakt forum post about the
  2026 limits (redirect), the Board Game Arena bug page, the ListenBrainz about page. Where
  only a search-result summary was available, the source is marked "(summary only)" in
  section 9 and the claim should be checked again before a design relies on it.
- Vote and thumbs-up counts are a snapshot of 2026-12-25. They show what the users of
  another product ask for, not what the users of this one will ask for. "Open" and
  "closed" are the state of an issue on that day; whether a closed request was built was
  checked only where a README says so.
- Several ideas depend on terms that were not read (Steam Web API, Trakt API, Plex, Emby,
  Kodi, Komga, ListenBrainz, Last.fm). Each such idea says so. Nothing is built before the
  terms note exists, as for every connector so far.
- Evidence for the accessibility theme is thin. The comparable products publish almost
  nothing about it; that theme rests mostly on this project's own requirements.

**Sizes:** S = a few steps inside an existing package. M = one package of its own
(design round, migration, tests, docs). L = several packages or a new subsystem.

**Ranks** run over all 42 ideas (1 = first). The rank weighs evidence, fit with a
household instance, and size.

## 1. Baseline: what exists and what is planned (not proposed again)

- **Exists (1.0.x, 1.1.0):** twelve kinds; statuses; tags; private notes; ratings with
  half stars (stored 0 to 100); reviews with a spoiler flag and visibility; lists shared
  by link; yearly goals (opt-in, private); Stats with time tiles and "this year so far";
  History; people, links, merge, game groups, shared sessions; the notification rules
  engine with inbox, e-mail, ntfy, Gotify, Discord, Matrix, Apprise and signed webhooks;
  the watched webhook; imports (own CSV and JSON Lines format, the legacy export, Trakt
  files) and the export; an offline queue for one-click logs; OIDC and TOTP; the admin
  area; the REST API with an OpenAPI document; book editions, episode names, counts,
  "Read again"; items added by hand; storage budget and image cache.
- **Planned (1.1.0 rest, 1.2.0):** automatic sharing with linked people; task executor;
  Audiobookshelf; gPodder sync; a ready Jellyfin template; Netflix history file import;
  language per view; instance language; search by other titles and season names; numbered
  lists, optional parts, checklist import, list files, film series lists; Upcoming page and
  release notifications; recommendations ("Next in order", "Because you rated"); score
  sheets with records; plays in the export; maintenance mode.
- **Later 1.x and v2 (owner's list):** roadmap page, browser extension, Android app
  (offline-first), Plex and Emby endpoints, the hub, card games with variants, votable
  lists, campaign unlocks.

Section 7 shows that many of the most wanted features of the other trackers are already
covered by this list.

## 2. Top 10 for the owner

One plain sentence each; details under the id in sections 4 and 5.

1. **MIG-1 TV Time archive import.** TV Time closed on 2026-07-15 and millions of people
   hold an export file with nowhere good to put it; reading that file is the most timely
   way to win new members.
2. **INT-1 Personal access tokens.** The API is already there, but a script, a dashboard
   or a phone app has no safe key of its own to use it; an API that others can build on
   is the most upvoted request in the largest comparable tracker.
3. **INT-2 Calendar feed.** The Upcoming page of 1.2.0 can also be offered as a calendar
   address, so new episodes show up in the calendar people already look at.
4. **LOG-1 Episode and season ratings.** People want to say "this episode was great"
   and not only rate the whole show; for some it is the last thing that keeps them on
   Trakt.
5. **DIS-1 Where to watch.** Show on each film and show which streaming services have it
   in the person's country, and let them filter Planned by the services they pay for.
6. **INT-3 History from the media server.** When someone connects Jellyfin, bring in
   what they already watched there, not only what they watch from now on.
7. **SOC-1 Lists edited together.** A "watch together" list that every member of the
   household can add to and tick off.
8. **STA-1 Year in review.** A calm page per year ("what you watched, read, played and
   with whom") that can be saved as a picture.
9. **BG-1 Ownership and loans, for every kind.** Mark what you own, where it is and who
   borrowed it; today the documentation has to tell people to use a list named "Owned".
10. **MIG-2 Complete personal archive.** One download with everything a person entered
    (today tags, reviews, goals and people are not in the export), also on a schedule,
    and exports in the formats of other trackers so that leaving is as easy as joining.

## 3. Ranked overview

| Rank | Id | Idea | Theme | Size |
|---|---|---|---|---|
| 1 | MIG-1 | TV Time archive import | migration | M |
| 2 | INT-1 | Personal access tokens with scopes | integrations | S |
| 3 | INT-2 | Calendar feed for Upcoming | integrations | S |
| 4 | LOG-1 | Episode and season ratings | logging | M |
| 5 | DIS-1 | Where to watch | discovery | M |
| 6 | INT-3 | History backfill from media servers | integrations | M |
| 7 | SOC-1 | Lists edited together | social | M |
| 8 | STA-1 | Year in review | stats | M |
| 9 | BG-1 | Ownership, shelf and loans for every kind | board games | M |
| 10 | MIG-2 | Complete personal archive, exports in other formats | migration | M |
| 11 | MIG-3 | Goodreads and StoryGraph import with editions | migration | S-M |
| 12 | MIG-4 | Letterboxd import | migration | S |
| 13 | INT-4 | Steam library and playtime | integrations | M |
| 14 | SOC-2 | Suggest an item to a linked person | social | S |
| 15 | DIS-3 | New-season nudge for finished shows | discovery | S |
| 16 | SOC-3 | Profile page by link | social | M |
| 17 | BG-2 | Play challenges as goals | board games | S |
| 18 | MOB-1 | Installable web app with share target | mobile | M |
| 19 | MOB-2 | Plays and score sheets offline | mobile | M |
| 20 | A11Y-1 | Date and time format per person | accessibility | S |
| 21 | A11Y-2 | More page languages and a translation path | accessibility | M |
| 22 | MIG-5 | Trakt account sync | migration | M |
| 23 | LOG-2 | Quotes and dated journal entries | logging | S-M |
| 24 | DIS-2 | "Tonight" picker for the household | discovery | S-M |
| 25 | INT-5 | Kodi sender | integrations | M |
| 26 | INT-6 | Reading progress from comic and ebook servers | integrations | M |
| 27 | STA-2 | Stats by creator and by genre | stats | S |
| 28 | LOG-3 | Time to beat and backlog hours | logging | S-M |
| 29 | LOG-4 | "Played on" for games | logging | S |
| 30 | BG-3 | Share a play as a page or picture | board games | S |
| 31 | BG-4 | Table tools: play timer, first player | board games | S |
| 32 | DIS-4 | Saved filters as smart lists | discovery | M |
| 33 | MOB-3 | Barcode scan to add | mobile | S-M |
| 34 | A11Y-3 | Spoiler-safe episode rows | accessibility | S |
| 35 | OPS-3 | "Bring your history" assistant for new members | operations | S |
| 36 | OPS-1 | Scheduled backup with visible status | operations | M |
| 37 | OPS-2 | Images for ARM boards | operations | S-M |
| 38 | SOC-4 | Read or watch together with progress-locked comments | social | L |
| 39 | INT-7 | Music listens | integrations | L |
| 40 | A11Y-4 | Hide the kinds you do not use | accessibility | S |
| 41 | A11Y-5 | Accessibility page for operators | accessibility | S |
| 42 | LOG-5 | Custom kinds without code | logging | L |

## 4. Ideas by theme

Each entry: who wants it (evidence), size, what it depends on in the existing designs,
privacy or licence concerns, and a sketch.

### 4.1 Logging

#### LOG-1 Episode and season ratings (rank 4, top 10)

- **Who wants it:** Yamtrack issue "Rating Episodes": 27 thumbs-up, open; a commenter
  calls it "the one feature I still want from Yamtrack before I can finally delete my
  Trakt account", another is "missing this from Trakt"; a later comment asks for notes
  per episode too [1][8]. Serializd's store listing leads with "Rate individual
  episodes, seasons, or entire series" [30].
- **Size:** M.
- **Depends on:** the episode rows and names of 1.1.0 (`docs/design/episodes-and-counts.md`),
  the 0 to 100 rating control, the export format (an optional key, added like `edition`),
  the sharing design (what a copy to a linked person carries).
- **Privacy, licence:** private like the entry's rating; a copy to a linked person does
  not carry it (notes stay with the sharer today). No licence question.
- **Sketch:** the menu of an episode row and the log dialog (behind "More") get the star
  control. A season shows a derived line ("Season 2: 4.1 from 8 rated episodes"); nothing
  is written back into the rating of the show, which stays the person's own verdict. The
  item page gets "Best episodes" once five or more are rated. Podcast episodes use the
  same control. The export writes an optional `rating` on an episode entry of `history`,
  only when set.

#### LOG-2 Quotes and dated journal entries (rank 23)

- **Who wants it:** StoryGraph's public roadmap: "Quotes" 275 votes (private notes, at 385
  the most wanted item there, exist here already) [24]; its store listing names a reading
  journal with progress updates [25]. BookWyrm has quotes and comments as their own post
  types next to reviews [27].
- **Size:** S-M.
- **Depends on:** the private note of an entry, progress events (a page or an episode to
  attach to), book editions (the page number belongs to an edition), review visibility.
- **Privacy, licence:** private by default. A quote is somebody else's text: keep it
  private or limit the length when shared on the instance; say so in the dialog.
- **Sketch:** the Notes tab becomes a small journal: entries with a date, optionally a
  page or an episode, and a type (note or quote). "Add a note" is offered in the log
  dialog, so a thought is written down at the moment of logging. Entries are in the
  export. The one long private note of today stays as the first entry.

#### LOG-3 Time to beat and backlog hours (rank 28)

- **Who wants it:** HowLongToBeat exists for this one number; a 2026 comparison calls its
  times "the closest thing this hobby has to a nutrition label" and notes that Backloggd
  added time-played averages in October 2025 [23]. MediaTracker has an open request for
  hours of progress on games [3].
- **Size:** S-M.
- **Depends on:** the IGDB connector; the IGDB API documentation lists a "Game Time To
  Beat" endpoint (its fields were not read) [42]; session durations; the time tiles.
- **Privacy, licence:** HowLongToBeat has no official public API [23], so its data is not
  an option. IGDB data stays under the terms the connector already follows. Averages of
  the instance's own members would reveal individuals in a household: show only the
  person's own time.
- **Sketch:** the game page shows the source's estimate ("about 25 h for the story") next
  to the person's logged time ("you: 11 h"). The Library's Play group can sum the Planned
  games ("your backlog: about 340 h") and sort by length, which is the triage use the
  comparison describes. No estimate is shown when the source has none.

#### LOG-4 "Played on" for games (rank 29)

- **Who wants it:** MediaTracker: "game entry does not include platform" (open) [3].
  Backloggd keeps a "Played on" field and extends its options (summary only) [45]. The
  owner's v2 notes already consider the edition idea for "game remasters".
- **Size:** S.
- **Depends on:** the pattern of book editions (an optional, changeable value on the
  entry, never on the shared item), the platforms the IGDB item lists.
- **Privacy, licence:** none.
- **Sketch:** the entry gets an optional "Played on" (one of the item's platforms, or free
  text), asked once in the session dialog and remembered. Stats get "by platform". It is
  the smallest useful step toward editions for other kinds and prepares BG-1 (which copy
  is owned) and INT-4 (Steam).

#### LOG-5 Custom kinds without code (rank 42)

- **Who wants it:** Ryot's most upvoted issue, "Allow Ryot to track anything" (36
  thumbs-up, open since 2023): people name whisky, restaurants, places, magazines,
  research papers, owned copies; the project announced a rewrite because "the current
  architecture has a hard ceiling" and a beta where "you can track anything" on
  2026-11-30 [2][13]. MediaTracker has requests for extra attributes and more kinds [3].
- **Size:** L.
- **Depends on:** kinds described as data (`docs/design/DESIGN.md` section 5.1), items
  added by hand, the score-sheet builder as the first "definitions made in the UI".
- **Privacy, licence:** none. The risk is scope: this product is a media tracker.
- **Sketch:** an admin defines a kind in the UI: a name, one of the four groups (or
  "Other"), one of the five existing progress models, and a few typed attributes. Items
  of such a kind are added by hand only. Recommendation: do not start it; watch how
  Ryot's version is received, and revisit after score sheets have shown how well
  "definitions as data" works here.

### 4.2 Social and household

#### SOC-1 Lists edited together (rank 7, top 10)

- **Who wants it:** Yamtrack ships it ("add other members to collaborate") [4]. Trakt
  gave collaborative lists to free users in February 2025 [17]. In Yamtrack's sharing
  thread a commenter describes "Movie Night" lists with several collaborators [7]. Ryot
  ("Collection collaboration", closed) and MediaTracker ("watchlist with multiple
  accounts", open) have the same request [2][3]. BookWyrm has group-owned lists [27].
- **Size:** M.
- **Depends on:** `docs/design/lists-and-recommendations-1.2.md` (numbered lists Q1, a
  version per change Q4), links between people (package C), the "list shared" event.
- **Privacy, licence:** editors see the list and who changed it. Showing each editor's
  progress on the items ("seen by everyone") reveals part of their library: only with
  each editor's consent.
- **Sketch:** the owner of a list adds linked people as editors. Each add, remove or move
  is a version that names who did it, with Undo. A numbered list shows the viewer's own
  progress as planned; when all editors agree, a row can also say "everyone has seen it".
  A household's "Watch together" list is then the natural input for DIS-2.

#### SOC-2 Suggest an item to a linked person (rank 14)

- **Who wants it:** Backloggd's roadmap has "Friend Recommendations" at 513 votes [22];
  Serializd's listing has "share recommendations" [30]. The 1.2.0 design leaves "what
  linked people rated" for later (lists design, Q12).
- **Size:** S.
- **Depends on:** the social events of the notification catalogue, the inbox, the "For
  you" page of package H as the place where suggestions collect.
- **Privacy, licence:** an explicit act of the sender; the receiver can mute suggestions
  per person. Nothing about the sender's library is shown beyond the one item.
- **Sketch:** "Suggest to..." on an item page picks a linked person and takes one line
  of text. The receiver gets an inbox entry and a row under "For you" with the reason
  "Suggested by <name>", "Add as Planned" and "Not interested". Fits the product's rule
  that social features are explicit, never automatic.

#### SOC-3 Profile page by link (rank 16)

- **Who wants it:** Yamtrack: "Sharing entire tracked library as a Read-only page", 27
  thumbs-up, two more requests closed into it; commenters ask for per-list choices and
  for single logs kept private [1][7]. Ryot sells profile sharing in its paid version
  [5]. `docs/design/DESIGN.md` section 9 already names "profiles with visibility
  private, instance or link"; only lists got it.
- **Size:** M.
- **Depends on:** list links (token, revoke by replacing), review visibility, the Privacy
  settings (visibility of Dropped).
- **Privacy, licence:** the most sensitive idea in this document. Off by default; the
  person chooses kinds and sections; never notes, people, sessions with others, tags, or
  Dropped unless chosen; no indexing by search engines; the link can be revoked; an admin
  of a hosted instance can turn the feature off.
- **Sketch:** Settings > Privacy gets "A page about what I track": a preview, switches
  per section (in progress, finished this year, ratings, public reviews, shared lists),
  then a link like a shared list's. The page has the brand header and nothing to click
  into the instance.

#### SOC-4 Read or watch together with progress-locked comments (rank 38)

- **Who wants it:** StoryGraph lists buddy reads, readalongs and book clubs among its
  features [25]; a search summary of reviews says comments in a buddy read stay hidden
  until a reader reaches that point (not checked on a primary page).
- **Size:** L.
- **Depends on:** automatic sharing (package C), LOG-2 (entries tied to a page or an
  episode), the spoiler flag of reviews, language per view (two people may read different
  editions and languages; a page number alone does not line up).
- **Privacy, licence:** comments are visible to the group only and leave with a member
  who leaves, or stay, as the group decides at the start.
- **Sketch:** linked people start a "together" run on one item. Each writes journal
  entries tied to an episode or a percentage of the book; an entry shows for another
  member only when that member has reached the point. Recommendation: later, after
  package C and LOG-2 are in use.

### 4.3 Discovery

#### DIS-1 Where to watch (rank 5, top 10)

- **Who wants it:** Yamtrack: "Provide Watch Provider/Streaming Provider information"
  (11 thumbs-up, closed) [1]. Trakt moved its "Watch now" filter into the free plan in
  February 2025, together with the new limits [17]. Ryot: a request for a
  notification when a watchlist item arrives on a service the person has [2].
- **Size:** M.
- **Depends on:** the TMDB connector, the weekly refresh and the notifications of
  package H (its design says "no streaming region" for 1.2.0, so this is an addition),
  per-person settings.
- **Privacy, licence:** TMDB's reference for the endpoint says: "In order to use this
  data you must attribute the source of the data as JustWatch." It returns providers per
  country (subscription, rent, buy, with ads) and a link to TMDB's own page, no deep
  links [41]. TMDB's cache and non-commercial terms apply as today. Provider logos are
  trademarks: show names as text unless the white-label rule for service logos is met.
  The person's country and services stay on the instance; only the item id goes out.
- **Sketch:** Settings > Account gets "Country" and "My services". A film or show page
  shows "Stream: A, B. Rent: C" with the JustWatch credit. The Library gets a filter "On
  my services" for Planned. Later, with package H's notifications: "Now on a service you
  have".

#### DIS-2 "Tonight" picker for the household (rank 24)

- **Who wants it:** evidence is indirect. The comparison of game trackers lists "no
  recommendation of what to play tonight" as a gap [23]; BG Stats offers filters such as
  owned and never played [33]; the requests for shared watchlists under SOC-1 describe
  the same evening. This is mostly an inference from the product's own positioning ("with
  the people you do it with").
- **Size:** S-M.
- **Depends on:** links and sharing choices (package C), SOC-1, BG-1 for board games,
  the attributes players, playing time and runtime, DIS-1 for the services filter.
- **Privacy, licence:** it reads the Planned items of several people: only among linked
  people who allow it, and it shows the overlap only.
- **Sketch:** "Tonight" asks who is there and how much time there is. For films and shows:
  Planned by everyone present (or on a shared list), within the time, on a service
  someone has. For board games: owned games that fit the number of players and the time,
  the ones not played for longest first. All local, no request leaves the instance.

#### DIS-3 New-season nudge for finished shows (rank 15)

- **Who wants it:** Yamtrack: "Move Completed shows to Planning when a new season drops"
  (17 thumbs-up, closed) and "mark the next season In progress when the current one is
  finished" (13, closed) [1]. A Lemmy commenter names knowing "when a new season of
  something comes out" as their biggest problem [21].
- **Size:** S.
- **Depends on:** package H (weekly refresh Q10, events Q11), the "Up to date" badge.
- **Privacy, licence:** none.
- **Sketch:** a Completed show whose source adds a season gets a "New season" badge and
  an entry under "Coming up". A per-person choice decides whether the status goes back
  to In progress by itself when the first new episode airs; such a change is written in
  History as made by the rule, with Undo.

#### DIS-4 Saved filters as smart lists (rank 32)

- **Who wants it:** Backloggd's roadmap: "More Advanced Filters" 6.6K votes [22].
  MediaTracker: keep filter and sort when coming back from an item (open) [3]. Ryot's
  paid version advertises "supercharged collections" [5]; BG Stats has custom filters
  [33]. The UX design keeps a saved "view" as an option for later.
- **Size:** M.
- **Depends on:** the Library's filter state in the address, lists, the per-person
  preferences on the server.
- **Privacy, licence:** a smart list shared with others would show whatever matches
  later: keep smart lists private in the first version.
- **Sketch:** "Save this view" on the Library stores the filter under a name; it appears
  under Lists with its own icon and always shows what matches now ("Unplayed games I
  own", "Short films, planned").

### 4.4 Stats

#### STA-1 Year in review (rank 8, top 10)

- **Who wants it:** Yamtrack: "Year in Review" (11 thumbs-up, open): plain lists that
  are easy to screenshot, and a clear split between "rated this year" and "watched this
  year" [1][10]. Pocket Casts publishes "Playback" every December [40]; ListenBrainz its
  "Year in Music" [37]; Last.fm a yearly report [38]; BG Stats has "This Year" insights
  and shareable pictures [33]; StoryGraph sells custom wrap-up graphics, and a reviewer
  asks for layouts that are nice to share [25].
- **Size:** M.
- **Depends on:** the monthly stats cache, the "this year so far" panel, goals, the time
  zone rule for years, charts with text equivalents, brand tokens (a white-label page).
- **Privacy, licence:** the page is private. Sharing is an explicit step (a picture or a
  link) with a choice of sections; the "with whom" section names people and is off in a
  shared version by default.
- **Sketch:** Stats gets a "Year" page for any year, available all year (not an event in
  December): totals per group, the most watched, read and played titles, best rated, new
  discoveries, time, people most often with, goals reached, for board games the most
  played games. Imported history counts under its real dates. No badges or streaks,
  which keeps it inside the "not gamified" rule of the UX design.

#### STA-2 Stats by creator and by genre (rank 27)

- **Who wants it:** StoryGraph's roadmap: "Author stats" 370 votes, "Author pages" 337
  [24]. Serializd advertises genre breakdowns [30]. A BG Stats reviewer asks to chart
  plays by mechanism [33].
- **Size:** S.
- **Depends on:** people of an item (authors, directors, designers), the facets of the
  kind descriptors, the Stats tabs.
- **Privacy, licence:** none.
- **Sketch:** each Stats tab gets two tables: "By creator" (most read authors, most
  watched directors, most played designers) and "By genre" (or mechanism for board
  games), each row linking to the filtered Library.

### 4.5 Imports, exports and migration from other trackers

#### MIG-1 TV Time archive import (rank 1, top 10)

- **Who wants it:** TV Time stopped on 2026-07-15. Its owner said the free app was no
  longer sustainable and that personal data would be deleted; the app had more than 26
  million installs; people could request an export until the end [14]. No new export is
  possible now, "a previously saved export still works", and it is a ZIP archive or CSV
  files [15]. Other services built importers within about a week (headline of [16];
  [15] is the page of one of them). In Yamtrack's tracker a commenter notes in July 2026 that the
  shutdown sends many people looking for a new tracker [12].
- **Size:** M.
- **Depends on:** the importers crate (dry run, unmatched list, safe to run twice), the
  show sources and episode lists, and a real sample file: the layout is known here only
  through other services' descriptions, so it must be read from a file a person donates,
  as was done for Trakt.
- **Privacy, licence:** the file is the person's own data and is processed on the
  instance. No licence question. A donated sample must be cleaned of personal data
  before it becomes a test fixture.
- **Sketch:** a card "TV Time" on Settings > Imports and export, first as "Waiting for a
  sample" (the existing pattern), then: upload the ZIP, dry run with counts (shows,
  episodes, films, watchlist), unmatched rows to the list, run. Watch dates become
  history; what the file has no date for counts as "date unknown". Say up front what
  cannot come over (comments, reactions, friends).

#### MIG-2 Complete personal archive, exports in other formats (rank 10, top 10)

- **Who wants it:** Pocket Casts users ask for a real export of their listening data;
  the answer is a subscription list and a data request that "may not include the details
  you're looking for" [39]. Trakt added a self-service data export while answering the
  2025 backlash [17]. Backloggd's roadmap has "Exporting" at 7.7K votes [22]. ListenBrainz
  users ask for CSV export [36]. A forum user wants to switch trackers "without any
  concerns about losing data" [19]. BookWyrm documents moving an account between
  instances [27]. Here: the user page says "The export is not a backup"; the documented
  row has no tags, reviews, goals or people, and plays arrive only with 1.2.0.
- **Size:** M.
- **Depends on:** the `library-export` format (additive keys), score sheets Q14 (plays),
  the job runner and the storage budget (scheduled archives), notifications.
- **Privacy, licence:** the archive holds the names in the person's address book; it is
  theirs. A scheduled archive kept on the server counts toward the person's quota and is
  deleted with the account.
- **Sketch:** "Download everything" writes one ZIP: the library export plus tags,
  reviews, goals, people (names only), lists with their order, and settings. "Every
  month" keeps the last three archives for download and tells the person when one is
  ready. "Export for another tracker" writes the common shapes (a Letterboxd-style CSV
  for films, a Goodreads-style CSV for books, Trakt-style JSON). The same ZIP, imported
  on another instance, is the account move.

#### MIG-3 Goodreads and StoryGraph import with editions (rank 11)

- **Who wants it:** Yamtrack: "Import from Goodreads" (13 thumbs-up, closed) [1]; Ryot
  lists a Goodreads importer [5]; StoryGraph imports from Goodreads [25]; Hardcover
  imports from both (summary only) [28]. `docs/design/DESIGN.md` section 16 names
  Goodreads for v1; the importers crate has the own format, the legacy export and Trakt.
- **Size:** S-M.
- **Depends on:** book editions of 1.1.0 (an ISBN names the edition), "Read again", the
  Open Library rate limit, the unmatched list. Goodreads' own help pages could not be
  read; the columns must come from a real file.
- **Privacy, licence:** the person's own file. None.
- **Sketch:** ISBN rows become the book with that edition; shelves become status and
  lists; dates read become history, extra reads without dates become "earlier times";
  ratings map to the 0 to 100 scale (quarter stars of StoryGraph fit exactly);
  did-not-finish becomes Dropped with the page.

#### MIG-4 Letterboxd import (rank 12)

- **Who wants it:** Yamtrack: "Import from Letterboxd" (12 thumbs-up, open) [1]. People
  leaving Trakt named Letterboxd as one destination [17], so files exist in both
  directions. Letterboxd documents a CSV with watch date, rewatch flag, tags, rating and
  review (summary only; the page refused a direct read) [32].
- **Size:** S.
- **Depends on:** the importers crate, tags, reviews, counts.
- **Privacy, licence:** the person's own file. None.
- **Sketch:** read the account export (diary, ratings, watchlist, lists): diary rows
  become dated views, the rewatch flag a second view, tags become tags, reviews become
  private notes unless the person chooses otherwise, the watchlist becomes Planned.

#### MIG-5 Trakt account sync (rank 22)

- **Who wants it:** MediaTracker's most upvoted issue is "Trakt sync" (7, open) [3]; Ryot
  has "Trakt Integration" open [2]; Yamtrack offers "periodic automatic imports" from
  Trakt and others [4]. People who cannot leave Trakt at once (because their player only
  talks to Trakt [19]) want both to stay in step.
- **Size:** M.
- **Depends on:** the Trakt file importer, the "Connected servers" model of
  `docs/design/integrations-1.2.md` (a job per connection, encrypted credentials,
  back-off, waiting list).
- **Privacy, licence:** the Trakt API terms were not read; they decide whether this is
  possible at all and whether each operator needs their own application.
- **Sketch:** a connection of type "Trakt" that reads the person's history every few
  hours, one way, into the same recording path as the file import. It is a bridge for
  the time a person still uses a Trakt-only player, not a second home for the data.

### 4.6 Integrations

#### INT-1 Personal access tokens with scopes (rank 2, top 10)

- **Who wants it:** Yamtrack's most upvoted issue is "REST API" (60 thumbs-up). The uses
  named in the thread: add-ons for Kodi, a phone app whose developer offers to integrate,
  a tool that keeps several trackers in step, a self-hosted dashboard ("currently
  requires CSV exports"), an assistant that adds items and notes, a webtoon integration
  that today scrapes forms [1][6]. StoryGraph's roadmap: "An API" 312 votes [24]. Ryot
  has an API [5]; Literal published API documentation in February 2026 (summary only)
  [29]. MediaTracker: "Home Assistant Integration" (5, open) [3].
- **Size:** S.
- **Depends on:** the token model of the watched webhook (only a hash is stored, shown
  once), the audit log, the sign-in limits. To check first: how a member who signs in
  only through the identity provider gets an API token today.
- **Privacy, licence:** scopes (read only; log; everything), an optional expiry, "last
  used" on the card, revoke at any time; an admin sees that tokens exist, never their
  value.
- **Sketch:** Settings > Integrations gets "Access tokens" beside the senders. The
  operations page documents two small read calls for dashboards ("in progress now",
  "recently finished") and one worked example each for a dashboard tile and for Home
  Assistant. The API exists; this is the key that lets others build on it, and the
  browser extension and the Android app need it anyway.

#### INT-2 Calendar feed for Upcoming (rank 3, top 10)

- **Who wants it:** Yamtrack ships a calendar address for external apps [4]. MediaTracker:
  "Calendar Sync with iCal" (open) [3]. Simkl keeps calendar sync for paying users
  (summary only) [31]. The 1.2.0 design lists a feed under Q9 as "possibly later".
- **Size:** S.
- **Depends on:** the Upcoming query of package H; a token like a shared list's.
- **Privacy, licence:** the address is a secret stored in a calendar app: one per
  person, revocable, titles and dates only, with a choice of kinds.
- **Sketch:** the Upcoming page gets "Subscribe in a calendar": an address that serves
  the next 90 days as all-day entries ("Severance S2 E3 - Name"), refreshed when the
  calendar app asks. Small, and it reaches people on their phones before any app exists.

#### INT-3 History backfill from media servers (rank 6, top 10)

- **Who wants it:** Yamtrack: "Jellyfin import old data" (24 thumbs-up, open). The
  requester leaves the tracker "unused" while waiting; the suggested detour through
  Trakt failed for another user [1][9]. Ryot: "Import from jellyfin" (closed) [2]. The
  1.2.0 design gives Audiobookshelf "Bring in your history" (Q10) but keeps Jellyfin on
  the webhook, which only sees what is watched from now on.
- **Size:** M.
- **Depends on:** "Connected servers" of `docs/design/integrations-1.2.md` (credentials,
  private hosts through the operator's list, waiting list Q6, the import runner with dry
  run and undo), counts ("earlier times").
- **Privacy, licence:** Jellyfin is GPL: public API documentation only, no code, as
  ruled. Plex and Emby terms were not read. The person connects their own user; only
  "played" data is read.
- **Sketch:** a Jellyfin connection used once: "Bring in your history" lists what the
  server marks as played, with the last date and the play count; the dry run shows
  matches by provider id. A view on the same day as one the webhook already recorded is
  skipped. After that the webhook carries on, or the connection keeps polling if the
  person prefers no template at all.

#### INT-4 Steam library and playtime (rank 13)

- **Who wants it:** Backloggd's roadmap: "Importing - Steam" is first with 20K votes
  [22]. Yamtrack: "Steam Integration" (14 thumbs-up, closed) [1]. A Ryot user wants "Steam
  games and playtime" [13]. HowLongToBeat, Grouvee and Infinite Backlog offer it [23]
  and (summaries only) [43][44].
- **Size:** M.
- **Depends on:** the decision log already says the Steam Web API is to be checked again
  and nothing is built before its terms note exists. The IGDB documentation lists an
  "External Game" endpoint that can map store ids to games (not read in detail) [42].
  Sessions model: a playtime total is not a session.
- **Privacy, licence:** terms unread. Other trackers need the Steam profile to be public
  for the import [43]; a per-person key would avoid that if the terms allow it.
- **Sketch:** a connection "Steam": games owned arrive as Planned (or with BG-1 as
  owned), games with playtime as In progress with a "time played" total on the entry
  that feeds the time tiles without inventing sessions. Refresh daily. The same shape
  would later fit other stores.

#### INT-5 Kodi sender (rank 25)

- **Who wants it:** Yamtrack: "Kodi integration" (26 thumbs-up, open) [1]. In the Lemmy
  thread a broken Kodi add-on of another tracker is "a dealbreaker" [20]. Ryot lists
  Kodi among its automatic sources [5]. The 1.2.0 design says "Kodi: not researched".
- **Size:** M.
- **Depends on:** the watched webhook with `episode_ids` (Q11 of the integrations
  design), INT-1.
- **Privacy, licence:** Kodi's licence and what it means for an add-on were not read. An
  add-on would have to live in its own repository under whatever licence that requires,
  so that the MIT code stays untouched.
- **Sketch:** a very small add-on that posts "finished" to the watched webhook with the
  ids Kodi knows. Before that: a research note on licence and the notification interface.

#### INT-6 Reading progress from comic and ebook servers (rank 26)

- **Who wants it:** Yamtrack: "Komga integration" (20 thumbs-up, open) [1]. StoryGraph
  now lists "sync with Kobo", after reviewers asked for e-reader sync [25]. Package F
  already reads ebooks from Audiobookshelf.
- **Size:** M per server.
- **Depends on:** "Connected servers"; book editions; for comics and manga a source
  (those kinds have none in v1, so items would be created from what the server sends,
  like audiobooks in package F).
- **Privacy, licence:** the terms and API documents of Komga and similar servers were not
  read.
- **Sketch:** the same card as Audiobookshelf: connect, test, bring in history, then
  poll. Pages read arrive as progress on the right volume.

#### INT-7 Music listens (rank 39)

- **Who wants it:** Yamtrack: "Music Tracking" (20 thumbs-up, open) [1]. Ryot: music
  tracker (closed), "Music scrobbling support" (open) [2]. MediaTracker: "Music tracker"
  [3]. In the ListenBrainz forum, hiding one's listening history is listed as something
  the service will not do, with the remark that anyone can run their own server; users
  also ask for editing and deleting listens, duplicate cleanup after an import, and
  correct time zones [36].
- **Size:** L.
- **Depends on:** the music kind (exists, without a source), a music source, and a new
  kind of high-volume event: a person has far more listens than views, which the stats
  cache and History were not sized for.
- **Privacy, licence:** private listening history is the gap named in [36]. The terms of
  ListenBrainz and Last.fm for exports and APIs were not read.
- **Sketch:** first only an import of a person's own export file into counts per album
  and artist (no row per track in History). Receiving listens live is a second, larger
  step. Recommendation: after the music source exists.

### 4.7 Board games

#### BG-1 Ownership, shelf and loans for every kind (rank 9, top 10)

- **Who wants it:** the user documentation lists "No owned mark" under the limits to
  know. BG Stats tracks owned, wishlist and want-to-play, several copies, price and date
  of purchase, where a game is kept, cost per play, and a filter for owned games never
  played [33]. A Ryot user asks for owned copies of films with their format, which
  became its own issue [13]. The Lemmy post that asks for a self-hosted tracker names
  "movies and shows in my collection" as its second need [20]; Trakt caps collections
  for free users [17]. MediaTracker: "Collection" (open) [3].
- **Size:** M.
- **Depends on:** `docs/design/DESIGN.md` section 9a designed the flags for board games;
  the decision log moved them to the first hub package. The notification events "loan
  due" and "a wishlist game is now owned by a linked person" already exist. Book
  editions (the copy owned is an edition), LOG-4, the bulk bar ("Mark owned" was
  designed), Stats ("unplayed owned games", cost per play).
- **Privacy, licence:** ownership is private by default; "who in the household owns it"
  shows only between linked people who agree; prices are never shared.
- **Sketch:** cut ownership loose from the hub and offer it for every kind: Owned,
  Wishlist, Previously owned; optional copy details (edition or platform, format, where
  it is kept, price and date); "Lent to <person> since <date>" with the existing
  reminder. The Library gets the "Owned" filter the UX design already draws.

#### BG-2 Play challenges as goals (rank 17)

- **Who wants it:** BG Stats sells a Challenges add-on: "x times y" (play x games y
  times), ongoing H-index goals, filters and time periods [33]. StoryGraph has reading
  challenges alone or with others, and "Filter reading challenges" has 106 votes on its
  roadmap [24][25].
- **Size:** S.
- **Depends on:** goals (one per year, group and measure today), plays in Stats, game
  groups, the H-index that the design names and that is not computed yet.
- **Privacy, licence:** goals are private; a group challenge is shared with the group by
  choice.
- **Sketch:** a second goal type: "n games, m plays each" over a year or without an end,
  optionally limited to a tag, to owned games or to a game group. Shown as "3 of 10
  games done; next closest: Azul, 8 of 10". As with today's goals: how many of how many,
  never "behind".

#### BG-3 Share a play as a page or picture (rank 30)

- **Who wants it:** BG Stats offers a shareable "Play Overview" and picture grids [33].
  A StoryGraph reviewer wants layouts made for sharing [25].
- **Size:** S.
- **Depends on:** list links, score sheets (records), brand tokens.
- **Privacy, licence:** a play names people: the sharer chooses full names, first names
  or initials; the link can be revoked.
- **Sketch:** "Share" on a play makes a read-only page (game, date, players, scores per
  category when a sheet was used, winner or co-op result) with the brand header, and
  offers it as a picture.

#### BG-4 Table tools: play timer, first player (rank 31)

- **Who wants it:** BG Stats has a play timer and a calculator keyboard for scores [33].
- **Size:** S.
- **Depends on:** the score-sheet table of package I (Q12), the duration of a play, MOB-2.
- **Privacy, licence:** none.
- **Sketch:** "Start a play" opens the dialog with a running timer that fills the
  duration on save (pause allowed), and "Pick who starts" that sets the existing
  starting-player field. Small additions that make the phone the thing on the table.

### 4.8 Operations and admin

#### OPS-3 "Bring your history" assistant for new members (rank 35)

- **Who wants it:** the Yamtrack user who leaves the tracker unused until old history is
  in [9]; Hardcover tells new users to import first because its match score needs the
  library (summary only) [46]; the TV Time closure [14]. Evidence for an assistant as
  such is indirect.
- **Size:** S.
- **Depends on:** the Imports page, "Connected servers", MIG-1, MIG-3, MIG-4, INT-3.
- **Privacy, licence:** none beyond the importers'.
- **Sketch:** a new member's empty Home offers "Where do you come from?": Trakt, TV Time,
  Letterboxd, Goodreads, StoryGraph, a media server, a file, nowhere. Each choice leads
  to the right importer with one honest paragraph: what comes over and what does not.

#### OPS-1 Scheduled backup with visible status (rank 36)

- **Who wants it:** no outside request was found; this is an inference. The operations
  page describes the backup as steps an operator runs by hand, and the TV Time story is a
  reminder of what lost history means to people [14].
- **Size:** M.
- **Depends on:** the task executor (#34), maintenance mode (#23), the storage settings.
  Open point: the app image may not contain the database's dump tool.
- **Privacy, licence:** a dump holds everything. Where it goes and who can read it is
  the operator's decision and must be said on the page; the secrets key is handled as
  the operations page prescribes.
- **Sketch:** a task "Backup now" and a schedule, a row "Last backup: 2 days ago" on the
  Admin overview, and the existing admin notification when the last one is older than a
  set number of days.

#### OPS-2 Images for ARM boards (rank 37)

- **Who wants it:** MediaTracker had a request for an image for the Raspberry Pi (closed)
  [3]; in the ListenBrainz forum a user asks for ARM images for Raspberry Pi and NAS
  devices [36]. No mention of ARM or multi-architecture images was found in the docs,
  the decision log or the changelog; check what the registry holds before planning.
- **Size:** S-M (mostly pipeline time).
- **Depends on:** the release pipeline.
- **Privacy, licence:** none.
- **Sketch:** publish the release image for 64-bit ARM as well and say on the install
  page which boards were tried.

### 4.9 Accessibility and personal settings

#### A11Y-1 Date and time format per person (rank 20)

- **Who wants it:** Ryot: "Date Formats" (9 thumbs-up, open) [2]. Yamtrack: "Date and
  time format settings" (10, closed) [1].
- **Size:** S.
- **Depends on:** the language settings of `docs/design/language-and-search-1.2.md`
  (app language, language for titles, instance language), the time zone setting.
- **Privacy, licence:** none.
- **Sketch:** Settings > Account: date format (as the language does it, or year-month-day,
  day-month-year, month-day-year), 12 or 24 hours, first day of the week. The last one
  matters for the Upcoming page, which groups by week. Someone who reads the app in
  English but writes dates the German way gets both.

#### A11Y-2 More page languages and a translation path (rank 21)

- **Who wants it:** Ryot: "Internationalization" (7 thumbs-up, open) [2]. Yamtrack:
  "Translation to other languages" (12, closed) [1]. Backloggd: "Review Language
  Preference" 767 votes [22]. The 1.2.0 language design offers 41 languages for titles
  while pages and e-mails exist in English and German only, and uses Russian as its
  example of a household language.
- **Size:** M.
- **Depends on:** the Fluent files and the test that keeps locales complete, brand
  overrides of strings. Right-to-left languages are out of scope by an earlier decision.
- **Privacy, licence:** contributed translations need a clear statement that they are
  given under the project's licence. A translation platform has its own terms (not
  researched).
- **Sketch:** add a third page language where a household needs one, and write down how
  a translation is contributed and reviewed (who checks length on small screens, how a
  missing key falls back). A partly translated language is offered as "incomplete"
  rather than hidden.

#### A11Y-3 Spoiler-safe episode rows (rank 34)

- **Who wants it:** thin evidence. Backloggd's roadmap has "Spoiler Markdown" at 1.4K
  votes (for reviews) [22]; the progress-locked comments under SOC-4 answer the same
  worry. Since 1.1.0 this application names episodes on rows, in the next step and in
  toasts, also the ones not watched yet.
- **Size:** S.
- **Depends on:** episode names (1.1.0), Upcoming and notifications (package H).
- **Privacy, licence:** none.
- **Sketch:** a per-person switch "Hide the names of episodes I have not watched": those
  rows, the next step, Upcoming and notifications say "Episode 6" until it is watched.

#### A11Y-4 Hide the kinds you do not use (rank 40)

- **Who wants it:** MediaTracker: "Hide Categories" (4 thumbs-up, open) [3]. Backloggd:
  "Hide Games" 354 votes [22].
- **Size:** S.
- **Depends on:** per-person preferences on the server; the admin's switch for kinds.
- **Privacy, licence:** none.
- **Sketch:** Settings > Account lists the groups and kinds with a switch each. A hidden
  kind disappears from the person's search scopes, chips and Stats tabs; nothing is
  deleted. Fewer controls on every page helps most on small screens and with a screen
  reader.

#### A11Y-5 Accessibility page for operators (rank 41)

- **Who wants it:** thin evidence. A StoryGraph user asks for better contrast of chart
  colours, touch targets of 44 px and better page structure (4 votes, 2023); the
  developer answers that the structure is being improved slowly [26]. This project
  already requires WCAG 2.2 AA and checks pages automatically.
- **Size:** S.
- **Depends on:** the About page (#18), the brand config (contact).
- **Privacy, licence:** none.
- **Sketch:** an "Accessibility" section on About: the target, what is checked
  automatically at every release, known gaps, and how to report a problem. A club or a
  community that runs a white-label instance can point to it.

### 4.10 Mobile and offline

#### MOB-1 Installable web app with share target (rank 18)

- **Who wants it:** MediaTracker: "Add PWA support" (4 thumbs-up, open) [3]. Ryot lists
  PWA support [5]. StoryGraph's roadmap: "Offline mode on mobile app" 130 votes [24].
  Backloggd: an iOS app at 15K votes [22]. Here the Android app and the browser
  extension are "Later 1.x"; a search of the sources found no web app manifest, service
  worker or share target, although the design lists a manifest among the brand outputs.
- **Size:** M.
- **Depends on:** the brand crate (name and icons from the brand config), the offline
  queue, the content security policy, the search palette's add mode.
- **Privacy, licence:** a shared link or text is handled by the instance only. What
  browsers on each phone system support must be checked first.
- **Sketch:** the web app can be installed with the brand's name and icon. "Share" from
  a film, book or game page in another app opens the palette with the title or id filled
  in (the same recognition the browser extension needs). Long-press shortcuts: "Search",
  "Log a play". A bridge until the Android app exists, and most of it is reused there.

#### MOB-2 Plays and score sheets offline (rank 19)

- **Who wants it:** BG Stats is used on the phone at the table and syncs later [33];
  StoryGraph's users ask for an offline mode [24]. In this repository the offline
  queue's own description says plays and sessions stay online-only, while the
  score-sheet draft (Q12) says a scored play is queued offline "like today". One of the
  two has to change before package I is built.
- **Size:** M.
- **Depends on:** the sync commands (a play as a command with a client-made id), the
  people list and the sheet definitions kept in the browser, the scoring code that
  already runs in the browser by design.
- **Privacy, licence:** names of people and a sheet are stored in the browser of that
  device; cleared on sign-out.
- **Sketch:** "Log a play" works without a connection for games already in the library:
  people from the cached list, the sheet from the cache, totals computed on the device,
  "Saved offline, will sync" with Undo as for other logs. The server computes the totals
  again when the play arrives.

#### MOB-3 Barcode scan to add (rank 33)

- **Who wants it:** StoryGraph lists a barcode scanner among its features [25].
- **Size:** S-M.
- **Depends on:** the ISBN search of 1.1.0 (an ISBN is an edition), MOB-1, BG-1 ("scan
  your shelf"). Board games carry their product codes as a reference only, by an earlier
  decision, so scanning is for books first. Browser support for reading barcodes differs
  and must be checked; typing the number stays possible.
- **Privacy, licence:** the camera picture stays on the device; only the number is sent.
- **Sketch:** a camera button in the palette on a phone: scan the back of a book, get
  exactly that edition, choose a status. With BG-1: scan several in a row as "Owned".

## 5. Designed earlier, not scheduled (reminders, not new ideas)

- **BoardGameGeek collection and plays, BG Stats file.** Named for v1 in
  `docs/design/DESIGN.md` section 16, not built. BG Stats itself imports plays from
  BoardGameGeek, Yucata and Board Game Arena [33]. `docs/research/board-game-sources.md`
  says the person's own collection export needs no token and is the way to "replace BGG
  for me". A BG Stats sample file is still awaited. With score sheets in 1.2.0 this is
  the import that fills them.
- **H-index, fives and dimes.** In the design; BG Stats shows H-index, fives, dimes,
  quarters and centuries [33].
- **Web push.** The channel is listed as "not available yet"; MOB-1 would give it a
  home.
- **Radarr and Sonarr, read-only.** "Not available yet" in the user docs; requested in
  Ryot (closed) and Yamtrack (11 thumbs-up) [1][2].
- **Sources and importers for anime and manga.** Yamtrack imports from MyAnimeList,
  AniList and Kitsu [4]; MediaTracker has the request open [3].
- **A rating scale of the person's choice.** MediaTracker: a 10-point scale (4
  thumbs-up) [3]; StoryGraph has quarter stars [25]. Ratings are stored 0 to 100 here, so
  this is a display setting.

## 6. Needs an owner ruling, or not recommended

- **Stremio add-on.** The second most wanted item in two trackers (Yamtrack 37
  thumbs-up, Ryot 10) [1][2][12]. An add-on would only exchange "watched" marks, but
  whether an add-on for that player fits the scope boundary in the README is the owner's
  call. The generic watched webhook already serves anyone who writes such a bridge.
- **Writing into other systems:** "Export lists to Sonarr/Radarr" (24 thumbs-up) and
  "Send watched status to Jellyfin" (17) in Yamtrack [1]. The design keeps those tools
  read-only and calls any push "later, opt-in, off by default". No change proposed.
- **Board Game Arena plays.** No official full export was found (summary only) [35];
  BG Stats does import from it [33]. Not before its terms are read.
- **A public feed and followers.** Reviewers of Serializd and StoryGraph ask for a
  friends' feed [25][30]. The product says it is not a social network; Home's recent
  activity with linked people covers a household.
- **Streaks.** StoryGraph has them [25]; the UX design rules them out.
- **HowLongToBeat data.** No official API [23]; see LOG-3 for the alternative.

## 7. Checked: wanted elsewhere, already covered or planned here

This list is the best evidence that the current plan fits real demand.

| Wanted elsewhere | Here |
|---|---|
| REST API (Yamtrack, 60 thumbs-up) [1][6] | exists with an OpenAPI document; INT-1 adds the key |
| Audiobookshelf (Yamtrack 26; Ryot, closed) [1][2] | 1.2.0, #36 |
| TheTVDB as a second source (Yamtrack 21) [1] | exists |
| Alternative and English titles (Yamtrack 15 and 13) [1] | 1.2.0, #12 and titles per person |
| Ranked lists with an order (Yamtrack 12; StoryGraph 164 votes) [1][24] | 1.2.0, #29 |
| Thumbnails and source answers kept on disk (Yamtrack 16 and 12) [1] | exists (image cache, HTTP cache, storage budget) |
| Private notes (StoryGraph's top item, 385 votes) [24] | exists |
| Items added by hand (MediaTracker) [3] | exists |
| ntfy, Discord, Apprise and other channels (MediaTracker) [3] | exist |
| Sign-in through an identity provider (Ryot, closed) [2] | exists |
| Podcasts and audiobooks as kinds (Yamtrack, MediaTracker) [1][3] | exist |
| Plex (Yamtrack and Ryot, closed) [1][2] | Later 1.x |
| Recommendations (Backloggd, 18K votes) [22] | 1.2.0, #30 |
| Progress when watching out of order (Yamtrack 10) [1][11] | each episode is its own event here, so it should hold; worth one test with the case from that issue (an anthology show, last episode first) |

## 8. What the migration stories teach (for any of the MIG ideas)

- **People move when a service closes or changes its price.** TV Time closed in July
  2026 [14]; Trakt doubled its price and capped free lists in 2025, and users named
  other trackers within days [17][19][21].
- **The export decides what survives.** A subscription list is not a listening history
  [39]; an archive that nobody can import is of little use [15].
- **Old history first.** A tracker that only records from today stays unused [9].
- **Duplicates are the usual damage** when two sources overlap [36]; the importers here
  are already safe to run twice, which is worth saying on the import page.
- **Say what will be lost before the import runs.** The imports design already asks for
  this; every new importer should keep it.

## 9. Sources (all read 2026-12-25)

"(summary only)" means the page itself could not be opened and only a search-result
summary was read.

1. Yamtrack issues sorted by thumbs-up, read through the public GitHub search interface:
   https://github.com/FuzzyGrim/Yamtrack/issues?q=is%3Aissue+sort%3Areactions-%2B1-desc
2. Ryot issues sorted by thumbs-up, same method:
   https://github.com/IgnisDa/ryot/issues?q=is%3Aissue+sort%3Areactions-%2B1-desc
3. MediaTracker issues sorted by thumbs-up, same method:
   https://github.com/bonukai/MediaTracker/issues?q=is%3Aissue+sort%3Areactions-%2B1-desc
4. Yamtrack README: https://raw.githubusercontent.com/FuzzyGrim/Yamtrack/dev/README.md
5. Ryot README: https://raw.githubusercontent.com/IgnisDa/ryot/main/README.md
6. Yamtrack issue 488, REST API: https://github.com/FuzzyGrim/Yamtrack/issues/488
7. Yamtrack issue 317, read-only library page: https://github.com/FuzzyGrim/Yamtrack/issues/317
8. Yamtrack issue 570, rating episodes: https://github.com/FuzzyGrim/Yamtrack/issues/570
9. Yamtrack issue 483, Jellyfin old data: https://github.com/FuzzyGrim/Yamtrack/issues/483
10. Yamtrack issue 1035, Year in Review: https://github.com/FuzzyGrim/Yamtrack/issues/1035
11. Yamtrack issue 1081, watching out of order: https://github.com/FuzzyGrim/Yamtrack/issues/1081
12. Yamtrack issue 798, Stremio add-on: https://github.com/FuzzyGrim/Yamtrack/issues/798
13. Ryot issue 73, track anything: https://github.com/IgnisDa/ryot/issues/73
14. TechCrunch, 2026-07-02, TV Time is shutting down:
    https://techcrunch.com/2026/07/02/popular-tv-tracking-app-tv-time-is-shutting-down-as-company-focuses-on-ai
15. Moviebase, "How to export TV Time data" (page updated 2026-09-11; a competing
    service's page): https://moviebase.app/resources/how-to-export-tv-time-data
16. 9to5Mac, 2026-07-09, headline "As TV Time prepares to shut down, JustWatch launches
    migration tool" (summary only):
    https://9to5mac.com/2026/07/09/as-tv-time-prepares-to-shut-down-justwatch-launches-migration-tool/
17. AlternativeTo news, February 2025, Trakt limits and prices:
    https://alternativeto.net/news/2025/2/trakt-tv-has-set-stricter-limits-for-free-users-and-raised-vip-subscription-prices-by-100-
18. Trakt forum, limits for 2026 (summary only; the address redirected and was not read;
    not relied on above): https://forums.trakt.tv/t/updating-trakt-limits-for-2026/101592
19. Firecore community, "Trakt Alternatives" (posts from May 2025 to December 2026):
    https://community.firecore.com/t/trakt-alternatives/55533
20. Lemmy thread "Selfhosted Trakt.tv alternative?", read through a mirror (the origin
    refused the read): https://scribe.disroot.org/post/1900519
21. Lemmy thread on the Trakt price change, read through a mirror:
    https://scribe.disroot.org/post/2759103/4803704
22. Backloggd roadmap with votes: https://backloggd.com/roadmap/
23. Two Average Gamers, "HowLongToBeat vs Backloggd" (updated 2026-10-27; a third-party
    review): https://www.twoaveragegamers.com/howlongtobeat-vs-backloggd/
24. StoryGraph roadmap with votes: https://roadmap.thestorygraph.com/
25. StoryGraph, App Store listing and reviews:
    https://apps.apple.com/us/app/storygraph-reading-tracker/id1570489264
26. StoryGraph roadmap post "A11y / Accessibility improvements" (2023):
    https://roadmap.thestorygraph.com/requests-ideas/posts/a11y-accessibility-improvements
27. BookWyrm documentation, start page: https://docs.joinbookwyrm.com/
28. Hardcover, App Store listing (summary only):
    https://apps.apple.com/us/app/hardcover-app/id1663379893
29. Literal changelog (summary only): https://literal.club/changelog
30. Serializd, App Store listing and reviews:
    https://apps.apple.com/us/app/serializd/id1581244120
31. Simkl, overview article and extension listing (summary only):
    https://kotaku.com/download/simkl-anime-tv-series
32. Letterboxd, "Importing your data" (summary only; direct read refused):
    https://letterboxd.com/about/importing-data/
33. BG Stats, App Store listing and reviews:
    https://apps.apple.com/us/app/board-game-stats/id892542000
34. BG Stats site (little detail; not relied on above): https://www.bgstatsapp.com/
35. Board Game Arena, request for a full game history export (summary only):
    https://en.boardgamearena.com/bug?id=15687
36. MetaBrainz community, "What do you want in ListenBrainz?":
    https://community.metabrainz.org/t/what-do-you-want-in-listenbrainz/444888
37. MetaBrainz blog, Year in Music 2025 (summary only):
    https://blog.metabrainz.org/2026/01/02/year-in-music-2025-new-and-improved/
38. Last.fm Pro page (summary only): https://www.last.fm/pro
39. Pocket Casts forum, "Listening Data Export" (request 2025-12-30, staff answer
    2026-01-02): https://forums.pocketcasts.com/forums/topic/listening-data-export
40. Pocket Casts support, Playback 2025 (summary only):
    https://support.pocketcasts.com/knowledge-base/playback-2025/
41. TMDB API reference, movie watch providers:
    https://developer.themoviedb.org/reference/movie-watch-providers
42. IGDB API documentation (table of contents only; endpoint sections not read):
    https://api-docs.igdb.com/
43. Grouvee forum on the Steam import (summary only):
    https://discuss.grouvee.com/t/steam-import-data-not-updated-after-initial-import/780
44. Infinite Backlog on AlternativeTo (summary only):
    https://alternativeto.net/software/infinite-backlog/about
45. Backloggd changelog 1.11.0 (summary only): https://backloggd.com/changelog/1_11_0
46. Hardcover blog on its match percentage (summary only):
    https://hardcover.app/blog/match-percentage

Not readable at all, so no claim rests on them: Goodreads help pages, the Hardcover
pricing page, r/selfhosted, the ListenBrainz about page.
