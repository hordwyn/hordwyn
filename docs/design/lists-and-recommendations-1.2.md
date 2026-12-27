# Design: lists, recommendations and upcoming releases (1.2.0, package H: issues #29, #30)

Status: **agreed by the owner on 2026-12-27 (see DEC-950..952; the DEC line wins where it differs)**. Nothing is built yet. Each question has one
**Recommended** option and the alternatives.

## 0. Where we start (code of main, 2026-12-24)

- **Lists** (`lists`, `list_items`): a list has an owner, a name, a description and a
  visibility (private, everyone on the instance, or anyone with a link token). Items are in
  an order (`position`), may have a note, and may be of any kind (a list can mix films, shows
  and books). The owner moves items up and down or drags them.
- "Shared with me" shows the instance-visible lists of linked people; a person page shows the
  lists that person shares; a link opens a read-only page.
- "Add all to my library" adds every item of a list the person may read as Planned and says
  how many were added and how many were there already. There is no choice per item.
- The CSV and legacy imports can put rows into named lists (target `lists`). A list cannot be
  exported or imported as a list, copied, versioned or voted on. Lists made from a source
  (a film series) do not exist.
- The hub is not built. Its design covers the shared catalogue only; the v2 notes say lists
  would be a second hub object, and a list of films would hold source ids, not source data
  (TMDB data stays out of the hub).
- **Release data we already store:** every episode's air date and each season's air date
  (DEC-448), a show's airing status, a movie's release date. The episode job fetches a season
  again while an episode has no date or has not aired yet.
- **Notifications:** the events "item released", "new episode", "new chapter" and "release
  date changed" are in the catalogue and can be subscribed to, but nothing sends them yet
  (DEC-143, notifications page).
- **Recommendations:** none.

## 1. Sources and their terms (read 2026-12-24)

| Source | What it offers | Terms for this use |
|---|---|---|
| TMDB [1]..[6] | movie details `belongs_to_collection` (`id`, `name`, posters); `GET /3/collection/{id}`: `name`, `overview`, `parts[]` with `id`, `name`, `release_date`, `media_type`; `/3/movie/{id}/recommendations` and `/3/tv/{id}/recommendations` (no description of how they are made); `/similar` ("based on genres and keywords", "not always" accurate, says TMDB); `/3/movie/upcoming` (a discover call for the next weeks, per `region`); show details `status`, `in_production`, `last_episode_to_air`, `next_episode_to_air` (shape not documented); `/3/movie/{id}/release_dates` per country with types 1..6 (premiere, theatrical limited, theatrical, digital, physical, TV) | cache at most 6 months; attribution (already shown); non-commercial; source ids in a list file are not TMDB content |
| Open Library [7] | no series field: a live search with `fields=key,title,series` returned no `series` (2026-12-24); no recommendations | no new rights claimed; "not intended to serve as a data backend for third-party services"; User-Agent with contact; 1 request per second (3 identified) |
| Wikidata [8] | "part of the series" (P179) with "series ordinal" (P1545) as qualifier, "follows" / "followed by" (P155, P156): book and film series with an order | CC0 for structured data; our Wikidata connector serves board games only today |
| IGDB [9] | `collections` and `franchises` of a game, release dates (from a summary of the docs; to be checked before use) | free for non-commercial use under the Twitch agreement |

## 2. Lists with an order (#29)

**Q1. An ordered list.**

- **Recommended:** a list can be marked "numbered" (a reading, watch or play order). It then
  shows "1.", "2.", ... and, for each viewer, how far they are from their own library
  ("You: 3 of 7 done") and which item is next ("Next: The Two Towers"). A plain list stays as
  now.
- Alternative: every list is numbered (lists of favourites do not need numbers).

**Q2. Core and extra parts (Harry Potter: the seven books, plus Fantastic Beasts and Cursed
Child).**

- **Recommended:** a list item can be marked "optional". The page shows optional items lighter
  with an "Optional" tag; the import of Q3 leaves them unticked.
- Alternatives: named sections ("Main story", "Extras", "Chronological extras"): more freedom,
  more editing; or separate lists for core and extended.

**Q3. Adding a list to the library as a checklist.**

- **Recommended:** "Add to my library" opens a checklist: every item ticked except optional
  ones and those already in the library (shown as "In your library"). The person unticks what
  they do not want and confirms; the ticked items are added as Planned. "Also save this list
  to my lists" is offered in the same dialog (Q4).
- Alternative: keep "Add all" (no choice) and let people remove what they do not want.

**Q4. Saving someone else's list, and changes after that.**

- **Recommended:** "Save to my lists" makes a copy that remembers where it came from and the
  version it was copied at. Each list counts versions (every add, remove, move or optional
  mark is one). The copy shows "The original changed (2 added, 1 moved) - Take changes /
  Ignore". The copy is the person's own and can be edited freely.
- Alternatives: follow the original live, read-only (no own edits); a plain copy with no link
  (changes never arrive).

**Q5. Votes.**

- **Recommended: no votes in 1.2.0.** On one household instance there are few voters; votes
  belong to the hub (v2), together with curated orders (core, extended, chronological,
  publication).
- Alternative: a "Like" per list on the instance, sorted by likes in "On this instance".

**Q6. Lists from sources (a film series).**

- **Recommended:** movies only in 1.2.0. The movie refresh keeps TMDB's
  `belongs_to_collection` (id and name) in the movie's attributes. A movie that belongs to a
  collection shows "Part of The Lord of the Rings Collection - Make a list" on its page; this
  fetches the collection once and creates a numbered list of its parts in release order (the
  person's own list, which they can edit). Parts with no release date yet go last, marked
  "not released yet".
- Book series: by hand in 1.2.0 (Open Library has no series data we can query). Wikidata
  (P179 with P1545, CC0) can follow later for books and films.
- Game series (IGDB collections and franchises): later, after checking the IGDB docs.
- A franchise across films and shows (all Marvel films and shows in chronological order) is
  not a TMDB collection; it is a list made by hand, shared by file (Q7), and later in the hub.
- Alternative: also store collection membership as a catalogue relation (a "collection"
  object of its own): more model for the same page.

**Q7. Lists as files (the "imported" part).**

- **Recommended:** "Export list" writes a small JSON file (`list-export` version 1): name,
  description, numbered, and per item the source ids (`tmdb:120`, `openlibrary:OL...W`,
  `isbn:...`), kind, title, year, note and optional mark. "Import list" reads such a file:
  each item is resolved through the sources like an import row; unresolved items are listed
  with their title so they can be matched by hand (as in the importer). The file holds ids and
  titles, not source data, so it can be shared freely and is the shape a hub list can take
  later.
- Alternative: lists only within one instance (no file).

## 3. Upcoming releases (#30)

**Q8. What counts as upcoming, and for which items.**

- **Recommended:** for every library entry except Dropped:
  - shows and anime: the next episodes with a stored air date from today on, and a new
    season with a stored season date;
  - movies: a release date in the future;
  - parts of a TMDB collection the person has started (Q6) that are not released yet;
  - any other item whose stored release date is in the future (games, books, when the source
    or the person set one).
  Dates are days, as the sources give them; no times and no streaming region.
- Alternative: only shows In progress (the most useful part, much smaller).

**Q9. Where it shows.**

- **Recommended:** a "Coming up" block on Home (the next 7 days, at most 5 rows: "Fri 3 Jan -
  Severance S2 E3 - Name") and an "Upcoming" page (next 90 days, grouped by week, filter by
  kind). Each row links to the item.
- Alternatives: a calendar grid per month (heavier on a phone); a calendar feed (iCal) to
  subscribe to in another app, possibly later.

**Q10. Keeping dates fresh.**

- **Recommended:** library shows whose airing status is not "ended" or "canceled" get their
  details refreshed once a week on the background lane (new seasons appear in the season
  list); the episode job then fetches the new seasons as today. Library movies with a future
  release date are refreshed weekly too. Everything else keeps the 150-day refresh.
- Alternative: rely on the 150-day refresh (a new season can show up months late).

**Q11. Notifications.**

- **Recommended:** send the existing events: "new episode" on the air date of an episode of a
  show the person has In progress, Planned or Paused; "item released" for a movie or a
  collection part on its release date; "release date changed" when a stored future date moves.
  Each reaches a person once (existing rule). Members subscribe as today; new members get the
  inbox channel for "new episode" on (an inbox entry, no e-mail).
- Alternatives: everything off until subscribed; a daily digest instead of one message per
  episode.

## 4. Recommendations (#30)

**Q12. Where suggestions come from.**

- **Recommended, two kinds, explained on each row:**
  - "Next in order": the next part of a numbered list or a collection the person started
    ("Next in The Lord of the Rings: The Two Towers"), for every kind. Local, no request.
  - "Because you rated Heat 9/10": TMDB recommendations of the person's highest rated movies
    and shows (up to 10 seeds), fetched when the page is opened and kept in the HTTP cache,
    without items already in the library or dismissed. Only the item id goes to TMDB, never
    the person's ratings or library.
- Alternatives: local only (genre overlap in the own library: weak, finds nothing new);
  TMDB "similar" (genres and keywords only); also what linked people rated highly ("Anna
  rated it 9/10"), possibly later, after sharing (package C) is in use.

**Q13. Where suggestions show, and saying no.**

- **Recommended:** a "For you" page (account menu and a Home block with 3 rows). Each row:
  cover, title, the reason line, "Add as Planned" and "Not interested". "Not interested" hides
  that title for the person for good (kept per person, undo on the page).
- Alternative: suggestions inside the item page only ("More like this").

**Q14. Kinds.**

- **Recommended:** "Next in order" for every kind; "Because you rated" for movies and shows in
  1.2.0 (TMDB is the only source with recommendations we have checked). Games can follow after
  the IGDB check; books have no source for it.
- Alternative: wait until more kinds have a source.

## 5. Migration (draft only; 0006, additive)

Main has 0001..0003; package C of 1.1.0 adds 0004; package G (language and search) drafts
0005. If the order of packages changes, the numbers follow at build time.

```sql
-- 0006_lists_and_recommendations.sql (DRAFT, not in migrations/ until the owner agreed)
-- numbered lists, versions and where a copy came from (Q1, Q4, Q6, Q7)
ALTER TABLE lists
  ADD COLUMN numbered boolean NOT NULL DEFAULT false,
  ADD COLUMN version int NOT NULL DEFAULT 1,
  -- {"type": "list", "id": "<uuid>", "version": 3}, {"type": "tmdb_collection", "id": "<id>"}
  -- or {"type": "file"}; NULL: made here by hand
  ADD COLUMN origin jsonb;
-- optional parts (Q2)
ALTER TABLE list_items
  ADD COLUMN optional boolean NOT NULL DEFAULT false;
-- what changed per version, so a copy can say "2 added, 1 moved" (Q4)
CREATE TABLE list_changes (
  list_id uuid NOT NULL REFERENCES lists(id) ON DELETE CASCADE,
  version int NOT NULL,
  change jsonb NOT NULL,           -- {"op": "add" | "remove" | "move" | "optional", "item_id": ..., ...}
  changed_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (list_id, version)
);
-- "Not interested" (Q13); a source id, the title may not be a stored item
CREATE TABLE recommendation_dismissals (
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  external_id text NOT NULL,       -- tmdb:movie:603, tmdb:tv:1399
  dismissed_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, external_id)
);
```

The collection of a movie needs no column (an attribute in the movie's `attributes` jsonb, as
`seasons` for shows). Upcoming releases need no table: they are read from stored dates.
Notifications use the existing deduplication. Lists travel as `list-export` files (Q7); the
library export stays as it is.

## 6. Steps once agreed (test-first, one commit each)

1. Migration 0006, domain and store: numbered, optional, versions and changes, origin,
   dismissals.
2. App: progress per viewer on a numbered list, the checklist add (Q3), copies and "Take
   changes" (Q4), list file export and import (Q7).
3. Connector: TMDB `belongs_to_collection`, collection details, recommendations; "Make a list"
   from a collection (Q6).
4. App and jobs: upcoming read model (Q8), weekly refresh of airing shows and future movies
   (Q10), the release notifications (Q11), recommendations with dismissals (Q12, Q13).
5. Web: list page (numbers, progress, optional, checklist, copy banner, file buttons), Home
   blocks, Upcoming page, For you page.
6. REST, upgrade seed and `upgrade-test` from 1.1.0; docs (user guide, notifications page,
   release notes), CHANGELOG.

## Owner questions

1. **Numbered lists.** Should a list show "You: 3 of 7 done, next: The Two Towers"? Example:
   your "Lord of the Rings" list knows you finished the first film.
2. **Optional parts.** Is an "optional" mark enough (Harry Potter: 7 books ticked, Fantastic
   Beasts and Cursed Child unticked), or do you want named sections ("Main", "Extras")?
3. **Copies.** When you save a friend's list and they add a film later, should your copy say
   "the original changed - take changes?", or should it simply stay as it was?
4. **Votes.** OK to leave votes for the hub (v2)?
5. **Film series from TMDB.** On "The Fellowship of the Ring", a button "Make a list of this
   series" builds the list of the films in release order. Book series by hand for now. OK?
6. **Upcoming.** A "Coming up" block on Home ("Fri - Severance S2 E3") and a page with the
   next 90 days. Which items: everything not Dropped, or only shows you are watching?
7. **Notifications.** Should "new episode" be on by default in the inbox (not e-mail) for
   shows you watch?
8. **Suggestions.** Is it fine that the app asks TMDB "what is like Heat?" (only the film's id
   goes out, never your ratings)? And should suggestions from your linked people ("Anna rated
   it 9/10") come later?

## References (all read 2026-12-24)

1. TMDB collection details: https://developer.themoviedb.org/reference/collection-details
2. TMDB movie details (`belongs_to_collection`): https://developer.themoviedb.org/reference/movie-details
3. TMDB recommendations and similar:
   https://developer.themoviedb.org/reference/movie-recommendations ,
   https://developer.themoviedb.org/reference/movie-similar ,
   https://developer.themoviedb.org/reference/tv-series-recommendations ,
   https://developer.themoviedb.org/reference/tv-series-similar
4. TMDB upcoming movies: https://developer.themoviedb.org/reference/movie-upcoming-list
5. TMDB TV series details (`status`, `next_episode_to_air`):
   https://developer.themoviedb.org/reference/tv-series-details ;
   release dates: https://developer.themoviedb.org/reference/movie-release-dates
6. TMDB API terms of use ("last updated on: October 20, 2023"): https://www.themoviedb.org/api-terms-of-use
7. Open Library search API: https://openlibrary.org/dev/docs/api/search ; developers:
   https://openlibrary.org/developers/api ; licensing: https://openlibrary.org/developers/licensing ;
   live check: https://openlibrary.org/search.json?q=harry%20potter&fields=key,title,series&limit=3
8. Wikidata properties: https://www.wikidata.org/wiki/Property:P179 ,
   https://www.wikidata.org/wiki/Property:P1545 , https://www.wikidata.org/wiki/Property:P155 ,
   https://www.wikidata.org/wiki/Property:P156 ; licensing: https://www.wikidata.org/wiki/Wikidata:Licensing
9. IGDB API docs: https://api-docs.igdb.com/ (game section read from a summary; to be checked)
10. Owner wishes: `docs/handoff/v2-notes.md` (lists and hub, recommendations and upcoming
    releases); notification events: `docs/modules/ROOT/pages/notifications.adoc`
