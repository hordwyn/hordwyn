import { test, expect, request, type Page } from "./fixtures";
import { expectNoA11yViolations, hydrated, importDone, signUp } from "./helpers";

// Lists with an order, Coming up and For you (release 1.2.0, package H: #29, #30, #39;
// DEC-959..964). Each test has its own users and items; the TMDB mock's synthetic film series
// "Harbor Trilogy" (990100), its recommendations and the show "Tidewater" (990020, airing in
// the next days) are this spec's own. No other spec reads them.

async function open(page: Page, path: string) {
  await page.goto(path);
  await hydrated(page);
}

type Row = { source_id: string; kind: string; title: string; year?: number; status: string; external_ids?: Record<string, string> };

/// Import rows into the person's library; the item ids by title.
async function seed(page: Page, rows: Row[]): Promise<Record<string, string>> {
  const file = [JSON.stringify({ format: "library-export", version: 1 }), ...rows.map((r) => JSON.stringify(r))].join("\n");
  const started = await page.request.post("/api/v1/imports?format=generic-jsonl", {
    data: file,
    headers: { "content-type": "application/octet-stream" },
  });
  expect(started.status()).toBe(202);
  await importDone(page, (await started.json()).id);
  const lib = await (await page.request.get("/api/v1/library?limit=200")).json();
  return Object.fromEntries(lib.items.map((i: { item: { title: string; id: string } }) => [i.item.title, i.item.id]));
}

test("a numbered list shows progress, the checklist leaves optional parts out, a copy takes the original's changes, a list file comes back", async ({ page, browser }) => {
  test.setTimeout(180_000);
  const stamp = Date.now();
  await signUp(page, `hord${stamp}`, "Lou");
  const items = await seed(page, [
    { source_id: "o1", kind: "movie", title: "Order One", year: 2001, status: "completed" },
    { source_id: "o2", kind: "movie", title: "Order Two", year: 2002, status: "planned" },
    { source_id: "o3", kind: "movie", title: "Order Extra", year: 2003, status: "planned" },
  ]);
  const made = await page.request.post("/api/v1/lists", { data: { name: "Order saga" } });
  const list = (await made.json()).id as string;
  for (const t of ["Order One", "Order Extra", "Order Two"]) {
    expect((await page.request.post(`/api/v1/lists/${list}/items`, { data: { item_id: items[t] } })).ok()).toBeTruthy();
  }
  await open(page, `/lists/${list}`);
  const numbered = page.getByTestId("lst-numbered");
  await expect(numbered).toHaveAttribute("aria-pressed", "false");
  await numbered.click();
  await expect(numbered).toHaveAttribute("aria-pressed", "true");
  await page.getByRole("button", { name: "Optional: Order Extra" }).click();
  const progress = page.getByTestId("lst-progress");
  await expect(progress).toHaveText("You: 1 of 2 done next: Order Two");
  await expect(page.getByTestId("lst-row").filter({ hasText: "Order Extra" })).toContainText("Optional");
  await expect(page.getByTestId("lst-row").filter({ hasText: "Order One" })).toContainText("Done");
  await expectNoA11yViolations(page, "numbered list");
  expect((await page.request.put(`/api/v1/lists/${list}/visibility`, { data: { visibility: "instance" } })).ok()).toBeTruthy();

  // another person: the checklist starts with the optional part unticked
  const other = await browser.newContext();
  const guest = await other.newPage();
  await signUp(guest, `hordg${stamp}`, "Gus");
  await open(guest, `/lists/${list}`);
  await expect(guest.getByTestId("lst-progress")).toHaveText("You: 0 of 2 done next: Order One");
  await guest.getByRole("button", { name: "Add to my library" }).click();
  const sheet = guest.getByRole("dialog", { name: "Add to my library" });
  await expect(sheet.getByRole("checkbox", { name: "Order Extra (2003)" })).not.toBeChecked();
  await expect(sheet.getByRole("checkbox", { name: "Order One (2001)" })).toBeChecked();
  await expectNoA11yViolations(guest, "checklist");
  await sheet.getByRole("button", { name: "Add 2 items" }).click();
  await expect(guest.getByText("Added 2 to your library; 0 were there already.")).toBeVisible();

  // "Save to my lists": the copy remembers its original and compares when read
  await guest.getByRole("button", { name: "Save to my lists" }).click();
  await expect(guest).not.toHaveURL(new RegExp(`/lists/${list}$`));
  await hydrated(guest);
  const copy = new URL(guest.url()).pathname.split("/").pop() as string;
  await expect(guest.getByTestId("lst-compare")).toContainText("Saved from Order saga; nothing changed since.");
  expect((await page.request.delete(`/api/v1/lists/${list}/items/${items["Order Two"]}`)).ok()).toBeTruthy();
  await open(guest, `/lists/${copy}`);
  const compare = guest.getByTestId("lst-compare");
  await expect(compare).toContainText("No longer in the original");
  await compare.getByRole("checkbox", { name: /Order Two/ }).check();
  await compare.getByRole("button", { name: "Take the ticked changes" }).click();
  await expect(guest.getByText("0 added, 1 removed.")).toBeVisible();
  await expect(guest.getByTestId("lst-row")).toHaveCount(2);

  // the list file goes out; with a row nobody knows it comes back with that row to find
  const file = await (await guest.request.get(`/api/v1/lists/${copy}/export`)).json();
  expect(file.format).toBe("list-export");
  file.name = "From a file";
  file.items.push({ ids: ["tmdb:999999999"], kind: "movie", title: "A Lost Film", year: 1950 });
  await open(guest, "/lists");
  await guest.getByTestId("lst-import").setInputFiles({ name: "list.json", mimeType: "application/json", buffer: Buffer.from(JSON.stringify(file)) });
  await expect(guest.getByRole("heading", { level: 1, name: "From a file" })).toBeVisible({ timeout: 20_000 });
  await hydrated(guest);
  const unresolved = guest.getByTestId("lst-unresolved");
  await expect(unresolved).toContainText("A Lost Film (1950)");
  const removed = guest.waitForResponse((r) => r.url().includes("/unresolved/0"));
  await unresolved.getByRole("button", { name: "Remove A Lost Film from the list" }).click();
  expect((await removed).status()).toBe(200);
  await expect(guest.getByTestId("lst-unresolved")).toHaveCount(0);
  await other.close();
});

test("a film series becomes a numbered list; a job brings suggestions; For you says why and takes a no", async ({ page }) => {
  test.setTimeout(180_000);
  await signUp(page, `hors${Date.now()}`, "Sam");
  const items = await seed(page, [
    { source_id: "h1", kind: "movie", title: "Harbor Lights", year: 1999, status: "completed", external_ids: { tmdb: "990010" } },
  ]);
  const id = items["Harbor Lights"];
  // the refresh keeps the film's series (DEC-960)
  await expect
    .poll(async () => JSON.stringify((await (await page.request.get(`/api/v1/items/${id}/page`)).json()).item.attributes), { timeout: 90_000 })
    .toContain("Harbor Trilogy");
  await open(page, `/items/${id}`);
  const series = page.getByTestId("item-series");
  await expect(series).toContainText("Part of Harbor Trilogy");
  await series.getByRole("button", { name: "Make a list of this series" }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Harbor Trilogy" })).toBeVisible({ timeout: 20_000 });
  await hydrated(page);
  await expect(page.getByTestId("lst-row").getByRole("link")).toHaveText(["Harbor Lights (1999)", "Harbor Storms (2002)", "Harbor Dawn"]);
  await expect(page.getByTestId("lst-row").filter({ hasText: "Harbor Dawn" })).toContainText("Not released yet");
  await expect(page.getByTestId("lst-progress")).toHaveText("You: 1 of 3 done next: Harbor Storms");

  // a high rating queues the suggestions; nothing is asked while a page loads (review H-2)
  expect((await page.request.put(`/api/v1/library/${id}/rating`, { data: { rating: 90 } })).ok()).toBeTruthy();
  await expect
    .poll(async () => (await (await page.request.get("/api/v1/for-you")).json()).because.length, { timeout: 90_000 })
    .toBe(2);
  await open(page, "/for-you");
  const rows = page.getByTestId("fy-row");
  await expect(rows.filter({ hasText: "Harbor Storms" })).toContainText("Next in Harbor Trilogy");
  const keeper = rows.filter({ hasText: "Lighthouse Keeper" });
  await expect(keeper).toContainText("Because you rated Harbor Lights 9/10");
  await expectNoA11yViolations(page, "for you");
  await keeper.getByRole("button", { name: "Not interested: Lighthouse Keeper" }).click();
  const dismissed = page.getByRole("region", { name: "Not interested" });
  await expect(dismissed).toContainText("Lighthouse Keeper");
  await expect(page.getByTestId("fy-row").filter({ hasText: "Lighthouse Keeper" })).toHaveCount(0);
  await dismissed.getByRole("button", { name: "Undo: Lighthouse Keeper" }).click();
  await expect(page.getByTestId("fy-row").filter({ hasText: "Lighthouse Keeper" })).toHaveCount(1);
  await page.getByRole("button", { name: "Add as Planned: Salt Road" }).click();
  await expect(page.getByText("Salt Road is in your library as Planned.")).toBeVisible();
  await expect(page.getByTestId("fy-row").filter({ hasText: "Salt Road" })).toHaveCount(0);

  // Home: three rows, "Next in order" first
  await open(page, "/");
  const home = page.getByTestId("home-for-you");
  await expect(home.getByTestId("fy-row").first()).toContainText("Harbor Storms");
});

test("Coming up on Home and the Upcoming page; the calendar feed needs no session; new episodes can be turned off", async ({ page }) => {
  test.setTimeout(180_000);
  await signUp(page, `horu${Date.now()}`, "Uma");
  await seed(page, [
    { source_id: "t1", kind: "show", title: "Tidewater", year: 2026, status: "in_progress", external_ids: { tmdb: "990020" } },
  ]);
  // the episode job stores the dates; Coming up reads them
  await expect
    .poll(async () => (await (await page.request.get("/api/v1/upcoming")).json()).rows.length, { timeout: 90_000 })
    .toBe(2);
  await open(page, "/");
  const coming = page.getByTestId("home-coming-up");
  await expect(coming.getByTestId("upcoming-row").first()).toContainText("Tomorrow");
  await expect(coming.getByTestId("upcoming-row").first()).toContainText("Tidewater");
  await expect(coming.getByTestId("upcoming-row").first()).toContainText("S1 E1-2");
  await page.getByRole("link", { name: "All upcoming" }).click();
  await expect(page).toHaveURL(/\/upcoming$/);
  await hydrated(page);
  await expect(page.getByTestId("upcoming-row")).toHaveCount(2);
  await expect(page.getByTestId("upcoming-row").nth(1)).toContainText("S1 E3");
  await expectNoA11yViolations(page, "upcoming");

  // the calendar feed: shown once, read without a session, turned off
  await page.getByRole("button", { name: "Make a calendar address" }).click();
  const field = page.locator("#up-feed-url");
  await expect(field).toHaveValue(/\/api\/v1\/calendar\/.+\.ics$/);
  const url = await field.inputValue();
  const anonymous = await request.newContext();
  const ics = await anonymous.get(url);
  expect(ics.status()).toBe(200);
  expect(ics.headers()["content-type"]).toContain("text/calendar");
  const text = await ics.text();
  expect(text).toContain("BEGIN:VCALENDAR");
  expect(text).toContain("SUMMARY:Tidewater S1 E1-2");
  await expect(page.getByTestId("up-feed-state")).toBeVisible();
  await page.getByRole("button", { name: "Turn the feed off" }).click();
  await expect(page.getByText("The calendar feed is off.")).toBeVisible();
  expect((await anonymous.get(url)).status()).toBe(404);
  await anonymous.dispose();

  // "new episode" is on by default; turned off, it stays off
  const notices = page.getByRole("switch", { name: /Tell me in my inbox/ });
  await expect(notices).toHaveAttribute("aria-checked", "true");
  await notices.click();
  await expect
    .poll(async () => (await (await page.request.get("/api/v1/upcoming")).json()).episode_notices, { timeout: 10_000 })
    .toBe(false);
  await open(page, "/upcoming");
  await expect(page.getByRole("switch", { name: /Tell me in my inbox/ })).toHaveAttribute("aria-checked", "false");
});
