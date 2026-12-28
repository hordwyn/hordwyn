// Serves the TMDB fixtures of the connectors crate over HTTP for the e2e tests: search for any
// query returns the recorded search results; details exist only for recorded ids; images 404.
// Synthetic fixtures from the TMDB API reference, see docs/connectors/tmdb.md.
//
// WP4-7: plus one synthetic show that exists only here (id 990001, "Lantern Coast"), shaped
// like TV Series > Details and TV Seasons > Details, so the release-date tests seed their own
// show (DEC-445): season 1 aired in full, season 2 has one episode still to come.
import { createServer } from "node:http";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const dir = new URL("../../rust/crates/connectors/fixtures/tmdb/", import.meta.url).pathname; // ESM file (.mjs)
const byPath = new Map();
for (const f of readdirSync(dir).filter((f) => f.endsWith(".json"))) {
  const fx = JSON.parse(readFileSync(join(dir, f), "utf8"));
  const asked = new URL(fx.request.url);
  // the season fixtures with names per language (issue #10) are the connector tests' own: the
  // other specs keep the episodes of the recorded show without names
  const language = asked.searchParams.get("language");
  if (language && language !== "en-US") {
    continue;
  }
  byPath.set(asked.pathname, fx);
}

const episode = (season, n, air_date) => ({ air_date, episode_number: n, episode_type: "standard", runtime: 44, season_number: season });
const synthetic = (body) => ({ status: 200, body });
byPath.set(
  "/3/tv/990001",
  synthetic({
    id: 990001,
    name: "Lantern Coast",
    original_name: "Lantern Coast",
    first_air_date: "2024-01-05",
    overview: "Synthetic show of the e2e tests.",
    genres: [{ id: 18, name: "Drama" }],
    networks: [{ id: 1, name: "Test Network" }],
    status: "Returning Series",
    episode_run_time: [44],
    original_language: "en",
    poster_path: null,
    backdrop_path: null,
    seasons: [
      { air_date: "2024-01-05", episode_count: 3, season_number: 1 },
      { air_date: "2025-02-07", episode_count: 2, season_number: 2 },
    ],
  }),
);
byPath.set(
  "/3/tv/990001/season/1",
  synthetic({
    air_date: "2024-01-05",
    season_number: 1,
    episodes: [episode(1, 1, "2024-01-05"), episode(1, 2, "2024-01-12"), episode(1, 3, "2024-01-19")],
  }),
);
byPath.set(
  "/3/tv/990001/season/2",
  synthetic({
    air_date: "2025-02-07",
    season_number: 2,
    episodes: [episode(2, 1, "2025-02-07"), episode(2, 2, "2099-01-01")],
  }),
);

// Issue #10: one more synthetic show (id 990003, "Signal Hill") whose episodes have names in
// English (its original language) and German, the third one in English only; its season
// answers in the asked `language` (TV Seasons > Details), so two members read two languages.
const NAMES = {
  en: ["Lamps Lit", "The Fog Bell", "Keepers of the Light"],
  de: ["Lampen an", "Die Nebelglocke", null],
};
byPath.set(
  "/3/tv/990003",
  synthetic({
    id: 990003,
    name: "Signal Hill",
    original_name: "Signal Hill",
    first_air_date: "2023-03-01",
    overview: "Synthetic show of the e2e tests.",
    genres: [{ id: 18, name: "Drama" }],
    networks: [{ id: 1, name: "Test Network" }],
    status: "Ended",
    episode_run_time: [40],
    original_language: "en",
    poster_path: null,
    backdrop_path: null,
    seasons: [{ air_date: "2023-03-01", episode_count: 3, season_number: 1 }],
  }),
);
const namedSeason = (language) => {
  const names = NAMES[(language ?? "en").slice(0, 2)] ?? [];
  const dates = ["2023-03-01", "2023-03-08", "2023-03-15"];
  return {
    air_date: "2023-03-01",
    season_number: 1,
    // TMDB answers a made-up name when it has none in the language
    episodes: dates.map((d, i) => ({ ...episode(1, i + 1, d), name: names[i] ?? `Episode ${i + 1}` })),
  };
};

// Package G (1.2.0, #12, L5): one more synthetic show (id 990004, "Pocket Tales") with a German
// title and an alternative title appended to its details (`append_to_response`), and a season
// whose own name answers in the asked language: "Indigo Bay" in English, none in German.
byPath.set(
  "/3/tv/990004",
  synthetic({
    id: 990004,
    name: "Pocket Tales",
    original_name: "Pocket Tales",
    first_air_date: "2022-04-01",
    overview: "Synthetic show of the e2e tests.",
    genres: [{ id: 16, name: "Animation" }],
    networks: [{ id: 1, name: "Test Network" }],
    status: "Ended",
    episode_run_time: [22],
    original_language: "en",
    poster_path: null,
    backdrop_path: null,
    seasons: [{ air_date: "2022-04-01", episode_count: 2, season_number: 1 }],
    translations: {
      translations: [
        { iso_3166_1: "DE", iso_639_1: "de", name: "Deutsch", english_name: "German", data: { name: "Taschengeschichten", overview: "" } },
      ],
    },
    alternative_titles: { results: [{ iso_3166_1: "US", title: "Pocket Tales: Harbour League", type: "" }] },
  }),
);
const talesSeason = (language) => ({
  air_date: "2022-04-01",
  season_number: 1,
  name: (language ?? "en").startsWith("de") ? "Staffel 1" : "Indigo Bay",
  episodes: [episode(1, 1, "2022-04-01"), episode(1, 2, "2022-04-08")],
});

const port = Number(process.env.TMDB_MOCK_PORT ?? 3011);

// A show search for "fight club <number>" (the query of the palette test alone, OT1A-7: the
// other specs search "fight club" and get the fixture at once) answers late and with one
// synthetic show that exists only here (id 990002, shaped like Search > TV): the palette
// test (OT-1) needs one batch that arrives after the first results are on screen. The answer
// is held until the test asks for it (`POST /late/release`, after it pressed its keys), so a
// slow host cannot let it arrive too early; a hold nobody releases ends after LATE_MAX_MS
// (well inside the server's 30 s source timeout). It was a fixed 1.5 s delay before, which a
// loaded CI runner outran (DEC-844).
const LATE_MAX_MS = 15_000;
const held = new Set();
const answerLate = (send) => {
  const hold = { send, timer: setTimeout(() => release(hold), LATE_MAX_MS) };
  held.add(hold);
};
const release = (hold) => {
  clearTimeout(hold.timer);
  held.delete(hold);
  hold.send();
};
const lateShow = {
  page: 1,
  results: [
    {
      adult: false,
      backdrop_path: null,
      genre_ids: [18],
      id: 990002,
      origin_country: ["US"],
      original_language: "en",
      original_name: "Fight Club Nights",
      overview: "Synthetic show of the e2e tests.",
      popularity: 1.0,
      poster_path: null,
      first_air_date: "2024-03-01",
      name: "Fight Club Nights",
      vote_average: 0,
      vote_count: 0,
    },
  ],
  total_pages: 1,
  total_results: 1,
};

// Package H (1.2.0, #29, #30): a film series of three (collection 990100, the third not out yet),
// recommendations for its first film, and a show airing in the next days (episode dates are
// computed from today when the mock starts). No other spec reads them.
const movie = (id, title, release_date, extra = {}) => ({
  id,
  title,
  original_title: title,
  release_date,
  overview: "Synthetic film of the e2e tests.",
  runtime: 100,
  genres: [{ id: 18, name: "Drama" }],
  original_language: "en",
  poster_path: null,
  backdrop_path: null,
  vote_count: 10,
  belongs_to_collection: null,
  ...extra,
});
const harbor = { id: 990100, name: "Harbor Trilogy", poster_path: null, backdrop_path: null };
byPath.set("/3/movie/990010", synthetic(movie(990010, "Harbor Lights", "1999-04-02", { belongs_to_collection: harbor })));
byPath.set("/3/movie/990011", synthetic(movie(990011, "Harbor Storms", "2002-05-03", { belongs_to_collection: harbor })));
byPath.set("/3/movie/990012", synthetic(movie(990012, "Harbor Dawn", "", { belongs_to_collection: harbor })));
byPath.set("/3/movie/990013", synthetic(movie(990013, "Lighthouse Keeper", "2005-06-04")));
byPath.set("/3/movie/990014", synthetic(movie(990014, "Salt Road", "2010-07-05")));
const hit = (m) => ({ ...m, media_type: "movie", genre_ids: [18], adult: false, popularity: 1, video: false, vote_average: 7 });
byPath.set(
  "/3/collection/990100",
  synthetic({
    ...harbor,
    overview: "Synthetic series of the e2e tests.",
    parts: [990011, 990010, 990012].map((id) => hit(byPath.get(`/3/movie/${id}`).body)),
  }),
);
byPath.set(
  "/3/movie/990010/recommendations",
  synthetic({ page: 1, total_pages: 1, total_results: 2, results: [990013, 990014].map((id) => hit(byPath.get(`/3/movie/${id}`).body)) }),
);
const inDays = (n) => new Date(Date.now() + n * 86_400_000).toISOString().slice(0, 10);
byPath.set(
  "/3/tv/990020",
  synthetic({
    id: 990020,
    name: "Tidewater",
    original_name: "Tidewater",
    first_air_date: inDays(-30),
    overview: "Synthetic show of the e2e tests.",
    genres: [{ id: 18, name: "Drama" }],
    networks: [{ id: 1, name: "Test Network" }],
    status: "Returning Series",
    episode_run_time: [44],
    original_language: "en",
    poster_path: null,
    backdrop_path: null,
    seasons: [{ air_date: inDays(1), episode_count: 3, season_number: 1 }],
  }),
);
byPath.set(
  "/3/tv/990020/season/1",
  synthetic({ air_date: inDays(1), season_number: 1, episodes: [episode(1, 1, inDays(1)), episode(1, 2, inDays(1)), episode(1, 3, inDays(3))] }),
);

createServer((req, res) => {
  const url = new URL(req.url, "http://localhost");
  const path = url.pathname;
  if (path === "/health") {
    res.writeHead(200).end("ok");
    return;
  }
  if (path === "/late/held") {
    res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ held: held.size }));
    return;
  }
  if (path === "/late/release" && req.method === "POST") {
    const n = held.size;
    for (const hold of [...held]) {
      release(hold);
    }
    res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ released: n }));
    return;
  }
  if (path === "/3/tv/990004/season/1") {
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify(talesSeason(url.searchParams.get("language"))));
    return;
  }
  if (path === "/3/tv/990003/season/1") {
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify(namedSeason(url.searchParams.get("language"))));
    return;
  }
  const fx = byPath.get(path);
  if (!fx) {
    res.writeHead(404, { "content-type": "application/json" });
    res.end(JSON.stringify({ success: false, status_code: 34 }));
    return;
  }
  const late = path === "/3/search/tv" && /^fight club \d+$/.test(url.searchParams.get("query") ?? "");
  if (late) {
    answerLate(() => {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify(lateShow));
    });
    return;
  }
  res.writeHead(fx.status, { "content-type": "application/json" });
  res.end(JSON.stringify(fx.body));
}).listen(port, "127.0.0.1", () => console.log(`tmdb mock on ${port}`));
