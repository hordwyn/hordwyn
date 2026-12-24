-- 1.1.0: sharing with linked people (issues #13, #15, #19; docs/design/sharing.md section 6,
-- DEC-896). Additive: columns with defaults or NULL, one new table.

-- What a session consumed and the view it was logged with (Q1); for a copy, its original
-- and whether the receiver made it theirs (by hand, or changed it since, Q6).
ALTER TABLE sessions
  ADD COLUMN progress jsonb,
  ADD COLUMN event_id uuid REFERENCES progress_events(id) ON DELETE SET NULL,
  ADD COLUMN copied_from uuid,
  ADD COLUMN copy_kept boolean NOT NULL DEFAULT false;
CREATE INDEX sessions_copied_from ON sessions (copied_from) WHERE copied_from IS NOT NULL;
CREATE INDEX sessions_event ON sessions (event_id) WHERE event_id IS NOT NULL;

-- The receiver's choice per linked person (Q4); NULL: the default of Settings > Privacy.
ALTER TABLE companions ADD COLUMN receive text
  CHECK (receive IN ('auto', 'ask', 'hide'));
ALTER TABLE users ADD COLUMN receive_default text NOT NULL DEFAULT 'auto'
  CHECK (receive_default IN ('auto', 'ask', 'hide'));
-- Links that exist at the upgrade keep how they worked before, a shared row to copy ("Ask
-- me"); links made from now on follow the default, "Add automatically" (Q4, DEC-912).
UPDATE companions SET receive = 'ask' WHERE linked_user IS NOT NULL AND NOT is_self;

-- The one-time offer of earlier sessions after a late link (Q7), until it is answered.
CREATE TABLE share_offers (
  receiver_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  sharer_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  created_at timestamptz NOT NULL,
  PRIMARY KEY (receiver_id, sharer_id)
);
