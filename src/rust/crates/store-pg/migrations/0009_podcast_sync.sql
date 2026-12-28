-- 1.2.0: the podcast sync, this server as the gPodder sync server for AntennaPod (issue #37;
-- design integrations-1.2 section 12, DEC-939, DEC-965..DEC-969). Additive: new tables only.

-- Device passwords: a person signs in to the sync API with their user name and one of these,
-- never with the account password. Only the hash of the password is kept; it is shown once.
CREATE TABLE gpodder_passwords (
  id uuid PRIMARY KEY,
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  name text NOT NULL,
  password_hash text NOT NULL UNIQUE,
  created_at timestamptz NOT NULL,
  last_used_at timestamptz
);

CREATE INDEX gpodder_passwords_user ON gpodder_passwords (user_id);

-- Sessions of the login call (the `sessionid` cookie), by the hash of the cookie; they end
-- with their device password.
CREATE TABLE gpodder_sessions (
  session_hash text PRIMARY KEY,
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  password_id uuid NOT NULL REFERENCES gpodder_passwords(id) ON DELETE CASCADE,
  expires_at timestamptz NOT NULL
);

CREATE INDEX gpodder_sessions_password ON gpodder_sessions (password_id);

-- The devices a person's apps registered (id, caption and type as the app sends them).
CREATE TABLE gpodder_devices (
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  device_id text NOT NULL,
  caption text NOT NULL DEFAULT '',
  device_type text NOT NULL DEFAULT 'other',
  updated_at timestamptz NOT NULL,
  PRIMARY KEY (user_id, device_id)
);

-- A person's feeds: subscribed or not, the sync timestamp of the last subscription change
-- (NULL: only named by episode actions), and the link to a podcast item: `new` (not looked
-- up yet), `linked`, `waiting` (on the card: "Find it", "Ignore") or `ignored`; free text
-- checked by the application (review X-8). `planned`: the subscription was put into the
-- library (or found there) once.
CREATE TABLE gpodder_feeds (
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  feed_url text NOT NULL,
  subscribed boolean NOT NULL DEFAULT false,
  changed bigint,
  link_state text NOT NULL DEFAULT 'new',
  item_id uuid REFERENCES catalog_items(id) ON DELETE SET NULL,
  planned boolean NOT NULL DEFAULT false,
  updated_at timestamptz NOT NULL,
  PRIMARY KEY (user_id, feed_url)
);

-- Episode actions as the apps uploaded them (answered back to the person's other devices),
-- with where each stands (`new`, `done`, `logged`, `waiting_feed`, `waiting_episode`,
-- `ignored`) and the episode it was matched to. `uploaded` is the sync timestamp of the
-- upload. An equal action uploaded again is stored once.
CREATE TABLE gpodder_actions (
  id uuid PRIMARY KEY,
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  feed_url text NOT NULL,
  episode_url text NOT NULL,
  guid text,
  device_id text,
  action text NOT NULL,
  at timestamptz NOT NULL,
  started integer,
  position integer,
  total integer,
  uploaded bigint NOT NULL,
  state text NOT NULL DEFAULT 'new',
  item_id uuid REFERENCES catalog_items(id) ON DELETE SET NULL,
  season integer,
  number integer
);

CREATE UNIQUE INDEX gpodder_actions_once
  ON gpodder_actions (user_id, feed_url, episode_url, action, at, (COALESCE(position, -1)));
CREATE INDEX gpodder_actions_uploaded ON gpodder_actions (user_id, uploaded);
CREATE INDEX gpodder_actions_open ON gpodder_actions (user_id, at)
  WHERE state IN ('new', 'waiting_feed', 'waiting_episode');

-- Shared by every person: the podcast a feed address was found as through the podcast
-- source (a person's own "Find it" stays in gpodder_feeds, review F-4), and when a podcast's
-- episodes were last fetched from its feed (`feed_url` NULL for a podcast only matched by
-- hand).
CREATE TABLE podcast_feeds (
  item_id uuid PRIMARY KEY REFERENCES catalog_items(id) ON DELETE CASCADE,
  feed_url text UNIQUE,
  episodes_fetched_at timestamptz
);

-- Review F-2: podcast episodes live in catalog_episodes and catalog_episode_titles with a
-- season and number given once; only the keys the feed names them by are kept here.
CREATE TABLE podcast_episode_keys (
  item_id uuid NOT NULL REFERENCES catalog_items(id) ON DELETE CASCADE,
  season integer NOT NULL CHECK (season > 0),
  number integer NOT NULL CHECK (number > 0),
  media_url text NOT NULL,
  guid text,
  PRIMARY KEY (item_id, season, number),
  UNIQUE (item_id, media_url)
);

CREATE INDEX podcast_episode_keys_guid ON podcast_episode_keys (item_id, guid)
  WHERE guid IS NOT NULL;
