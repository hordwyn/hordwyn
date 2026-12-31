-- 1.2.0: score sheets and campaigns (issue #28, DEC-952, design docs/design/score-sheets-1.2.md sections 7 and 11,
-- DEC-979, DEC-983). Additive: three new tables and three nullable columns on `sessions`.

-- A sheet, shared with every member of the instance; the maker and admins change it. Kept
-- when its maker leaves (owner NULL). A sheet keeps its game: the clean-up of unreferenced
-- catalog items skips an item with a sheet (review I-7; items are never merged).
CREATE TABLE score_sheets (
  id uuid PRIMARY KEY,
  item_id uuid NOT NULL REFERENCES catalog_items(id),
  owner_id uuid REFERENCES users(id) ON DELETE SET NULL,
  -- `game`; `campaign` follows in part 2 (checked in the application)
  kind text NOT NULL DEFAULT 'game',
  -- the current version's name per language, for lists
  name jsonb NOT NULL,
  default_language text NOT NULL,
  current_version int NOT NULL CHECK (current_version > 0),
  -- {"type": "made"}, {"type": "copy", ...}, {"type": "file", ...}, {"type": "archive"}
  origin jsonb NOT NULL DEFAULT '{"type": "made"}',
  licence text NOT NULL DEFAULT 'CC0-1.0' CHECK (licence = 'CC0-1.0'),
  -- the maker agreed to CC0 when the sheet was made (DEC-952 S8)
  cc0_agreed_at timestamptz NOT NULL,
  -- hidden from the lists, never deleted while a play uses it
  removed_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX score_sheets_item ON score_sheets(item_id);

-- Every version of a sheet; one a play used is frozen (`used` is never cleared, also not
-- when that play is undone: the version stays as it was scored).
CREATE TABLE score_sheet_versions (
  sheet_id uuid NOT NULL REFERENCES score_sheets(id),
  version int NOT NULL CHECK (version > 0),
  -- the `sheet` part of the file format, checked by the application
  definition jsonb NOT NULL,
  note text,
  used boolean NOT NULL DEFAULT false,
  created_by uuid REFERENCES users(id) ON DELETE SET NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (sheet_id, version)
);

-- A play scored with a sheet: the version, the typed values and the stored result.
ALTER TABLE sessions
  ADD COLUMN sheet_id uuid,
  ADD COLUMN sheet_version int,
  ADD COLUMN sheet_values jsonb,
  ADD CONSTRAINT sessions_sheet_fkey FOREIGN KEY (sheet_id, sheet_version)
    REFERENCES score_sheet_versions(sheet_id, version),
  ADD CONSTRAINT sessions_sheet_check CHECK (
    (sheet_id IS NULL) = (sheet_version IS NULL) AND (sheet_id IS NULL) = (sheet_values IS NULL));
CREATE INDEX sessions_sheet ON sessions(sheet_id) WHERE sheet_id IS NOT NULL;

-- A campaign (part 2): one game group of its owner follows a campaign sheet's version over
-- the plays of a per-game sheet. Its state is computed from those plays when it is read;
-- only the steps placed per play and the achievements ticked by hand are kept here.
CREATE TABLE campaigns (
  id uuid PRIMARY KEY,
  owner_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  sheet_id uuid NOT NULL,
  sheet_version int NOT NULL,
  game_sheet_id uuid NOT NULL REFERENCES score_sheets(id),
  game_group_id uuid NOT NULL REFERENCES game_groups(id),
  name text NOT NULL,
  started_on date NOT NULL,
  ended_on date CHECK (ended_on IS NULL OR ended_on >= started_on),
  -- {"<session id>": [{"path": 0, "step": 1}, ...]}: the steps placed per play
  placements jsonb NOT NULL DEFAULT '{}',
  -- {"<checklist item>": <plays logged when it was ticked by hand>}
  ticked jsonb NOT NULL DEFAULT '{}',
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  FOREIGN KEY (sheet_id, sheet_version) REFERENCES score_sheet_versions(sheet_id, version)
);
CREATE INDEX campaigns_owner ON campaigns(owner_id);
