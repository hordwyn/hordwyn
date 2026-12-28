# Design: integrations (1.2.0, package F: issues #36, #37, #25)

Status: **agreed by the owner on 2026-12-27 (DEC-937)**, with the changes of section 11
(from the round-3 design review F-1, F-2, F-3), which win over the questions where they
differ. The question to the member who asked for #36 and #37 is relayed; gPodder waits for
the answer, Audiobookshelf does not.

## 0. Where we start (code of release/1.1.0-sharing, 2026-12-24)

- `crates/integrations` has one inbound integration: the generic **watched webhook**
  `POST /api/v1/hooks/watched` in our own JSON format (`WatchedEvent`: `kind` movie or
  episode, `title`, `year`, `ids`, `series {title, year, ids}`, `season`, `episode`,
  `watched_at`, `source`, `id`), with a per-integration bearer token (`itk_`, DEC-151). At
  least one provider id is required; unknown fields are refused. A call records a dated
  progress event through `App::import_progress` (idempotent op id, DEC-159), creates the
  catalogue item if needed (`find_or_create_catalog_item`, never changing an existing item,
  DEC-153), queues a refresh, and notifies the user. Settings > Integrations shows sender
  cards with the last call, refusals with the field, and a test call (DEC-338..341).
- Jellyfin works through that webhook with a template **the user writes**; the user docs
  still say we do not use Jellyfin's documentation (DEC-149). DEC-169 has since allowed
  reading public API docs of GPL services.
- Nothing in Hordwyn polls another server for a person. Outgoing requests go through
  `apps/server/src/outbound.rs`; private addresses are refused unless the operator lists the
  host in `outbound.allow_private_hosts` (file or environment only, DEC-766, DEC-776).
- `crates/importers`: generic CSV/JSON Lines, the previous tracker's export and Trakt files
  (DEC-297, DEC-360). Rows without a usable id go to an **unmatched list** that a person
  matches through the search palette (DEC-357).
- Kinds (`kinds/src/builtin/listen.rs`): `audiobook` is `Timed` (position in seconds;
  attributes `authors`, `narrators`, `duration_seconds`, `isbn13`, `asin`), **its own kind,
  not a book edition** (DEC-871), and has **no data source** today. `podcast` is `Episodic`
  (season and episode number; attribute `feed_url`; source Podcast Index with `itunes` and
  `podcast_guid` ids). Books are `Paged` with editions (Open Library by ISBN). Podcasts have
  no episode list from any source (episodes-and-counts design, section 0).
- Secrets a server must read back (TOTP seeds, sign-in provider secrets) are stored encrypted
  with the server's cipher and listed in one registry for `cli secrets status|prune`
  (DEC-276, DEC-367).

## 1. Sources and their terms (summary of the research, section 1)

| Source | Licence | How we may use it |
|---|---|---|
| Audiobookshelf | server GPL-3.0; API docs Apache-2.0, out of date [1][2][7] | our own HTTP client from the docs; no code |
| gPodder sync (gpodder.net, Nextcloud app, oPodSync) | AGPL-3.0 servers; API docs with no licence [11][16][17][18] | our own client or server from the docs; no code |
| Jellyfin webhook plugin | GPL-3.0; README read as docs [20] | a template we write ourselves |
| Netflix, Amazon, Disney+ exports | the person's own data [23][24][28][29] | file import at the person's request |

No GPL or AGPL code is read or copied (KICKOFF rule, DEC-169).

## 2. How data arrives

**Q1. Push or poll, per integration.**

- **Recommended:**
  - **Audiobookshelf: poll.** It has no progress webhook (R-1). Hordwyn asks the person's
    server every 15 minutes with their token: the items in progress and the progress list,
    and keeps only what changed since the last `lastUpdate` it saw. A "Sync now" button on
    the card asks at once.
  - **gPodder: poll the person's existing sync server** (R-5): Hordwyn is one more device of
    their gpodder.net, Nextcloud or oPodSync account and reads subscriptions and episode
    actions with `since`, every 15 minutes. The phone keeps syncing where it does today.
  - **Jellyfin: push**, as today, through the watched webhook with a ready template (Q11).
  - **Streaming services: a file** the person downloads and uploads (Q13).
- Alternatives:
  - Audiobookshelf over its socket connection (`user_item_progress_updated`, R-1): near real
    time, but one open connection per person and a socket.io client to maintain.
  - **Hordwyn as a gPodder server**: the phone syncs straight to Hordwyn (gpodder.net API 2:
    login, devices, subscriptions, episode actions). Fewer moving parts for a person with no
    sync server, but a phone syncs to one server only, so people who already sync elsewhere
    would have to move; AntennaPod's Nextcloud provider needs the Nextcloud login flow, which
    we would not offer (only its gPodder provider with a custom address would work, R-5).
    Pick this instead if the friend has no sync server today.
  - A second generic webhook ("listened") that scripts fill: no Hordwyn-side polling, but
    every person needs a script.

**Q2. Where polling runs, and how often.**

- **Recommended:** a job per connection on the background lane (the jobs crate, lease renewal
  as today), every 15 minutes, spread over the quarter hour so connections do not fire
  together; back off on errors (1, 5, 15, 60 minutes); after a 401 the connection pauses and
  the person gets a notice "Audiobookshelf refused the token, connect again". Paused during
  maintenance mode (issue #23) like other jobs.
- Alternative: a fixed interval set by the admin (simpler; one knob for everyone).

## 3. Connecting an account

**Q3. Where and how a person connects.**

- **Recommended:** Settings > Integrations gets a second block, **Connected servers**, above
  the existing webhook senders. "Connect a server" asks:
  - Type: Audiobookshelf, gPodder (gpodder.net or compatible), Nextcloud gPodder Sync.
  - Server address, for example `https://abs.example.org` or `https://cloud.example.org`.
  - Audiobookshelf: an **API key** for the person's own Audiobookshelf user. Only an
    Audiobookshelf admin can make one (R-2), so the page says so: "Ask your Audiobookshelf
    admin for an API key for your user, or make one yourself if you are the admin." The key
    is stored, never shown again.
  - gPodder: user name and password (Nextcloud: an app password). Stored, never shown again;
    Hordwyn registers itself as a device named "Hordwyn".
  - "Test" checks the address and the credentials before saving (one read, nothing recorded)
    and shows what it found ("Found 3 libraries, 12 books in progress").
  - The card then shows: last sync, what it recorded last, errors in plain words, "Sync now",
    "Pause", "Disconnect" (disconnect asks whether to keep what was recorded; default keep).
- Credentials are encrypted with the server's cipher and listed in the secrets registry
  (DEC-367), never logged, redacted in any remembered body (DEC-369).
- Alternatives:
  - Audiobookshelf user name and password, Hordwyn logs in and keeps the refresh token. Works
    for members who are not admins, but the new login flow is not in the readable docs (R-2);
    build it only after checking it against a real server.
  - The old per-user Audiobookshelf token (may no longer work on current servers, R-2).

**Q4. Servers on the home network.**

- **Recommended:** the connection's address goes through the same outbound rules as every
  other request: a public address works; a private one (for example `192.168.1.20` or
  `abs.lan`) only when the **operator** lists it in `outbound.allow_private_hosts`. The form
  says this in plain words when it refuses: "This server is on a private network. The person
  who runs Hordwyn must allow `abs.lan:13378` first." No new setting, no admin UI switch
  (DEC-766: an admin of a hosted instance must not open the operator's network).
- Alternative: a separate list `integrations.allow_private_hosts`. More precise, but a second
  list to explain, and DEC-776 chose one list for every outgoing request.

## 4. Matching to the catalogue

**Q5. How a remote item finds its Hordwyn item.**

- **Recommended:**
  - **Audiobookshelf audiobook** -> kind `audiobook`. Look up an existing item by ISBN, then
    ASIN (external ids `isbn` and `asin`). None: create the audiobook item from what the
    server sends (title, authors, narrators, duration, year, ISBN, ASIN). Audiobooks have no
    data source (section 0), so this is the same as adding one by hand, just filled in.
  - **Audiobookshelf ebook** -> kind `book`. ISBN -> Open Library, which also sets the
    edition (DEC-871). No ISBN, or Open Library does not know it: the row goes to the
    connection's **waiting list** (Q6).
  - **Audiobookshelf podcast** and **gPodder feed** -> kind `podcast`, by feed URL: an item
    whose `feed_url` matches, else Podcast Index `/podcasts/byfeedurl` (R-7, [34]). A feed URL
    that moved (`update_urls`) updates the link, not the item. Not found: waiting list.
  - A link, once made (automatic or by hand), is remembered per connection, so the same
    remote item never asks again.
- Alternatives: title and author search for everything (more automatic, more wrong
  matches); never create audiobooks, always ask (more work for every new book).

**Q6. What happens without a match.**

- **Recommended:** a **waiting list** on the connection's card, like the unmatched list of
  imports (DEC-357): each row shows what the server said ("Project Hail Mary, Andy Weir,
  ebook") with three choices: **Find it** (the search palette, prefilled), **Add by hand**
  (opens the add-item form prefilled with title, author and year, then links it), **Ignore**
  (never ask again for this one). Progress that arrives while a row waits is kept and applied
  when it is matched, so nothing is lost.
- Alternative: create a title-only item at once (no waiting, but duplicates when the real
  item is added later).

## 5. What counts

**Q7. Progress and finish, per kind.**

- **Recommended:**
  - **Audiobook (Audiobookshelf):** `currentTime` becomes the position (`Position {seconds}`),
    dated by `lastUpdate`, at most one event per sync and only when the position moved by a
    minute or more. `isFinished` sets Completed, dated by `finishedAt`. Progress that starts
    again after a finish (not finished, position near the start, `lastUpdate` after
    `finishedAt`) starts a **Listen again** run (issue #11, `Rewatch` marker) instead of
    rewinding the first listen.
  - **Ebook (Audiobookshelf):** Audiobookshelf's docs do not say how ebook progress is kept
    (R-3). If the server gives a percent, it becomes a page of the entry's edition (percent
    times the edition's pages); without a page total, only "started" (In progress) and
    finished are recorded. To be confirmed on the friend's server before building.
  - **Podcast episode (gPodder or Audiobookshelf):** an episode counts as listened when the
    latest play position reaches 90 % of its length, or is within 2 minutes of the end
    (whichever comes first; Plex uses 90 % for its "viewed" event [30]). Partial positions are
    not stored: Hordwyn logs whole podcast episodes. The episode is dated by the action's
    `timestamp`.
- Alternatives: record every position change (more history rows, noisy stats); a finish only
  (no "in progress" for long audiobooks); a different threshold for podcasts (95 %, or the
  very end, which misses people who skip the outro).

**Q8. Podcast episodes have no numbers in gPodder.**

gPodder names an episode by its media URL (and a `guid` in the Nextcloud flavour, R-7);
Hordwyn logs podcasts by season and episode number.

- **Recommended:** fetch the podcast's episode list from Podcast Index (`/episodes/byfeedid`,
  up to 1000) when a feed is linked and when an unknown episode arrives. Use the feed's own
  season and episode numbers when it gives them; otherwise season 1, numbered by publication
  date (oldest = 1). Keep a small key table (guid, media URL -> season, number) so later
  actions find their episode directly. An episode Podcast Index does not know waits for the
  next refresh, then goes to the waiting list. Whether Podcast Index episode records carry
  `guid`, `enclosureUrl`, `season` and `episode` must be confirmed first (R-7: the spec
  answer was cut).
- Alternatives: read the RSS feed ourselves (no API key needed, but a feed parser to keep and
  one more outgoing request per feed); log podcast listens without episode numbers (needs a
  new progress shape; changes counts and stats).

**Q9. Audiobooks that come as feeds (gPodder).**

An audiobook in a podcast app is an ordinary feed: one episode per file or chapter, no ISBN
(R-8).

- **Recommended:** each linked feed has a switch **"This is an audiobook"**. Off (default): a
  podcast. On: the feed links to an audiobook item (Find it or Add by hand, as in Q6); its
  position is the sum, over the files, of the latest position heard in each file; it is
  Completed when every file reaches 90 %, or when the person marks it finished. No episodes
  are logged for it.
- Alternatives: guess from the feed (genre "Audiobooks", one season, no dates): automatic but
  unreliable; leave gPodder audiobooks out of 1.2.0 until the friend says they use it.

## 6. First-time import

**Q10. Bringing in what is already there.**

- **Recommended:** right after a connection is saved, the card offers **"Bring in your
  history"** with a dry run first, through the existing import runner (an import record with
  counts, the unmatched rows on the waiting list, and the same undo of an import):
  - Audiobookshelf: every item with progress (finished and in progress) from the person's
    progress list, and on request the listening sessions as dated history (paged, 10 per
    page by default [3]; Hordwyn asks for larger pages and paces itself).
  - gPodder: subscriptions with `since=0`, and episode actions with `aggregated=true` (latest
    action per episode).
  - Afterwards the connection only reads what is new.
- **Subscriptions -> library (gPodder):** a subscribed podcast with at least one listened
  episode becomes **In progress**; a subscribed podcast with none becomes **Planned**. An
  unsubscribe changes nothing in Hordwyn (the person may have finished it, or just tidied up;
  they can set Paused or Dropped themselves).
- Alternatives: no history import, only from now on (simplest, but the friend starts from an
  empty library); every subscription as In progress.

## 7. Jellyfin and other media servers (#25)

**Q11. The ready-made Jellyfin template.**

- **Recommended:** the Connect panel gets a **Jellyfin** tab that shows a finished template
  to copy (Handlebars, R-9), sent on `PlaybackStop` only when `PlayedToCompletion` is true,
  filtered to one Jellyfin user (`if_equals NotificationUsername`), using `json_encode` for
  names, `Provider_tmdb` / `Provider_imdb` / `Provider_tvdb` for ids, `SeasonNumber`,
  `EpisodeNumber`, `UtcTimestamp` as `watched_at`, and `"source": "Jellyfin"`. The docs page
  is rewritten to match (and the DEC-149 sentence replaced by DEC-169).
  - **Series ids gap:** for an episode, the plugin documents only the episode's own provider
    ids, not the series' (R-9). So the webhook gains an optional `episode_ids` field: when
    `series.ids` is missing, Hordwyn finds the show from the episode's TheTVDB or IMDb id
    (TheTVDB episode lookup through the existing connector, or TMDB "find" [33]), and falls
    back to the series title plus year. Confirm with one real Jellyfin call before building.
  - `EpisodeNumberEnd` (double episodes) logs each episode in the range.
- Alternatives: our own Jellyfin plugin (a .NET plugin linking Jellyfin's GPL libraries would
  be GPL itself; not for this project); polling Jellyfin's API (allowed since DEC-169, but a
  second path for the same data); keep "write your own template" (today's state).

**Q12. More media servers.**

- **Recommended:** not in 1.2.0. Plex and Emby send fixed formats (R-10), so each needs its
  own small endpoint (`/hooks/plex` reading the multipart `payload`, `/hooks/emby`), mapped
  into the same recording path. One issue each in Later 1.x, built when a member asks.
  Kodi: not researched.
- Alternative: build Plex now (Plex Pass only, and nobody on the instance has asked).

**Q13. Which streaming-history export first.**

- **Recommended: Netflix**, the quick **"Download All"** file from a profile's watch history
  (minutes, in a browser, R-11). It has titles and dates only, so each row is matched by
  title search (show name, season and episode parsed from the title); rows that do not match
  go to the unmatched list (DEC-357). The exact columns must come from a real file: the
  owner (or the friend) drops one sample into the owner inbox, as for Trakt (DEC-297). The
  full Netflix export (`ViewingActivity.csv`, with start time and duration, up to 30 days to
  arrive) is the second step: it allows skipping short views (for example under 5 minutes).
  Amazon, Disney+: "Waiting for a sample" cards (as in DEC-362) until someone has a file.
- Alternatives: the full Netflix export first (better data, but a 30-day wait); point people
  to Trakt (needs a Trakt account and its own Netflix route).

## 8. Migration (draft only; next free number, additive)

```sql
-- 00NN_integration_connections.sql (DRAFT, not in migrations/ until the owner agreed)
CREATE TABLE integration_connections (
  id uuid PRIMARY KEY,
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  kind text NOT NULL CHECK (kind IN ('audiobookshelf','gpodder','gpodder_nextcloud')),
  name text NOT NULL,
  base_url text NOT NULL,
  username text,
  secret bytea NOT NULL,            -- encrypted with the server cipher (secrets registry)
  secret_key_version int NOT NULL,
  device_id text,                   -- gPodder device Hordwyn registered
  cursor jsonb NOT NULL DEFAULT '{}', -- since timestamps, last lastUpdate seen
  state text NOT NULL DEFAULT 'active' CHECK (state IN ('active','paused','refused')),
  last_sync_at timestamptz, last_error text, last_item_id uuid
    REFERENCES catalog_items(id) ON DELETE SET NULL,
  created_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE integration_links (
  connection_id uuid NOT NULL REFERENCES integration_connections(id) ON DELETE CASCADE,
  remote_id text NOT NULL,          -- Audiobookshelf item id, or the feed URL
  item_id uuid REFERENCES catalog_items(id) ON DELETE SET NULL,
  state text NOT NULL CHECK (state IN ('linked','waiting','ignored')),
  as_audiobook boolean NOT NULL DEFAULT false,  -- Q9
  remote_title text, remote jsonb,  -- what the server said, redacted, for the waiting list
  pending jsonb NOT NULL DEFAULT '[]', -- progress kept until matched (Q6)
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (connection_id, remote_id)
);
CREATE TABLE podcast_episode_keys (
  item_id uuid NOT NULL REFERENCES catalog_items(id) ON DELETE CASCADE,
  media_url text NOT NULL,
  guid text,
  season int NOT NULL, number int NOT NULL,
  published_at timestamptz,
  PRIMARY KEY (item_id, media_url)
);
CREATE INDEX podcast_episode_keys_guid ON podcast_episode_keys(item_id, guid);
```

Column names of existing tables (`users`, `catalog_items`) and the secret columns follow
whatever the secrets registry uses today; to be aligned in step 1. Upgrade test: the seed
needs no new data (new tables only); `upgrade-test` from 1.1.0 must pass unchanged.

## 9. Owner questions (plain words)

1. **Audiobookshelf key.** Only an Audiobookshelf admin can make the key Hordwyn needs. Is it
   fine that the page says "ask your Audiobookshelf admin"? (Example: your friend runs the
   server, so they make the key for themselves.)
2. **Home network.** If an Audiobookshelf server sits at home (for example `abs.lan`),
   you as the person running Hordwyn add it once to the allowed list in the configuration
   file. Fine, or should members be able to do that themselves?
3. **Podcast apps.** Hordwyn would read from the sync service the phone already uses
   (gpodder.net or Nextcloud), not replace it. Fine? Or should Hordwyn itself be the sync
   service the phone talks to?
4. **When is a podcast episode "listened"?** Proposed: at 90 % or 2 minutes before the end.
   (Example: a 60-minute episode counts after 54 minutes.)
5. **Subscriptions.** A podcast someone subscribed to but never played: show it as
   "Planned" in the library, or leave it out?
6. **Unsubscribing.** If someone unsubscribes on the phone, Hordwyn changes nothing. Fine?
7. **Audiobooks in a podcast app.** A switch "This is an audiobook" per feed, off by default.
   Fine, or leave this out until the friend says they need it?
8. **Old history.** When someone connects, offer to bring in everything they already
   listened to (with a preview first)? (Example: 40 finished audiobooks appear in the
   library with their finish dates.)
9. **Books without a match.** They wait on a list with "Find it", "Add by hand", "Ignore".
   Fine?
10. **Jellyfin.** Ship a ready template people copy, rather than writing our own Jellyfin
    plugin. Fine?
11. **Netflix first.** Start with the quick Netflix download (titles and dates only). Can you
    or the friend send one real file (a few rows are enough) so we see its exact shape?
12. **Plex and Emby later.** Only when someone asks. Fine?

**Question for the friend who asked for #36 and #37:**
"What do you use for audiobooks and podcasts today: which app on your phone (for example
AntennaPod), does it sync to something (gpodder.net, your Nextcloud, another server, or
nothing), and do you run Audiobookshelf yourself (are you its admin, and do you read ebooks
in it too)?"

## 10. Steps once agreed (test-first, one commit each)

1. Domain and migration (`UPDATE_SCHEMA=1`), store, secrets registry entry; outbound wiring
   `Outbound::integrations` honouring `outbound.allow_private_hosts`.
2. Connections: create, test, pause, disconnect; Settings > Integrations "Connected servers"
   block; the waiting list with Find it, Add by hand, Ignore.
3. Audiobookshelf client (from the docs only) and the sync job: audiobooks, then podcasts,
   then ebooks once their progress is confirmed; first-time import through the runner.
4. gPodder client (API 2 and the Nextcloud flavour) and the sync job; Podcast Index episode
   lists and `podcast_episode_keys`; the audiobook switch.
5. Watched webhook: `episode_ids` and the show lookup; the Jellyfin template tab; docs page
   rewritten (DEC-169).
6. Netflix quick-file importer once a sample exists (fixtures synthetic, from the sample's
   shape).
7. REST and docs (user guide, integrations page, release notes), CHANGELOG, e2e with stub
   servers on 127.0.0.1 (listed in the test configuration's allowed hosts).

## 11. Owner rulings (2026-12-27, DEC-937)

The owner approved the twelve points of the review round as recommended:

1. Audiobookshelf: each person connects their own server (Settings > Integrations) with a key
   only the Audiobookshelf admin can make; polled every 15 minutes (no push).
2. A server on the home network is allowed once by the operator in the configuration
   (`outbound.allow_private_hosts`); members cannot.
3. First connection offers the earlier history with a preview.
4. Unmatched books wait on a list with "Find it", "Add by hand", "Ignore".
5. Changed (review F-3): a play after a finish starts "Listen again" only after about 10
   minutes of real listening, not on any play.
6. Changed on 2026-12-27 (DEC-939): the member uses AntennaPod with no sync service yet, so
   Hordwyn becomes the sync server AntennaPod talks to (the subset of the gpodder.net API
   that AntennaPod uses), per person, with a token per device. Built as package F part 2 on
   its own branch, see section 12. (Before: Hordwyn reads from the phone's sync service.)
7. An episode counts as listened at 90 % or 2 minutes before its end.
8. A subscription never played shows as Planned; unsubscribing changes nothing.
9. Changed: the "this is an audiobook" switch for feeds is left out until the member asks.
10. Jellyfin: a ready-made template (no plugin) and the import of its watched history (#42).
11. Changed (review F-1): the Netflix import comes after package G; it matches a row by the
    episode name inside the show first, by number only as a fallback, and shows the matches
    before anything is logged. A real export file is needed first.
12. TV Time import (#41) through the import runner with a preview; Plex and Emby only on
    request.

Also from the review, without a question: podcast episode numbers are given once and never
change, and podcast episodes live in the existing episode tables with their names (F-2);
audiobook items made from a member's server are treated like items entered by hand (F-4);
ebook pages from a sync are stamped with the entry's edition and never change a set edition
(F-5).

Later ruling of 2026-12-27 (DEC-938): the member runs Audiobookshelf himself as its admin and
uses it for audiobooks only. Ebook progress is left out of this package (a later item if
someone asks); the F-5 rule stays for when it is built.

## 12. F part 2: gPodder sync server (DEC-939, not built in part 1)

Hordwyn answers the gpodder.net API (version 2) for AntennaPod's "gpodder.net" provider with
a custom server address. Sources: the gpodder.net API documentation [11]-[14] of the research
(read as documentation; the mygpo server is AGPL-3.0 and AntennaPod is GPL-3.0: no code of
either is read or copied, DEC-169) and AntennaPod's synchronisation help [19], which says
AntennaPod syncs subscriptions, listening progress and played state. Which calls AntennaPod
makes in which order is not in its help page: the first build step confirms the list below
with a real AntennaPod against a test instance (request log) and changes it where it differs.

Endpoints (paths of the gpodder.net docs; `<user>` is the Hordwyn user name):

| Call | Docs | What Hordwyn does |
|---|---|---|
| `POST /api/2/auth/<user>/login.json`, `.../logout.json` | Authentication API [12] | HTTP Basic with the user name and a **device token** (made in Settings > Integrations, shown once, stored hashed like `itk_` tokens), never the account password; sets a `sessionid` cookie |
| `GET /api/2/devices/<user>.json`, `POST /api/2/devices/<user>/<device>.json` | Devices [13] | list, create or rename the person's devices (an unknown device is created) |
| `GET /api/2/subscriptions/<user>/<device>.json?since=<t>` | Subscriptions API [13] | `{"add": [...], "remove": [...], "timestamp": n}` since `t` |
| `POST /api/2/subscriptions/<user>/<device>.json` | Subscriptions API [13] | apply `add`/`remove`, answer `timestamp` and `update_urls` |
| `GET /api/2/episodes/<user>.json?since=<t>&aggregated=true` | Episode Actions API [14] | actions uploaded after `t` (`podcast`, `episode`, `action`, `timestamp`, `started`, `position`, `total`) |
| `POST /api/2/episodes/<user>.json` | Episode Actions API [14] | store the actions; a `play` whose `position` reaches 90 % or 2 minutes before `total` logs the episode (ruling 7) |

Rules carried over: subscriptions never played show as Planned, unsubscribing changes nothing
(ruling 8); episodes are matched by media URL (and `guid` when sent) into the existing episode
tables with stable numbers (F-2); a device token reaches only these endpoints; the endpoints
follow maintenance mode like every write. Migration (additive, next free number at build
time): device tokens, subscriptions per person, stored actions.

Built on 2026-12-28 (branch release/1.2.0-gpodder, DEC-965..968): the endpoints above at
`/api/2`, written from the gpodder.net docs. Still open: the request log of a real AntennaPod
against a test instance (the order of calls, whether it sends `guid`, the `timestamp` format,
whether it keeps Basic on every call or uses the cookie) to confirm the list.
