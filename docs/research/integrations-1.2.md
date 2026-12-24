# Research: integrations for 1.2.0 (package F: issues #36, #37, #25)

Date read for every web source: 2026-12-24. Research only: the design is in
`docs/design/integrations-1.2.md`. Inline references are [n]; the list is at the end.

Method. Public documentation, help pages and licence files were read with a generic client.
No account was created anywhere and no live API of a server was called. Where a page could not
be read, this is said, and what was used instead is named. Search-result snippets are marked
as such: they are leads, not facts, and need a sample or a second source before we rely on
them.

The request (docs/handoff/v2-notes.md, addition 2026-12-24): a member of the owner's instance
asked for "audiobooks via gPodder" and "Audiobookshelf (audiobooks, ebooks)". What that member
runs exactly is not known yet (see the design, owner questions).

## 1. Licence and terms check

Project rules: no GPL code, ever; reading the public API documentation and terms of a
GPL/AGPL service to write our own HTTP client is allowed (DEC-169, which supersedes the strict
reading in DEC-149). Nothing below is copied; field names and paths are protocol facts we
must speak.

| Source | Licence / terms as read | Read docs | Use | Copy code |
|---|---|---|---|---|
| Audiobookshelf server [7] | GPL-3.0 | n/a | talk to a person's own server | never |
| Audiobookshelf API docs, api.audiobookshelf.org [1] | Page shows no licence; its source repository (audiobookshelf-slate) is Apache-2.0 [2]. The page itself says the docs are "out-of-date and are no longer maintained" | yes | yes | Apache-2.0 docs, but nothing to copy |
| Audiobookshelf openapi.json in the server repository [10] | No `info.license`; lives in the GPL-3.0 repository. Read as API documentation (DEC-169) | yes | facts only | never |
| Audiobookshelf guides (API keys) [8], release notes [9] | No licence or terms on the page | yes | facts only | n/a |
| gpodder.net API docs (readthedocs) [11] | "(c) 2013, gpodder.net Team", no licence, no terms, no rate limit stated | yes | facts only | n/a |
| gpodder.net service [15] | Free service. Notices of 2026-09-06 ("We can't keep operating gpodder.net as a free global service with the functionalities it has had in the past"; now mainly a sync mechanism; inactive accounts may be archived, history may be trimmed) and 2025-06-23 (inactive accounts archived, "no way to re-activate") | yes | a person's own account only | n/a |
| mygpo (the gpodder.net server software) [16] | AGPL-3.0 | no code read | n/a | never |
| Nextcloud gPodder Sync app [17] | AGPL-3.0; its README documents its endpoints | README only | facts only | never |
| oPodSync [18] | AGPL-3.0; README lists the APIs it implements and tested clients | README only | facts only | never |
| AntennaPod sync help [19] | No licence on the page | yes | facts only | n/a |
| Jellyfin webhook plugin [20] | GPL-3.0; README lists template variables and helpers | README only (DEC-169) | facts only | never |
| jellyfin.org docs [21] | CC BY-ND 4.0 (footer) | yes | facts only, no adapted text | n/a |
| Jellyfin REST API reference | Not read for this package (no licence, DEC-149; readable since DEC-169). Polling is not recommended, see design Q11 | no | - | never |
| Netflix help pages [23][24] | Netflix help centre; no reuse licence; we read, we do not copy text | yes | file format facts | n/a |
| Netflix full export column names | From a tutorial [25]; the official data dictionary PDF copy [26] answered 403 | secondary | needs a sample | n/a |
| Amazon Prime Video, Disney+ exports [28][29] | Search snippets only; no official format page found | no | needs a sample | n/a |
| Plex webhooks [30] | Support page answered 403; facts from search snippets and a forum post only | no | later | n/a |
| Tautulli [31] | Server GPL-3.0; API reference at docs.tautulli.com, licence not stated in the part read | yes (API reference) | facts only | never |
| Emby webhooks [32] | Forum posts only (search snippets); no official payload schema found | no | later | n/a |
| TMDB find by external id [33] | TMDB API terms already apply (docs/connectors/tmdb.md) | yes | yes | n/a |
| Podcast Index API docs [34] | Docs repository MIT; data "free for any use" (docs/connectors/podcastindex.md) | yes | yes | n/a |

Result: every source can be used as planned. GPL/AGPL projects (Audiobookshelf, mygpo,
Nextcloud gPodder Sync, oPodSync, Jellyfin plugin, Tautulli) are read as documentation only;
no code is read or copied. The streaming-history files are a person's own data, exported by
them and uploaded by them, like the Trakt file (DEC-297).

## 2. Audiobookshelf (#36)

### 2.1 What the API offers

- **Auth.** Bearer token in `Authorization: Bearer <token>` (for GET also `?token=`) [1].
  Three ways to get one:
  - The old per-user token, from the web app or from `POST /login` at `response.user.token`
    [1]. Release 2.26.0 replaced it with "JWT authentication with refresh tokens"; the old
    system works until "no earlier than September 30, 2025" [9]. Whether servers of today still
    accept old tokens could not be checked (no live server called). Token and refresh lifetimes
    are not stated in the release notes [9].
  - **API keys** (since 2.26.0): "Act on behalf of a specific user", inherit that user's
    permissions, optional expiry, shown once, sent as a bearer token. But: you "must be an
    **admin user** to create API keys", and they are "designed for server-to-server
    communication and automation scripts"; third-party apps should "use the standard JWT
    authentication flow instead" [8].
  - The JWT login flow with refresh tokens: named in the release notes [9]; its endpoints and
    fields are not in the (out-of-date) API docs [1]. Not verified.
- **Items.** `GET /api/libraries`, `GET /api/libraries/<ID>/items`, `GET /api/items/<ID>` [1].
  Book metadata has `isbn`, `asin`, `title`, `authors`, `narrators`, `publishedYear` (a
  string); a book has `media.duration` and `media.ebookFileFormat` [1][4]. Podcast metadata
  has `feedUrl` and `itunesId`; a podcast episode has `season`, `episode`, `publishedAt` and an
  `enclosure.url`; `guid` is not documented in the schema [4].
- **Progress.** `GET /api/me/progress/<LibraryItemID>` (and `/<EpisodeID>` for podcast
  episodes), `GET /api/me/items-in-progress` [3]. Media Progress fields: `id`,
  `libraryItemId`, `episodeId`, `duration`, `progress` (0..1), `currentTime` (seconds),
  `isFinished`, `hideFromContinueListening`, `lastUpdate`, `startedAt`, `finishedAt` (ms since
  epoch) [3][4]. `GET /api/me` returns the user, whose login answer carries the progress list
  [1][3].
- **Ebook progress.** Not documented: no `ebookLocation` or `ebookProgress` in the docs [3][4]
  or in the server's openapi.json [10]. Whether the server keeps ebook progress, and in which
  unit, is open. To be checked against the friend's server (a real answer of
  `GET /api/me/progress/<id>` for an ebook).
- **History.** `GET /api/me/listening-sessions` (paged: `itemsPerPage`, default 10, `page`
  from 0) and `GET /api/me/listening-stats` [3][1]. A session ("Playback Session") has
  `libraryItemId`, `episodeId`, `mediaType`, `mediaMetadata`, `displayTitle`,
  `displayAuthor`, `duration`, `date`, `timeListening`, `startTime`, `currentTime`,
  `startedAt`, `updatedAt` [4]. The example metadata of a session has no `isbn` or `asin` [1];
  the item can be fetched by `libraryItemId`.
- **Push.** No webhook for progress. Notifications go out through Apprise for two events
  only: `onPodcastEpisodeDownloaded` and `onTest` [6]. A socket.io connection gets
  `user_item_progress_updated` after an `auth` event with the token [5]; that is a long-lived
  connection per person, not a webhook.
- **Rate limits.** None documented for the API. The login example shows server settings
  `rateLimitLoginRequests: 10` per `rateLimitLoginWindow: 600000` (ms) [1].

### 2.2 Identifiers for matching

ISBN and ASIN on books (both may be null) [4]; title, authors, narrators, published year;
`feedUrl` and `itunesId` on podcasts [4]. In Hordwyn the audiobook kind keeps `isbn13` and
`asin` as attributes and has no data source today (`kinds/src/builtin/listen.rs`, design
book-editions 0); books (ebooks) match Open Library by ISBN, which also sets the edition
(DEC-871). Podcasts match Podcast Index, which already stores `podcast_guid` and `itunes` ids
and has `/podcasts/byfeedurl` [34].

## 3. gPodder sync (#37)

### 3.1 The protocol (gpodder.net API 2) [11]-[14]

- **Auth.** HTTP Basic. `POST /api/2/auth/(username)/login.json` sets a `sessionid` cookie;
  `.../logout.json` ends it [12]. The docs do not say how the cookie is sent to other calls
  [12]; the other endpoints are marked "requires HTTP authentication" [14].
- **Devices.** Subscriptions are per user and device; a `PUT` to an unknown device creates it
  [13].
- **Subscriptions.** Full lists: `GET /subscriptions/(username).(format)` and per device;
  deltas: `GET /api/2/subscriptions/(username)/(deviceid).json?since=<timestamp>` answers
  `{"add": [feed URLs], "remove": [feed URLs], "timestamp": n}`; `POST` uploads changes and
  answers `update_urls` (old, new) for rewritten feed URLs [13].
- **Episode actions.** `GET /api/2/episodes/(username).json` with `podcast`, `device`,
  `since` (actions uploaded after that timestamp, whatever their own time) and `aggregated`
  (latest action per episode, since 2.1); answer `{"actions": [...], "timestamp": n}`;
  `POST` uploads [14]. An action has `podcast` (feed URL), `episode` (media URL), `device`,
  `action` (`download`, `play`, `delete`, `new`; a second list also names `flattr`),
  `timestamp` (ISO 8601, UTC), and for `play`: `started`, `position`, `total` (seconds)
  [14]. The gpodder.net docs do not mention `guid` [14].
- **Rate limits and terms.** None stated [11]. AntennaPod's help says the free gpodder.net
  server "is often overloaded" and recommends self-hosting [19].

### 3.2 The Nextcloud flavour [17]

Its own paths under `/index.php/apps/gpoddersync/`: `subscriptions` (`since`, UNIX time),
`subscription_change/create`, `episode_action` (`since`, `allActions`, default only play
actions), `episode_action/create`. Episode actions carry an optional `guid` that "should be
sent if available"; episodes are identified by `guid`, else by `episode` (media URL) [17]. The
README documents no login endpoint. AntennaPod connects to it through the Nextcloud provider
and a browser approval step [19] (the Nextcloud login flow; not documented in [17]).

### 3.3 Who speaks it

- Clients: AntennaPod (sync since 2.5.1), KDE Kasts, Podcast Merlin, RePod, Cardo,
  FocusPodcast and others list the Nextcloud app [17]; oPodSync was tested with AntennaPod
  2.6.1 (both APIs), gPodder 3.10.17, Kasts, PinePods, Rhythmbox [18].
- Servers a person may already use: gpodder.net, Nextcloud with gPodder Sync, oPodSync,
  goPodder, podsync, malipod [19].
- What AntennaPod syncs: subscriptions, listening progress and played state [19].

### 3.4 Audiobooks over gPodder

The protocol only knows feeds and episodes. An audiobook reaches a gPodder client as a podcast
feed (one episode per file or chapter); nothing in the protocol marks it as a book [13][14].
No ISBN or ASIN travels. Telling an audiobook feed from a podcast needs the person's help (or
the feed's own metadata, which we would have to fetch).

### 3.5 Identifiers

Feed URL (and `update_urls` when it moves) [13]; episode media URL; `guid` only in the
Nextcloud flavour [17]. Podcast Index can look a feed up by URL or GUID
(`/podcasts/byfeedurl`, `/podcasts/byguid`) and list its episodes (`/episodes/byfeedurl`,
`/episodes/byfeedid`, `max` 1..1000) [34]; whether its episode objects carry `guid`,
`enclosureUrl`, `season` and `episode` could not be confirmed (the spec answer was cut).

## 4. Jellyfin and other media servers (#25)

### 4.1 Jellyfin webhook plugin [20]

- Not listed among Jellyfin's official plugins on jellyfin.org; the docs have a separate page
  "Webhook Plugin for Notifications" [21].
- Notification types named in the README: `PlaybackStop`, `UserDataSaved`, `ItemAdded`
  (no full list) [20].
- Template engine: Handlebars, with helpers `if_equals` (case-insensitive), `if_exist`,
  `link_to`, `url_encode`, `json_encode` [20].
- Variables used by a Hordwyn template: `NotificationType`, `ItemType` (Movie, Episode,
  Season, Series, Album, Song...), `Name`, `Year`, `SeriesName`, `SeriesId`,
  `SeriesPremiereDate`, `SeasonNumber`, `EpisodeNumber`, `EpisodeNumberEnd`,
  `Provider_{id lower case}` (`Provider_tmdb`, `Provider_imdb`, `Provider_tvdb`),
  `PlayedToCompletion` ("only when NotificationType == PlaybackStop"), `UserId`,
  `NotificationUsername`, `UtcTimestamp`, `PlaybackPositionTicks`, `RunTimeTicks`, `ItemId`,
  `ServerName` [20].
- **Gap: series ids.** The README lists no provider ids of the series, only the item's own
  `Provider_*` and the internal `SeriesId` [20]. On an episode, the item is the episode. Our
  webhook needs the series' ids (`series.ids`). Plex shows the same pattern: a forum post says
  the `tmdb://` and `tvdb://` values in an episode's `Guid` list are episode ids, not series
  ids [30]. To be confirmed with one real Jellyfin call.
- Destinations named in the README: Discord, Gotify, Pushbullet, Pushover, SMTP, Slack [20].
  A generic destination with custom headers (which our docs page already tells people to use)
  is not described in the README as read. To be confirmed in the plugin's settings.
- No user or item-type filter is documented; templates can branch on `UserId` and `ItemType`
  [20].

### 4.2 Others

- **Plex.** Webhooks are a Plex Pass feature, posted as multipart with a JSON `payload` part;
  `media.scrobble` fires past 90 % [30] (snippets of the support page, which answered 403).
  The format is fixed, not templated: our generic webhook cannot read it without a
  Plex-specific endpoint.
- **Tautulli** (Plex history). `GET /api/v2?cmd=get_history` with an `X-Api-Key` header,
  fields `date`, `started`, `stopped`, `title`, `full_title`, `grandparent_title`,
  `parent_title`, `media_type`, `rating_key`, `percent_complete`, `watched_status`, `user`...;
  `export_metadata` writes CSV, JSON, XML or M3U per section, user or item [31].
- **Emby.** Fixed JSON payloads with `Event` (`playback.stop`, `library.new`), `User`,
  `Item`, later a `PlaybackInfo` with `PlayedToCompletion` and `PositionTicks` (forum posts
  only) [32]. Also not templated.
- **Kodi.** Not researched in this pass.
- **TMDB** can find by `tvdb_id` or `imdb_id` and answers in `tv_episode_results` among
  others; the episode result fields (for example the show id) are not documented on the
  reference page [33].

## 5. Streaming-history exports (#25)

| Service | How the person gets it | Format as known | Ids | Confidence |
|---|---|---|---|---|
| Netflix, quick | Account > Profiles > the profile > Watch history > "Download All" in a browser; per profile [23] | CSV; the help page names no columns [23]. Search snippets: two columns `Title` and `Date`, one row per title, the most recent date only, no time [27] | none, title text only | needs a sample |
| Netflix, full | Netflix getmyinfo page; up to 30 days; "Content Interaction History" includes viewing activity and ratings [24] | `ViewingActivity.csv` with `Profile Name`, `Start Time` (UTC), `Duration`, `Attributes`, `Title`, `Supplemental Video Type`, `Device Type`, `Bookmark`, `Latest Bookmark`, `Country` [25] | none | secondary source; needs a sample |
| Amazon Prime Video | Amazon "Request your data"; a zip of CSV folders by e-mail [28] | a file reported as `Digital.PrimeVideo.ViewingHistory` with title, time and device; no column list found [28] | unknown | snippets only |
| Disney+ | Formal privacy request (data subject rights portal), by jurisdiction [29] | no format found | unknown | snippets only |
| Plex via Tautulli | `export_metadata` or `get_history` [31] | CSV/JSON, documented fields | Plex rating keys, guids | documented, but a separate tool |
| Trakt | importer exists (`importers/trakt.rs`, DEC-297) | JSON | tmdb, imdb, tvdb | built |

Netflix is the only service with a self-serve download in a few clicks. Its titles have no
ids, so every row needs a title match (and the manual match list of DEC-357 for the rest).

## 6. Findings for the design

- R-1. Audiobookshelf has no progress webhook; Hordwyn must poll with a per-user token [3][6].
- R-2. Audiobookshelf API keys can only be made by an admin of that server [8]; the JWT
  login flow is the path for apps, and it is not documented in the readable docs [1][9].
- R-3. Audiobookshelf gives ISBN, ASIN, duration, position, percent, finished and finish
  time for audiobooks [3][4]; ebook progress is undocumented.
- R-4. Listening sessions give a dated history, paged [3][4].
- R-5. gPodder sync is poll-only by design (`since` timestamps) [13][14]. Hordwyn can either
  be one more client of the person's existing sync server, or be the sync server.
- R-6. gpodder.net is shrinking and overloaded [15][19]; most people who care self-host
  (Nextcloud app, oPodSync) [19].
- R-7. Episode actions name a feed URL and a media URL, plus `guid` only in the Nextcloud
  flavour [14][17]. Hordwyn podcasts log episodes by season and number; there is no podcast
  episode source today (design episodes-and-counts, section 0).
- R-8. An audiobook in gPodder is an ordinary feed with no book ids (3.4).
- R-9. The Jellyfin template can fill everything our webhook needs for movies; for episodes
  it has no documented series ids [20].
- R-10. Plex and Emby send fixed formats; each needs its own small endpoint [30][32].
- R-11. Netflix is the only self-serve streaming export; titles only [23][25][27].
- R-12. Our user docs (`docs/modules/ROOT/pages/integrations.adoc`) still say the project
  does not use Jellyfin's documentation (DEC-149); DEC-169 allows reading it.

## References (all read 2026-12-24)

1. Audiobookshelf API docs: https://api.audiobookshelf.org/ (read in parts; the page marks
   itself out of date)
2. Audiobookshelf API docs source: https://github.com/advplyr/audiobookshelf-slate and its
   licence https://raw.githubusercontent.com/advplyr/audiobookshelf-slate/master/LICENSE
3. "Me" section: https://raw.githubusercontent.com/advplyr/audiobookshelf-slate/master/source/includes/_me.md
4. Schemas: https://raw.githubusercontent.com/advplyr/audiobookshelf-slate/master/source/includes/_schemas.md
5. Socket: https://raw.githubusercontent.com/advplyr/audiobookshelf-slate/master/source/includes/_socket.md
6. Notifications: https://raw.githubusercontent.com/advplyr/audiobookshelf-slate/master/source/includes/_notifications.md
7. Audiobookshelf server repository (licence only): https://github.com/advplyr/audiobookshelf
8. Audiobookshelf guide "API keys": https://www.audiobookshelf.org/guides/api-keys/
9. Audiobookshelf release v2.26.0: https://github.com/advplyr/audiobookshelf/releases/tag/v2.26.0
10. Audiobookshelf openapi.json (API documentation in the server repository):
    https://raw.githubusercontent.com/advplyr/audiobookshelf/master/docs/openapi.json
11. gpodder.net API index: https://gpoddernet.readthedocs.io/en/latest/api/index.html
12. gpodder.net Authentication API: https://gpoddernet.readthedocs.io/en/latest/api/reference/auth.html
13. gpodder.net Subscriptions API: https://gpoddernet.readthedocs.io/en/latest/api/reference/subscriptions.html
14. gpodder.net Episode Actions API: https://gpoddernet.readthedocs.io/en/latest/api/reference/events.html
15. gpodder.net home page and notices: https://gpodder.net/
16. mygpo repository (licence only): https://github.com/gpodder/mygpo
17. Nextcloud gPodder Sync README: https://github.com/thrillfall/nextcloud-gpodder
18. oPodSync README: https://github.com/kd2org/opodsync
19. AntennaPod "How to synchronize between devices": https://antennapod.org/documentation/general/synchronization
20. Jellyfin webhook plugin: https://github.com/jellyfin/jellyfin-plugin-webhook and README
    https://raw.githubusercontent.com/jellyfin/jellyfin-plugin-webhook/master/README.md
21. Jellyfin plugins page: https://jellyfin.org/docs/general/server/plugins/
22. (not used: the Jellyfin REST API reference was not read for this package)
23. Netflix "How to see viewing history and device activity": https://help.netflix.com/en/node/101917
24. Netflix "What personal information Netflix holds about you": https://help.netflix.com/node/100624/
25. Dataquest, Netflix data tutorial (updated 2026-02-06): https://www.dataquest.io/blog/python-tutorial-analyze-personal-netflix-data/
26. Netflix data dictionary copy (Consumer Reports): https://innovation.consumerreports.org/wp-content/uploads/2022/03/Netflix-data-dictionary-2021.pdf
    (answered 403, not read)
27. Search snippets on the quick Netflix CSV, among them:
    https://communities.sas.com/t5/SAS-Communities-Library/How-to-download-your-Netflix-history-and-import-to-SAS/ta-p/725291
    (page itself not opened)
28. Search snippets on Amazon data requests, among them: https://takeoutday.org/guides/how-to-download-amazon-data
    (page itself not opened)
29. Disney data subject rights portal (search snippet): https://privacy.thewaltdisneycompany.com/en/current-privacy-policy/data-subject-rights-portal/
30. Plex webhooks support article: https://support.plex.tv/articles/115002267687-webhooks/ (answered 403;
    facts from search snippets) and forum post
    https://forums.plex.tv/t/bug-webhooks-returning-multiple-guid-fields-of-different-datatypes/636921 (snippet)
31. Tautulli repository (licence only): https://github.com/Tautulli/Tautulli; API reference:
    https://docs.tautulli.com/api-reference (first 100 000 characters read)
32. Emby forum, webhook payload (search snippets): https://emby.media/community/topic/114187-webhook-payload/
33. TMDB "Find by ID": https://developer.themoviedb.org/reference/find-by-id
34. Podcast Index API docs repository: https://github.com/Podcastindex-org/docs-api and spec
    https://raw.githubusercontent.com/Podcastindex-org/docs-api/master/docs/pi_api.json (first part read)
