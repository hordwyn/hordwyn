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

  // anna reads German: Settings > Account > Language for titles and names
  const annaContext = await browser.newContext();
  const anna = await annaContext.newPage();
  await signUp(anna, `namesde${Date.now()}`, "Anna");
  await open(anna, "/settings/account");
  await anna.getByLabel("Titles and names in").selectOption({ label: "German" });
  await anna.getByRole("button", { name: "Save the language" }).click();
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
  await expect(page.getByText("Season 1, episode 2 - The Fog Bell")).toBeVisible();
  await annaContext.close();
});
