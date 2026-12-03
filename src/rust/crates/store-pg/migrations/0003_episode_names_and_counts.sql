-- 1.1.0: episode names and counts (issues #10, #11, #14; docs/design/episodes-and-counts.md
-- section 5, DEC-887). Additive: one new table, two columns with defaults.

-- Episode names per language (a household reads in several languages). One row per episode
-- and language the source was asked in; an empty title: the source had no name for it in
-- that language (it is not asked again until the stored copy is old, DEC-888).
CREATE TABLE catalog_episode_titles (
  item_id uuid NOT NULL,
  season int NOT NULL,
  number int NOT NULL,
  language text NOT NULL,
  title text NOT NULL,
  fetched_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (item_id, season, number, language),
  FOREIGN KEY (item_id, season, number)
    REFERENCES catalog_episodes(item_id, season, number) ON DELETE CASCADE
);

-- The language a person reads titles and names in; NULL: their app language.
ALTER TABLE users ADD COLUMN content_language text;

-- Earlier times that were never logged: they add to the shown count only (never to stats,
-- goals or the history).
ALTER TABLE library_entries
  ADD COLUMN earlier_passes int NOT NULL DEFAULT 0
    CHECK (earlier_passes BETWEEN 0 AND 999);
