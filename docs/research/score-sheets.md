# Research: score sheets (1.2.0, package I, issue #28)

Date read for every web source: 2026-12-24. Research only: the design is
`docs/design/score-sheets-1.2.md`. Questions come from issue #28, the score-sheet notes in
`docs/handoff/v2-notes.md` (owner, 2026-11-14) and the hub design `docs/fable/hub-design.md`.
Inline references are [n]; the list is at the end.

Method. Public product pages, store listings, terms pages and help pages were read. No app
was installed, no code of any score app was opened, no rulebook text was copied. Several
pages refused automated reads (HTTP 403: BoardGameGeek, the publisher's product page of
Dorfromantik); this is said where it matters, and the fallback is named.

## 1. Licence and terms check

Project rule (KICKOFF, DEC-169): no GPL code; reading public docs and terms is fine. Copying
text, schemas or UI from any app is never done; we describe ideas in our own words
(DESIGN.md section 18).

| Source | Terms as read | Read | Use their data | Copy |
|---|---|---|---|---|
| BG Stats (app and site) [1][2][3][4] | Terms: users agree not to "copy, modify" or "reverse engineer the Site, or any Content or Service"; the company "does not grant any express or implied rights to use any Content or Service". No licence statement on the score-sheet page. Score-sheet templates are made by the app's team | yes (product, help, terms pages) | no: their sheets are their content, not open. A person's own export file may be imported later (owner sample still pending, HANDOFF OWN-3) | nothing |
| Board Game Arena [5] | General terms XIII.A: any "representation, reproduction, modification ... and/or exploitation of all or part of the BGA Sites" needs prior authorisation; XIII.D forbids extracting a substantial part of its databases; VII.A forbids automated access (robots, spiders) | yes (terms only) | no | nothing |
| BoardGameGeek files and forums [6][7] | Pages refused automated reads (403); read through search summaries only. The file-submission rules (updated May 2025, per the summary) require the copyright holder's written consent for files taken from elsewhere and say some publishers opted out of files. The site terms count "files" as user content. The XML API licence is non-commercial and separate (DEC-190) | summaries only | no: each file has its own author and no open licence is stated; BGG data is not used beyond the id (DEC-530) | nothing |
| Board Record (iOS app) [8] | Store listing only; terms not read | listing | no | nothing |
| Open-source score apps [9][10] | ScoreHub is GPL-3.0 (search summary): not opened. Scoreboard (vatbub), KeepScore, Score Tracker: simple counters per player; no shared sheet format found | listings only | no | nothing |
| Dorfromantik: The Board Game [11][12][13][14] | Rulebook not read (publisher page refused, 403). Scoring categories taken from a rules service summary [11] and two review pages [12][13]; described below in our own words | summaries | facts only (category names are not protected; see below) | no rule text |
| US Copyright Office, Circular 33 [15] | Read through a search summary (the PDF could not be extracted here): blank forms, including scorecards, and ideas, methods and systems are listed as not protected by copyright; a form can still hold protectable text or art | summary | n/a | n/a |
| CC0 1.0 [16] | Waiver "overtly, fully, permanently, irrevocably and unconditionally", covers database rights (Directive 96/9/EC), fallback licence, no warranties | yes | our own licence for shared sheets | n/a |
| Open Collective hosts [17][18][19] | Fee pages read; see section 6 | yes | n/a | n/a |
| Formula crates [20][21][22] | evalexpr: MIT up to 11.3.1, AGPL-3.0-only from 12.0.0 (2024-10-17); fasteval: MIT, last release 0.2.4 (2020-01-25); rhai: MIT OR Apache-2.0, 1.27.0 (2026-10-21) | crates.io metadata | evalexpr 12+: never (AGPL); 11.3.1 is old | n/a |

What this means for us:

- **A score sheet as a structure** (a list of categories, who scores them, how points add up)
  describes a method of play and is a blank form. Both are listed as not protected by
  copyright in the US [15]. This is not legal advice; EU law was not checked here. The safe
  rule for the hub stays the one of hub-design.md: labels and short help texts are written
  fresh, never copied from a rulebook; no scans, no publisher artwork, no logos.
- **Nobody's existing sheets can be imported.** BG Stats, BGA and BGG files are closed or
  per-author. Every sheet in Hordwyn is made by a person on an instance, released under CC0
  when shared (the owner already ruled CC0 for hub facts, DEC-531).
- **A formula evaluator is not borrowed from evalexpr** (AGPL since 12.0.0). rhai is a full
  scripting language (too much power for a sheet). A small evaluator of our own is the clean
  route if formulas are needed at all (design Q4).

## 2. What makes a score sheet

From the products read [1][3][8] and the owner's notes, in our own words:

1. **Categories.** Named rows that each give points: "Longest river", "Tasks", "Gold coins".
   A category has a type: a plain number of points, a count turned into points (3 points
   per task), a yes/no with fixed points, a choice from a list (each choice its points), or
   a value kept only for statistics that gives no points ("tiles left"). BG Stats calls the
   last kind "non-scoring fields" and marks them apart [3].
2. **Who a category belongs to.** Per player (each player has a value), per team, or shared
   by the whole table (a co-op game, one landscape). BG Stats has checkboxes per player and
   one-choice radio buttons shared by the sheet [3].
3. **Rounds or end of game.** A round sheet adds one number per player per round (card
   games, "first to 500"); an end-of-game sheet has categories filled once. BG Stats offers
   round scoring with result rules "best total", "best round", "rounds won", "scores only"
   [3]. Some sheets let a row repeat ("add row") [3].
4. **Groups and subtotals.** Categories in groups with a subtotal each (BG Stats [3]).
5. **Totals and formulas.** The total is usually the sum of the scoring categories. Some
   categories need arithmetic (sets of 1, 3, 6, 10 points; count times factor). BG Stats
   lets a person type arithmetic into a field but has no cross-row formulas [3]; Board
   Record advertises "complex scoresheet rules" without detail [8].
6. **Who wins.** Highest or lowest total; a target to reach; a loser instead of a winner
   (Durak, v2-notes); a co-op result (won, lost, no result). Ties: an ordered list of
   tie-breakers (a category that decides), else a shared win. BG Stats has no tie-breakers;
   a person changes the winner by hand and the app records that a tie-breaker was used [3].
7. **Variants, expansions, house rules.** BG Stats marks expansion rows and offers a list of
   alternative scorings on some sheets [3]. The owner wants house rules as forks of a base
   sheet (v2-notes).
8. **Statistics.** Board Record shows high, average and low per category and per round [8];
   the owner wants "your longest railway ever", best, average, totals per category, and a
   personal best per group for co-op plays (v2-notes).
9. **Campaigns.** A running total across plays and unlock thresholds (Dorfromantik:
   points unlock boxes of new tiles and tasks [12][13]; v2-notes).

## 3. The owner's example: Dorfromantik: The Board Game

Facts as read (no rulebook text; the rulebook itself was not read):

- Co-operative, 1 to 6 players, players lay hexagonal tiles into one shared landscape [12];
  a campaign: points unlock new tiles and tasks kept in boxes that start closed [12][13].
- End-of-game scoring categories named by the rules service [11]: completed tasks; areas
  marked with flags that are closed off; the longest railway ("track"); the longest river
  ("stream"); and more categories that come with unlocked campaign content. Whether each
  is scored for the group or per player is not stated on the pages read; the review pages
  speak of one group trying to beat its high score [13].
- The exact points of each category were not checked (the rulebook was not read). The
  sheet design must not depend on them: the person who builds the sheet types the rules
  from their own scoring card.

What the example asks of a sheet model: shared (table) categories, not per player; a count
and a length as values kept for statistics ("longest railway ever"); categories that only
exist once a campaign item is unlocked (optional modules); a group total and a campaign total
across plays; the play's duration (exists in v1).

## 4. How existing apps model and share sheets

| App | Who makes sheets | Custom sheets | Sharing | Stats per category |
|---|---|---|---|---|
| BG Stats [1][3] | the app's team, "3500+" games; requests by form, at the team's discretion; translations and updates to sheets cannot be requested | "No, not at the moment" (FAQ) | a picture of a filled sheet; sheets travel inside a shared play file; plays can be sent to other BG Stats users [2] | values outside the total kept "for reference or stats" [3] |
| Board Record [8] | users | yes, by round or category, with rules | users "publish them to the cloud for other players to discover and use" | high, average, low per category and round |
| BGA [5] | the online game computes the score | n/a | n/a | n/a |
| BGG files [6] | individual users upload PDFs or spreadsheets | n/a (files, not data) | download; per-file permission rules | none |
| Open-source counters [9][10] | none | no categories found | none | none |

Lessons:

- The one product that lets people build and publish sheets (Board Record) is closed. BG
  Stats keeps sheet-making central and slow. A community-built, open (CC0) sheet library is
  an empty spot.
- A shared play must carry its sheet values (BG Stats sends them with the play). For us
  that is package C's automatic copy to linked people.
- Sheets change; a play has to keep the version it was scored with.

## 5. What a hub for sheets needs

From hub-design.md (sections 3.2, 4, 7.3, 8) and the points above:

- **Identity and versions.** A sheet has a stable id; each published change is a new,
  immutable version number. A play records sheet id and version, so old plays keep their
  meaning. The hub's revision table and change feed (hub-design 3.2) fit as they are.
- **Forks.** A house rule or variant is a new sheet with a link to the sheet and version it
  came from. Changes to the original are not pushed into forks; a fork may offer "the
  original has a newer version".
- **Game reference.** A sheet names its game by ids that are open: the Wikidata QID first,
  the BGG id as a plain reference (DEC-193, DEC-805), plus the title as written. A hub item
  id once the hub serves board games.
- **Licence.** CC0 1.0 for every shared sheet, like other hub data (DEC-531); the person
  agrees when they share; the instance shows it in the share dialog. No images in a sheet.
- **Moderation.** Reuse the hub review flow: trust levels, review of new contributors,
  reports with reason codes (add `copied_rules` for rulebook text), takedown that keeps the
  version chain, rollback per contributor.
- **Choosing among many sheets.** Votes or a usage count per sheet and game; one sheet
  shown as the default for a game ("most used"); forks listed under it.
- **Languages.** Labels per language; the owner's household uses English, German and
  Russian (memory: content per person, not per instance).
- **Validation.** A sheet is checked against the sheet schema on the instance and again on
  the hub (size limits, field count, label length, formula depth).

## 6. Financing: Open Collective and similar

| Host | Fee as read | Notes |
|---|---|---|
| Open Source Collective [17] | "10% of funds raised"; covers accounting, payments, tax reporting, legal liability, platform use; verification through GitHub sign-in or manual | US non-profit umbrella; the project needs no legal entity of its own |
| Open Source Europe (formerly Open Collective Europe) [18] | 8% plus Stripe/PayPal fees for online contributions; 10% for bank transfers; 10% for tax-deductible donations and grants | Belgian non-profit (ASBL); projects must support the open source ecosystem; no stated EU-only rule |
| Open Collective platform [19] | a host pays the platform a share of its host fee ("15% Platform Share of your Host Fee revenue", search summary) | relevant only if the project became its own host |

Not checked here: GitHub Sponsors, Liberapay, Ko-fi, and German tax questions. The hub
design's rule stays: money buys delivery (hosting, quotas), never review outcomes or trust
(hub-design section 10).

## 7. Findings for the design

- R-1. Model a sheet as data (a JSON definition with a version), not code; a fixed set of
  field types covers every case read (number, count times points, yes/no, choice, points
  table, info only), with scope per player, team or table.
- R-2. Two sheet shapes cover the cases read: end-of-game categories and rounds.
- R-3. The total is a sum of scoring fields; a points table (value to points) covers set
  collection without formulas. Free formulas are optional; if built, our own small
  evaluator (evalexpr is AGPL now).
- R-4. A play keeps sheet id, version and values; the computed total goes into the existing
  participant score, so win rate, plays tab and BG Stats-like stats keep working.
- R-5. Co-op sheets have table-scoped fields and a group result; personal bests per game
  group come from existing `sessions.game_group_id`.
- R-6. Expansions and campaign content as optional modules switched on per play.
- R-7. Sharing before the hub: a sheet file (versioned JSON, CC0) that one instance exports
  and another imports. The hub later serves the same format.
- R-8. Hub: sheets as a second hub object type with versions, forks, votes, CC0, review;
  comes after hub H1 to H3; financing through a fiscal host is a later owner decision.

## References (all read 2026-12-24)

1. BG Stats, App Store listing: https://apps.apple.com/us/app/id892542000
2. BG Stats, home page: https://www.bgstatsapp.com/
3. BG Stats, score sheets page and FAQ: https://www.bgstatsapp.com/score-sheets/
4. BG Stats, terms of service: https://www.bgstatsapp.com/terms-of-service
5. Board Game Arena, legal information, general terms:
   https://en.boardgamearena.com/legal?section=tos
6. BoardGameGeek, File Submissions wiki page (403 to automated reads; search summary only):
   https://boardgamegeek.com/wiki/page/File_submissions
7. BoardGameGeek terms (403; search summary of the Geek sites' terms only):
   https://boardgamegeek.com/terms ; mirror https://videogamegeek.com/terms
8. Board Record, App Store listing: https://apps.apple.com/us/app/board-record/id1598527865
9. ScoreHub on IzzyOnDroid (search summary; GPL-3.0, not opened):
   https://apt.izzysoft.de/fdroid/index/apk/com.github.trivialloop.scorehub?repo=main
10. Score Tracker on Flathub: https://flathub.org/apps/io.github.weclaw1.ScoreTracker ;
    Scoreboard: https://github.com/vatbub/Scoreboard (search result only)
11. Dized rules, Dorfromantik: The Board Game, "How to gain points":
    https://rules.dized.com/game/0sEd918JQ4yLCoo_geXDbw/IL2GbLoIQe2PEm7hZUuFSA/how-to-gain-points
12. Spiel des Jahres, Dorfromantik: The Board Game:
    https://www.spiel-des-jahres.de/en/games/dorfromantik-the-board-game/
13. Shut Up and Sit Down, review: https://www.shutupandsitdown.com/?p=163562
14. Pegasus Spiele product page (403 to automated reads):
    https://pegasus.de/en/Dorfromantik-The-Board-Game-Game-of-the-Year-2023/51240E
15. US Copyright Office, Circular 33 "Works Not Protected by Copyright" (search summary; PDF
    not extracted): https://www.copyright.gov/circs/circ33.pdf
16. CC0 1.0 legal code: https://creativecommons.org/publicdomain/zero/1.0/legalcode.en
17. Open Source Collective, host application: https://opencollective.com/osc-host-application
18. Open Source Europe (formerly Open Collective Europe): https://opencollective.com/europe
19. Open Collective pricing (search summary): https://opencollective.com/pricing
20. evalexpr on crates.io: https://crates.io/api/v1/crates/evalexpr
21. fasteval on crates.io: https://crates.io/api/v1/crates/fasteval
22. rhai on crates.io: https://crates.io/api/v1/crates/rhai
