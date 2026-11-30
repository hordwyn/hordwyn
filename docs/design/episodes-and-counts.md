# Design: episode names and counts (1.1.0, package B: issues #10, #11, #14)

Status: **draft for the owner's review** (2026-11-30). Nothing is built. Each question has one
recommended option (marked **Recommended**) and the alternatives. The owner's rulings become
DEC lines (next free DEC-887); then the package is cut into test-first steps.

## 0. Where we start (code of main, 2026-11-30)

- Episodes are stored per show in `catalog_episodes (item_id, season, number, air_date,
  runtime_minutes)` and `catalog_episode_seasons`; no names (DEC-446 kept number, air date
  and runtime only, to stay minimal). Sources with episodes: TMDB (shows) and TheTVDB (shows).
  Anime and podcasts have no episode source. The job
  `catalog.episodes` refetches a season only when it is new, its count or date changed, an
  episode is missing, undated or not aired yet.
- Rows say "Episode 1"; the history says "Season 1, episode 5"; toasts "S1 E5".
- Counts ("Watched 3 times, last on ...", `ItemPageDto.times`): sessions for games and board
  games; whole passes or finished rewatch runs for shows, anime and podcasts; Finished events
  for movies. **Books, manga, comics, audiobooks and music can never count above 1**: their
  progress models have no way to start again after Completed. No per-episode count is shown;
  the library card shows no count.
- Stats count events (completions, pages, episodes, plays, minutes); a hand-set completion
  without a date counts in all-time totals only.

## 1. Sources and their terms (read 2026-11-30)

| Source | Episode names | Alternative orders | Terms for this use |
|---|---|---|---|
| TMDB [1][2][3] | `name` per episode in season details, translated with `language` (default `en-US`) | episode groups: original air date, absolute, DVD, digital, story arc, production, TV; each group episode has `name` and `order` | no rule against names; cache at most 6 months; attribution and the "not endorsed" notice (already shown); non-commercial |
| TheTVDB [4][5][6] | `name` per episode, translations per language | season types: official, dvd, absolute, alternate, regional | attribution with a link; licence pages contradict each other on data ownership; no redistribution |
| TVmaze [7] | `name` per episode | alternate lists | CC BY-SA 4.0: any use with credit, share-alike for redistributed data |
| AniList [8] | no per-episode titles | none | forbids use in competing tracker services without permission |
| Kitsu [9] | per-episode titles | none | terms could not be read |

Reading every source's documentation and terms is fine (DEC-169). No GPL code is involved.

## 2. Episode names (#10)

**Q1. Where names come from, and in which language.**

- **Recommended:** the show's own source (TMDB or TheTVDB, whichever answers its episodes
  today), in the instance language, like the show's title and overview (OT-34). A missing or
  empty name shows "Episode N" as now.
- Alternatives: the member's language (needs names stored per language; most rows would be
  fetched twice); English only (simpler, but German members see English names).

**Q2. Keeping them in sync.**

- **Recommended:** a season is fetched again when one of its episodes has no name yet (this
  also fills existing shows after the upgrade, paced like today's episode job, library shows
  first), and in any case when its stored copy is older than 5 months, for shows in somebody's
  library (TMDB allows 6 months of caching [1]). Search results nobody added keep the
  retention sweep.
- Alternative: a one-off `cli` backfill and no age rule (leaves names older than TMDB allows).

**Q3. Where names show.**

- **Recommended:** on every episode row ("5 - The Battle of Bulbasaur"), in the log dialog
  (the chosen episode with its name), in history rows and toasts ("S1 E5 - The Battle of
  Bulbasaur"), and a "Find an episode" box above the episode list that filters the rows by
  name or number (the owner's follow-up from OT-30: find the three skipped episodes).
- Alternative: rows only.

**Q4. Streaming order and absolute numbers (OT-30: Netflix leaves out and regroups episodes).**

- **Recommended: not in 1.1.0.** Names and the find box make the matching possible now. A
  later issue (`Later 1.x`) adds TMDB episode groups (the "Digital" or "Absolute" order of a
  show where TMDB has one) as a second numbering a person can switch the list to.
- Alternative: build it now (a second episode table per group, a switch on the item page,
  logging stays on TMDB's aired order). Roughly doubles the package.

## 3. Counts (#11)

**Q5. What counts as "a time", per kind.**

- **Recommended:**
  - Watch: a movie each time it is finished; a show or anime each whole pass or finished
    rewatch run (as now); each episode by its views.
  - Read and listen (books, manga, comics, audiobooks, music): each time it is completed
    (needs Q6).
  - Podcasts: whole passes as shows; episodes by their listens.
  - Play (video games, visual novels, board games): each play (session), as now.
  - The word follows the kind: "Watched 3 times", "Read 2 times", "Listened 2 times",
    "Played 14 times".
- Alternative: count every completion event for every kind (also shows completed by hand
  without watching, which reads wrong).

**Q6. Reading a book again (today impossible).**

- **Recommended:** "Read again" (and "Listen again") on a Completed book, comic, manga,
  audiobook or music item, like "Start a rewatch" on a show: the entry goes In progress, the
  page starts at the beginning, finishing completes it again and the count goes up. The pages
  of the reread count in Stats (they were read). A movie needs nothing new: "Watch again"
  logs another finish as today.
- Alternative: no reread run; rereads only through the earlier-times number of Q8 (stats
  and history never see them).

**Q7. Where counts show.**

- **Recommended:** on the item page as a clear line under the title ("Read 2 times, last on
  12 March 2026"; today it hides in the facts line and for shows only when completed); on the
  library card and list row a small "2x" when the count is 2 or more; on an episode row "2x"
  when that episode was seen more than once. The history stays as it is (every time is a row).
- Alternative: item page only.

## 4. Earlier times that were never logged (#14)

**Q8. One number per entry.**

- **Recommended:** "Earlier times (not logged)" on the item page, a number from 0 to 999 per
  library entry; the shown count is logged times plus this number ("Watched 4 times: 1 logged,
  3 earlier"). It never enters Stats, goals or the history, so they stay honest. It is
  exported and imported with the entry (an optional field; the export stays version 1).
- Alternatives: earlier times as undated events (they would count in all-time stats and the
  history); a number per episode as well (much more editing for little gain).

## 5. Migration (draft only; 0003, additive)

```sql
-- 0003_episode_names_and_counts.sql (DRAFT, not in migrations/ until the owner agreed)
ALTER TABLE catalog_episodes ADD COLUMN title text;
ALTER TABLE library_entries
  ADD COLUMN earlier_passes int NOT NULL DEFAULT 0
    CHECK (earlier_passes BETWEEN 0 AND 999);
```

The reread run of Q6 needs no column: like the show rewatch it is a marker event in the
existing `progress` jsonb (DEC-587, DEC-590), now also for the paged and timed models.
Upgrade test from v1.0.1 and from the 1.1.0 state with editions (0002).

## 6. Steps once agreed (test-first, one commit each)

1. Migration 0003, domain and store: episode titles, `earlier_passes`.
2. Connectors: names from TMDB season details and TheTVDB episodes; the refetch rules of Q2.
3. Web: names on rows, log dialog, history, toasts; the find box.
4. App: counts per kind (Q5), the read-again run (Q6), per-episode views, earlier times (Q8).
5. Web: the count line, card chip, episode chip, "Read again", the earlier-times editor.
6. Export/import, REST, upgrade seed and `upgrade-test`; docs and CHANGELOG.

## References (all read 2026-11-30)

1. TMDB API terms of use: https://www.themoviedb.org/api-terms-of-use
2. TMDB TV season details: https://developer.themoviedb.org/reference/tv-season-details
3. TMDB episode group details: https://developer.themoviedb.org/reference/tv-episode-group-details
   and episode groups of a series: https://developer.themoviedb.org/reference/tv-series-episode-groups
4. TheTVDB API information: https://thetvdb.com/api-information
5. TheTVDB terms of service: https://thetvdb.com/tos
6. TheTVDB v4 API: https://thetvdb.github.io/v4-api/swagger.yml
7. TVmaze API: https://www.tvmaze.com/api
8. AniList terms of use: https://anilist.gitbook.io/anilist-apiv2-docs/docs/guide/terms-of-use
9. Kitsu episodes endpoint: https://kitsu.io/api/edge/anime/1/episodes (terms page not readable)
