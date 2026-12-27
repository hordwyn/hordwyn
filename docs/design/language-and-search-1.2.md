# Design: language and search (1.2.0, package G: issues #22, #17, #12)

Status: **agreed by the owner on 2026-12-27 (see DEC-950..952; the DEC line wins where it differs)**. Nothing is built yet. Each question has one
**Recommended** option and the alternatives, except #12 (section 4): the owner wants to
brainstorm it, so it lists options with pros and cons and no recommendation.

## 0. Where we start (code of main, 2026-12-24)

- **Languages of a person.** The app language (`users.locale`; pages are translated into
  English and German only) and, since 1.1.0, the "Language for titles and names"
  (`users.content_language`, DEC-887). The title language is that setting, else the app
  language, else the instance language (DEC-890). It is one of 41 languages that TMDB and
  TheTVDB both offer (`domain::language`, DEC-888), Russian included.
- **The instance language** is the brand's `default_locale` ("en" in the default brand). It
  is read once at start and handed to the source registry (`Registry::with_language`), the
  notification engine and the page language negotiation. Admin > Overview shows it read-only
  in the brand card. It can only be changed by writing a custom brand (OT-34 part 3).
- What the instance language decides today:
  - the title, original title and description of every catalogue item: one copy per item,
    fetched in the instance language for everyone (`catalog-core/src/refresh.rs`, WD-2,
    LB-35);
  - one of the languages the episode job fetches names in (DEC-889);
  - notification and e-mail texts of members without a language, and the page language
    when the browser asks for none we have.
- **Episode names are per language** (`catalog_episode_titles`, 1.1.0). **Item titles are
  not**: a German or Russian reader sees the stored (instance language) title of a show.
- **Seasons** are stored with number, episode count and air date
  (`catalog_episode_seasons`); no name. TMDB sends a season name both in the show details
  (`seasons[].name`) and in the season call the episode job already makes (top-level `name`);
  we do not read it.
- **Search.** Two indexes matter: `catalog` (searchable: `title`, `original_title`,
  `description`) and `library` (per person: `title`, `original_title`, `notes`, `review`).
  Meilisearch is primary, Postgres full text plus `pg_trgm` the fallback (same fields,
  weighted). The palette (`api::ops::search`) answers from the local `catalog` index first,
  then streams the sources' results. The sources are asked in the member's app language, else
  the browser's, else the instance language; not in the title language (a small gap: a person
  with app language German and title language Russian searches the sources in German).
- TMDB's own search matches "original, translated and also known as names" of shows and
  "original, translated and alternative titles" of movies [3][4]. So a source search can find a
  show by another title, but once the item is stored the local index knows only one title and
  the original title.
- **Views** (`progress_events`) and **sessions** record no language.

## 1. Sources and their terms (read 2026-12-24)

| Source | What it offers | Terms for this use |
|---|---|---|
| TMDB [1][2][5] | `GET /3/tv/{id}/translations` and `/3/movie/{id}/translations`: every language in one call, `iso_639_1`, `iso_3166_1`, `data.name` (shows) or `data.title` (movies), often empty. `GET /3/tv/{id}/alternative_titles` (`results[]`) and `/3/movie/{id}/alternative_titles` (`titles[]`): `iso_3166_1`, `title`, `type` ("romanization", "working title", ...). Both can ride on the details call with `append_to_response` (20 items at most) | cache at most 6 months (1.C); delete on termination (1.D); logo and the "not endorsed" notice (already shown); non-commercial; no training of ML/AI with the data |
| TheTVDB [6][7] | `/search` matches "the main title ... including all translations and aliases"; a translation per language (`/series/{id}/translations/{language}`: `name`, `aliases`, `overview`); the extended series record has `aliases` and seasons with a `name`. Only the search part of the spec could be read word for word; the rest must be checked in step 2 | attribution with a link; no redistribution (unchanged) |

Our existing 150-day refresh (DEC-453, DEC-889) already keeps every stored TMDB copy under six
months, so titles fetched with the item follow the same rule.

## 2. Language per view (#22)

**Q1. Where the language is stored.**

- **Recommended: on the view** (each logged episode, finish, page or position), as an optional
  language. "S1 E5 in German" and later "S1 E5 in English" are two views with their own
  language. A session logged with a view takes the view's language (package C links them).
  Nothing is set on old views.
- Alternatives: on the session only (books and shows logged alone have no session); on the
  library entry only (one language per item: cannot say "first German, then English").

**Q2. What "language" means.**

- **Recommended: one language, the one you heard or read** (audio for a show, the text for a
  book). Same list of 41 languages as the title language.
- Alternative: audio and subtitles as two fields ("Japanese, German subtitles"). More
  exact for anime, but twice the choices in the log dialog for every view.

**Q3. Filling it in without extra work.**

- **Recommended:** the log dialog has a small "Language" field, filled with the language of
  the entry's last view; empty on the first view. The quick "Watched" button on an episode row
  uses the last language too. Changing it once changes it for the next views.
- Alternatives: a default per entry set on the item page (one more setting to keep); always
  empty (people would rarely fill it).

**Q4. Does a view in another language count as a rewatch?**

- **Recommended: no, counting does not change** (DEC-887: one watch is once, watching again is
  twice). An episode watched in German and then in English already counts 2 views ("2x"); a
  whole second pass in English is a rewatch run as today.
- Alternative: a new language starts a separate count ("1x German, 1x English").

**Q5. Where it shows.**

- **Recommended:** the history row ("Season 1, episode 5 - Name, in German"), the item page
  line "Watched in German, English", a "Language" filter in History, and a "By language"
  table in Stats (episodes, pages and minutes per language). Views without a language count
  as "not set".
- Alternative: history only in 1.2.0, stats later.

**Q6. Export, import, API.**

- **Recommended:** an optional `language` key on history entries in `library-export`
  version 1 (written only when set), read back by the import; `language` on the progress
  DTO and the log request (additive). A 1.1.x build refuses such a file
  (`deny_unknown_fields`); say so in the release notes.
- Alternative: format version 2.

## 3. Instance language in Admin (#17), and titles per person

**Q7. The setting.**

- **Recommended:** Admin > Instance > "Language of this instance", stored in
  `instance_settings.language` (empty: the brand's `default_locale`, as today). It offers the
  41 title languages. Page and notification texts use it when the app is translated into it,
  else the brand's `default_locale`. A change writes an admin audit row.
- Alternatives: only the translated languages (English, German): a Russian household could
  not make Russian the language of stored titles; keep the brand file only (today).

**Q8. What happens when it changes.**

- **Recommended:** the new language applies at once without a restart (the registry reads it
  like the source switches, not once at start). Items in somebody's library are queued for a
  refresh on the background lane (paced like the names sweep of DEC-889), and the names sweep
  runs at once. Items nobody has follow at their next refresh. The search index follows each
  refresh.
- Alternative: apply on the next restart (simpler, but the admin page would say one thing and
  the app do another until then).

**Q9. Item titles in each person's language (OT-34 part 2, left open by DEC-887).**

With Q7 one household still shares one title language. The owner's household reads English,
German and Russian (DEC-887).

- **Recommended: titles per language in 1.2.0, shows and movies first.** The TMDB details
  refresh also asks for `translations` and `alternative_titles` in the same request
  (`append_to_response`, no extra call) and stores them in `catalog_item_titles`. A person sees
  the title in their title language, else the stored title. Descriptions stay in the instance
  language. TheTVDB shows: translations in the members' title languages, like episode names.
  Books keep the edition title (book editions design, Q10); other kinds keep one title. The same
  rows feed the search (#12 option A).
- Alternatives: descriptions per language too (more text to store and refresh, and TMDB
  often has none); not in 1.2.0 (Q7 alone: one language per household).

**Q10. Searching the sources in the title language.**

- **Recommended:** the palette asks the sources in the person's title language (their
  "Language for titles and names"), else as today. Results then show the titles they will see
  after adding.
- Alternative: keep the app language (today).

## 4. Find a show by a season name or an alternative title (#12, OT-28): options

The case: "Pokemon Indigo League" (Netflix's title) finds nothing. On TMDB it is season 1
("Indigo League") of "Pokemon" (1997). Whether TMDB also lists it as an alternative title of
the show must be checked with a live request before the brainstorm. The options can be
combined.

**Option A: alternative titles and translations in the search.** Every row of
`catalog_item_titles` (Q9) goes into the item's search document as one more searchable field
(`aka`), behind title and original title in weight. The library index gets it too.

- Pros: one change for every show and movie; finds a show by its German, Russian or regional
  title ("Haus des Geldes" finds "Money Heist"); no extra requests if Q9 is done.
- Cons: only titles TMDB or TheTVDB know; OT-28 is solved only if TMDB lists "Indigo League"
  for the show; more noise (romanizations, working titles), so a filter on `type` may be needed.

**Option B: season names lead to the season.** The episode job stores the season name it
already receives (per language, like episode names, `catalog_season_titles`). Names that only
say "Season 1" or "Specials" are stored empty (DEC-888 rule). Each named season gets its own
search entry: "Pokemon - Season 1: Indigo League". Choosing it adds the show and opens it at
that season.

- Pros: solves OT-28 exactly; works for every show whose source names its seasons (anime,
  long-running cartoons, reality shows); no new request.
- Cons: more search documents (one per named season); a new kind of result row in the
  palette; only seasons of shows already stored locally are found (a show nobody added is not
  in the local index at all).

**Option C: the person's own alternative title.** On the item page, "Also known as ...": a
person adds a title ("Pokemon Indigo League"), optionally pointing at a season. It is shared
on the instance (like a page total) and indexed.

- Pros: works for anything (streaming names, nicknames, books, games), no source needed;
  small.
- Cons: someone has to type it once; it helps only after the first time; needs a way to remove
  wrong ones.

**Option D: search the sources more cleverly, store nothing.** When the local index finds
nothing, the palette also tries the text without its last words ("Pokemon Indigo League" then
"Pokemon"), and marks such results "Closest match".

- Pros: no data, no migration.
- Cons: guesswork; often the wrong show; does not lead to the season.

A possible combination for the talk: A (comes almost free with Q9) plus B (solves OT-28), and
C later if names are still missing.

## 5. Migration (draft only; 0005, additive)

Main has 0001..0003; package C of 1.1.0 adds 0004. If another 1.2.0 package lands a migration
first, the number moves up at build time.

```sql
-- 0005_language_and_search.sql (DRAFT, not in migrations/ until the owner agreed)
-- the language a view was watched, read or heard in (#22, Q1); NULL: not set
ALTER TABLE progress_events ADD COLUMN language text;
-- the instance language (#17, Q7); NULL: the brand's default_locale
ALTER TABLE instance_settings ADD COLUMN language text;
-- titles per language and alternative titles (Q9, #12 option A; option C adds 'user')
CREATE TABLE catalog_item_titles (
  item_id uuid NOT NULL REFERENCES catalog_items(id) ON DELETE CASCADE,
  type text NOT NULL CHECK (type IN ('translation', 'alternative', 'user')),
  language text NOT NULL DEFAULT '',  -- ISO 639-1; '' for an alternative title (TMDB gives a country)
  country text NOT NULL DEFAULT '',   -- ISO 3166-1 when the source gives one
  title text NOT NULL,
  source text NOT NULL,               -- tmdb, tvdb, user
  fetched_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (item_id, type, language, country, title)
);
-- season names per language (#12 option B), like catalog_episode_titles (DEC-888)
CREATE TABLE catalog_season_titles (
  item_id uuid NOT NULL,
  season int NOT NULL,
  language text NOT NULL,
  title text NOT NULL,                -- '' = asked, none (or only "Season N")
  fetched_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (item_id, season, language),
  FOREIGN KEY (item_id, season)
    REFERENCES catalog_episode_seasons(item_id, season) ON DELETE CASCADE
);
```

Only the parts of the chosen options are kept. Titles are not exported (source data, TheTVDB
forbids redistribution, as for episode names in DEC-894); a `user` title would be.

## 6. Steps once agreed (test-first, one commit each)

1. Migration 0005, domain and store: view language, instance language, item and season titles.
2. Connectors: TMDB `append_to_response=translations,alternative_titles`, season names from
   the season call; TheTVDB translations and season names (check the spec first).
3. App: instance language at runtime and the refresh on change (Q7, Q8); titles in the
   viewer's language (Q9); the view language with its default (Q1..Q3).
4. Search: the chosen #12 options in both backends (`aka`, season documents, reindex).
5. Web: Admin setting, language field in the log dialog, history, item page, Stats table,
   season result rows.
6. Export/import, REST, upgrade seed and `upgrade-test` from 1.1.0; docs and CHANGELOG.

## Owner questions

1. **Language per view.** When you log "Pokemon S1 E5", should the app ask "in which
   language?" and remember your last answer? Example: you watch in German all week, the field
   stays German; one evening in English, you change it once.
2. **Audio or subtitles?** Is one language enough ("German"), or do you want two
   ("Japanese audio, German subtitles")?
3. **A second language is not a rewatch.** Watching S1 E5 in German and then in English shows
   "2x" on the episode, as today. OK?
4. **Instance language.** Should the admin page offer all 41 languages (so a household could
   pick Russian for stored titles), even though pages and e-mails exist only in English and
   German?
5. **Titles per person.** Should each person see show and movie titles in their own title
   language? Example: one person sees "Money Heist", another "Haus des Geldes", a third
   the Russian title, for the same item.
6. **Finding "Pokemon Indigo League" (brainstorm).** Which of these do you like?
   A: other titles of a show become searchable ("Haus des Geldes" finds "Money Heist").
   B: season names become searchable ("Indigo League" finds Pokemon, season 1).
   C: you can type your own "also known as" title on an item.
   D: the search guesses by dropping words. Any mix is possible.

## References (all read 2026-12-24)

1. TMDB TV series translations: https://developer.themoviedb.org/reference/tv-series-translations
   and movie translations: https://developer.themoviedb.org/reference/movie-translations
2. TMDB TV series alternative titles: https://developer.themoviedb.org/reference/tv-series-alternative-titles
   and movie alternative titles: https://developer.themoviedb.org/reference/movie-alternative-titles
3. TMDB search TV: https://developer.themoviedb.org/reference/search-tv
4. TMDB search movie: https://developer.themoviedb.org/reference/search-movie
5. TMDB TV series details (`seasons[].name`, `append_to_response`, 20 items at most):
   https://developer.themoviedb.org/reference/tv-series-details ;
   append to response: https://developer.themoviedb.org/docs/append-to-response ;
   API terms of use ("last updated on: October 20, 2023"): https://www.themoviedb.org/api-terms-of-use
6. TheTVDB v4 API: https://thetvdb.github.io/v4-api/swagger.yml (search read word for word;
   translations and season names to be checked)
7. TheTVDB API information and terms: https://thetvdb.com/api-information , https://thetvdb.com/tos
   (as recorded in `docs/connectors/tvdb.md`)
8. Owner test notes OT-28, OT-34: `docs/handoff/owner-test-2026-11-15.md`; DEC-887..890 in
   `docs/DECISIONS.md`; the view-language wish in `docs/handoff/v2-notes.md`
