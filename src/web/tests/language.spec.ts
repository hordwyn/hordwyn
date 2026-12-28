import { test, expect, type Page } from "./fixtures";
import { expectNoA11yViolations, hydrated, importDone, signUp } from "./helpers";

// Language and search (release 1.2.0, package G: #22, #12, L5; DEC-953..958). The show is
// this spec's own: the TMDB mock's synthetic "Pocket Tales" (id 990004, a German title, an
// alternative title, season 1 named "Indigo Bay" in English). No other spec reads it.

const SHOW = "Pocket Tales";

async function open(page: Page, path: string) {
  await page.goto(path);
  await hydrated(page);
}

async function importShow(page: Page) {
  const row = { source_id: "pt1", kind: "show", title: SHOW, year: 2022, status: "in_progress", external_ids: { tmdb: "990004" } };
  const file = [JSON.stringify({ format: "library-export", version: 1 }), JSON.stringify(row)].join("\n");
  const started = await page.request.post("/api/v1/imports?format=generic-jsonl", {
    data: file,
    headers: { "content-type": "application/octet-stream" },
  });
  expect(started.status()).toBe(202);
  await importDone(page, (await started.json()).id);
  const lib = await (await page.request.get("/api/v1/library?limit=200")).json();
  return lib.items.find((i: { item: { external_ids: { value: string }[] } }) =>
    i.item.external_ids.some((e) => e.value === "990004"),
  ).item.id as string;
}

async function pageOf(page: Page, id: string) {
  return (await page.request.get(`/api/v1/items/${id}/page`)).json();
}

async function search(page: Page, text: string) {
  await page.keyboard.press("Control+k");
  const dialog = page.getByRole("dialog", { name: "Search" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("combobox").fill(text);
  return dialog;
}

test("a season name and another title find the show; each reads their own title", async ({ page, browser }) => {
  test.setTimeout(180_000);
  await signUp(page, `lang${Date.now()}`, "Robin");
  const id = await importShow(page);
  // the episode job stores the season's name (#12 B)
  await expect
    .poll(async () => JSON.stringify((await pageOf(page, id)).season_names ?? []), { timeout: 90_000 })
    .toContain("Indigo Bay");

  // the palette offers the season and opens the show there
  await open(page, "/");
  let dialog = await search(page, "Indigo Bay");
  const season = dialog.getByRole("option", { name: "Pocket Tales - Season 1: Indigo Bay" });
  await expect(season).toBeVisible({ timeout: 20_000 });
  await season.click();
  await expect(page).toHaveURL(new RegExp(`/items/${id}\\?season=1`));
  await hydrated(page);
  await expect(page.getByRole("tab", { name: "Episodes" })).toHaveAttribute("aria-selected", "true");

  // its alternative title finds it (#12 A)
  dialog = await search(page, "Harbour League");
  await expect(dialog.getByRole("option", { name: /^Pocket Tales/ }).first()).toBeVisible({ timeout: 20_000 });
  await page.keyboard.press("Escape");

  // anna reads German titles: the same show is "Taschengeschichten" for her (L5)
  const annaContext = await browser.newContext();
  const anna = await annaContext.newPage();
  await signUp(anna, `langde${Date.now()}`, "Anna");
  expect((await anna.request.put("/api/v1/auth/me/content-language", { data: { content_language: "de" } })).status()).toBe(200);
  expect((await anna.request.post("/api/v1/library", { data: { item_id: id } })).status()).toBe(200);
  await open(anna, `/items/${id}`);
  await expect(anna.getByRole("heading", { level: 1, name: "Taschengeschichten" })).toBeVisible();
  await open(page, `/items/${id}`);
  await expect(page.getByRole("heading", { level: 1, name: SHOW })).toBeVisible();
  await annaContext.close();
});

test("a view's language is asked once and kept; own titles find the show", async ({ page }) => {
  test.setTimeout(150_000);
  await signUp(page, `view${Date.now()}`, "Robin");
  const id = await importShow(page);
  await open(page, `/items/${id}`);

  // Log with a language: the dialog's field (#22)
  await page.getByRole("button", { name: `Watched with...: ${SHOW}` }).click();
  const sheet = page.getByRole("dialog", { name: "Watched S1 E1", exact: true });
  await expect(sheet).toBeVisible();
  // the field waits behind "More" (DEC-567: the dialog opens with when and who)
  await sheet.getByRole("button", { name: /^More/ }).click();
  await sheet.getByLabel("Language").selectOption({ label: "German" });
  await expectNoA11yViolations(page, "log dialog with language");
  await sheet.getByRole("button", { name: "Save" }).click();
  await expect(sheet).toBeHidden();
  await expect(page.getByTestId("item-languages")).toHaveText("Watched in German");
  // the next log starts with it
  const body = await pageOf(page, id);
  expect(body.last_language).toBe("de");
  await open(page, "/history");
  await expect(page.getByText(/, in German$/).first()).toBeVisible();

  // an own "also known as" title, for season 1 (#12 C)
  await open(page, `/items/${id}`);
  const aka = page.getByTestId("own-titles");
  await aka.getByLabel("Your own title").fill("Bay Kids");
  await aka.getByLabel("For season").selectOption("1");
  await aka.getByRole("button", { name: "Add" }).click();
  await expect(aka.getByText("Bay Kids")).toBeVisible();
  await expectNoA11yViolations(page, "own titles");
  const dialog = await search(page, "Bay Kids");
  await expect(dialog.getByRole("option", { name: /^Pocket Tales - Season 1/ })).toBeVisible({ timeout: 20_000 });
  await page.keyboard.press("Escape");
  await aka.getByRole("button", { name: "Remove Bay Kids" }).click();
  await expect(aka.getByText("Bay Kids")).toBeHidden();
});
