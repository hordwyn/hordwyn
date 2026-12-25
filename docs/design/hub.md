# Design: the hub (own service; board games, score sheets, lists, votes)

Status: **agreed by the owner on 2026-12-25 (DEC-922)**, all recommended options; hub 0.1 is built in its own repository (hordwyn/hub).
"Build the hub too"; this document brings the hub design up to date so it can be agreed in
one short round. It replaces the build plan of `docs/fable/hub-design.md` (2026-11-09, called
"the old design" below); the old design stays the reference for details that are not repeated
here (validation rules, the signing profile, the legal drafts). Each question has one
**Recommended** option and the alternatives. Inline references are [n]; the list is at the
end. This is not legal advice.

## 0. Where we start (docs and code of main, 2026-12-25)

- **No hub code exists.** The only "hub" in the code is the "You" page of the phone
  navigation. Releases so far: v1.0.0 and v1.0.1; 1.1.0 is being finished; the 1.2.0 designs
  are drafts.
- **The old design** made the hub a role of the instance binary (`[hub] serve = true`), a
  catalogue of items and images only, with signed instance-to-hub requests, edits voted on
  by reviewers, and seven packages H1 to H7.
- **Its 15 owner questions were mostly answered** on the review page of 2026-11-10
  (`docs/fable/round2/owner-answers-2026-11-10.md`, DEC-530, DEC-531, DEC-532): 13 answered,
  2 never looked at and in force as defaults (review timing, search engine), 2 answers asked
  back with no reply on record (image licence, "everything we do"). Section 11 lists all 15.
- **What changed since then:**
  - v1 shipped board games without the hub: the instance has a `wikidata` connector for the
    kind `board_game` (DEC-641, DEC-792), search and details only, through the Action API,
    no bulk listing, no images (DEC-642). Only the Wikidata QID is a matching key; the BGG
    id and the GTINs are reference attributes (DEC-805). Items can be entered by hand.
  - The hub gets **its own repository** when it starts, likely `hordwyn/hub` (DEC-840). The
    website already lives in its own repository and takes the crates `ui` and `brand` as git
    dependencies pinned to a commit (DEC-841).
  - The address is `hub.hordwyn.com`, staging beside it (owner, 2026-11-13,
    `docs/research/domains.md`). The hub address stays a configuration value.
  - The owner's v2 list adds **score sheets from the hub** (the top item), **ordered lists
    people can vote on**, card games with variants, and **Open Collective** as the financing
    idea (`docs/handoff/v2-notes.md`).
  - 1.2.0 (drafts) defines the file formats the hub will carry: `score-sheet` version 1,
    CC0, with an origin slot for the hub (`docs/design/score-sheets-1.2.md`, section 6 and
    Q16), and `list-export` version 1 with source ids instead of source data; votes are
    "left for the hub" (`docs/design/lists-and-recommendations-1.2.md`, Q5, Q7).
- **What the instance offers for reuse:** `ui` (components, no workspace dependencies),
  `brand` (white-label settings), `connectors` (feature `wikidata`; it pulls in
  `catalog-core`, `kinds`, `domain` and `app`), the governed HTTP client in `catalog-core`
  (rate gate, cache, circuit breaker, operator contact), the kind schemas in `kinds`
  (`board_game.json`), and from 1.2.0 the score-sheet rules in `domain`.
- **Numbers:** Wikidata held 4,748 board games and 4,907 items with a BGG id on 2026-11-06
  (`docs/research/board-game-sources.md`, section 2.1). BoardGameGeek has more than 100,000
  (same file); its data may not be used (DEC-190, DEC-530).
- **Catalogue bootstrap:** how the catalogue grows beyond Wikidata is researched separately.
  `docs/research/boardgame-bootstrap.md` did not exist when this was written; see the hook
  in section 12.

## 1. What the hub is and who runs it

**Q1. One more switch in every instance, or a service of its own?**

- **Recommended: a service of its own, in its own repository (DEC-840), built from the
  instance's crates.** A home instance stays a tracker; the hub is a second, public program
  with its own database, releases and version numbers ("hub 0.1"). This **changes DEC-531**,
  which confirmed "a role of the same binary". Reasons: a home instance should not ship a
  public catalogue, a review queue and their attack surface; hub fixes should not wait for
  an app release (the reason the website moved out, DEC-840); the hub's tables stay out of
  the instance's migrations.
- Alternative A: the role in the instance binary (the old design). One codebase and "any
  instance can be a hub", but every instance carries the hub code and both release together.
- Alternative B: no server at first: the catalogue and the sheets as files in a public
  repository, published as a static site; changes arrive as merge requests. Costs nothing
  and cannot be attacked, but has no accounts, no votes and no "Share to the hub" button,
  and contributors need a GitLab account. A dead end for everything after 0.1.

**Q2. What the hub holds.**

- **Recommended: four things, in this order:**
  1. **A board-game catalogue** (the replacement for BoardGameGeek as a data source): games
     and expansions with title, year, players, playing time, age, designers, publishers,
     mechanics, ids (Wikidata QID, BGG id as a plain reference, GTINs).
  2. **Score sheets** for those games, in the `score-sheet` format of 1.2.0: versions,
     copies with a "made from" link, labels in several languages.
  3. **Ordered lists** in the `list-export` format (a reading, watch or play order; core and
     optional parts), across kinds. A list holds references (ids and a title as typed), not
     catalogue data.
  4. **Votes** of people with a hub account on sheets and lists (Q10).
  Other kinds follow later in the order of DEC-532 ("everything we do", movies and shows
  last). Card games with variants (v2 notes, item 2) use the same pieces: a game, sheets of
  the `rounds` shape, variants as copies of a sheet.
- Alternative: the catalogue only (the old design). The owner's top wish (sheets from the
  hub) would wait for a second design.
- Never on the hub: a person's library, plays, scores, ratings, notes or people (section 9).

**Q3. Who runs it: the project, anyone, or both?**

- **Recommended: both, with one main hub.** The project runs the reference hub at
  `hub.hordwyn.com`. The hub's code is open like the app (MIT) and its data is public domain
  (CC0) with a full download and a change feed, so anyone can run a copy or a hub of their
  own, and an instance can be pointed at another hub address. Hubs do not sync accounts,
  votes or open proposals with each other; a second hub can only copy the public data
  (a mirror).
- Alternative A: the project's hub only, closed code or no download. Simpler to explain, but
  the community would depend on one operator; the old design's goal G8 says no.
- Alternative B: real federation (several hubs that exchange changes). Much more to build
  and to moderate; the old design ruled it out as well (non-goals).

## 2. How instances talk to the hub

**Q4. Reading (hub 0.1).**

- **Recommended: a new connector `hub` in the instance, read only.** It implements the
  existing `Search` and `Details` capabilities for `board_game`, plus two calls the
  score-sheet builder uses ("From the hub": the sheets of a game, one sheet file).
  - A hub game arrives like data of any other source and is merged with the existing rules;
    a person's own corrections always win. Field order for board games: the person, the
    hub, Wikidata.
  - Games already in an instance are matched by their QID (`GET /games/by/wikidata/Q...`);
    nothing is migrated.
  - A sheet from the hub is copied into the instance with its origin; "a newer version is
    on the hub" is offered, never applied by itself (score sheets Q16).
  - The Wikidata connector stays: it is the fallback when the hub is off or does not answer,
    and for operators who do not want a hub.
  - Requests carry the plain `User-Agent` (app name and version, `ContactUse::None`): no
    account, no instance name, no operator contact, no key.
- Alternative: each instance downloads the whole catalogue and searches it locally (the hub
  then never sees a search text). Better for privacy and fully offline, but a second local
  catalogue to store, index and refresh. The change feed of 0.1 keeps this possible later.

**Q5. On or off in a fresh instance?**

- **Recommended: off until the admin switches it on** (Admin, Data sources: "Use the Hordwyn
  hub for board games and score sheets", one click, with a line on what is sent). No
  instance talks to a new party without the admin's say.
- Alternative: on by default, like the other sources that need no key. More people would
  use it from day one; it is a new outside connection nobody chose.

**Q6. Publishing (from hub 0.2).**

- **Recommended: publishing needs a personal hub account.** A person signs up on the hub
  (Q8), creates a token on their hub page and pastes it once into their instance
  ("Connect my hub account"). "Share to the hub" on a sheet (later on a list or a game
  correction) sends the proposal with that token. The instance itself is never registered:
  the hub does not learn its address or its admin's contact.
  This **changes the answer HUB-3 of 2026-11-10** ("no account needed; the instance vouches
  with a signed request and a pseudonym per member"). Reasons: one token instead of
  instance keys, signatures and an approval step for every instance; the address of a home
  instance stays private; one account to warn or block when something goes wrong.
- Alternative A: as ruled in November (the old design, sections 3.4 and 6.2). Nobody needs
  an account, but the signing work (package H2) comes before anything can be shared, and
  the hub keeps a list of instances.
- Alternative B: no publishing from instances; people upload sheet files on the hub's web
  page. Least to build; one more step for every sheet.
- The instance-side check that a proposal holds no data from restricted sources (the old
  design, section 6) is only needed for game facts of kinds that have such sources. Board
  games have none in the instance (no BGG connector, DEC-530). It comes with those kinds.

**Q7. When the hub or the network is away.**

- **Recommended: the instance never waits for the hub.**
  - Everything a person uses is stored in their instance: games, sheets and lists are
    copies. A hub outage changes nothing for logging, scoring and stats.
  - Reads go through the governed client: short timeout, cache, circuit breaker; a search
    simply shows the other sources' results.
  - A daily job reads the change feed (`GET /changes?since=`) and refreshes only the games
    and sheets the instance holds. The feed is the same for everyone, so the hub does not
    learn what an instance holds.
  - A proposal is saved locally first and sent by the job queue with a fixed id; sending
    again never makes a duplicate. The page says "Waiting to send", then "Sent, waiting for
    review", "Accepted" or "Rejected: reason".
- Alternative: live calls only, errors shown to the person. Less code, but a hub hiccup
  becomes the person's problem.

## 3. Accounts and moderation

**Q8. Hub accounts.**

- **Recommended:** a nickname and an e-mail address (for sign-in and notices), sign-up by
  invite at the start (HUB-9, in force), no real name. Public pages show the nickname.
  Stored records carry a random id per account that is used nowhere else; deleting the
  account deletes the link from that id to the person, and what they shared stays as public
  domain data without a name (DEC-533). Tokens are shown once and stored as hashes.
- Alternative: sign-in through GitLab or GitHub only (no passwords to keep; shuts out people
  without such an account).
- Readers need no account, ever.

**Q9. Review before anything is public.**

- **Recommended: every proposal is looked at by a moderator before it shows.** The owner is
  the first moderator (HUB-10, in force); more are appointed. A decision has a reason from a
  short list (duplicate, wrong, copied rulebook text, spam, not in scope, other) that the
  proposer sees in their instance. Anyone can report a page without an account; a moderator
  can hide a sheet, a list or a change, and undo everything one account did. Later, proven
  accounts are accepted without waiting (the trust levels of the old design, section 4.1).
- Alternative: publish first, fix afterwards (Wikidata, Open Food Facts). Faster, but one
  moderator cannot watch a public site around the clock.
- The old design's voting on edits (three reviewers, four days) needs several reviewers. It
  waits until there are some (section 11, old question 8).

**Q10. Votes.**

- **Recommended: one "useful" vote per account per sheet or list, which can be taken
  back.** The sheet with the most votes is offered first for a game, copies are listed
  under the sheet they were made from; several orders of one series (publication order,
  story order, core only) are ranked the same way. Public pages show the count only, never
  who voted. Until votes exist (0.1, 0.2) the project marks one sheet per game as the first
  choice.
- Alternative A: up and down votes (down votes invite quarrels; a bad sheet is reported,
  not voted down).
- Alternative B: count how many instances use a sheet. Needs instances to report what they
  use; against section 9.

## 4. Licences

**Q11.**

- **Recommended:**
  - **Everything people contribute is CC0 1.0** (public domain): game facts (HUB-1, in
    force), sheets (already fixed in the sheet format) and lists. CC0 waives copyright and
    database rights "overtly, fully, permanently, irrevocably and unconditionally" [1]. The
    share dialog says so before the first share, and says: write your own labels, never
    copy rulebook text, no publisher artwork.
  - **Sources are named even where CC0 does not ask for it.** Every game field keeps where
    it came from (Wikidata with the QID, a contributor, a project import). Game pages and
    the instance say "Data from the Hordwyn hub (CC0); parts from Wikidata". Wikidata's
    structured data is CC0 and it accepts only public-domain and CC0 data [2], so hub data
    can go back to Wikidata.
  - **Nothing from restricted sources:** no BoardGameGeek data beyond the id (DEC-530), no
    text or data from TMDB, IGDB, TVmaze or Wikipedia (DEC-532, DEC-546). A list may name a
    film by its source id; that is a reference, not data.
  - **Images: none in hub 0.1 to 0.3** (the instance has none for board games today,
    DEC-642). When they come: the uploader picks CC BY 4.0 or CC0, both cannot be taken
    back (DEC-532; the confirmation asked back in November is owner question 8). CC BY 4.0
    is "irrevocable", and the credit must be removed when the uploader asks [3].
  - **The hub's code: MIT**, like the app.
- Alternative: CC BY-SA or ODbL for the data. Both would block giving data back to Wikidata
  and put notice duties on every instance (the old design, section 7.3).

## 5. Data model and API

**Q12. One shape for games, sheets and lists.**

- **Recommended: every public thing is an "object" with numbered, unchangeable versions.**
  A game, a sheet and a list each get an id; every accepted change adds a version; one
  running number over all versions is the change feed. Hiding or blanking a version (a
  takedown) keeps the chain. A sheet version is exactly the `score-sheet` file, a list
  version exactly the `list-export` file, so an instance, a file and the hub speak one
  format.
- Alternative: separate tables and rules per type (three times the review, feed and
  takedown code).

Draft schema (the hub's own database and its own migrations, starting at 0001):

```sql
-- DRAFT, not built
CREATE TABLE objects (
  id uuid PRIMARY KEY,
  type text NOT NULL CHECK (type IN ('game', 'sheet', 'list')),
  game_id uuid REFERENCES objects(id),        -- a sheet's game; NULL for games and lists
  made_from uuid REFERENCES objects(id),      -- a copy ("house rules") of another sheet/list
  made_from_version int,
  merged_into uuid REFERENCES objects(id),    -- two entries of one game joined
  first_choice boolean NOT NULL DEFAULT false, -- set by the project until votes exist
  hidden_at timestamptz,                      -- taken down; the row stays
  created_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE versions (
  seq bigserial PRIMARY KEY,                  -- the change feed cursor
  object_id uuid NOT NULL REFERENCES objects(id),
  number int NOT NULL CHECK (number > 0),
  body jsonb NOT NULL,          -- game fields | score-sheet file | list-export file
  sources jsonb NOT NULL DEFAULT '{}',        -- games: field -> {from, ref}
  licence text NOT NULL DEFAULT 'CC0-1.0' CHECK (licence = 'CC0-1.0'),
  author uuid,                  -- the account's random id; NULL: project import or seed
  note text,
  blanked_at timestamptz,                     -- content removed, the number stays
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (object_id, number)
);
CREATE TABLE game_ids (                       -- wikidata, bgg, gtin
  object_id uuid NOT NULL REFERENCES objects(id),
  ns text NOT NULL, value text NOT NULL,
  PRIMARY KEY (object_id, ns, value)
);
CREATE UNIQUE INDEX game_ids_qid ON game_ids (value) WHERE ns = 'wikidata'; -- DEC-805
-- from hub 0.2
CREATE TABLE accounts (id uuid PRIMARY KEY, subject uuid UNIQUE, nickname text UNIQUE,
  email_enc bytea, state text NOT NULL, invited_by uuid, created_at timestamptz NOT NULL);
CREATE TABLE tokens (hash bytea PRIMARY KEY, account_id uuid NOT NULL REFERENCES accounts(id)
  ON DELETE CASCADE, created_at timestamptz NOT NULL, last_used_at timestamptz);
CREATE TABLE proposals (id uuid PRIMARY KEY,  -- the id the instance chose (sent once)
  author uuid NOT NULL, type text NOT NULL, object_id uuid, payload jsonb NOT NULL,
  status text NOT NULL,         -- pending | accepted | rejected | withdrawn
  reason text, note text, decided_by uuid, created_at timestamptz NOT NULL,
  decided_at timestamptz);
CREATE TABLE reports (id uuid PRIMARY KEY, object_id uuid, reason text NOT NULL,
  text text, contact_enc bytea, status text NOT NULL, created_at timestamptz NOT NULL);
-- from hub 0.3
CREATE TABLE votes (object_id uuid NOT NULL REFERENCES objects(id),
  account_id uuid NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  created_at timestamptz NOT NULL, PRIMARY KEY (object_id, account_id));
```

Draft API (JSON over HTTPS, base path `/api/v1`):

| Call | Who | From | What |
|---|---|---|---|
| `GET /meta` | anyone | 0.1 | hub name, licence, kinds, limits, contact, API version |
| `GET /games?q=&lang=&limit=` | anyone | 0.1 | search |
| `GET /games/{id}` | anyone | 0.1 | the game, its version number, where each field came from |
| `GET /games/by/{ns}/{value}` | anyone | 0.1 | find by QID, BGG id or GTIN |
| `GET /games/{id}/sheets` | anyone | 0.1 | sheets of a game: name, version, first choice, votes, made from |
| `GET /sheets/{id}`, `/sheets/{id}/versions/{n}` | anyone | 0.1 | the `score-sheet` file |
| `GET /changes?since=&limit=` | anyone | 0.1 | the change feed, with takedowns |
| `GET /dump/latest` | anyone | 0.1 | everything public as one download |
| `POST /proposals`, `GET /proposals/{id}`, `POST /proposals/{id}/withdraw` | account token | 0.2 | share a sheet (later a list, a game change); see the decision |
| `POST /reports` | anyone | 0.2 | report a page (reason, link, optional contact) |
| `GET /lists?q=`, `GET /lists/{id}`, `/lists/{id}/versions/{n}` | anyone | 0.3 | the `list-export` file |
| `PUT /votes/{object}`, `DELETE /votes/{object}` | account token | 0.3 | vote, take back |

Rules: readers must send a `User-Agent`; limits per address (start values of the old design,
section 5.2: 60 searches and 300 reads a minute); a repeated `POST /proposals` with the same
id returns the stored answer; errors carry a stable code. The hub checks every sheet and
list with the same rules as an instance (limits of the sheet format, no HTML).

The read API is versioned from day one (`/api/v1`). Before hub 1.0 the write API may still
change; the file formats belong to the instance and follow its version rules.

## 6. The stack

**Q13.**

- **Recommended: the instance's building blocks, taken as git dependencies pinned to a
  commit, like the website (DEC-841).**

| Piece | Where it lives | Notes |
|---|---|---|
| Hub server (HTTP API, web pages, jobs, admin commands) | hub repository | Rust, axum, sqlx and PostgreSQL as in the app (DEC-002), one container image |
| Pages (game, sheets, lists, account, review queue) | hub repository | built from `ui` components and a brand directory of its own through `brand`; rendered on the server; whether the review queue needs browser-side code is decided in step 2 |
| Seeding and refreshing from Wikidata | `connectors` (feature `wikidata`) from the app repository | the connector has search and details only; the seed needs a bulk listing, which section 12 decides. The hub sends the project's contact to Wikidata; an instance that uses the hub and switches its own Wikidata source off sends its operator contact to nobody for board games |
| Checks for sheets and games | `domain` (sheet rules, from 1.2.0 package I), `kinds` (`board_game` schema) | the same code on both sides, so a file valid at home is valid on the hub |
| The shapes of API answers | a new small crate in the app repository (working name `hub-contracts`, no workspace dependencies, like `contracts`) | the instance's `hub` connector and the hub both use it; the hub depends on the app repository, never the other way round |
| The `hub` connector, "From the hub", "Share to the hub", "Connect my hub account" | app repository (`connectors`, `web`, `app`) | ships with instance releases |
| Search | PostgreSQL full text and trigram search | old question 14, default in force; Meilisearch only if needed |

- Not reused: the instance's `web`, `api` and `store-pg` crates (they are the tracker).
- Alternative A: copy the needed code into the hub repository (no pin to bump; two copies
  drift apart, and the sheet rules must not).
- Alternative B: publish the shared crates to a registry (clean versions; more release work
  than the project needs now; DEC-841 chose pins for the same reason).

## 7. Hosting and cost

**Q14.**

- **Recommended: a small rented server for the reference hub, separate from the owner's
  home instance, from hub 0.1; staging next to development.** A public service should not
  sit beside a household's real data, and should not go down with a home connection.
  - What runs there: the hub image, PostgreSQL, a reverse proxy with a certificate, a
    nightly database backup to another place.
  - Price read today for one provider (Hetzner, monthly, without VAT, through a page
    summary) [4]: 1 vCPU, 2 GB RAM, 40 GB disk from EUR 9.99; 2 vCPU, 4 GB, 80 GB from
    EUR 16.99. Which size is enough is measured on staging first; nothing was measured for
    this document. The domain is already registered.
  - Size of the data: about 8,250 games (measured 2026-12-25, docs/research/boardgame-bootstrap.md) at the start (section 0) and small text files per
    sheet; no images before 0.4.
  - Staging hub (HUB-13, in force): a second, throwaway copy with its own database; tests
    never touch the reference hub.
- Alternative A: on the owner's own server behind its proxy (`docs/research/domains.md`,
  section 6). No new cost; public traffic lands on the home machine.
- Alternative B: files on a static host (Q1, alternative B). No cost; ends at 0.1.

## 8. Financing

**Q15.**

- **Recommended: donations through a fiscal host on Open Collective, started when the hub
  opens to other people's instances (hub 0.5); until then the owner pays the server.**
  Nothing is sold, and money never buys a review decision, a vote or a place in a list (the
  guard rail of the old design, section 10). First choice: **Open Source Europe**, a
  Belgian non-profit: 8 percent plus payment fees on online donations, 10 percent on bank
  transfers and grants; projects must support the open source ecosystem and use funds only
  for the project [5]. The project needs no legal body of its own.
- Alternative A: Open Source Collective (United States): "10% of funds raised", covering
  accounting, payments, tax reporting, invoices and legal liability [6]. It asks for an
  open source licence, a repository under an organisation (not a personal account), recent
  activity or significant usage, and an application by a maintainer [7]. The `hordwyn`
  groups exist (DEC-840) and the licence is MIT.
- Alternative B: Liberapay: takes no cut; the payment processors' fees apply (about 3
  percent with Stripe, 5.1 percent with PayPal, as the page reports) [8]. Donations go to
  an account holder directly, so the project would need someone who receives them.
- Alternative C: decide later (the answer HUB-12 of November) and take no money at all.
- Not checked: GitHub Sponsors (page not readable today), tax questions in Germany.

## 9. Privacy

**Q16. What leaves an instance.**

- **Recommended: no personal data from instances, by design.**

| When | What the hub receives | What it never receives |
|---|---|---|
| Hub switched off (the default, Q5) | nothing | - |
| Reading (0.1) | the search text or a game or sheet id, the sender's network address, the app's name and version | members, names, the instance's address or name, the operator contact, the library, plays, scores, ratings, lists, what an instance holds (the feed is the same for all) |
| Sharing (0.2) | the sheet or list the person chose to share, with their token | who played, play values, private notes; the sheet file has no owner field |
| Voting (0.3) | the vote, with the token | - |

  - On the hub: network addresses only in the web server log for 7 days and as a salted
    hash for rate limits (the old design, section 7.2); accounts hold a nickname and an
    e-mail address, which the person gave the hub themselves; deleting the account removes
    them (Q8).
  - No usage statistics from instances, no tracking on hub pages, no third-party scripts.
  - A privacy page and a contact address exist from 0.1.
- Alternative: an opt-in "this instance uses these sheets" ping for better rankings
  (Q10, alternative B).

## 10. Milestones

**Q17. Hub 0.1 and what follows.**

- **Recommended:**

| Stage | The hub can | The instance gets | Open to |
|---|---|---|---|
| **0.1 Read** | hold the board-game catalogue (seed: section 12) and sheets the project puts in with an admin command (made at home with the 1.2.0 builder, exported as files); search; game and sheet pages; change feed; full download; about, licence, privacy and contact pages | the `hub` connector (search, details), "From the hub" in the sheet builder, the Data sources switch, "Data from the hub" credit | everyone, reading only |
| **0.2 Share sheets** | accounts by invite, tokens, proposals, the review queue, reasons, reports, hiding, undoing one account's changes, contributor terms | "Connect my hub account", "Share to the hub", state of a proposal | the owner's circle (invites) |
| **0.3 Lists and votes** | ordered lists with core and optional parts, votes on sheets and lists, copies shown under their original | "From the hub" for lists (checklist import of the lists design), sharing a list, voting from the instance | invited accounts |
| **0.4 Catalogue from people** | missing games and expansions, corrections, duplicate checks, joining two entries, images (CC BY 4.0 or CC0), accounts that no longer wait for review | "Propose to the hub" on a game | invited accounts |
| **0.5 Open** | open sign-up, the full report, decision and appeal flow, account deletion and retention jobs, staging routine, donations | - | everyone |
| Later | more kinds (DEC-532), card games with variants, audiobook editions (DEC-532), mirrors | per kind | - |

- Reading is public from 0.1: the data is public domain and only the project writes, so
  there is nothing to moderate. This refines the answer HUB-0 ("own instances only at
  first"), which now applies to writing: invites only until 0.5.
- Hub 0.1's catalogue part needs nothing from 1.2.0. Its sheet part needs the `score-sheet`
  format agreed and the sheet rules in `domain` (package I, step 1). If package I is built
  last, as the 1.2.0 plan says, either hub 0.1 ships the catalogue first and the sheets
  when package I lands, or step 1 of package I is pulled forward.
- Against the old packages: 0.1 is H1 plus sheets; H2 (instance keys and signatures) falls
  away with Q6; H3 is split over 0.2 and 0.4; H4 is in 0.4; H5 and H6 are 0.5; H7 is
  "Later".
- Alternative A: the catalogue with contributions first (0.1, then 0.4), sheets after. It
  follows the old plan, and the owner's top wish waits longest.
- Alternative B: sheets only in 0.1, games referenced by QID, no catalogue. Fastest, but
  the "BoardGameGeek replacement" part does not start.

## 11. The 15 questions of the old design

"Ruling" is the owner's answer of 2026-11-10 unless it says default.

| # | Old question | Ruling so far | Recommendation now |
|---|---|---|---|
| 1 | Licence of hub data | CC0 1.0 (HUB-1, DEC-531) | Keep; it also covers sheets and lists (Q11) |
| 2 | Image licence | CC BY 4.0 or CC0 only, no licence that can be taken back (HUB-2, DEC-532); confirmation asked back, none on record | Keep; confirm (owner question 8). No images before 0.4 |
| 3 | Who a contribution belongs to | The instance, with a pseudonym per member; account optional (HUB-3) | **Change:** a personal hub account for publishing (Q6) |
| 4 | Movies and shows on the hub | "Everything we do", movies and shows last (HUB-4, DEC-532); asked back: ids plus missing facts, or a full copy, for kinds with an open database | Keep the order. Not needed before 0.5; the question back stays open and blocks nothing now. Lists may name films by id from 0.3 |
| 5 | BGG, IGDB, MAL ids as plain identifiers | BGG id yes; IGDB and MAL after a check (HUB-5) | Keep. The BGG id is a reference, not a matching key (DEC-805) |
| 6 | Hashes of purged TMDB text for the copy check | Yes, within the retention limit; ask the lawyer (HUB-6) | Obsolete for now: no kind with TMDB data is on the hub before "Later". It returns with movies and shows |
| 7 | BGG connector | Not built; the owner may reverse it with a valid token (HUB-7, DEC-530) | Keep. Section 12 must respect it |
| 8 | Review timing (4 days, 48 hours, 3 votes, auto-accept after 14 days and 10 changes) | Default, never reviewed by the owner | Obsolete until there are several reviewers: a moderator decides every proposal (Q9). "Votes" now means people's votes on sheets and lists (Q10) |
| 9 | Sign-up at launch | Accounts by invite, instances by approval (HUB-9) | Keep invites until 0.5. Approval of instances falls away: instances are not registered (Q6) |
| 10 | Who reviews | The owner first; trusted contributors are appointed (HUB-10) | Keep |
| 11 | Report and takedown flow, lawyer | Full flow, and the owner engages a lawyer (HUB-11) | Keep, by stage: 0.1 has project content only (contact address, takedown by mail); the review queue and reports in 0.2; the full flow and the lawyer's check of the terms before 0.5. Whether a lawyer is engaged is owner question 9 |
| 12 | First way to earn money | Decide later (HUB-12); since then the owner named Open Collective | Donations through a fiscal host from 0.5; nothing sold (Q15) |
| 13 | Staging hub | Yes, a second instance (HUB-13) | Keep, as a second copy of the hub service (Q14) |
| 14 | Search engine on the hub | Default, never reviewed: PostgreSQL search first | Keep; a technical default, no owner question |
| 15 | Open product databases as a barcode source | No (HUB-15) | Keep, unless section 12 finds a reason |

## 12. Catalogue bootstrap (hook)

**HOOK, to be filled in:** `docs/research/boardgame-bootstrap.md` is being written by
another agent and did not exist when this design was finished (2026-12-25). When it exists,
check this design against it:

- the seed of hub 0.1 (Q17) and the bulk listing the seed client needs (section 6);
- the sources per field and their credit lines (Q11);
- whether expansions and games missing from Wikidata need 0.4 earlier (Q17, alternative A);
- old questions 7 and 15 (no BGG data, no barcode source), which the research must respect
  or ask the owner to change.

Until then this design assumes only what is decided: the seed is Wikidata (CC0, DEC-192,
DEC-531), about 8,250 games, with the etiquette rules of DEC-192; everything else comes
from people (0.4) and from the project's own entries.

## 13. Steps once agreed (hub 0.1; test-first, one commit each)

1. Decision lines for the rulings (the changes to DEC-531 and HUB-3 among them); create the
   hub repository with CI, the pinned dependencies and a brand directory.
2. App repository: the crate for API shapes; hub repository: schema 0001 (objects,
   versions, game ids), the version writer and the change feed.
3. Seed and refresh jobs (after section 12), the admin command that puts in sheet files.
4. Read API (`/meta`, games, sheets, changes, download) with limits; pages for search, a
   game, a sheet; about, licence, privacy, contact.
5. App repository: the `hub` connector (search, details, sheets), the Data sources switch,
   "From the hub" in the builder, the credit line; a daily feed job.
6. Staging hub, then the reference hub at `hub.hordwyn.com`; docs (operator page, user
   guide), release notes on both sides.

## Owner questions

1. **Own program or a switch?** Should the hub be its own public program, with its own
   repository and releases, instead of a switch inside every instance? Example: your home
   instance stays a tracker; `hub.hordwyn.com` is a second program. (Recommended: own
   program. This changes "a role of the same binary" from November.)
2. **Hub 0.1 = read only?** First version: the board-game catalogue plus score sheets that
   we put in ourselves; instances can search and fetch, nobody else can upload yet. Example:
   you build the Dorfromantik sheet at home, we load it into the hub, a friend's instance
   offers it under "From the hub". (Recommended: yes.)
3. **Account for sharing?** To share a sheet, a person signs up on the hub once (nickname
   and e-mail) and connects their instance with a token. In November you chose "no account,
   the instance vouches". (Recommended: account; simpler, and the hub never learns your
   instance's address.)
4. **Off by default?** A fresh instance does not talk to the hub until the admin clicks
   "Use the Hordwyn hub" in Data sources. (Recommended: off. Or on, like Wikidata today?)
5. **Votes.** One "useful" vote per account per sheet or list; the one with the most votes
   is offered first; only the count is public. Example: three Harry Potter reading orders,
   "The seven books" has 40 votes and stands on top. (Recommended: yes, no down votes.)
6. **Where it runs.** A small rented server, about EUR 10 to 17 a month plus VAT, separate
   from your home instance; or on your own server for free. (Recommended: rented.)
7. **Money.** Donations through Open Collective (Open Source Europe: 8 percent plus payment
   fees) once strangers can join; until then you pay the server; nothing is ever sold.
   (Recommended: yes.)
8. **Images, later.** Confirm: a photo is shared as CC BY 4.0 or CC0 and that cannot be
   taken back. Example: you upload a box photo; you can have your name and the photo
   removed from the hub, but copies others made stay legal. (Recommended: confirm.)
9. **Lawyer and operator.** Has a lawyer been engaged since November? Before strangers can
   upload we need checked terms, a privacy page and a named operator. Is the operator you
   personally?
10. **Order after 0.1.** Sharing sheets (0.2), then lists and votes (0.3), then missing
    games and corrections from people (0.4), then open to everyone (0.5). Example: a missing
    expansion stays a hand-made entry in your instance until 0.4. (Recommended: this order.
    Or games from people before lists?)

## References

External pages, all read 2026-12-25 (through an automated page reader; figures as shown
there):

1. CC0 1.0 legal code: https://creativecommons.org/publicdomain/zero/1.0/legalcode.en
2. Wikidata licensing: https://www.wikidata.org/wiki/Wikidata:Licensing
3. CC BY 4.0 legal code, sections 2(a)(1) and 3(a)(3):
   https://creativecommons.org/licenses/by/4.0/legalcode.en
4. Hetzner cloud servers, shared plans: https://www.hetzner.com/cloud and
   https://www.hetzner.com/cloud/regular-performance/ (plans CPX12 and CPX22, lowest price
   of the locations listed)
5. Open Source Europe on Open Collective: https://opencollective.com/europe
6. Open Source Collective, host application: https://opencollective.com/osc-host-application
7. Open Source Collective, acceptance criteria:
   https://docs.oscollective.org/getting-started/acceptance-criteria
8. Liberapay FAQ: https://liberapay.com/about/faq

Not readable on 2026-12-25 (404): the GitHub Sponsors page on fees,
https://docs.github.com/en/sponsors/sponsoring-open-source-contributors/about-sponsoring-open-source-contributors
Not read again today: the pages the old design cites (read 2026-11-09), the
BoardGameGeek terms (DEC-190).

Repository: `docs/fable/hub-design.md`; `docs/fable/round2/owner-answers-2026-11-10.md`
(section 1, 11.1, 11.2, 12, 13); `docs/DECISIONS.md` (DEC-190, 192, 530 to 533, 546, 641,
642, 792, 805, 840, 841); `docs/handoff/v2-notes.md`; `docs/handoff/1.2.0-plan.md`;
`docs/design/score-sheets-1.2.md`; `docs/research/score-sheets.md`;
`docs/design/lists-and-recommendations-1.2.md`; `docs/research/board-game-sources.md`;
`docs/research/domains.md`; `docs/connectors/wikidata.md`;
`docs/modules/ROOT/pages/architecture.adoc`; the manifests of the crates `ui`, `brand`,
`connectors`, `catalog-core`, `kinds`, `contracts`; issues #28 and #29.
