-- 1.2.0: connected servers (package F: issues #36, #25, #42; design integrations-1.2,
-- DEC-937, DEC-938..). Additive: two new tables.

-- A person's connection to their own Audiobookshelf or Jellyfin server. The key is stored
-- encrypted with the server's cipher (secrets registry, purpose `integration_connection`)
-- and never shown again. `kind` and `state` are free text checked by the application
-- (review X-8: the list of kinds will grow). `last_error` holds a category code, never text
-- the remote server sent (review F-6, X-13).
CREATE TABLE integration_connections (
  id uuid PRIMARY KEY,
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  kind text NOT NULL,
  base_url text NOT NULL,
  -- Jellyfin: the user whose history is read; Audiobookshelf: the user the key belongs to
  remote_user text,
  secret bytea NOT NULL,
  state text NOT NULL DEFAULT 'active',
  -- what the poll has read so far (Audiobookshelf: the newest `lastUpdate`)
  cursor jsonb NOT NULL DEFAULT '{}'::jsonb,
  next_sync_at timestamptz,
  failures integer NOT NULL DEFAULT 0,
  last_sync_at timestamptz,
  last_error text,
  -- how many steps the last sync recorded, and the title of the last one
  last_recorded integer NOT NULL DEFAULT 0,
  last_title text,
  -- the run of the sync that holds the connection (#32: a second run waits or stops)
  sync_token uuid,
  sync_claimed_at timestamptz,
  -- the dry run of "Bring in your history", once offered
  history_import uuid,
  created_at timestamptz NOT NULL,
  updated_at timestamptz NOT NULL
);

CREATE INDEX integration_connections_user ON integration_connections (user_id);
CREATE INDEX integration_connections_due ON integration_connections (next_sync_at)
  WHERE state = 'active';

-- A remote item of a connection: linked to a catalog item, waiting for the person (no match:
-- "Find it", "Add by hand", "Ignore"), or ignored. `remote` is what the server said about it
-- (title, authors, year, ISBN, ASIN), shown only to the connection's owner; `last` is the
-- progress the sync saw last (position, finish), kept while a row waits so nothing is lost.
CREATE TABLE integration_links (
  connection_id uuid NOT NULL REFERENCES integration_connections(id) ON DELETE CASCADE,
  remote_id text NOT NULL,
  state text NOT NULL,
  item_id uuid REFERENCES catalog_items(id) ON DELETE SET NULL,
  remote jsonb NOT NULL DEFAULT '{}'::jsonb,
  last jsonb NOT NULL DEFAULT '{}'::jsonb,
  updated_at timestamptz NOT NULL,
  PRIMARY KEY (connection_id, remote_id)
);
