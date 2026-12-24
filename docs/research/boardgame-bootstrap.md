# Research: bootstrapping the board-game catalogue

Date: 2026-12-25. Every URL below was read on that date unless a line says otherwise.
Licence and terms were read before anything else for every candidate. Numbers marked
"measured" are answers of the public Wikidata query service or API on 2026-12-25 (serial
requests, a generic client name, no contact sent). What could not be read is listed in
section 9 and marked `UNVERIFIED` where it is used. Nothing was built and no code of any
other project was read. This is not legal advice.

Question from the owner: is there a way to bootstrap our board-game library so a new
instance, or the planned community hub, starts with a good set of board games (titles,
years, designers, publishers, player counts, play time, age, mechanics, expansions, images
where allowed, alternative and translated names), instead of filling it one search at a
time?

Short answer:

- **Yes, for about 8,250 games, from exactly one source: Wikidata (CC0).** The whole set
  can be listed and fetched through the API in about 200 requests; no dump is needed. A
  compact seed file is about 1 MB compressed (5 MB plain).
- **A seed changes speed, privacy and offline use, not coverage.** It holds the same items
  the live search of v1 already reaches. About 2,500 of them have player counts, about
  1,750 have players plus a year or a publisher, 494 a designer, 218 a mechanic, 130 an
  expansion link. Names are the strong part: 28,433 labels and 7,309 alternative names.
- **No second open source adds a large tranche.** BoardGameGeek (over 150,000 games) is
  closed by contract and by the project's own rulings, every public "BGG dataset" is a copy
  of it, Board Game Atlas is gone, and the other databases have no licence or forbid bulk
  reuse. Everything beyond Wikidata comes from people: the hub's contributions and what
  each household types in.
- **Recommended:** one CC0 seed file, built weekly by the project from the Wikidata API,
  used twice: the hub loads it as its first catalogue, and an instance can load the same
  file with one switch (downloaded, not shipped in the image). Details open on demand as
  today. Section 6.

## 1. Where we start

- Board games come from Wikidata through the instance's `wikidata` connector (DEC-192,
  DEC-641, DEC-792 to DEC-811): a class-filtered full-text search over 39 classes, then
  `wbgetentities`; the Action API only, no SPARQL, no dumps, no Commons. Only the QID is a
  matching key; the BGG id and the GTINs are reference attributes (DEC-805). `maxlag=5` on
  background calls, the operator contact in the User-Agent, and without a contact the
  source is not asked at all (DEC-800).
- The connector stores title, English title, year, description, players, playing time,
  age, mechanics, genres, BGG id and GTINs. It does not store designers, artists,
  publishers (no store for people relations yet), the expansion relation (P8646) or an
  image (DEC-642). A catalogue item has one title and one original title; there is no
  store for alternative or translated names of an item yet (the 1.2.0 language design
  proposes `catalog_item_titles`, shows and movies first).
- BoardGameGeek data is not used: terms recorded in DEC-190, the connector is not built
  (DEC-530), the BGG id is a plain reference.
- The hub design of 2026-12-25 (`docs/design/hub.md`) makes the hub a service of its own
  that holds a CC0 board-game catalogue from version 0.1, seeded from Wikidata, with
  contributions of missing games only in 0.4. Its section 12 is a hook that waits for this
  document; section 7.5 below answers it point by point.

## 2. Wikidata today (measured 2026-12-25)

Licence: "is released into the public domain under Creative Commons Zero" for the main,
Property, Lexeme and EntitySchema namespaces (https://www.wikidata.org/wiki/Wikidata:Licensing,
last edited 2026-09-24). Dumps carry the same licence
(https://www.wikidata.org/wiki/Wikidata:Database_download, last edited 2026-04-09).

### 2.1 How many items, and which fields

"The 39 classes" are the connector's `CLASSES` (instance of, P31). Query service counts:

| Set | Items |
|---|---|
| instance of one of the 39 classes | 8,253 (the search index says 8,251) |
| board game class tree (P31/P279* of Q131436) | 5,006 (4,748 on 2026-11-06) |
| any item with a BoardGameGeek id (P2339) | 5,523 (4,907 on 2026-11-06, +12.6 % in 49 days) |
| of those, kept by the 39 classes | 5,426 (98.2 %; search index: 5,429 of 5,527) |
| BGG ids used on more than one item | 16 (18 on 2026-11-06) |
| items with a Board Game Arena id (P15008) | 1,492 |
| items with a Luding id (P3528) | 1,193 |
| items with a Tabletopia id (P12970) | 8 |

Field coverage, items that have at least one statement:

| Field | Property | Of the 8,253 | Of the 5,523 with a BGG id |
|---|---|---|---|
| players, minimum | P1872 | 2,495 (30.2 %) | 2,366 (42.8 %) |
| players, maximum | P1873 | 2,465 (29.9 %) | 2,344 (42.4 %) |
| publication date | P577 | 2,123 (25.7 %) | 1,984 (35.9 %) |
| publisher | P123 | 1,634 (19.8 %) | 1,470 (26.6 %) |
| minimum age | P2899 | 1,077 (13.0 %) | 1,035 (18.7 %) |
| playing time | P2047 | 875 (10.6 %) | 830 (15.0 %) |
| genre | P136 | 865 (10.5 %) | 740 (13.4 %) |
| image (Commons file name) | P18 | 923 (11.2 %) | 686 (12.4 %) |
| GTIN | P3962 | 565 (6.8 %) | 536 (9.7 %) |
| designer (P287, P170 or P12969) | three properties | 494 (6.0 %) | 420 (7.6 %) |
| official website | P856 | 282 (3.4 %) | 223 |
| mechanics | P4151 | 218 (2.6 %) | 221 (4.0 %) |
| part of a series | P179 | 177 (2.1 %) | 172 |
| expansion of | P8646 | 130 (1.6 %) | 123 (2.2 %) |
| illustrator | P110 | 45 (0.5 %) | 42 (0.8 %) |
| players min and max, plus a date or a publisher | - | 1,752 (21.2 %) | - |
| BoardGameGeek id | P2339 | 5,426 (65.7 %) | all |

Other counts over the 8,253: 52,659 statements in all; 5,560 items (67.4 %) have at least
one Wikipedia or other sitelink, 3,538 an English Wikipedia article. Items that are an
instance of "board game expansion" (Q60474521): 171. Items with any "expansion of"
statement: 7,417 across all game types (video games included). Publication dates
by decade: 2020s 574, 2010s 605, 2000s 338, 1990s 164, 1980s 177, 1970s 179. The items
link to 770 distinct people and organisations (publishers, designers, illustrators) and to
124 distinct mechanics and genres.

Not in Wikidata at all: complexity ("weight") and "best with N players". Both are
BoardGameGeek community figures (docs/connectors/wikidata.md).

### 2.2 Names

| Measure | Count |
|---|---|
| labels on the 8,253 items | 28,433, in 305 language codes (3.4 per item) |
| English label | 7,137 (86.5 %) |
| French / German / Russian label | 2,321 / 2,304 (27.9 %) / 954 (11.6 %) |
| `mul` label (valid in every language) | 1,486 |
| nl / it / es / zh / ja | 909 / 851 / 830 / 812 / 803 |
| items with neither an English nor a `mul` label | 846 |
| items with no label at all | 4 |
| alternative names (aliases) | 7,309, on 1,966 items |
| descriptions (short, "2019 board game") | 29,346 |

### 2.3 Where the values come from

Of the 2,501 minimum-player statements, 172 carry any reference. 53 of those say "stated
in BoardGameGeek" and 30 give a boardgamegeek.com address; the rest name publishers'
sites, Pagat.com, the Spiel des Jahres database and others. So for 93 % of the values
Wikidata does not say where they came from. Section 5.4 says what follows from that.

### 2.4 Getting everything in bulk: three ways, tested

| Way | Tested today | Limits | Verdict |
|---|---|---|---|
| Search API listing: `list=search` with an empty text and the class filter (`haswbstatement:P31=...`), `srlimit=500`, `sroffset`, `srsort=create_timestamp_asc` | `totalhits` 8,251; a sorted page at offset 8,000 answered | the window ends at 10,000: offset 10,000 answers `cirrussearch-offset-too-large`. Above about 9,000 items the class list must be split into two requests and the ids de-duplicated | **use this**: same host and module as the connector, nothing new to govern |
| Query service (SPARQL): one query returns every QID of the 39 classes | 0.6 s; the coverage queries over all items under 6 s each | "hard query deadline ... 60 seconds", "60 seconds of processing time each 60 seconds" per client, 30 error queries a minute, 5 parallel queries per IP, 429 when exceeded (https://www.mediawiki.org/wiki/Wikidata_Query_Service/User_Manual). Six label and sitelink queries hit the 60 s deadline until they were rewritten with a named subquery | fallback, and the tool for coverage reports |
| JSON dump: `latest-all.json.gz` | not downloaded | 158,067,258,517 bytes (2026-12-23), `.bz2` 104,581,008,988 bytes, truthy N-Triples `.bz2` 43,912,599,404 bytes (https://dumps.wikimedia.org/wikidatawiki/entities/); "created on a weekly basis"; one entity per line | not needed for 8,253 items; see design 3 |

After the listing, the entities are fetched with `wbgetentities`, 50 ids a request: 166
requests for the items, 18 for the labels of the 894 linked items, 17 for the listing.
About 200 requests. At the connector's pace (2 a second, one at a time) that is under two
minutes; the rate limit page allows 200 a minute for "Unauthenticated bot requests with a
compliant User-Agent" and 10 a minute for unidentified clients
(https://www.mediawiki.org/wiki/Wikimedia_APIs/Rate_limits, last edited 2026-11-08,
"subject to experimentation and change"). `wbgetentities&props=info` returns `lastrevid`
and `modified` per item (tested), so a refresh can ask 166 light requests and fetch only
what changed.

The download page also names WDumper and wdsub for custom partial dumps; neither was
tried.

### 2.5 Sizes (measured on a sample of 100 items chosen by hash, scaled to 8,253)

| Form | Per 100 items | All items |
|---|---|---|
| full entities as the API returns them (labels, aliases, descriptions, statements with references, sitelinks) | 359,168 bytes; gzip 68,141; zstd 54,124 | about 29.6 MB; gzip 5.6 MB; zstd 4.5 MB |
| compact rows: id, every label, alias and description, the sitelink count, and the plain values of the 23 properties we could use | 62,360 bytes; gzip 12,732; zstd 11,971 | about 5.1 MB; gzip 1.05 MB; zstd 1.0 MB |
| compact rows with labels in 20 languages and aliases and descriptions in three | 50,517 bytes; gzip 9,242 | about 4.2 MB; gzip 0.76 MB |

The labels of the 894 linked people, publishers, mechanics and genres come on top: not
measured, a few hundred kB at most by the same arithmetic. In an instance's database the
seed is 8,253 catalogue rows plus search index entries; not measured, on the order of
10 MB. Images are not part of any of this (section 4.2).

### 2.6 A spot check of known titles

Wingspan, Dorfromantik, Cascadia, Heat, Harmonies, Sky Team, SETI, Durak, Brass:
Birmingham, Catan: Seafarers, Bomb Busters and Ark Nova all have an item. A real measure
of "is my shelf in there" is the owner's own collection export matched by BGG id against
the 5,523 ids (owner action, section 8).

## 3. Comparison table

"Repo" = may the data be put into an open-source repository, a release image or a seed
file. "Hub" = may it enter a catalogue the hub publishes as CC0.

| Source | Coverage | Fields | Licence and terms | Repo | Hub (CC0) | Refresh path | Verdict |
|---|---|---|---|---|---|---|---|
| Wikidata | 8,253 items in our 39 classes; 5,523 with a BGG id | names in many languages, aliases, year, players, time, age, publisher, some designers and mechanics, ids, few expansions (section 2) | CC0; no key; User-Agent with contact and etiquette asked | yes | yes | weekly listing plus `wbgetentities`; `lastrevid` per item; weekly dumps | **the seed** |
| Wikimedia Commons | 923 of the 8,253 have a file (P18) | photos of play and components; box art is normally refused | per file: CC0, CC BY, CC BY-SA, public domain | file names yes; files only with author and licence stored (DEC-194) | CC BY-SA files only as the old hub design allowed for Commons images | on demand per item | images later, never in the seed |
| BoardGameGeek XML API | "over 150,000" games (Wikipedia article on BGG, figure for 2024) | everything, including weight, best player count, expansions, alternate names | registered application and token per application since autumn 2025; non-commercial, no modification, revocable, credit and logo, no AI training; images not covered (DEC-190; `UNVERIFIED` today, the site refuses this host) | no | no | - | **no** (DEC-190, DEC-530) |
| BGG ranks CSV ("data dumps") | all ranked games: names, ids, ranks, average rating | no players, no designers | "for licensing purposes, this data is considered to be part of the XML API" (search-engine summary of the BGG wiki; the page itself answered "You don't have access to this page" without a login) | no | no | daily file for logged-in members | **no** |
| Copies of BGG data (Kaggle, Zenodo, IEEE DataPort, Git repositories) | 500 to 22,000 games each | BGG fields, frozen at the scrape date | the uploader's label (CC BY 4.0, CC BY-SA 3.0, "Other", "Data files (c) Original Authors", none); the uploader cannot grant what BGG's terms withhold | no | no | none (2021 to 2025 snapshots; one ranking history is pushed daily, no licence) | **no** |
| Board Game Atlas | gone | - | host names do not resolve (2026-12-25); closed 2023 | - | - | - | dead |
| Board Game Arena | its own online catalogue; Wikidata links 1,492 items to it | game pages | French operator; terms forbid extraction "of all or a qualitatively or quantitatively substantial part of the content of one or more of the databases" and automated collection; no API | no | no | - | id and link through Wikidata only |
| Tabletopia | its own online catalogue; Wikidata links 8 items | game pages | terms forbid copying and software that "mines" information; no API mentioned | no | no | - | no |
| Ludopedia (Brazil) | not stated | rich (players, time, age, designers, mechanics, expansions), Portuguese | API 0.0.5, OAuth, application registration; no data licence stated | no | no | API | no (DEC-198 stands) |
| Tesera (Russia) | not stated | game pages, Russian | site rules: content without a named author "only with the consent of the Administration"; no API or data licence in the footer | no | no | - | no |
| Luding, Spiel des Jahres, brettspiele.digital, Tric Trac | German and French catalogues | - | no API, no reuse terms (research of 2026-11-06, not re-read today); EU makers, so the database right applies (section 5) | no | no | - | ids and links through Wikidata only |
| Wikipedia infoboxes, DBpedia | 3,538 of our items have an English article | players, time, designers, publishers in infoboxes | Wikipedia text CC BY-SA 4.0; DBpedia CC BY-SA 3.0 and GFDL | with attribution and share-alike | **no** (share-alike cannot become CC0) | - | not as a source; the facts belong in Wikidata, then they reach us as CC0 |
| Open Products Facts | 27 products in the category "board games" | barcode, name, brand | ODbL for the database, DbCL for contents, images CC BY-SA | with attribution and share-alike | no (ODbL) | API, dumps | no; too small to argue about (HUB-15 stands) |
| OpenTabletop | none: a specification | schema only | Apache-2.0 code, CC BY 4.0 text; last push 2026-07-20 | - | - | - | vocabulary to watch |
| Ludii / Digital Ludeme Project | traditional and historical games | rules as game descriptions, history | the software is CC BY-NC-ND 4.0; a licence for the database was not found | no | no | - | no |
| BoardGameFYI | not stated | games, designers, publishers, awards | client MIT; no data licence and no data source stated; first release 2026-03 | no | no | - | no |
| Publishers | their own lines | their own product facts | no open catalogue feed found (one search); press kits are press-only (research of 2026-11-06) | only with a written grant | only with a CC0 grant | per publisher | outreach, hub era |
| People (contributors, each household) | whatever they own | everything on the box | CC0 by the hub's contributor terms (hub design Q11) | yes | yes | continuous | **the only way past Wikidata** |

## 4. Candidates in detail

### 4.1 Wikidata

Section 2. Two things matter beyond the numbers:

- It grows: 616 more BGG-linked items in seven weeks, and the Board Game Arena id property
  (P15008) already sits on 1,492 items. The project page
  (https://www.wikidata.org/wiki/Wikidata:WikiProject_Board_Games, last edited 2026-06-14)
  lists the property set we already map, plus Kallax.io, RPGGeek and RPGnet ids, and points
  to Mix'n'match for matching id catalogues. A weekly rebuilt seed follows that growth for
  free.
- It is a wiki: a seed is a snapshot and can freeze a vandalised or simply wrong value for
  a week. Guards are in section 6.4.

### 4.2 Images

Nothing changes against DEC-194 and DEC-642. 923 items name a Commons file; the file's
licence and author must be read from Commons per file and stored with it; box art is
normally not on Commons, so the picture is a photo of play. A seed can carry the file name
(a fact, CC0) and nothing else. At roughly 100 kB a rendition, all 923 would be on the
order of 90 MB (an estimate, not measured), which is one more reason to fetch on demand.
BoardGameGeek images, publishers' press pictures and pictures from the online platforms
are not usable (DEC-190, DEC-194).

### 4.3 BoardGameGeek

The site answers this host and the web fetcher with HTTP 403 (also its sister sites that
mirror the wiki), and reading an archived copy is refused by the session policy (as in
DEC-107). So nothing below was read at the source today. What is on record or was seen
second-hand:

- Terms as the owner supplied them on 2026-11-06 (DEC-190, docs/connectors/bgg.md): a
  licence to reproduce and display, strictly non-commercial, revocable at any time, the
  data may not be modified, credit by name and the "Powered by BGG" logo, no use to train
  an AI system, images not mentioned; Terms of Service 6.D(iv): no API use that competes
  with or displaces the site.
- Since autumn 2025 every API client needs a registered application and a token
  ("Starting in Fall 2025, BoardGameGeek requires all API clients to use authorization",
  README of a third-party client,
  https://cdn.jsdelivr.net/npm/bgg-ts-client@0.3.0/README.md; a KDE mailing list thread of
  December 2025 shows a collection manager failing with "unauthorized" and users being
  sent to the applications page,
  https://mail.kde.org/pipermail/tellico-users/2025-December/002088.html).
- Commercial use (search-engine summary of the wiki page "BGG XML API Commercial Use",
  `UNVERIFIED` at the source): taking payments, showing ads and selling merchandise count
  as commercial; licences are given case by case, often free up to a number of users for
  new paid apps and then for a monthly fee; BGG may decline when an app competes with its
  own interest.
- The ranks CSV: one file with "the names, ids, ranks, and average rating for all of the
  games", and "for licensing purposes, this data is considered to be part of the XML API"
  (search-engine summary of the wiki page "BGG XML API", `UNVERIFIED` at the source). The
  download page answered an anonymous request with "Error: You don't have access to this
  page." So the one bulk file BGG offers is under the same terms as the API and has none
  of the fields we lack.
- BoardGameGeek is a United States organisation (Wikidata item Q887528, country).

Result: no BGG data, bulk or single, enters the seed, the instance catalogue or the hub.
The BGG id stays a reference that arrives through Wikidata or is typed by a person.

### 4.4 Copies of BGG data

Licence fields as the platforms report them (Kaggle and GitLab or GitHub metadata, read
through their public APIs today):

| Dataset | Licence label | Last update | Content |
|---|---|---|---|
| kaggle.com/datasets/andrewmvd/board-games | CC BY 4.0 | 2021-10-05 | "Data on 20k Board Games scraped from BoardGamesGeek" |
| kaggle.com/datasets/threnjen/board-games-database-from-boardgamegeek | CC BY-SA 3.0 | 2022-01-17 | "22k Games, 411K users, 19mil ratings" |
| kaggle.com/datasets/jvanelteren/boardgamegeek-reviews | "Other (specified in description)" | 2025-02-01 | "13M reviews by 290k users" |
| kaggle.com/datasets/mshepherd/board-games | "Data files (c) Original Authors" | 2023-06-20 | "Data scraped from various board game sites, including BoardGameGeek" |
| zenodo.org/records/17582410 | CC BY 4.0 | 2025-11-11 | 500 games from five browse pages |
| a daily history of the BGG ranking on GitHub and GitLab (`bgg-ranking-historicals`) | no licence file | pushed 2026-12-24 | rank, name, id, year, ratings per day |
| the scraper behind recommend.games (GitLab) | MIT (the code) | 2026-11-14 | code only; the one dataset its author published says "(c) Original Authors" |

Each label is the uploader's. An uploader can license their own selection and arrangement
but cannot remove conditions under which the data was obtained, and one of them says so
in the licence field itself. Using any of these would bring BGG data in by the back door
(DEC-197 already rejects the Kaggle and IEEE DataPort copies for this reason), and all but
the ranking history are frozen.

### 4.5 Online platforms: Board Game Arena, Tabletopia

- Board Game Arena (https://en.boardgamearena.com/legal?section=tos): published by a
  company with its registered office in France. The terms forbid "any representation,
  reproduction, modification, distortion and/or exploitation of all or part of the BGA
  Sites", "the extraction by permanent or temporary transfer of all or a qualitatively or
  quantitatively substantial part of the content of one or more of the databases", and
  obtaining information "using automated methods". No API is mentioned. Only two thirds of
  the page were read (it holds every policy in two languages; the part read had no date
  for the terms of use).
- Tabletopia (https://tabletopia.com/pages/terms-of-use, no date on the page): the user
  may not "Copy or reproduce ..." the service, nor use software that "intercepts,
  collects, reads, or 'mines' information"; no API is mentioned.

Both are useful only as ids that Wikidata already carries (P15008 on 1,492 items is a good
sign that a game is played today) and as outbound links.

### 4.6 Regional databases

- Ludopedia: the API description still answers (version 0.0.5, OAuth 2.0;
  https://ludopedia.com.br/api/openapi.yaml). No data licence in it. Nothing new against
  DEC-198.
- Tesera (tesera.ru, now redirecting to teseraru.com; rules at /article/agreement/):
  content belongs to the member who posted it; content without a named author may be used
  by third parties only with the administration's consent, content with one only with the
  author's permission; quotations must name the source. No API and no data licence are
  linked. Not a source. For the household's Russian titles, Wikidata has 954 Russian
  labels in our set.
- Luding, Spiel des Jahres, brettspiele.digital (the database the magazine spielbox links
  to), Tric Trac: not re-read today; on 2026-11-06 none had an API or reuse terms
  (docs/research/board-game-sources.md 2.5, 2.6). A search for an openly licensed German
  board-game wiki found none.

### 4.7 Wikipedia and DBpedia

3,538 of our items have an English Wikipedia article, and game infoboxes often hold
players, playing time, designer and publisher. Wikipedia's text is CC BY-SA 4.0 and
DBpedia's extraction is published "under the terms of the Creative Commons
Attribution-ShareAlike 3.0 License and the GNU Free Documentation License"
(https://www.dbpedia.org/about/). Share-alike data cannot go into a CC0 hub (hub design
Q11; old design 7.3). The clean route is upstream: a fact that an editor adds to the
Wikidata item becomes CC0 there and reaches every seed afterwards. That is the
"Suggest to Wikidata" idea of DEC-196 applied to gaps instead of missing games.

### 4.8 Others

- Open Products Facts: the category "board games" holds 27 products (API count today).
  Licence ODbL with share-alike (https://world.openproductsfacts.org/terms-of-use). Not a
  bootstrap source; HUB-15 (no connector) stands.
- OpenTabletop: still a specification without data (Apache-2.0, last push 2026-07-20,
  no stars).
- Ludii and the Digital Ludeme Project: an academic database of traditional games; the
  portal gives CC BY-NC-ND 4.0 for the software, and a licence for the game database was
  not found (the forum thread on it answered 404). Non-commercial and no-derivatives
  terms would not fit CC0 anyway. Only interesting later for traditional card and board
  games (v2 notes, item 2), and then as a link.
- BoardGameFYI: a new site with a free API and an MIT client (first release 2026-03-06).
  It states neither where its data comes from nor a licence for it. Not usable.
- Publishers: one search found no publisher with an open catalogue feed. A publisher can
  grant CC0 on its own product facts; that is outreach for the time the hub is public.
- Not assessed: Kallax.io, RPGGeek (same owner and terms as BGG), price comparison sites.

## 5. Legal notes

Not legal advice. The old hub design already plans a lawyer for the hub (HUB-11); the
questions in 5.6 belong on that list.

### 5.1 United States: facts are free, contracts are not

Feist v. Rural (499 U.S. 340, 1991; text read at
https://www.law.cornell.edu/supremecourt/text/499/340): "[i]n no event may copyright
extend to the facts themselves"; "only the compiler's selection and arrangement may be
protected; the raw facts may be copied at will"; "originality, not 'sweat of the brow,'
is the touchstone of copyright protection in directories and other fact-based works". A
game's title, year, player count, playing time and age are such facts. The United States
has no database right. (The rule that titles and short phrases are not protected,
37 CFR 202.1(a), could not be opened today: `UNVERIFIED`.) Descriptions, reviews, rule
texts and pictures are works and are protected.

What still binds in the United States is contract: whoever accepts API terms or terms of
service is bound by them, whatever copyright says.

### 5.2 European Union: two rights in a database

Directive 96/9/EC (text read at https://www.legislation.gov.uk/eudr/1996/9/body; the
EUR-Lex page did not load):

- Copyright in the structure, Article 3(1): databases "which, by reason of the selection
  or arrangement of their contents, constitute the author's own intellectual creation".
  Article 3(2): it "shall not extend to their contents". A complete list of games sorted
  by id has little of that.
- The sui generis right, Article 7(1): the maker of a database with "a substantial
  investment in either the obtaining, verification or presentation of the contents" may
  "prevent extraction and/or re-utilization of the whole or of a substantial part,
  evaluated qualitatively and/or quantitatively". It applies "irrespective of
  eligibility of the contents" for copyright (7(4)), so it covers bare facts.
- Article 7(5): "repeated and systematic extraction and/or re-utilization of
  insubstantial parts" that conflicts with normal exploitation is not permitted either.
  Scraping slowly does not help.
- Article 8(1): a lawful user may extract and re-use insubstantial parts "for any
  purposes whatsoever"; Article 15 makes contract terms against that void.
- Article 10: fifteen years, and "any substantial change ... including any substantial
  change resulting from the accumulation of successive additions" starts a new term. A
  database that is kept up stays protected.
- Article 11: the right applies to makers who are "nationals of a Member State or who have
  their habitual residence in the territory of the Community" and to companies formed
  under a Member State's law with their seat there; databases made in third countries
  only by an agreement of the Council.
- Germany implements it in sections 87a to 87e of the copyright act; 87a(1) repeats the
  investment test ("deren Beschaffung, Ueberpruefung oder Darstellung eine nach Art oder
  Umfang wesentliche Investition erfordert",
  https://www.gesetze-im-internet.de/urhg/__87a.html).

Case law, from secondary sources read today:

- British Horseracing Board v William Hill, C-203/02, 9 November 2004: the right "does
  not protect the resources used for the creation of materials which go into the
  database" (summary at https://cyberlaw.stanford.edu, 2005-02). Investment in creating
  data does not count; investment in collecting and checking existing data does. A
  community catalogue of published games collects existing facts, so it is the protected
  kind.
- CV-Online Latvia v Melons, C-762/19, June 2021: infringement needs a risk to the
  maker's investment as well (Wikipedia, "Database Directive").
- Ryanair v PR Aviation, C-30/14, 2015: where a database has neither right, the
  Directive's user freedoms do not apply and "the directive has no bearing on" the site's
  terms; contract law decides
  (https://www.lawgazette.co.uk/legal-updates/protection-for-unprotected-databases/5046552.article).
- Football Dataco v Yahoo, C-604/10, 2012: copyright denied for fixture lists (title and
  summary of a search result only; `UNVERIFIED`).

### 5.3 What CC0 does

CC0 1.0 (https://creativecommons.org/publicdomain/zero/1.0/legalcode.en) names "database
rights (such as those arising under Directive 96/9/EC ...)" among the rights waived,
"permanently, irrevocably", with a licence as fallback where a waiver is not possible.
Two limits:

- A waiver covers only the rights of the one who waives. CC0 section 4(b): the work is
  offered "as-is" with "no representations or warranties of any kind".
- So "it is on Wikidata" means the editors and the Wikimedia projects claim nothing. It
  does not prove that every value was free to put there.

### 5.4 Applied to our sources

| Source | Facts protected by copyright | EU database right | Contract | Result |
|---|---|---|---|---|
| Wikidata | no | waived by CC0 | none beyond etiquette | use, in bulk |
| BoardGameGeek | no (US: Feist) | by the text of Article 11 not available to a maker outside the EU (a lawyer should confirm) | yes: API terms and terms of service, on everyone who uses the site or a token | no use; the obstacle is the contract and the project's rulings (DEC-190, DEC-530), and it stays one |
| Copies of BGG data | no | as BGG | the scraper was bound; a downstream user has no contract with BGG, but would knowingly build on data taken against terms, and could not honestly offer it as CC0 | no use |
| Board Game Arena, Luding, Spiel des Jahres, brettspiele.digital, Tric Trac | no | **yes**, EU makers; bulk or systematic copying needs their permission | their terms | ids and links through Wikidata only |
| Ludopedia, Tesera | no | probably not (the makers appear to sit outside the EU; not checked) | their terms; no licence offered | no bulk use |
| A person typing what is printed on a box | no | none: the box is not a database | none | free; this is what contributors do |

On Wikidata's own provenance (2.3): 83 of 2,501 minimum-player statements cite
BoardGameGeek, and most cite nothing. Single facts copied by individual editors are not
protected in the United States, and by Article 11 not by the EU right either when the
maker is outside the EU; the Wikimedia projects have published them under CC0 for years.
The remaining risk is small and is the same one DEC-192 accepted for the live connector.
A seed does not raise it: it holds the same values the connector fetches one by one.

### 5.5 The hub's own position

- A hub run from the EU that collects and checks game facts makes a database with a
  database right of its own. CC0 gives it away on purpose (hub design Q11). That is what
  lets instances, mirrors and Wikidata take the data, and it is why the seed file, the
  hub's full download and an instance's copy need no licence text beyond "CC0".
- Contributor terms should say where facts may come from: the box, the rulebook's facts
  (not its text), the publisher's page, one's own knowledge, and not: copied out of
  another database, by hand or by script. Article 7(5) is the reason for EU databases,
  BGG's terms for BGG.
- Game titles are also trade marks in many cases. Naming a game to identify it is the
  normal use of a catalogue; no source was read for this today (`UNVERIFIED`, lawyer).

### 5.6 Questions for the lawyer already planned

1. Is the reading of Article 11 right for a database made by a United States company?
2. Does importing Wikidata statements that cite BoardGameGeek need any filter?
3. May titles and years that arrive in a person's own BGG collection export be offered
   to the hub (section 7.3)?
4. Contributor terms: wording of "do not copy from other databases".

## 6. Bootstrap designs

All three use Wikidata only. They differ in who holds the bulk copy and how it is made.

### 6.1 Design 1 (recommended): one seed file, built from the API, used by the hub and by instances

**Build (the project, weekly).** A job lists every item of the class list through the
search API (2.4), fetches the entities 50 at a time and the labels of the linked people,
publishers, mechanics and genres, maps them with the connector's existing rules (best
rank, units, year, DEC-796) and writes one file:

- name `board-games-seed.jsonl.zst` plus a checksum file; first line a header: format
  version, "CC0-1.0", "Source: Wikidata", build time, class list, item count;
- one line per game: QID, classes, all labels and aliases by language, descriptions in the
  languages the app is translated into, year, players, playing time, age, the QIDs and
  labels of publishers, designers and illustrators, of mechanics and genres, "expansion
  of" and series QIDs, BGG id, GTINs, Luding, Spiel des Jahres and Board Game Arena ids,
  the Commons file name, the sitelink count, the revision id;
- about 1 MB compressed, 5 MB plain (2.5); about 200 requests and two minutes a build,
  with `maxlag=5` and the project's contact in the User-Agent.

The connector needs one new call for this (the listing), the mapping it already has, and
mapping for what it skips today (people, the expansion link, series, further ids, the file
name).
The job can live with the hub (which needs it anyway, hub design section 6) or run from
the app repository before the hub exists.

**The hub (0.1)** imports the file as its first catalogue: every game a system entry with
the source "Wikidata" and the QID per field, and offers its own full download, which then
also holds what people added.

**An instance** gets a switch in Admin, Data sources: "Load the board-game catalogue
(about 8,000 games, 1 MB, from Wikidata, public domain)". It downloads the file (from the
hub's download when the hub exists, from a project release before that), checks the
checksum and stores each game as a catalogue item with the external id `wikidata` and the
provenance `wikidata`, marked stale. From then on:

- a search finds these games in the instance's own index at once, without a request to
  anybody, without the operator contact, and offline;
- opening or adding a game refreshes it from the hub or Wikidata as today (two requests),
  which is the "enriched on demand" part; an instance without a contact keeps the seed's
  values;
- a game that is not in the seed is searched live as today, and typed in by hand if
  nobody has it.

**Refresh.** The instance asks for the file again once a month with a conditional request
and gets nothing when it has not changed. A new file updates only fields whose provenance
is still `wikidata`; a person's corrections and hub values win, as in every refresh today.
A QID that was merged upstream is followed; a game that vanished upstream keeps its row.
With the hub, the change feed can replace the monthly file later.

**Cost and limits.**

- 8,253 catalogue rows in an instance that may want twenty of them, and two thirds of
  them carry a title and little else. Search results get longer, with many thin rows; the
  sitelink count is only a tie-break in the ranking today (DEC-611), so the ranking needs a
  look once thousands of local rows compete with the few a household owns.
- Without new stores the instance drops part of the file: names per language, people and
  the expansion link have nowhere to go today (section 1). The seed is still useful
  without them (title in the instance language, facts), and it is the cheapest feed for
  those stores once they exist.
- A snapshot can hold a wrong value for a week (6.4).

**Variant 1b: the file inside the release image.** Works with no network at all and adds
1 MB to the image. But it is as old as the release, every instance carries it whether it
has board games or not, and a second copy path (image, then download) must be tested. Only
worth it if "works fully offline from the first start" is a goal.

### 6.2 Design 2: the hub holds the catalogue, instances ask it live

The hub design's Q4 as written. The hub seeds itself with the same build job; an instance
has no local catalogue and sends each search to the hub (or to Wikidata when the hub is
off).

- For: nothing to store, index or refresh in the instance; always current; the smallest
  change.
- Against: a new instance starts as empty as today until the hub exists and is switched
  on; every search text goes to the hub; nothing works offline; the hub must carry every
  instance's search load.
- It is a subset of design 1: design 1 without the switch. Starting with design 2 and
  adding the switch later loses nothing.

### 6.3 Design 3: build from the weekly JSON dump

Stream `latest-all.json.gz` (158 GB), keep the lines whose P31 is in the class list, write
the same seed file.

- For: no API calls at all; one pass can serve several kinds at once. The open-data notes
  count 178,897 video game items on Wikidata; a set of that size is beyond the search
  listing window (10,000) and would take about 3,600 `wbgetentities` requests.
- Against: 158 GB downloaded per build to keep 30 MB; hours of build time (not measured);
  a dump is up to a week old when it appears. For board games the API build is about
  25,000 times less data on the wire (about 6 MB compressed).
- Verdict: not for board games. Look at it again when the hub takes a kind with more than
  about 50,000 items (hub design "Later").

### 6.4 Guards for any seed build

- Refuse to publish when the item count falls by more than a few percent against the last
  build, or when a field's coverage falls sharply (an outage, a mass revert, vandalism).
- Keep only values that pass the connector's checks (units, digits-only BGG id, GTIN
  length) and the kind schema; skip an item without any label.
- Report, do not merge: the 16 BGG ids that sit on two items stay two items (DEC-805).
- Publish the checksum beside the file; the instance checks it before import.
- The file says "CC0-1.0" and "Source: Wikidata" in its header, and the pages keep the
  credit "Data from Wikidata (CC0)" that DEC-192 chose.

## 7. What a seed cannot give, and where it comes from instead

### 7.1 Sources per field and their credit lines

| Field | In the seed (of 8,253) | Past that | Credit line |
|---|---|---|---|
| title, translated and alternative names | all but 4; 28,433 labels, 7,309 aliases | people | "Data from Wikidata (CC0)"; with the hub: "Data from the hub (CC0); parts from Wikidata" |
| year | 25.7 % | people (it is on the box) | same |
| players | 30 % | people | same |
| playing time, age | 10.6 %, 13 % | people | same |
| publishers | 19.8 % | people; later publishers themselves | same |
| designers, illustrators | 6 %, 0.5 % | people | same |
| mechanics, genres | 2.6 %, 10.5 % | people; a small fixed vocabulary of the hub's own would help more than free text | same |
| expansions | 130 links, 171 expansion items | people | same |
| BGG id, GTINs, other ids | 65.7 %, 6.8 % | people (typed); never fetched | none needed; references only |
| image | a Commons file name on 11.2 % | people's uploads on the hub (0.4) | per file: author, licence, link (DEC-194) |
| weight, best player count | none | nothing open; a hub vote later, if wanted | - |

### 7.2 Ways to grow past the seed, all lawful

1. **People, through the hub** (hub 0.4): missing games, expansions, corrections. This is
   the only source for the long tail and for expansions.
2. **The project's own entries**: games typed in at home (provenance `user`), exported as
   files and put into the hub with an admin command, the way hub 0.1 already plans it for
   score sheets. It needs no accounts and no review queue, and it would let the hub start
   with the owner's shelf complete.
3. **Upstream**: add missing facts to Wikidata itself ("Suggest to Wikidata", DEC-196).
   Slower, but every other user of Wikidata gains and the next seed carries it.
4. **Publishers**: ask for product lists under CC0 once the hub is public.

### 7.3 A person's own BGG collection export

Today's rule (docs/research/board-game-sources.md 3): rows of a person's own export are
matched by BGG id, then by title and year; unmatched rows become local items with the
person's own values only. With a seed in the instance the match by BGG id works offline
against 5,523 ids, which also gives the owner the hit rate of their own shelf. Whether the
title and year of an unmatched row, which reached the instance through a BGG export, may
later be offered to the hub is not decided anywhere. Recommended until a lawyer says
otherwise: no; such an item is offered to the hub only after a person has confirmed the
values from the box ("I checked this against my copy").

### 7.4 What the instance would need to keep everything the seed holds

- names per language and aliases: the `catalog_item_titles` table of the 1.2.0 language
  design (Q9), extended to board games, and the same rows in the search index;
- people and publishers: the store for people relations the kind already assumes;
- the expansion relation: `expansion_of` exists as a relation type of the kind; nothing
  writes it yet.

None of these blocks a first seed.

### 7.5 Answers to the hook in the hub design, section 12

- **The seed of hub 0.1 and the bulk listing:** design 1's build job; the listing is the
  search API with the class filter and paging (2.4), with the query service as fallback.
  The numbers in the hub design ("about 5,000 games") should read about 8,250 items in
  the 39 classes, 5,000 in the board game class tree.
- **Sources per field and credit lines:** 7.1. Nothing changes in Q11.
- **Do expansions and missing games need 0.4 earlier?** The data says the catalogue will
  feel thin until people can add to it: 171 expansion items, player counts on 30 %. Two
  ways to soften that without moving 0.4: the admin command for the project's own game
  files in 0.1 (7.2, item 2), or moving "missing games and corrections" (without images
  and merging) ahead of lists and votes. Owner decision 4.
- **Old questions 7 (no BGG data) and 15 (no barcode source):** both respected. Nothing
  found today argues for changing either: BGG's terms got stricter (tokens for every
  client), its one bulk file is under the same terms, and Open Products Facts has 27 board
  games.

## 8. Owner decisions

1. **Build the seed at all, and when?** Recommended: yes, as the first step of hub 0.1
   (the hub needs it anyway); the instance switch can follow in the same or the next
   instance release.
2. **Instance: switch (download), in the image, or hub-only?** Recommended: a switch, off
   by default, in Data sources (design 1). Alternatives: on by default at first start;
   variant 1b; design 2.
3. **Where the file lives before the hub exists**, and which contact the build sends to
   Wikidata (the project's, as the hub design says for the hub).
4. **Catalogue from people earlier?** Admin command for the project's own game files in
   hub 0.1, or 0.4 moved forward, or neither (7.5).
5. **Names per language for board games in 1.2.0?** The seed brings 28,433 labels and
   7,309 aliases; the language design's Q9 currently says shows and movies first.
6. **BGG export rows and the hub** (7.3): keep them local until confirmed from the box?
7. **Ask BoardGameGeek for anything?** For example a written permission to hold ids,
   names and years. Recommended: no; DEC-530 stands and the terms point the other way.
   The owner noted "I may reverse it once we have a valid token"; a token would not change
   what may be stored in a CC0 catalogue.
8. **Owner action, no decision:** export the own BGG collection and count how many of its
   ids are among Wikidata's 5,523. That number says more about "a good set" than any
   total here.

## 9. Not verified today

- BoardGameGeek and its sister sites: every page answered HTTP 403; an archived copy was
  not allowed. All BGG terms above come from the owner's texts of 2026-11-06 (DEC-190),
  from third parties, or from search-engine summaries, as marked.
- EUR-Lex did not load; the Directive was read at legislation.gov.uk (the retained text,
  same articles). The judgments were read in secondary sources only; Football Dataco not
  at all.
- 37 CFR 202.1 (titles and short phrases) could not be opened.
- Board Game Arena's terms: two thirds of the page read; no date found for them.
- Kaggle licence labels come from the platform's metadata, not from the dataset pages.
- Luding, Spiel des Jahres, brettspiele.digital, Tric Trac: not re-read; state of
  2026-11-06.
- Sizes are scaled from a sample of 100 items; the database size in an instance and the
  dump build time were not measured.
- Uncertain by nature: counts move daily (two counts of the same set differed by 2 to 4
  items between the query service and the search index today).

## 10. Sources (read 2026-12-25)

- Wikidata licensing: https://www.wikidata.org/wiki/Wikidata:Licensing
- Wikidata database download: https://www.wikidata.org/wiki/Wikidata:Database_download
- Dump listing: https://dumps.wikimedia.org/wikidatawiki/entities/
- Query service limits: https://www.mediawiki.org/wiki/Wikidata_Query_Service/User_Manual
- API rate limits: https://www.mediawiki.org/wiki/Wikimedia_APIs/Rate_limits
- WikiProject Board Games: https://www.wikidata.org/wiki/Wikidata:WikiProject_Board_Games
- Counts: https://query.wikidata.org/sparql and https://www.wikidata.org/w/api.php
  (`list=search`, `wbgetentities`, `wbsearchentities`)
- CC0 1.0 legal code: https://creativecommons.org/publicdomain/zero/1.0/legalcode.en
- Directive 96/9/EC: https://www.legislation.gov.uk/eudr/1996/9/body
- German copyright act, section 87a: https://www.gesetze-im-internet.de/urhg/__87a.html
- Feist v. Rural: https://www.law.cornell.edu/supremecourt/text/499/340
- C-203/02 summary:
  https://cyberlaw.stanford.edu/blog/2005/02/european-court-justice-defines-scope-database-directive-protection-exclude-obtaining
- C-30/14 summary:
  https://www.lawgazette.co.uk/legal-updates/protection-for-unprotected-databases/5046552.article
- C-762/19: https://en.wikipedia.org/wiki/Database_Directive
- BoardGameGeek, size: https://en.wikipedia.org/wiki/BoardGameGeek
- BGG authorization since autumn 2025: https://cdn.jsdelivr.net/npm/bgg-ts-client@0.3.0/README.md ;
  https://mail.kde.org/pipermail/tellico-users/2025-December/002088.html
- BGG pages that refused this host: https://boardgamegeek.com/wiki/page/XML_API_Terms_of_Use ;
  https://boardgamegeek.com/using_the_xml_api ; https://boardgamegeek.com/data_dumps/bg_ranks
- Kaggle dataset metadata: https://www.kaggle.com/api/v1/datasets/view/ followed by the
  dataset names of 4.4
- Zenodo record: https://zenodo.org/records/17582410
- Repository metadata: https://api.github.com/repos/beefsack/bgg-ranking-historicals ;
  https://api.github.com/repos/tabletop-commons/OpenTabletop ;
  https://gitlab.com/api/v4/groups/recommend.games/projects
- Board Game Arena terms: https://en.boardgamearena.com/legal?section=tos
- Tabletopia terms: https://tabletopia.com/pages/terms-of-use
- Ludopedia API description: https://ludopedia.com.br/api/openapi.yaml
- Tesera rules: https://teseraru.com/article/agreement/
- DBpedia: https://www.dbpedia.org/about/
- Open Products Facts: https://world.openproductsfacts.org/terms-of-use ;
  https://world.openproductsfacts.org/category/board-games.json
- Ludii: https://ludii.games/download.php (search summary)
- BoardGameFYI client: https://pypi.org/project/boardgamefyi/
- In this repository: `docs/DECISIONS.md` (DEC-107, DEC-190 to DEC-198, DEC-530, DEC-531,
  DEC-611, DEC-641, DEC-642, DEC-792 to DEC-811), `docs/connectors/wikidata.md`,
  `docs/connectors/bgg.md`, `docs/research/board-game-sources.md`,
  `docs/fable/hub-design.md`, `docs/fable/open-data-sources.md`, `docs/design/hub.md`,
  `docs/design/score-sheets-1.2.md`, `docs/design/language-and-search-1.2.md`,
  `docs/handoff/v2-notes.md`.
