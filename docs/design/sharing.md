# Design: sharing with linked people (1.1.0, package C: issues #13, #15, #19)

Status: **draft for the owner's review** (2026-12-05). Nothing is built. Each question has one
recommended option (marked **Recommended**) and the alternatives. The owner's rulings become
DEC lines (next free DEC-896). #35 (Copy to my log feedback) is already on main (DEC-867).

## 0. Where we start (code of main, 2026-12-05)

- A person keeps entries in People; an entry can be linked to another account after a link
  request is accepted (`companions.linked_user`). The link is one-way: only the requester's
  entry is linked; the accepter has no entry for the requester (OT-35).
- A session (a play, or "Watched with ...") is the owner's: date, duration, participants
  (People entries), scores, notes. It does **not** record what was consumed: a show session
  does not say which episode, a book session no page. Views and sessions are paired by time
  for the history ("Watched S1 E5 with Anna").
- A linked person sees sessions they took part in read-only (when the owner shares sessions,
  `users.share_sessions`) and copies them one at a time ("Copy to my log"); a copy logs the
  progress only for games and movies, so a show copy adds the show without the episode
  (OT-33). Since DEC-867 the copy names the owner when the copier has a linked entry for
  them, and is never shared back.
- "Watched with ..." is offered only while there is a next step; a view logged alone cannot
  get people later (OT-24).

## 1. A session says what was consumed (needed by #13 and #19)

**Q1.** **Recommended:** a session gets an optional `progress` (the same values as a logged
step: an episode, a page, a position, a finish) and, when it was logged together with a view,
the id of that view. New sessions carry it; old sessions keep pairing by time as today.
Migration 0004, additive (two nullable columns on `sessions`).
- Alternative: keep pairing by time only (a copy can then never be sure which episode it was).

## 2. Linking both ways (#15)

**Q2.** **Recommended:** accepting a link request adds the requester to the accepter's People,
already linked (both have agreed: one asked, the other accepted). The accept dialog shows it
as a ticked option "Add <name> to your people", so it can be unticked. For links accepted
before 1.1.0, the People page shows "Linked with you, not in your people: <name> - Add" once
per such account.
- Alternative: always add without asking; or only offer the button afterwards.

## 3. Adding people to a view after the fact (#13)

**Q3.** **Recommended:** "Add people" on any logged view (a history row, the item page's
History tab, a watched episode's row menu): the people join that view; no second view is
logged and nothing counts twice. Linked people among them get it the way #19 says.
- Alternative: log a new view with the people (counts as watching again; that is what the
  episode row menu does today on a watched episode, which this replaces).

## 4. Automatic sharing (#19)

**Q4. Who decides.** **Recommended:** the receiver, per linked person, with three choices in
People (on the linked person's page) and a default in Settings > Privacy:
"Add to my log automatically" / "Ask me" (today's behaviour: a shared row with "Copy to my
log") / "Don't show". Default for new links: **Add automatically** (the owner: "it must not
become a chore"). The sharer keeps today's switch "Share sessions with linked people" in
Settings > Privacy.
- Alternative: the sharer decides per person; or a default of "Ask me".

**Q5. What arrives.** **Recommended:** the full step, as if the receiver had logged it: the
episode, the page or position, the finish, the play with their own score and result; the
item lands in their library if it is not there; the copy names the sharer ("with <name>")
when the receiver has a linked entry for them (DEC-867). Notes, location and the other
people stay with the sharer.
- Alternative: only the item and the date (today's copy for shows).

**Q6. When the sharer undoes or deletes it.** **Recommended:** an automatic copy follows the
original: it is removed when the sharer undoes or deletes the original, unless the receiver
changed it in between (then it stays theirs). A copy the receiver made by hand ("Ask me",
"Copy to my log") always stays.
- Alternative: copies never follow (a mistaken log stays in everybody's history).

**Q7. Earlier sessions after a late link.** **Recommended:** when a link starts (or a receiver
switches to "Add automatically"), the receiver is offered once: "<name> logged 23 sessions
with you before. Add them to your log?" with a list to untick from. Nothing is copied without
that answer.
- Alternative: copy all earlier ones automatically; or one by one only (today).

**Q8. Notification.** **Recommended:** an automatic copy is announced like today's shared
session (inbox, with Undo for the receiver), so nothing lands unseen.

## 5. The browser's language for new members (owner, 2026-12-05)

**Q9.** **Recommended:** at sign-up, an accepted invite and the first sign-in through the
identity provider, the first language of the browser (`Accept-Language`) that the title
language list offers (DEC-888) is stored as the person's "Language for titles and names"; the
app language stays "automatic". Members whose title language is still empty get it the same
way at their next sign-in. Everybody can change it in Settings > Account. No migration.

## 6. Migration (draft; 0004, additive)

```sql
-- 0004_sharing.sql (DRAFT, not in migrations/ until the owner agreed)
ALTER TABLE sessions
  ADD COLUMN progress jsonb,                                   -- what was consumed (Q1)
  ADD COLUMN event_id uuid REFERENCES progress_events(id) ON DELETE SET NULL,
  ADD COLUMN copied_from uuid,                                 -- the original of a copy (Q6)
  ADD COLUMN copy_kept boolean NOT NULL DEFAULT false;         -- the receiver changed it (Q6)
-- the receiver's choice per linked person (Q4); NULL: the default of Settings > Privacy
ALTER TABLE companions ADD COLUMN receive text
  CHECK (receive IN ('auto', 'ask', 'hide'));
ALTER TABLE users ADD COLUMN receive_default text NOT NULL DEFAULT 'auto'
  CHECK (receive_default IN ('auto', 'ask', 'hide'));
```

## 7. Steps once agreed (test-first)

1. Migration 0004, domain, store: session progress and view, copy origin, receive choices.
2. #15: accept adds the requester (ticked option), "Add <name>" for older one-way links.
3. #13: "Add people" on a logged view.
4. #19: the receive choice, automatic copies with the full step, follow-on undo/delete, the
   offer for earlier sessions, notifications.
5. Q9: the browser's language at sign-up and next sign-in.
6. Export/import (a session's progress, additive), REST, upgrade seed and `upgrade-test`,
   docs, CHANGELOG.
