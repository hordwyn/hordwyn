import { test, expect, type Page } from "./fixtures";
import { expectNoA11yViolations, expectReflow, hydrated, signUp } from "./helpers";

// Settings > Integrations, "Connected servers" (package F: #36, #42): connect an
// Audiobookshelf stand-in (tests/audiobookshelf-mock.mjs, on the operator's list of private
// hosts); a host that is not listed is refused with the entry to add; "Sync now" polls it;
// unmatched books wait with Find it, Add by hand and Ignore; "Bring in your history" prepares a
// preview on the imports page; a Jellyfin stand-in brings in its played movies; axe and
// reflow at 360 px.

const PAGE = "/settings/integrations";
const ABS = `http://127.0.0.1:${Number(process.env.ABS_MOCK_PORT ?? 3017)}`;
const JELLYFIN = `http://127.0.0.1:${Number(process.env.JELLYFIN_MOCK_PORT ?? 3018)}`;

const ms = (iso: string) => new Date(iso).getTime();
const progress = (id: string, t: number, last: string) => ({
  id, libraryItemId: id, episodeId: null, duration: 36000, currentTime: t,
  isFinished: false, lastUpdate: ms(last), finishedAt: null,
});

async function serve(page: Page, key: string, list: unknown[]) {
  const r = await page.request.post(`${ABS}/__e2e/progress`, { data: { key, progress: list } });
  expect(r.status()).toBe(204);
}

async function connect(page: Page, kind: string, url: string, key: string, user?: string) {
  await page.getByRole("button", { name: "Connect a server" }).click();
  const form = page.getByTestId("cs-form");
  await form.getByLabel("Server").selectOption(kind);
  await form.getByLabel("Address").fill(url);
  await form.getByLabel("API key").fill(key);
  if (user) {
    await form.getByLabel("Your user name on the server").fill(user);
  }
  await form.getByRole("button", { name: "Test and save" }).click();
}

test("an Audiobookshelf server: refused hosts, sync, waiting list, history", async ({ page }) => {
  test.setTimeout(120_000);
  const key = `abs-${Date.now()}`;
  await signUp(page, `abs${Date.now()}`);
  await page.goto(PAGE);
  await hydrated(page);
  await expect(page.getByRole("heading", { level: 2, name: "Connected servers" })).toBeVisible();

  // a local port the operator did not list
  await connect(page, "audiobookshelf", "http://127.0.0.1:1", key);
  await expect(page.getByTestId("cs-error")).toContainText("The person who runs this app must allow 127.0.0.1:1 first.");
  // a wrong key
  await page.getByLabel("Address").fill(ABS);
  await page.getByLabel("API key").fill("wrong");
  await page.getByRole("button", { name: "Test and save" }).click();
  await expect(page.getByTestId("cs-error")).toContainText("The server refused the key.");

  await serve(page, key, [progress("li_e2e_2", 600, "2026-01-01T09:00:00Z")]);
  await page.getByLabel("API key").fill(key);
  await page.getByRole("button", { name: "Test and save" }).click();
  await expect(page.getByTestId("cs-found")).toContainText("Found 1 libraries, 1 books in progress and 0 finished.");
  const card = page.getByTestId("cs-card-audiobookshelf");
  await expect(card).toContainText(ABS);
  await expect(card).toContainText("Working");

  // the first sync only notes where the server stands
  await card.getByRole("button", { name: "Sync now" }).click();
  await expect(card.getByTestId("cs-last")).toContainText("0 recorded", { timeout: 30_000 });
  await serve(page, key, [
    progress("li_e2e_1", 1200, "2026-01-02T10:00:00Z"),
    progress("li_e2e_2", 1800, "2026-01-02T11:00:00Z"),
  ]);
  await card.getByRole("button", { name: "Sync now" }).click();
  const waiting = card.getByTestId("cs-waiting");
  await expect(waiting.getByRole("listitem")).toHaveCount(2, { timeout: 30_000 });
  await expect(card).toContainText("2 books are waiting");
  await expect(waiting).toContainText("Quiet Harbour");
  await expect(waiting).toContainText("Robin Reed, 2014");
  await expectNoA11yViolations(page, "connected servers");
  await expectReflow(page, "connected servers");

  // Add by hand records what was heard; Ignore never asks again
  await waiting.getByRole("listitem").filter({ hasText: "Quiet Harbour" }).getByRole("button", { name: "Add by hand" }).click();
  await expect(waiting.getByRole("listitem")).toHaveCount(1);
  await waiting.getByRole("listitem").filter({ hasText: "Night Ferry" }).getByRole("button", { name: "Ignore" }).click();
  await expect(card.getByTestId("cs-waiting")).toHaveCount(0);

  // pause and resume
  await card.getByRole("button", { name: "Pause" }).click();
  await expect(card).toContainText("Paused");
  await card.getByRole("button", { name: "Resume" }).click();
  await expect(card).toContainText("Working");

  // the history: a preview on the imports page
  await card.getByRole("button", { name: "Bring in your history" }).click();
  await expect(page.getByText("The preview is being prepared on the Imports page.")).toBeVisible();
  await card.getByRole("link", { name: "Open the preview" }).click();
  const panel = page.getByTestId("imp-panel").first();
  await expect(panel).toHaveAttribute("data-state", "previewed", { timeout: 30_000 });
  await expect(panel).toContainText("Audiobookshelf history");

  // remove
  await page.goto(PAGE);
  await hydrated(page);
  await page.getByTestId("cs-card-audiobookshelf").getByRole("button", { name: "Remove" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Remove" }).click();
  await expect(page.getByTestId("cs-card-audiobookshelf")).toHaveCount(0);
});

test("a Jellyfin server brings in its played history with a preview", async ({ page }) => {
  test.setTimeout(90_000);
  await signUp(page, `jf${Date.now()}`);
  await page.goto(PAGE);
  await hydrated(page);
  await connect(page, "jellyfin", JELLYFIN, "jf-e2e", "nobody");
  await expect(page.getByTestId("cs-error")).toContainText("The server has no user of this name.");
  await page.getByLabel("Your user name on the server").fill("Robin");
  await page.getByRole("button", { name: "Test and save" }).click();
  await expect(page.getByTestId("cs-found")).toContainText("Found your user with 2 played movies and episodes.");
  const card = page.getByTestId("cs-card-jellyfin");
  await expect(card).toContainText("(Robin)");
  await expect(card.getByRole("button", { name: "Sync now" })).toHaveCount(0);
  await card.getByRole("button", { name: "Bring in your history" }).click();
  await card.getByRole("link", { name: "Open the preview" }).click();
  const panel = page.getByTestId("imp-panel").first();
  await expect(panel).toHaveAttribute("data-state", "previewed", { timeout: 30_000 });
  await expect(panel).toContainText("Jellyfin history");
});
