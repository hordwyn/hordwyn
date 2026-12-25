import { test, expect, type Page } from "./fixtures";
import { ADMIN, expectNoA11yViolations, hydrated, importDone, signIn, signUp } from "./helpers";

// #23 maintenance mode: an admin switches it on in Admin > Instance; a member sees the
// banner on every page, and a one-click log waits in the browser's queue (the server answers
// 503) until the admin switches it off, then it is sent once. It refuses every write of
// every spec, so this spec runs alone after all others (playwright.config.ts) and always
// switches it off again.

const ROWS = [
  {
    source_id: "1",
    kind: "show",
    title: "Lighthouse Keepers",
    year: 2021,
    status: "in_progress",
    history: [{ date: "2026-02-03", progress: { type: "episode", season: 1, episode: 1 } }],
  },
];

async function seed(page: Page): Promise<string> {
  const file = [JSON.stringify({ format: "library-export", version: 1 }), ...ROWS.map((r) => JSON.stringify(r))].join("\n");
  const started = await page.request.post("/api/v1/imports?format=generic-jsonl", {
    data: file,
    headers: { "content-type": "application/octet-stream" },
  });
  expect(started.status()).toBe(202);
  const { id } = await started.json();
  await importDone(page, id);
  const lib = await (await page.request.get("/api/v1/library?limit=5")).json();
  return lib.items[0].item.id;
}

async function episodes(page: Page, item: string): Promise<string[]> {
  const events = await (await page.request.get(`/api/v1/items/${item}/progress`)).json();
  return events
    .filter((e: { progress: { type: string } }) => e.progress.type === "episode")
    .map((e: { progress: { season: number; episode: number } }) => `S${e.progress.season}E${e.progress.episode}`)
    .sort();
}

async function home(page: Page) {
  await page.goto("/");
  await hydrated(page);
  return page.getByTestId("continue-card").filter({ hasText: "Lighthouse Keepers" });
}

test("in maintenance mode a member sees the banner and a log waits until it is off", async ({ page, browser }) => {
  test.setTimeout(150_000);
  await signUp(page, `maint${Date.now()}`);
  const item = await seed(page);

  const adminContext = await browser.newContext();
  const admin = await adminContext.newPage();
  await signIn(admin, ADMIN);
  try {
    await admin.goto("/admin/instance");
    await hydrated(admin);
    const section = admin.getByTestId("maintenance");
    await expect(section.getByTestId("maintenance-state")).toHaveText("Off.");
    await section.getByLabel("Note (optional)").fill("e2e upgrade");
    await section.getByRole("button", { name: "Switch maintenance mode on" }).click();
    await expect(section.getByText("Maintenance mode is on.")).toBeVisible();
    await expect(section.getByTestId("maintenance-state")).toContainText(`switched on by ${ADMIN}`);

    // the member: the banner, and the next step waits in the queue
    const card = await home(page);
    await expect(page.getByTestId("maintenance-banner")).toContainText("This instance is in maintenance.");
    await expectNoA11yViolations(page, "maintenance banner");
    await card.getByRole("button", { name: "Mark S1 E2 watched: Lighthouse Keepers" }).click();
    await expect(page.getByRole("status").filter({ hasText: "Saved offline, will sync" })).toBeVisible();
    await expect(page.getByText("1 change waiting")).toBeVisible();
    expect(await episodes(page, item)).toEqual(["S1E1"]);

    // the overview says so too
    await admin.goto("/admin");
    await hydrated(admin);
    await expect(admin.getByTestId("maintenance-attention")).toContainText(ADMIN);

    await admin.goto("/admin/instance");
    await hydrated(admin);
    await admin.getByTestId("maintenance").getByRole("button", { name: "Switch maintenance mode off" }).click();
    await expect(admin.getByTestId("maintenance").getByText("Maintenance mode is off.")).toBeVisible();

    // the next page load sends the queue, once
    await home(page);
    await expect(page.getByTestId("maintenance-banner")).toHaveCount(0);
    await expect.poll(() => episodes(page, item)).toEqual(["S1E1", "S1E2"]);
    await expect(page.getByText("1 change waiting")).toHaveCount(0);
  } finally {
    // whatever failed above, the instance takes writes again
    const r = await admin.request.put("/api/v1/admin/maintenance", { data: { on: false } });
    expect(r.ok(), `maintenance off ${r.status()}`).toBeTruthy();
    await adminContext.close();
  }
});
