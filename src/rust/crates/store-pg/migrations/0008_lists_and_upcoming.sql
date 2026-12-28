-- 1.2.0: lists, coming up and suggestions (package H: issues #29, #30, #39; design
-- lists-and-recommendations-1.2, DEC-951, DEC-959..). Additive: three columns with defaults
-- and five new tables. Upcoming releases need no table: they are read from stored dates.

-- Numbered lists (a watch or reading order, T1) and where a list came from (T3, T4):
-- {"type": "list", "id": "<uuid>", "token": "<link token>"?} for a saved copy,
-- {"type": "tmdb_collection", "id": "<id>"} for a film series, {"type": "file"} for an
-- imported list file. NULL: made here by hand. No version log (review H-1): a copy is
-- compared with its original when it is read.
ALTER TABLE lists
  ADD COLUMN numbered boolean NOT NULL DEFAULT false,
  ADD COLUMN origin jsonb;

-- An optional part of a list (T2): left unticked when the list is added to a library.
ALTER TABLE list_items ADD COLUMN optional boolean NOT NULL DEFAULT false;

CREATE INDEX lists_origin ON lists ((origin ->> 'id')) WHERE origin IS NOT NULL;

-- The rows of an imported list file that matched no item (T4): kept with the list, with
-- their title, until the person finds the item or removes the row.
CREATE TABLE list_unresolved (
  list_id uuid NOT NULL REFERENCES lists(id) ON DELETE CASCADE,
  position int NOT NULL,
  kind text NOT NULL,
  title text NOT NULL,
  year int,
  -- source ids as the file gave them (`tmdb:120`, `isbn:...`)
  ids text[] NOT NULL DEFAULT '{}',
  note text,
  optional boolean NOT NULL DEFAULT false,
  PRIMARY KEY (list_id, position)
);

-- "Because you rated" (T7): what a source recommends for a person's highly rated items,
-- fetched by a job, never while a page loads (review H-2). The recommended titles are
-- catalog items (as search results are), so "Add as Planned" and "Not interested" have an
-- identity. A run replaces every row of the person.
CREATE TABLE suggestions (
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  item_id uuid NOT NULL REFERENCES catalog_items(id) ON DELETE CASCADE,
  -- the rated item it was recommended for, and that rating (0..100)
  seed_item_id uuid NOT NULL REFERENCES catalog_items(id) ON DELETE CASCADE,
  seed_rating smallint NOT NULL,
  rank int NOT NULL,
  fetched_at timestamptz NOT NULL,
  PRIMARY KEY (user_id, item_id)
);

-- "Not interested": the item is never suggested to the person again (undo on the page).
-- The item reference is NO ACTION: catalog retention keeps a dismissed item (a deleted one
-- would come back as a new item with the next run).
CREATE TABLE suggestion_dismissals (
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  item_id uuid NOT NULL REFERENCES catalog_items(id),
  dismissed_at timestamptz NOT NULL,
  PRIMARY KEY (user_id, item_id)
);

-- The secret address of a person's calendar feed (#39): only its SHA-256 is kept, so the
-- address is shown once; a new one replaces it, deleting the row turns the feed off.
CREATE TABLE calendar_feeds (
  user_id uuid PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
  token_hash text NOT NULL UNIQUE,
  created_at timestamptz NOT NULL
);

-- The release date the daily notice job saw last for an item, so a moved date can be told
-- ("release date changed", #30). Filled on the first run without notices.
CREATE TABLE release_dates_seen (
  item_id uuid PRIMARY KEY REFERENCES catalog_items(id) ON DELETE CASCADE,
  release_date date NOT NULL,
  seen_at timestamptz NOT NULL
);
