import { test, expect, type Page } from "./fixtures";
import { expectNoA11yViolations, hydrated, importDone, signUp } from "./helpers";

// Episode names and counts (release 1.1.0, issues #10, #11, #14; docs/design/
// episodes-and-counts.md). The shows and books here are this spec's own: the TMDB mock's
// synthetic "Signal Hill" (id 990003, names in English, its original language, and German,
// the third episode English only). No other spec reads them.

const SHOW = "Signal Hill";

async function open(page: Page, path: string) {
  await page.goto(path);
  await hydrated(page);
}

/** Import rows of the export format (version 1) into the signed-in library. */
async function importRows(page: Page, rows: object[]) {
  const file = [JSON.stringify({ format: "library-export", version: 1 }), ...rows.map((r) => JSON.stringify(r))].join("\n");
  const started = await page.request.post("/api/v1/imports?format=generic-jsonl", {
    data: file,
    headers: { "content-type": "application/octet-stream" },
  });
  expect(started.status()).toBe(202);
  await importDone(page, (await started.json()).id);
}

async function itemId(page: Page, title: string): Promise<string> {
  const lib = await (await page.request.get("/api/v1/library?limit=200")).json();
  return lib.items.find((i: { item: { title: string } }) => i.item.title === title).item.id;
}

/** The first episode's name the item page says, once the episode job stored it. */
async function firstName(page: Page, id: string): Promise<string | null> {
  const body = await (await page.request.get(`/api/v1/items/${id}/page`)).json();
  return body.episodes?.[0]?.title ?? null;
}

test("each person reads episode names in their language, and finds an episode", async ({ page, browser }) => {
  test.setTimeout(180_000);
  await signUp(page, `names${Date.now()}`, "Robin");
  await importRows(page, [
    { source_id: "sh1", kind: "show", title: SHOW, year: 2023, status: "in_progress", external_ids: { tmdb: "990003" } },
  ]);
  const id = await itemId(page, SHOW);
  await expect.poll(() => firstName(page, id), { timeout: 90_000 }).toBe("Lamps Lit");

  await open(page, `/items/${id}`);
  await page.getByRole("tab", { name: "Episodes" }).click();
  const tab = page.getByRole("tabpanel", { name: "Episodes" });
  await expect(tab.getByTestId("episode-name")).toHaveText(["1 - Lamps Lit", "2 - The Fog Bell", "3 - Keepers of the Light"]);

  // "Find an episode": by a part of the name, by number; empty brings the season back
  const find = tab.getByRole("searchbox", { name: "Find an episode" });
  await find.fill("fog");
  await expect(tab.getByTestId("episodes-find-count")).toHaveText("One episode found");
  await expect(tab.getByTestId("episodes-found").getByTestId("episode-name")).toHaveText(["S1 E2 - The Fog Bell"]);
  await find.fill("3");
  await expect(tab.getByTestId("episodes-found").getByTestId("episode-name")).toHaveText(["S1 E3 - Keepers of the Light"]);
  await find.fill("nothing like it");
  await expect(tab.getByTestId("episodes-find-count")).toHaveText("No episode matches.");
  await expectNoA11yViolations(page, "find an episode");
  await find.fill("fog");
  // a found episode is marked like any row; the toast names it
  await tab.getByRole("button", { name: "Mark S1 E2 watched" }).click();
  await tab.getByRole("button", { name: "Only S1 E2" }).click();
  await expect(page.getByText("Watched S1 E2 - The Fog Bell")).toBeVisible();
  await find.fill("");
  await expect(tab.getByTestId("episode-name")).toHaveCount(3);
  // a second view: the row says 2x (issue #11)
  await tab.getByRole("button", { name: "Watch S1 E2 again" }).click();
  await expect(tab.getByTestId("episode-row").nth(1).getByTestId("times-chip")).toContainText("Seen 2 times");

  // anna reads German: Settings > Account > Language for titles and names
  const annaContext = await browser.newContext();
  const anna = await annaContext.newPage();
  await signUp(anna, `namesde${Date.now()}`, "Anna");
  await open(anna, "/settings/account");
  await anna.getByLabel("Titles and names in").selectOption({ label: "German" });
  // the names render on the server: saving reloads the page
  const reloaded = anna.waitForEvent("framenavigated");
  await anna.getByRole("button", { name: "Save the language" }).click();
  await reloaded;
  await hydrated(anna);
  await expect(anna.getByLabel("Titles and names in")).toHaveValue("de");
  expect((await anna.request.post("/api/v1/library", { data: { item_id: id } })).status()).toBe(200);
  await expect.poll(() => firstName(anna, id), { timeout: 90_000 }).toBe("Lampen an");
  await open(anna, `/items/${id}`);
  await anna.getByRole("tab", { name: "Episodes" }).click();
  const hers = anna.getByRole("tabpanel", { name: "Episodes" });
  // the third has no German name: the original one
  await expect(hers.getByTestId("episode-name")).toHaveText(["1 - Lampen an", "2 - Die Nebelglocke", "3 - Keepers of the Light"]);
  // robin still reads English
  await open(page, `/items/${id}`);
  await page.getByRole("tab", { name: "Episodes" }).click();
  await expect(page.getByRole("tabpanel", { name: "Episodes" }).getByTestId("episode-name").first()).toHaveText("1 - Lamps Lit");
  // the History names the episode in the reader's language
  await open(page, "/history");
  await expect(page.getByText("Season 1, episode 2 - The Fog Bell")).toHaveCount(2);
  await annaContext.close();
});

const bar = (page: Page) => page.getByTestId("action-bar");

test("a book read again counts twice, earlier times add to it, and the card says 3x", async ({ page }) => {
  test.setTimeout(150_000);
  await signUp(page, `reread${Date.now()}`, "Ben");
  const BOOK = "The Lighthouse Log";
  await importRows(page, [
    {
      source_id: "bk1",
      kind: "book",
      title: BOOK,
      year: 2019,
      status: "completed",
      history: [{ date: "2026-02-01", progress: { type: "paged", page: 300 } }],
    },
  ]);
  const id = await itemId(page, BOOK);
  expect((await page.request.put(`/api/v1/items/${id}/page-count`, { data: { pages: 300 } })).status()).toBe(200);
  await open(page, `/items/${id}`);
  const fact = page.getByTestId("item-fact-line");
  await expect(fact).toHaveText("Read once");

  // Read again (the bar's button, DEC-932): In progress, the page starts at the beginning
  await bar(page).getByRole("button", { name: "Read again" }).click();
  await expect(page.getByRole("status").filter({ hasText: "Reading again" })).toBeVisible();
  await expect(page.getByLabel("Status")).toHaveValue("in_progress");
  const field = bar(page).getByLabel("Current page");
  await expect(field).toHaveValue("");
  await field.fill("120");
  await field.press("Enter");
  await expect(page.getByRole("status").filter({ hasText: "Logged: Page 120" })).toBeVisible();
  // Finished: the last page finishes the read again, and it counts
  await bar(page).getByRole("button", { name: "Finished" }).click();
  await expect(page.getByLabel("Status")).toHaveValue("completed");
  await expect(fact).toHaveText(/^Read 2 times, last on /);

  // earlier times (not logged): the History tab
  await page.getByRole("tab", { name: /^History/ }).click();
  const earlier = page.getByTestId("earlier-times");
  await earlier.getByLabel("Earlier times (not logged)").fill("1000");
  await earlier.getByRole("button", { name: "Save" }).click();
  await expect(earlier.getByText("Use a number from 0 to 999.")).toBeVisible();
  await earlier.getByLabel("Earlier times (not logged)").fill("1");
  await earlier.getByRole("button", { name: "Save" }).click();
  await expect(fact).toHaveText(/^Read 3 times: 2 logged, 1 earlier, last on /);
  await expectNoA11yViolations(page, "earlier times");

  // the library card says 3x
  await open(page, "/library");
  const card = page.getByTestId("library-card").filter({ hasText: BOOK });
  await expect(card.getByTestId("times-chip").locator('[aria-hidden="true"]')).toHaveText("3x");
  await expect(card.getByTestId("times-chip")).toContainText("3 times");

  // Stats: both reads are finished books, the reread's pages count, the earlier time does not
  await open(page, "/stats");
  await expect(page.getByTestId("banked-tile-books").locator("dd")).toHaveText(["600 pages", "2 books finished"]);
});

test("a completed book offers Read again instead of Finished, an audiobook Listen again, a movie is as before", async ({ page }) => {
  test.setTimeout(150_000);
  await signUp(page, `again${Date.now()}`, "Robin");
  const BOOK = "The Second Tide";
  const AUDIO = "Harbour Voices";
  const MOVIE = "Pier Seven";
  await importRows(page, [
    {
      source_id: "ag1",
      kind: "book",
      title: BOOK,
      year: 2018,
      status: "completed",
      history: [{ date: "2026-03-01", progress: { type: "paged", page: 250 } }],
    },
    { source_id: "ag2", kind: "audiobook", title: AUDIO, year: 2020, status: "completed" },
    { source_id: "ag3", kind: "movie", title: MOVIE, year: 2017, status: "completed" },
  ]);
  const id = await itemId(page, BOOK);
  expect((await page.request.put(`/api/v1/items/${id}/page-count`, { data: { pages: 250 } })).status()).toBe(200);
  await open(page, `/items/${id}`);
  const fact = page.getByTestId("item-fact-line");
  await expect(fact).toHaveText("Read once");

  // Completed, no run open: the bar offers Read again, not the page field and Finished (issue #11)
  const again = bar(page).getByRole("button", { name: "Read again" });
  await expect(again).toBeVisible();
  await expect(bar(page).getByRole("button", { name: "Finished" })).toHaveCount(0);
  await expect(bar(page).getByLabel("Current page")).toHaveCount(0);
  // the overflow menu does not say it twice
  await bar(page).getByRole("button", { name: `More actions for ${BOOK}` }).click();
  await expect(page.getByRole("menuitem", { name: "Mark as In progress" })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Read again" })).toHaveCount(0);
  await page.keyboard.press("Escape");

  // it opens the run: In progress, the page field and Finished are back
  await again.click();
  await expect(page.getByRole("status").filter({ hasText: "Reading again" })).toBeVisible();
  await expect(page.getByLabel("Status")).toHaveValue("in_progress");
  const field = bar(page).getByLabel("Current page");
  await expect(field).toHaveValue("");
  await expect(bar(page).getByRole("button", { name: "Finished" })).toBeVisible();
  // the last page completes the run, and it counts
  await field.fill("250");
  await field.press("Enter");
  await expect(page.getByLabel("Status")).toHaveValue("completed");
  await expect(fact).toHaveText(/^Read 2 times, last on /);
  await expect(bar(page).getByRole("button", { name: "Read again" })).toBeVisible();
  await expectNoA11yViolations(page, "read again in the bar");

  // the library card says 2x
  await open(page, "/library");
  const card = page.getByTestId("library-card").filter({ hasText: BOOK });
  await expect(card.getByTestId("times-chip").locator('[aria-hidden="true"]')).toHaveText("2x");

  // an audiobook listens again
  await open(page, `/items/${await itemId(page, AUDIO)}`);
  const listen = bar(page).getByRole("button", { name: "Listen again" });
  await expect(listen).toBeVisible();
  await expect(bar(page).getByRole("button", { name: "Finished" })).toHaveCount(0);
  await listen.click();
  await expect(page.getByRole("status").filter({ hasText: "Listening again" })).toBeVisible();
  await expect(page.getByLabel("Status")).toHaveValue("in_progress");
  await expect(bar(page).getByRole("button", { name: "Finished" })).toBeVisible();

  // a completed movie keeps its bar: the next step, no read or listen again
  await open(page, `/items/${await itemId(page, MOVIE)}`);
  await expect(bar(page).getByRole("button", { name: "Mark as watched" })).toBeVisible();
  await expect(bar(page).getByRole("button", { name: /^(Read|Listen) again$/ })).toHaveCount(0);
});
