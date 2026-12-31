# Design: score sheets (1.2.0, package I, issue #28)

Status: **agreed by the owner on 2026-12-27 (see DEC-950..952; the DEC line wins where it differs)**. Part 1 is built (DEC-976..982); part 2, campaign sheets, is designed in section 11 (DEC-978).
`docs/research/score-sheets.md` (cited as R-n for its findings in section 7, [n] for its
references), the owner's notes in `docs/handoff/v2-notes.md` (2026-11-14) and the hub design
`docs/fable/hub-design.md`. Each question has one **Recommended** option and the
alternatives.

The cut: 1.2.0 ships a sheet builder in the instance, scoring a play with a sheet, and stats
per category. Sharing between instances in 1.2.0 is a sheet file (download, import). The hub
distribution is designed here (section 8) and comes later, after the hub itself.

## 0. Where we start (code of main, 2026-12-24)

- A play is a `Session` (`domain/src/session.rs`, table `sessions`): owner, game item, start,
  duration, place, notes, `incomplete`, an optional game group (`game_group_id`) and a co-op
  outcome (`won`, `lost`, `none`). No sheet, no categories.
- Each player is a `Participant` (table `session_participants`): a People entry, one `score`
  (a float), `winner`, `rank`, `team`, `faction`, `starting_player`, `first_play`.
- The play dialog (`web/src/log_sheet.rs`) takes one score per player and picks the winner
  by hand or "highest score" (`Auto`); co-op and its result sit behind "More".
- The game page's Plays tab (`web/src/plays_tab.rs`) shows plays, time played and the
  person's win rate (`Session::decided`, `result_for`). Stats keep counts per month
  (`stats_item_months`); nothing per category.
- Game groups exist (`game_groups`, `game_group_members`); a play keeps its group.
- Board games come from Wikidata (DEC-792..811): QID as the matching key, the BGG id as a
  plain reference (`bgg_id`, DEC-805). No hub is built (DEC-641 moved it after v1).
- Export (`library-export` version 1, `api/src/ops.rs` `export_rows`): a play is only a
  history entry `{"type": "session", "session_id": ...}`; players and scores are not
  exported today.
- 1.1.0 package C (DEC-896) adds `sessions.progress` and automatic copies of a play to
  linked people (migration 0004).
- Media kinds are already described as data (`crates/kinds`, JSON schemas): the same idea
  fits sheets.

## 1. What a sheet is and where it lives

**Q1. A record of its own, shared in the instance?**

- **Recommended: a score sheet is its own record, linked to one game item and shared with
  every member of the instance** (like a corrected page total). The person who made it and
  admins may change it; others use it or copy it ("Make my own version"). A sheet has
  versions: every saved change is a new version; old versions stay (Q6).
- Alternative A: private per member. Household members would each build the same sheet.
- Alternative B: attributes on the game item (one sheet per game). No variants, no house
  rules, and no room for the hub's many sheets per game.

**Q2. Which kinds?**

- **Recommended: board games only in 1.2.0** (the kind with the `Sessions` progress model and
  scores today). Video games keep their plain scores.
- Alternative: every kind with sessions. Nobody asked for it; it can follow.

## 2. The sheet model

**Q3. Field types (the building blocks).**

- **Recommended: a fixed set of field types, no code** (R-1):

| Type | The person types | Points | Example |
|---|---|---|---|
| `points` | a number | the number itself | "Gold coins: 12" |
| `count` | a whole number | number times a factor | "Tasks done: 4, 3 points each" |
| `table` | a whole number | looked up in a list | "Sets: 1, 3, 6, 10 points for 1 to 4" |
| `check` | yes / no | fixed points when yes | "Longest road card: 2 points" |
| `choice` | one of a list | points of the choice | "Ending: village 5, town 8" |
| `info` | a number | none (stats only) | "Longest railway: 14 tiles" |

  Every field also has: a label, an optional short help text, a **scope** (`player`, `team`
  or `table`), **minus allowed** yes/no (penalties), an optional group (subtotals, e.g.
  "End of game" and "Bonus"), an optional module (Q7), and **stat** yes/no with an
  aggregation (`max`, `min`, `sum`, `average`) for Q10. A `count` or `table` field can be
  marked "also keep the raw value as a stat" (the number of tasks, not only their points).
- Alternative: free form fields with a formula each (more power, harder to build, every sheet
  needs a formula).

**Q4. Formulas.**

- **Recommended: no free formulas in 1.2.0.** The total is the sum of the scoring fields (the
  ones of the player, plus the team's and the table's fields where the sheet says they
  count). `count` and `table` cover multiplication and set collection (R-3). If a real game
  needs more, a later version adds a small evaluator of our own (numbers, field names,
  `+ - * /`, `min`, `max`, `floor`, no loops, no calls out). Not evalexpr: it is AGPL since
  12.0.0 [20]. Not rhai: a full scripting language [22].
- Alternative: the small evaluator now (more to test and explain in the builder).

**Q5. Two sheet shapes, the result, ties, teams, co-op.**

- **Recommended:**
  - **Shape:** `categories` (fields filled once at the end) or `rounds` (one number per
    player per round, rows added at the table; total = sum of rounds; optional target, e.g.
    "game ends at 500"). A rounds sheet may also have category fields (bonus at the end).
  - **Who wins:** `highest`, `lowest`, or `none` (just keep scores). The computed total goes
    into the participant's existing `score`, and the winner follows the rule, so the win
    rate, the Plays tab and the history keep working unchanged (R-4). The person can still
    change the winner by hand; the play then says "winner set by hand".
  - **Ties:** an ordered list of tie-breaker fields ("most coins, then fewest cards");
    if still tied, all tied players win (shared win).
  - **Teams:** a sheet may have team fields; players get a team as today
    (`Participant.team`); the team total is the sum of its players' fields plus team fields;
    every player of the best team is a winner.
  - **Co-op:** a sheet marked co-op has table fields only (or table plus player info
    fields), one shared total, and the existing co-op result (won, lost, no result). An
    optional "won at N points or more" sets the result; the person can change it.
- Alternative: categories only in 1.2.0, rounds later (card games, the owner's v2 item 2,
  would wait).

**Q6. Versions.**

- **Recommended: a version is frozen once a play used it.** Saving a change to a used sheet
  makes a new version; the play keeps the version it was scored with and shows its values
  with that version's labels. Unused versions are overwritten (no clutter while building).
  Each version may carry a one-line change note.
- Alternative: edit in place (old plays could change their meaning: a field renamed or a
  factor changed would rewrite history).

**Q7. Variants, expansions, house rules, campaign content.**

- **Recommended: modules.** A field may belong to a named module ("Expansion: Bridges",
  "Campaign: Circus"). When logging, the person ticks which modules were in play; only their
  fields show. The play stores the ticked modules. A house rule is a copy of the sheet with
  the change ("Make my own version", which records where it came from, Q1).
- Alternative: a separate sheet for every expansion and variant (many near-copies).

**Q8. Campaigns (Dorfromantik unlocks).**

- **Recommended: in 1.2.0 only the running total per game group** (sum and best of the
  group's plays with that sheet, shown in the Plays tab, Q10). Unlock thresholds and the
  unlock state per group ("next: box 5 at 550 points") come in a later version with their
  own small design; the module ticks (Q7) already say what was unlocked in a play.
- Alternative: thresholds and unlock state now (a campaign record per group and sheet, more
  UI in 1.2.0).

**Q9. Labels in several languages.**

- **Recommended: labels in the maker's language, with optional translations per label**
  (`{"en": "Longest river", "de": "Laengster Fluss"}`; the member's language is shown, else
  the first one). The builder has "Add a translation" per field. This matters in the owner's
  household (English, German, Russian) and later in the hub.
- Alternative: one language per sheet; a translation is a copy.

## 3. Stats per category

**Q10. What the stats show and where.**

- **Recommended:**
  - The game's Plays tab gets a **Records** block for the sheet in use: per stat field its
    aggregation ("Longest railway: 18, on 2026-11-13 with the Sunday group"), the best and
    average total, and for co-op games the best total per game group (personal best per
    group). A filter for the sheet when a game has several.
  - The plays table gets one column per stat field (scroll on a phone).
  - Computed when the page is read, by one query over the plays of that game and sheet
    (a person has tens to hundreds of plays of one game, not millions). No new stats cache
    in 1.2.0; the existing cache stays as it is.
  - A field's stat counts only plays scored with a version that has the same field id
    (field ids stay when a label changes).
- Alternative: a per-field stats cache like `stats_item_months` (faster, more code and one
  more thing to rebuild after an import).
- Not in 1.2.0: category stats on the Stats page across games, search facets.

## 4. The builder and the table

**Q11. The builder UI.**

- **Recommended:** on the game page, Plays tab: "Score sheet: none - Make one". The builder
  page has three parts:
  1. **Start:** blank categories sheet, blank rounds sheet, or a copy of another sheet of
     the instance or an imported file (Q13).
  2. **Fields:** a list; each row says it in words ("Tasks done, per table, 3 points each,
     a stat"); add, edit in a small dialog, drag to reorder, group, module.
  3. **Try it:** a live preview with two made-up players (or the table) where the person
     types values and sees the total and the winner, using the same code that scores a real
     play.
  Settings at the top: name, shape, who wins, tie-breakers, co-op and its threshold.
- Alternative: a plain form with all field settings at once (faster to build, harder to
  read on a phone).

**Q12. Scoring a play.**

- **Recommended:** the play dialog asks "Score sheet" (the one last used for this game is
  preselected; "Plain scores" stays possible). With a sheet, the score part becomes a grid:
  fields as rows, players as columns (on a phone one player at a time with a player switch,
  table fields once). Totals update as the person types; the winner (or the co-op result)
  is filled from the rule. Save stores the values with the sheet version, the totals in the
  players' scores and the winner. Offline logging (DEC-237) queues it like today.
  - The sheet's scoring code lives in the `domain` crate and runs both in the browser
    (Leptos) and on the server; the server recomputes the totals and refuses values that do
    not fit the version.
  - A play logged with plain scores can get a sheet later ("Score with a sheet" on the
    play): values typed then, totals replace the plain scores after a confirmation.
- Alternative: a sheet only from the game page ("Score with sheet"), the quick dialog stays
  plain.

**Q12a. Plays copied to linked people (package C).** **Recommended:** the copy carries sheet,
version and values; the receiver sees the same sheet (same instance). No question for the
owner beyond package C's rulings.

## 5. Files, import, export, REST

**Q13. Sharing a sheet before the hub exists.**

- **Recommended: a sheet file.** "Download sheet" gives a JSON file in the sheet format
  (section 6, format `score-sheet`, version 1) with the game's ids (Wikidata QID, BGG id as a
  reference, title) and the licence `CC0-1.0`; "Import sheet" on any instance reads it,
  finds the game by its QID (or asks), and adds the sheet with "imported from file" as its
  origin. The download dialog says once: "Shared sheets are public domain (CC0). Write your
  own labels; do not copy the rulebook." The hub later serves the same format (R-7).
- Alternative: no sharing until the hub.

**Q14. Library export and REST.**

- **Recommended:**
  - Export: a history entry of a play gets an optional `play` object (players by name,
    scores, winner, co-op result, sheet id and version, values), written only when set, like
    the edition in 1.1.0. The instance's sheets used by the person's plays are written as
    extra lines of type `score-sheet` after the rows, or as a second file in the download;
    import reads both. A 1.1 build refuses such a file (`deny_unknown_fields`); say so in the
    release notes, as for editions.
  - REST (additive): `GET/POST /score-sheets`, `GET/PUT /score-sheets/{id}`,
    `GET /score-sheets/{id}/versions/{n}`, `GET /score-sheets/{id}/file`,
    `POST /score-sheets/import`; the play DTO and log-play request get optional `sheet`
    (id, version, modules, values).
- Alternative: sheets and play details in format version 2 (honest, but 1.2.0 is a minor).

## 6. The sheet format (draft)

```json
{
  "format": "score-sheet",
  "version": 1,
  "id": "8c1f...",
  "sheet_version": 3,
  "name": {"en": "Dorfromantik, base game"},
  "game": {"wikidata": "Q...", "bgg": "...", "title": "Dorfromantik: The Board Game"},
  "licence": "CC0-1.0",
  "forked_from": null,
  "shape": "categories",
  "result": {"winner": "none", "coop": true, "coop_won_at": null},
  "tie_breakers": [],
  "modules": [{"id": "m1", "name": {"en": "Campaign content"}}],
  "fields": [
    {"id": "tasks", "type": "points", "scope": "table", "label": {"en": "Tasks"},
     "stat": "max"},
    {"id": "railway", "type": "points", "scope": "table",
     "label": {"en": "Longest railway"}, "stat": "max"},
    {"id": "railway_len", "type": "info", "scope": "table",
     "label": {"en": "Railway length (tiles)"}, "stat": "max"}
  ]
}
```

Limits checked on save and import: at most 60 fields, 12 modules, labels 60 characters,
help texts 200 characters, factors and table entries between -1000 and 1000, no HTML.

Play values stored on the session: `{"modules": ["m1"], "table": {"tasks": 40},
"players": {"<people entry id>": {...}}, "rounds": [{"<people entry id>": 12}]}`.

## 7. Migration (draft only; additive)

The next free number on main is **0004**, taken by 1.1.0 package C. 1.2.0 packages build in
the order M, F, G, H, I (1.2.0 plan), and some may add migrations first, so this one is
**0005 or later**; the number is taken when it is built.

```sql
-- 00NN_score_sheets.sql (DRAFT, not in migrations/ until the owner agreed the design)
CREATE TABLE score_sheets (
  id uuid PRIMARY KEY,
  item_id uuid NOT NULL REFERENCES catalog_items(id),
  owner_id uuid REFERENCES users(id) ON DELETE SET NULL,   -- the maker; kept when they leave
  name jsonb NOT NULL,                                     -- labels per language
  current_version int NOT NULL DEFAULT 1,
  forked_from uuid REFERENCES score_sheets(id) ON DELETE SET NULL,
  forked_from_version int,
  origin jsonb NOT NULL DEFAULT '{}',                      -- {"file": ...} now, {"hub": ...} later
  licence text NOT NULL DEFAULT 'CC0-1.0' CHECK (licence = 'CC0-1.0'),
  removed_at timestamptz,                                  -- hidden, never deleted while used
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX score_sheets_item ON score_sheets(item_id);
CREATE TABLE score_sheet_versions (
  sheet_id uuid NOT NULL REFERENCES score_sheets(id),
  version int NOT NULL CHECK (version > 0),
  definition jsonb NOT NULL,                               -- section 6, checked by the app
  note text,
  used boolean NOT NULL DEFAULT false,                     -- frozen once a play used it (Q6)
  created_by uuid REFERENCES users(id) ON DELETE SET NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (sheet_id, version)
);
ALTER TABLE sessions
  ADD COLUMN sheet_id uuid,
  ADD COLUMN sheet_version int,
  ADD COLUMN sheet_values jsonb,
  ADD COLUMN winner_by_hand boolean NOT NULL DEFAULT false,
  ADD CONSTRAINT sessions_sheet_fkey FOREIGN KEY (sheet_id, sheet_version)
    REFERENCES score_sheet_versions(sheet_id, version);
CREATE INDEX sessions_sheet ON sessions(sheet_id) WHERE sheet_id IS NOT NULL;
```

**Q15. Existing plays.**

- **Recommended:** nothing changes; old plays have no sheet and keep their plain scores. A
  person can give an old play a sheet by hand (Q12). Upgrade test: the seed gets a 1.1.0 play
  with scores, a winner and a co-op play; `upgrade-test` from 1.1.0 must keep them and show
  them with "Plain scores".
- Alternative: none sensible (old plays have no category values to convert).

## 8. Hub distribution (designed, later)

**Q16. What goes where.**

- **Recommended:**
  - **1.2.0 (instance):** sheet model, builder, scoring, stats, the sheet file (Q13). The
    file format already has everything the hub needs: id, version, fork link, game ids,
    licence.
  - **Hub, after hub H1 to H3** (hub-design section 12: read API and `hub` connector, peers,
    review): sheets as a second hub object type next to items. Each sheet version is an
    immutable hub revision; a fork is a sheet with `forked_from`; the game is referenced by
    the hub item (or the QID until board games are hub items). Contributions are CC0 like
    all hub data (DEC-531), go through the same review and trust levels, with one more
    reason code for copied rulebook text. People vote or "use" a sheet; the most used one is
    the default for a game and forks are listed under it.
  - **On the instance, with the hub:** the builder's "Start" gets "From the hub" (search by
    game); a hub sheet is copied into the instance with its origin, and "a newer version is
    on the hub" offers the update (never automatic: plays keep their version). "Share to the
    hub" sends a local sheet as a proposal.
  - **Financing:** decided when the hub opens to other people's instances (after H5).
    Candidates read: Open Source Collective, 10 percent of funds raised [17]; Open Source
    Europe (Belgium), 8 percent plus payment fees online, 10 percent for transfers and
    grants [18]. Money never buys review outcomes (hub-design section 10).
- Alternative A: build a small sheet-only hub in 1.2.0 (a public list of sheet files on the
  reference instance, no review). Faster to have, but a second, weaker review path that the
  real hub later has to replace.
- Alternative B: put sheets in the hub first and the builder after (the owner's two wishes
  in the other order; nobody could score a play in 1.2.0).

## 9. Worked example

An illustration with made-up numbers: a household logs Dorfromantik: The Board Game as
the game group "Sunday group". Someone opens the game, Plays tab, "Make one", blank
categories sheet, co-op. Fields, all for the table: Tasks (points), Flags (points), Longest railway (points, a stat), Longest river
(points, a stat), Railway length and River length (info, stats, "max"), and a module
"Campaign content" for the fields that come with unlocked boxes. The exact points rules are
typed from the household's own scoring card, not from us. At the table the dialog shows one
column (the table), the total adds up, the duration is typed as today. The Plays tab then
says "Best total: 312 (Sunday group, 2026-12-20); longest railway: 18". The household can
download the sheet file and give it to a friend's instance.

## 10. Steps once agreed (test-first, one commit each)

1. Domain: sheet definition, validation, the scoring code (totals, winner, ties, teams,
   co-op), with tests per field type and rule; the format's JSON Schema.
2. Migration, store: sheets, versions, session columns; freezing a used version.
3. App: create, change (new version when used), copy, remove; log a play with a sheet;
   score an old play; package C copies carry the sheet.
4. Web: the builder with live preview; the play dialog grid (phone and desktop); the
   Records block and stat columns on the Plays tab.
5. Sheet file download and import; export/import of play details and sheets; REST.
6. Upgrade seed and `upgrade-test` from 1.1.0; docs (user guide, sheet format page), release
   notes, CHANGELOG.

## Owner questions

1. **Shared or private?** Should a sheet you make be usable by everyone on your instance?
   Example: you build the Dorfromantik sheet, and your partner can use it for their plays
   without building it again. (Recommended: yes, shared; only you and admins change it.)
2. **Rounds in 1.2.0?** Should 1.2.0 also handle games scored round by round? Example: Uno,
   each round you type points, the game ends at 500. (Recommended: yes.)
3. **Formulas?** Is "points per item" and "a points list" enough, or do you know a game that
   needs real formulas? Example: "4 tasks x 3 points" works; "points = railway length minus
   2, but at least 0" would need a formula. (Recommended: no formulas in 1.2.0.)
4. **Dorfromantik points:** on your scoring card, is the score for the longest railway just
   its length, or something else? Is everything scored for the group, nothing per player?
   (This decides the example sheet and a test.)
5. **Campaign unlocks:** is a running group total enough for 1.2.0, with "next unlock at
   550 points" later? Example: the Plays tab says "Sunday group: 2,840 points over 9
   plays". (Recommended: yes, thresholds later.)
6. **Old plays:** may an old play get a sheet afterwards, replacing its plain scores after
   you confirm? Example: last week's play with "Total 280" gets the categories typed in.
   (Recommended: yes.)
7. **Languages:** do you want labels in several languages on one sheet? Example: "Longest
   river" shows as "Laengster Fluss" for a German member. (Recommended: yes, optional.)
8. **Sharing by file in 1.2.0:** fine to share sheets as a downloadable file until the hub
   exists, always as public domain (CC0)? (Recommended: yes.)
9. **Hub later:** agree that hub sharing waits until the hub itself is built (read, peers,
   review), and that money (Open Collective or similar) is decided when other people's
   instances join? (Recommended: yes.)

## 10a. The principle: a generic engine (owner, 2026-12-31; DEC-980)

"It should stay generic either way. The idea is an engine with which players can build
score-sheet logic." Every building block is generic, combinable in the builder and named
generically in code, docs and the UI:

- fields (`number`, `count`, `check`, `info`, `formula`), list and grid layout, scopes
  (`player`, `table`), formulas, modules gated by a tick;
- for part 2: **ladders** (a result mapped to a value by thresholds), **tracks** (stations
  joined by paths of steps, with forks), **unlocks** (a station that opens modules or a
  label) and **checklists**.

Nothing in the code, the format, the docs or the tests is specific to one game. The owner's
example (a co-operative tile game with a campaign) is one use of the blocks and is described
here by structure only. A campaign sheet is a composition of ladder, track, unlocks and
checklist, not a feature of one game. Looking up rules is a later idea (v2 notes).

## 11. Campaign sheets (part 2; DEC-978)

What the owner's example shows (structure only; no game texts, artwork or names):

- **One campaign sheet per campaign**, bound to a game group, with a start date and an
  optional end date. Each play of the group with the per-game sheet belongs to it and gets
  the next **game number** (shown at the top of the per-game sheet, editable;
  `Inputs.game_number`, already in format version 1).
- **A results ladder**: rows of score thresholds, each with a label (the lowest band "0-99",
  then 100, 110, ... up to 400 in the example) and a step count (1 to 15). A play's result
  lands in the highest row whose threshold it reaches (149 in the 140 row) and moves that
  row's steps. Each row keeps a tick count (how often it was reached).
- **A progress track** (as corrected by DEC-984): a graph of stations joined by paths of
  dots; one dot is one step; the group spends a play's steps one by one where it likes, also
  split across branches, as long as every step stays connected to the start through stations
  reached; stations cost no steps; a step may carry a reward. Reaching a station clears it and
  unlocks what the maker set: modules of the per-game sheet, checklist items or a label, from
  the next play on.
- **An achievement checklist** in groups (two in the example), ticked by cleared stations or
  by hand.
- **The per-game sheet** shows unlocked modules as available (pre-ticked "unlocked");
  scoring a module still needs its count.
- **The campaign page**: the ladder with the results so far, the track with the current
  position and the cleared stations, the checklist, the plays with their game numbers. Undo
  of a play moves back (the position is computed from the plays, never stored alone).

The owner's answers to the questions asked (2026-12-31):

1. Game number: only the play's number within the campaign (the crown has no meaning).
2. Ladder: the result's row gives the steps ("140 gives 4 steps"); each step is one dot.
3. Track node costs: the dots between stations are the cost; a station is cleared when
   reached and can be used from the next play.
4. Paths: at one point the group may choose left or right.
5. "+heart" fields and markers like a "3" on cards: their meaning is unclear to the owner;
   stations stay generic (label, optional note, what they unlock), no game semantics.
6. Unlocks: automatic when a station is reached; checklist entries may also be ticked by
   hand.

Format room: `SheetDef.kind` already has `campaign` (refused by version 1 builds of part 1);
the campaign definition adds `ladder`, `track` (stations, paths with steps, forks) and
`checklist` blocks, each generic.
