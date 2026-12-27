-- 1.2.0: language and search (package G: issues #22, #17, #12; design language-and-search-1.2,
-- DEC-950, DEC-953..). Additive: one nullable column and three new tables. The language of a
-- logged view (#22) needs no column: it rides in the event's `progress` jsonb (`language`).

-- The instance language (#17): one of the 41 title languages; NULL: the brand's
-- `default_locale`, as before.
ALTER TABLE instance_settings ADD COLUMN language text;

-- Titles of a show or movie in other languages and its alternative titles, as its source
-- gives them with the details (L5, #12 option A). A refresh replaces every row of its source
-- (a changed translation leaves no old row). `translation`: one row per language the source
-- was asked in or answered; an empty title means "asked, none" (TheTVDB is asked per
-- language). `alternative`: other names (TMDB per country, TheTVDB aliases per language).
-- The rows are source data: they go with the rest of it (retention, DEC-453) and are not
-- exported.
CREATE TABLE catalog_item_titles (
  item_id uuid NOT NULL REFERENCES catalog_items(id) ON DELETE CASCADE,
  source text NOT NULL,
  type text NOT NULL CHECK (type IN ('translation', 'alternative')),
  -- ISO 639-1 from the list of 41 (DEC-888); '' when the source names only a country
  language text NOT NULL DEFAULT '',
  -- ISO 3166-1 when the source gives one
  country text NOT NULL DEFAULT '',
  title text NOT NULL,
  fetched_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (item_id, source, type, language, country, title)
);

-- Season names per language (#12 option B), like `catalog_episode_titles` (DEC-888): one row
-- per season and language the source was asked in; '' = asked, none (or only "Season N").
CREATE TABLE catalog_season_titles (
  item_id uuid NOT NULL,
  season int NOT NULL,
  language text NOT NULL,
  title text NOT NULL,
  fetched_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (item_id, season, language),
  FOREIGN KEY (item_id, season)
    REFERENCES catalog_episode_seasons(item_id, season) ON DELETE CASCADE
);

-- A person's own "also known as" title of an item (#12 option C): private to that person,
-- searchable for them, optionally naming a season. It is theirs (exported with their
-- library), not the source's.
CREATE TABLE user_item_titles (
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  item_id uuid NOT NULL REFERENCES catalog_items(id) ON DELETE CASCADE,
  title text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
  season int CHECK (season IS NULL OR season >= 0),
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, item_id, title)
);

CREATE INDEX user_item_titles_item ON user_item_titles (item_id);
