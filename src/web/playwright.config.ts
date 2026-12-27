import { defineConfig, devices } from "@playwright/test";

// The site must be built first (`cargo xtask e2e` runs `cargo leptos build`) and Postgres must
// be reachable at E2E_DATABASE_URL (`cargo xtask e2e` creates a fresh database).
const port = Number(process.env.E2E_PORT ?? 3010);
const tmdbPort = Number(process.env.TMDB_MOCK_PORT ?? 3011);
const oidcPort = Number(process.env.OIDC_MOCK_PORT ?? 3012);
// the mail sink (tests/mail-sink.mjs): SMTP for the server, HTTP for the specs
const mailSmtpPort = Number(process.env.MAIL_SINK_SMTP_PORT ?? 3013);
const mailHttpPort = Number(process.env.MAIL_SINK_HTTP_PORT ?? 3014);
// the Open Library mock (tests/openlibrary-mock.mjs): the API and the covers on one host
const openLibraryPort = Number(process.env.OPENLIBRARY_MOCK_PORT ?? 3015);
// the Wikidata mock (tests/wikidata-mock.mjs): the Action API of board games
const wikidataPort = Number(process.env.WIKIDATA_MOCK_PORT ?? 3016);
// the Audiobookshelf and Jellyfin stand-ins (tests/*-mock.mjs): members' own servers, so on the
// operator's list of private hosts (package F)
const absPort = Number(process.env.ABS_MOCK_PORT ?? 3017);
const jellyfinPort = Number(process.env.JELLYFIN_MOCK_PORT ?? 3018);
const repo = `${require("node:path").resolve(__dirname, "../..")}/`;
const serverCmd = process.env.E2E_SERVER_CMD ?? "../rust/target/debug/server";
// UX3-25 panic guard (DEC-384): with E2E_SERVER_LOG set (`cargo xtask e2e` sets it to a file
// outside the repo) the server's stdout and stderr go to that file, and xtask fails the run on
// any `panicked at` line in it
const serverLog = process.env.E2E_SERVER_LOG;

export default defineConfig({
  testDir: "./tests",
  fullyParallel: true,
  // In CI a failed test runs once more for a second trace (does it fail the same way?), but a
  // test that passes only on the retry still fails the run: a retry never hides a race
  // (DEC-844).
  retries: process.env.CI ? 1 : 0,
  failOnFlakyTests: !!process.env.CI,
  // The CI runner shares its host with other jobs (and, on the project runner, a live
  // instance): two workers keep hydration within the waits; E2E_WORKERS overrides (DEC-847).
  workers: process.env.E2E_WORKERS ? Number(process.env.E2E_WORKERS) : process.env.CI ? 2 : undefined,
  reporter: process.env.CI ? [["list"], ["html", { open: "never" }]] : "list",
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    trace: "retain-on-failure",
  },
  projects: [
    // the instance admins exist before any spec runs (tests/global.setup.ts)
    { name: "setup", testMatch: /global\.setup\.ts/ },
    {
      name: "chromium",
      use: { ...devices["Desktop Chrome"] },
      dependencies: ["setup"],
      testIgnore: /(signin|contact|maintenance)\.spec\.ts/,
    },
    // the operator contact is an instance setting the other specs need (Wikidata, board games):
    // the spec that takes it away runs alone, after them, and puts it back
    {
      name: "contact",
      use: { ...devices["Desktop Chrome"] },
      dependencies: ["chromium"],
      testMatch: /contact\.spec\.ts/,
      fullyParallel: false,
    },
    // the sign-in specs add an identity provider and switch the instance to `auto` mode for a
    // while, which changes every signed-out page: they run alone, after the other specs
    {
      name: "sso",
      use: { ...devices["Desktop Chrome"] },
      dependencies: ["contact"],
      testMatch: /signin\.spec\.ts/,
      fullyParallel: false,
    },
    // maintenance mode refuses every write of every spec while it is on (#23): its spec runs
    // alone, last, and switches it off again
    {
      name: "maintenance",
      use: { ...devices["Desktop Chrome"] },
      dependencies: ["sso"],
      testMatch: /maintenance\.spec\.ts/,
      fullyParallel: false,
    },
  ],
  webServer: [
    {
      command: "node tests/tmdb-mock.mjs",
      url: `http://127.0.0.1:${tmdbPort}/health`,
      reuseExistingServer: !process.env.CI,
      env: { TMDB_MOCK_PORT: String(tmdbPort) },
    },
    {
      command: "node tests/openlibrary-mock.mjs",
      url: `http://127.0.0.1:${openLibraryPort}/health`,
      reuseExistingServer: !process.env.CI,
      env: { OPENLIBRARY_MOCK_PORT: String(openLibraryPort) },
    },
    {
      command: "node tests/wikidata-mock.mjs",
      url: `http://127.0.0.1:${wikidataPort}/health`,
      reuseExistingServer: !process.env.CI,
      env: { WIKIDATA_MOCK_PORT: String(wikidataPort) },
    },
    {
      command: "node tests/audiobookshelf-mock.mjs",
      url: `http://127.0.0.1:${absPort}/health`,
      reuseExistingServer: !process.env.CI,
      env: { ABS_MOCK_PORT: String(absPort) },
    },
    {
      command: "node tests/jellyfin-mock.mjs",
      url: `http://127.0.0.1:${jellyfinPort}/health`,
      reuseExistingServer: !process.env.CI,
      env: { JELLYFIN_MOCK_PORT: String(jellyfinPort) },
    },
    {
      command: "node tests/oidc-mock.mjs",
      url: `http://127.0.0.1:${oidcPort}/health`,
      reuseExistingServer: !process.env.CI,
      env: { OIDC_MOCK_PORT: String(oidcPort) },
    },
    {
      command: "node tests/mail-sink.mjs",
      url: `http://127.0.0.1:${mailHttpPort}/health`,
      reuseExistingServer: !process.env.CI,
      env: { MAIL_SINK_SMTP_PORT: String(mailSmtpPort), MAIL_SINK_HTTP_PORT: String(mailHttpPort) },
    },
    {
      command: serverLog ? `sh -c 'exec ${serverCmd} >>"$E2E_SERVER_LOG" 2>&1'` : serverCmd,
      cwd: "../rust",
      url: `http://127.0.0.1:${port}/healthz`,
      reuseExistingServer: !process.env.CI,
      timeout: 120_000,
      env: {
        LEPTOS_SITE_ROOT: "target/site",
        LEPTOS_OUTPUT_NAME: "app",
        // the bundle files carry content hashes (hash-files in Cargo.toml; target/debug/hash.txt)
        LEPTOS_HASH_FILES: "true",
        LEPTOS_SITE_ADDR: `127.0.0.1:${port}`,
        LEPTOS_ENV: "DEV",
        APP__SERVER__BIND: `127.0.0.1:${port}`,
        APP__SERVER__PUBLIC_URL: `http://127.0.0.1:${port}`,
        APP__DATABASE__URL: process.env.E2E_DATABASE_URL ?? "postgres://app@127.0.0.1:55432/app_e2e",
        APP__AUTH__SIGNUP: "open",
        APP__AUTH__SECURE_COOKIES: "false",
        APP__SEARCH__BACKEND: "postgres",
        APP__STORAGE__BACKEND: "memory",
        // a temporary secrets key: every run starts on a fresh database (UX2-1)
        APP__SECRETS__EPHEMERAL: "true",
        APP__BRAND__DIR: process.env.E2E_BRAND_DIR ?? `${repo}config/brand/default`,
        APP__CONNECTORS__TMDB__BASE_URL: `http://127.0.0.1:${tmdbPort}`,
        APP__CONNECTORS__TMDB__API_KEY: "e2e-not-a-real-key",
        // no key; without this the server would ask openlibrary.org itself
        APP__CONNECTORS__OPENLIBRARY__BASE_URL: `http://127.0.0.1:${openLibraryPort}`,
        // no key; asked only once the operator contact is set (tests/global.setup.ts sets it)
        APP__CONNECTORS__WIKIDATA__BASE_URL: `http://127.0.0.1:${wikidataPort}`,
        APP__OUTBOUND__ALLOW_PRIVATE_HOSTS: `["127.0.0.1:${absPort}", "127.0.0.1:${jellyfinPort}"]`,
        // an operator contact of the developer's shell never reaches the e2e server (an
        // empty value is "not set"; review BOOK-16)
        SOURCE_OPERATOR_CONTACT: "",
        APP__INSTANCE__OPERATOR_CONTACT: "",
        ...(serverLog ? { E2E_SERVER_LOG: serverLog } : {}),
      },
    },
  ],
});
