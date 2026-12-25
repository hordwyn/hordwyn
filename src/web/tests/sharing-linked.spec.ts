import { test, expect, type Browser, type Page } from "./fixtures";
import { hydrated, importDone, PASSWORD, signUp } from "./helpers";

// Sharing with linked people (1.1.0, package C, docs/design/sharing.md): accepting a link
// adds the requester both ways (#15), people join a logged view without a second view (#13),
// sessions arrive in the linked person's log as they chose, with the inbox Undo, follow the
// sharer's undo, and earlier ones are offered once (#19); a new member's browser language
// becomes their language for titles (Q9). Every test has accounts and items of its own.

type Member = { page: Page; id: string; close: () => Promise<void> };

/** An account made through the API, in a browser context of its own. */
async function member(browser: Browser, username: string, display: string): Promise<Member> {
  const context = await browser.newContext();
  const page = await context.newPage();
  const r = await page.request.post("/api/v1/auth/sign-up", {
    data: { username, display_name: display, password: PASSWORD },
  });
  expect(r.status(), await r.text()).toBe(201);
  return { page, id: (await r.json()).user.id, close: () => context.close() };
}

/** `from` makes an entry `name` and asks `username` to confirm it is them; the entry's id. */
async function askLink(from: Page, name: string, username: string): Promise<string> {
  const entry = await (await from.request.post("/api/v1/companions", { data: { name } })).json();
  const r = await from.request.post(`/api/v1/companions/${entry.id}/link-requests`, { data: { username } });
  expect(r.status()).toBe(201);
  return entry.id;
}

/** `to` accepts the newest request (API), adding the requester to its people when `add`. */
async function acceptLink(to: Page, add: boolean) {
  const reqs = await (await to.request.get("/api/v1/link-requests")).json();
  const r = await to.request.post(`/api/v1/link-requests/${reqs[reqs.length - 1].id}/accept`, {
    data: { add_to_people: add },
  });
  expect(r.status()).toBe(200);
}

/** Import rows into `page`'s library; answers the item ids by title. */
async function seed(page: Page, rows: object[]): Promise<Record<string, string>> {
  const file = [JSON.stringify({ format: "library-export", version: 1 }), ...rows.map((r) => JSON.stringify(r))].join("\n");
  const started = await page.request.post("/api/v1/imports?format=generic-jsonl", {
    data: file,
    headers: { "content-type": "application/octet-stream" },
  });
  expect(started.status()).toBe(202);
  await importDone(page, (await started.json()).id);
  const lib = await (await page.request.get("/api/v1/library?limit=50")).json();
  return Object.fromEntries(lib.items.map((i: { item: { title: string; id: string } }) => [i.item.title, i.item.id]));
}

const SHOW = {
  source_id: "lc",
  kind: "show",
  title: "Lantern Coast",
  year: 2024,
  status: "in_progress",
  external_ids: { tmdb: "990001" },
  history: [{ date: "2026-02-04", progress: { type: "episode", season: 1, episode: 1 } }],
};
const MOVIE = { source_id: "sw", kind: "movie", title: "Star Wars", year: 1977, status: "planned", external_ids: { tmdb: "11" } };

const episode = (season: number, n: number) => ({ type: "episode", season, episode: n });

/** `who` logs `progress` of `item` with the people `with` (API); the event's id. */
async function log(who: Page, item: string, progress: object, with_: string[] = []): Promise<string> {
  const r = await who.request.post(`/api/v1/items/${item}/progress`, { data: { progress, with: with_ } });
  expect(r.status(), await r.text()).toBe(200);
  return (await r.json()).id;
}

async function sessions(who: Page): Promise<{ id: string; automatic: boolean; progress?: { episode?: number } }[]> {
  return (await who.request.get("/api/v1/sessions")).json();
}

/** How often `who` has a view of episode `n` of season 1 of `item` (undone ones left out). */
async function views(who: Page, item: string, n: number): Promise<number> {
  const page = await (await who.request.get(`/api/v1/items/${item}/page`)).json();
  return page.progress.filter((e: { progress: { type: string; episode?: number } }) => e.progress.type === "episode" && e.progress.episode === n).length;
}

async function open(page: Page, path: string) {
  await page.goto(path);
  await hydrated(page);
}

function card(page: Page, name: string) {
  return page.getByTestId("pp-card").filter({ has: page.getByRole("link", { name, exact: true }) });
}

test("accepting a link adds the requester both ways; an unticked accept is added later", async ({ page, browser }) => {
  test.setTimeout(120_000);
  const stamp = Date.now();
  await signUp(page, `rob${stamp}`, "Robin");
  const anna = await member(browser, `ann${stamp}`, "Anna");
  const ben = await member(browser, `ben${stamp}`, "Ben");
  await askLink(anna.page, "Robin", `rob${stamp}`);
  await askLink(ben.page, "Robin", `rob${stamp}`);

  await open(page, "/people");
  const fromAnna = page.getByTestId("pp-request").filter({ hasText: "Anna says" });
  await expect(fromAnna.getByLabel("Add Anna to your people")).toBeChecked();
  await fromAnna.getByRole("button", { name: "Accept the request from Anna" }).click();
  await expect(page.getByText("You are now linked with Anna.")).toBeVisible();
  await expect(card(page, "Anna")).toContainText(`Linked to @ann${stamp}`);

  const fromBen = page.getByTestId("pp-request").filter({ hasText: "Ben says" });
  await fromBen.getByLabel("Add Ben to your people").uncheck();
  await fromBen.getByRole("button", { name: "Accept the request from Ben" }).click();
  await expect(page.getByText("You are now linked with Ben.")).toBeVisible();
  await expect(card(page, "Ben")).toHaveCount(0);
  const oneWay = page.getByTestId("pp-one-way");
  await expect(oneWay).toContainText("Ben has you in their people");
  await oneWay.getByRole("button", { name: "Add Ben to your people" }).click();
  await expect(page.getByText("Ben is in your people now.")).toBeVisible();
  await expect(card(page, "Ben")).toContainText(`Linked to @ben${stamp}`);
  await expect(page.getByTestId("pp-one-way")).toHaveCount(0);
  await anna.close();
  await ben.close();
});

test("a shared episode lands in the log with Undo in the inbox; Ask me and Don't show", async ({ page, browser }) => {
  test.setTimeout(180_000);
  const stamp = Date.now();
  await signUp(page, `rcv${stamp}`, "Robin");
  const anna = await member(browser, `shr${stamp}`, "Anna");
  const ids = await seed(anna.page, [SHOW]);
  const show = ids["Lantern Coast"];
  const robinEntry = await askLink(anna.page, "Robin", `rcv${stamp}`);
  await acceptLink(page, true);

  // anna watches S1 E2 with robin: the episode is logged for him
  await log(anna.page, show, episode(1, 2), [robinEntry]);
  await expect.poll(() => views(page, show, 2)).toBe(1);
  const copies = await sessions(page);
  expect(copies).toHaveLength(1);
  expect(copies[0].automatic).toBe(true);

  // the inbox announces it, with Undo
  await open(page, "/settings/notifications");
  const notice = page.getByRole("button", { name: "Undo: Anna logged Lantern Coast with you" });
  await notice.click();
  await expect(notice).toHaveCount(0);
  expect(await sessions(page)).toHaveLength(0);
  expect(await views(page, show, 2)).toBe(0);

  // "Ask me" on anna's page: the next one is a shared row to copy by hand
  const mine = await (await page.request.get("/api/v1/companions")).json();
  const annaEntry = mine.find((c: { linked_user?: string }) => c.linked_user === anna.id).id;
  await open(page, `/people/${annaEntry}`);
  const choice = page.getByLabel("When they log something with you");
  await expect(choice).toHaveValue("");
  await choice.selectOption({ label: "Ask me" });
  await page.getByRole("button", { name: "Save" }).click();
  await expect(page.getByText("Saved.")).toBeVisible();
  await log(anna.page, show, episode(1, 3), [robinEntry]);
  await open(page, "/history");
  // two shared rows: this one, and S1 E2 again (its copy was undone; DEC-901)
  const shared = page.getByTestId("activity-row").filter({ hasText: "by Anna" });
  await expect(shared).toHaveCount(2);
  await expect(shared.getByRole("button", { name: "Copy to my log" })).toHaveCount(2);
  expect(await sessions(page)).toHaveLength(0);

  // "Don't show": anna's rows are gone and nothing new arrives
  await open(page, `/people/${annaEntry}`);
  await page.getByLabel("When they log something with you").selectOption({ label: "Don't show" });
  await page.getByRole("button", { name: "Save" }).click();
  await expect(page.getByText("Saved.")).toBeVisible();
  await log(anna.page, show, episode(2, 1), [robinEntry]);
  await open(page, "/history");
  await expect(page.getByTestId("activity-row").filter({ hasText: "by Anna" })).toHaveCount(0);
  expect(await sessions(page)).toHaveLength(0);
  await anna.close();
});

test("people join a view without a second view; the sharer's undo keeps only changed copies", async ({ page, browser }) => {
  test.setTimeout(180_000);
  const stamp = Date.now();
  await signUp(page, `jn${stamp}`, "Robin");
  const anna = await member(browser, `sh${stamp}`, "Anna");
  const ids = await seed(anna.page, [SHOW]);
  const show = ids["Lantern Coast"];
  const robinEntry = await askLink(anna.page, "Robin", `jn${stamp}`);
  await acceptLink(page, true);
  await page.request.post("/api/v1/companions", { data: { name: "Ben" } });

  // an untouched copy goes when anna undoes her view
  const first = await log(anna.page, show, episode(1, 2), [robinEntry]);
  await expect.poll(async () => (await sessions(page)).length).toBe(1);
  expect((await anna.page.request.post(`/api/v1/progress/${first}/undo`)).status()).toBe(200);
  expect(await sessions(page)).toHaveLength(0);
  expect(await views(page, show, 2)).toBe(0);

  // robin adds Ben to the next copy: it is his now, and nothing counts twice
  const second = await log(anna.page, show, episode(1, 3), [robinEntry]);
  await open(page, "/history");
  const row = page.getByTestId("activity-row").filter({ hasText: "Lantern Coast" }).filter({ hasText: "with Anna" });
  await row.getByRole("button", { name: "Add people to Lantern Coast" }).click();
  const dialog = page.getByRole("dialog", { name: "Add people" });
  await dialog.getByRole("button", { name: "Ben", exact: true }).click();
  await dialog.getByRole("button", { name: "Add", exact: true }).click();
  await expect(page.getByText("People added.")).toBeVisible();
  await expect(dialog).toHaveCount(0);
  await expect(page.getByTestId("activity-row").filter({ hasText: "with Anna, Ben" })).toHaveCount(1);
  expect(await views(page, show, 3)).toBe(1);
  expect((await anna.page.request.post(`/api/v1/progress/${second}/undo`)).status()).toBe(200);
  const kept = await sessions(page);
  expect(kept).toHaveLength(1);
  expect(kept[0].automatic).toBe(false);
  expect(await views(page, show, 3)).toBe(1);

  // a view logged alone gets people afterwards: the item page's History tab
  await log(page, show, episode(1, 1));
  await open(page, `/items/${show}?tab=history`);
  await page.getByRole("tab", { name: /^History/ }).click();
  const alone = page.getByRole("tabpanel").getByTestId("activity-row").filter({ hasNotText: "with" }).first();
  await alone.getByRole("button", { name: "Add people to Lantern Coast" }).click();
  const again = page.getByRole("dialog", { name: "Add people" });
  await again.getByRole("button", { name: "Anna", exact: true }).click();
  await again.getByRole("button", { name: "Add", exact: true }).click();
  await expect(page.getByText("People added.")).toBeVisible();
  // anna gets it as she chose (automatically): one view of S1 E1 more for her
  await expect.poll(() => views(anna.page, show, 1)).toBe(2);
  await anna.close();
});

test("a late link offers the earlier sessions once, until answered", async ({ page, browser }) => {
  test.setTimeout(180_000);
  const stamp = Date.now();
  await signUp(page, `lt${stamp}`, "Robin");
  const anna = await member(browser, `ol${stamp}`, "Anna");
  const ids = await seed(anna.page, [SHOW, MOVIE]);
  // anna logged two sessions with "Robin" before he had an account linked to the entry
  const entry = (await (await anna.page.request.post("/api/v1/companions", { data: { name: "Robin" } })).json()).id;
  await log(anna.page, ids["Lantern Coast"], episode(1, 2), [entry]);
  await log(anna.page, ids["Star Wars"], { type: "finished" }, [entry]);
  const r = await anna.page.request.post(`/api/v1/companions/${entry}/link-requests`, { data: { username: `lt${stamp}` } });
  expect(r.status()).toBe(201);

  await open(page, "/people");
  await page.getByRole("button", { name: "Accept the request from Anna" }).click();
  await expect(page.getByText("You are now linked with Anna.")).toBeVisible();
  const offer = page.getByTestId("pp-offer");
  await expect(offer).toContainText("Anna logged 2 sessions with you before. Add them to your log?");
  expect(await sessions(page)).toHaveLength(0);
  // it is still there after a reload
  await page.reload();
  await hydrated(page);
  await expect(offer).toBeVisible();
  await offer.getByLabel(/^Star Wars - /).uncheck();
  await offer.getByRole("button", { name: "Add to my log" }).click();
  await expect(page.getByText("One session was added to your log.")).toBeVisible();
  await expect(page.getByTestId("pp-offer")).toHaveCount(0);
  const copies = await sessions(page);
  expect(copies).toHaveLength(1);
  expect(copies[0].automatic).toBe(false);
  expect(await views(page, ids["Lantern Coast"], 2)).toBe(1);
  await page.reload();
  await hydrated(page);
  await expect(page.getByTestId("pp-offer")).toHaveCount(0);
  await anna.close();
});

test("a new member's browser language becomes the language for titles", async ({ browser }) => {
  const context = await browser.newContext({ locale: "ru-RU" });
  const page = await context.newPage();
  await signUp(page, `ru${Date.now()}`, "Rus");
  const me = await (await page.request.get("/api/v1/auth/me")).json();
  expect(me.content_language).toBe("ru");
  // the app language stays automatic
  expect(me.locale ?? null).toBeNull();
  await context.close();
});

test("a saved default shows after a page change, and a person's first choice names it", async ({ page, browser }) => {
  test.setTimeout(120_000);
  const stamp = Date.now();
  await signUp(page, `dfr${stamp}`, "Robin");
  const anna = await member(browser, `dfa${stamp}`, "Anna");
  await askLink(anna.page, "Robin", `dfr${stamp}`);
  await acceptLink(page, true);
  await open(page, "/settings/privacy");
  const field = page.getByLabel("When a linked person logs something with you");
  await expect(field).toHaveValue("auto");
  await field.selectOption({ label: "Ask me" });
  await page.getByRole("button", { name: "Save" }).click();
  await expect(page.getByText("Saved.")).toBeVisible();
  // to People and anna's page and back, without a reload (R3-10)
  await page.getByRole("link", { name: "People", exact: true }).first().click();
  await expect(page).toHaveURL(/\/people$/);
  await card(page, "Anna").getByRole("link", { name: "Anna", exact: true }).click();
  await expect(page.getByLabel("When they log something with you").locator("option").first()).toHaveText(
    "As in Settings (Ask me)",
  );
  await page.goBack();
  await page.goBack();
  await expect(page).toHaveURL(/\/settings\/privacy$/);
  await expect(page.getByLabel("When a linked person logs something with you")).toHaveValue("ask");
  await anna.close();
});
