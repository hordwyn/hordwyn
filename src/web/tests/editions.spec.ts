import { test, expect, type Page } from "./fixtures";
import { expectNoA11yViolations, hydrated, signUp } from "./helpers";

// Book editions (issue #20, docs/design/book-editions.md), on the worked example: A Court of
// Thorns and Roses, the Collector's Edition (ISBN 978-1-5476-0417-3, Open Library
// OL28352792M, 433 numbered pages where `number_of_pages` says 448). The mock serves the
// synthetic answers of the connectors crate (fixtures/openlibrary/*OL17352669W*,
// isbn-9781547604173-synthetic.json). No other spec reads this work. An ISBN search row is
// that edition and adding it sets it; a title search adds the work without one ("Edition:
// not set - Choose"); the picker lists the readable editions with filters, carries the page
// over by percent ("Continue on page N"), takes an edition by hand and "No specific edition".

const bar = (page: Page) => page.getByTestId("action-bar");
const WORK = "A Court of Thorns and Roses";
const COLLECTORS = "Collector's Edition, Hardcover, Bloomsbury YA 2019, 433 pages";

async function searchRead(page: Page, text: string) {
  await page.keyboard.press("Control+k");
  const dialog = page.getByRole("dialog", { name: "Search" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("radio", { name: "Read" }).click();
  await dialog.getByRole("combobox").fill(text);
  return dialog;
}

test("an ISBN search row is the edition, and adding it sets the edition", async ({ page }) => {
  test.setTimeout(120_000);
  await signUp(page, `ed${Date.now()}`, "Edition Tester");
  const dialog = await searchRead(page, "978-1-5476-0417-3");
  const option = dialog.getByRole("option", { name: `${WORK} - ${COLLECTORS}` });
  await expect(option).toBeVisible({ timeout: 20_000 });
  await option.click();
  await expect(page).toHaveURL(/\?edition=/);
  await hydrated(page);
  await expect(page.getByRole("heading", { level: 1, name: WORK })).toBeVisible();
  await page.getByRole("button", { name: "Want to read" }).click();
  await expect(page.getByTestId("edition-text")).toHaveText(`Edition: ${COLLECTORS}`);
  // the work keeps its first publication; the edition's year stands beside it (Q9)
  await expect(page.getByTestId("edition-years")).toHaveText("First published 2015; this edition 2019");
  // the edition's numbered pages, no estimate (Q5, Q6)
  await expect(bar(page).getByTestId("pages-of")).toHaveText("of 433 pages", { timeout: 20_000 });
  await expectNoA11yViolations(page, "book with an edition");
});

test("a title search adds the work; Choose an edition and continue on the same share of the book", async ({ page }) => {
  test.setTimeout(180_000);
  await signUp(page, `ed${Date.now()}`, "Edition Picker");
  const dialog = await searchRead(page, "thorns roses");
  const option = dialog.getByRole("option", { name: `${WORK} (2015)` });
  await expect(option).toBeVisible({ timeout: 20_000 });
  await option.click();
  await expect(page).toHaveURL(/\/items\/[^?]+$/);
  await hydrated(page);
  await page.getByRole("button", { name: "Want to read" }).click();
  await expect(page.getByTestId("edition-text")).toHaveText("Edition: not set");
  // without an edition the work's median counts, as an estimate
  await expect(bar(page).getByTestId("pages-of")).toHaveText("of 454 pages (estimate)", { timeout: 20_000 });
  const field = bar(page).getByLabel("Current page");
  await field.fill("200");
  await field.press("Enter");
  await expect(page.getByRole("status").filter({ hasText: "Logged: Page 200" })).toBeVisible();
  await expect(page.getByTestId("ip-status")).toHaveText("In progress");

  // the picker: the readable editions, newest first; the audio CD is left out (Q3)
  await page.getByRole("button", { name: "Choose the edition you read" }).click();
  const picker = page.getByRole("dialog", { name: "Which edition do you read?" });
  await expect(picker).toBeVisible();
  const rows = picker.getByTestId("edition-row");
  await expect(rows.filter({ hasText: COLLECTORS })).toBeVisible({ timeout: 20_000 });
  await expect(rows.filter({ hasText: "Hardcover, Bloomsbury 2015, 419 pages" })).toBeVisible();
  await expect(rows.filter({ hasText: "Das Reich der sieben Hoefe" })).toBeVisible();
  await expect(rows.filter({ hasText: "Recorded Books" })).toHaveCount(0);
  await expectNoA11yViolations(page, "edition picker");
  // the filters: format, language, an ISBN or a publisher
  await picker.getByLabel("Format").selectOption("paperback");
  await expect(rows.filter({ hasText: "dtv" })).toBeVisible();
  await expect(rows.filter({ hasText: "Bloomsbury" })).toHaveCount(0);
  await picker.getByLabel("Format").selectOption("");
  await picker.getByLabel("Language").selectOption("ger");
  await expect(rows.filter({ hasText: "Bloomsbury" })).toHaveCount(0);
  await picker.getByLabel("Language").selectOption("");
  await picker.getByLabel("ISBN or publisher").fill("978-1-5476-0417-3");
  await expect(rows).toHaveCount(1);
  await expect(rows.first()).toContainText(COLLECTORS);

  // mid-read: page 200 of the work's 454 is page 191 of the edition's 433 (Q7)
  await rows.first().click();
  await expect(picker.getByTestId("edition-carry-text")).toHaveText("You are on page 200 of 454 (44 %).");
  const carry = picker.getByLabel("Continue on page");
  await expect(carry).toHaveValue("191");
  await expect(picker).toContainText("of 433 pages in the new edition");
  await carry.fill("500");
  await picker.getByRole("button", { name: "Save" }).click();
  await expect(picker.getByText("Enter a page from 1 to 433.")).toBeVisible();
  await carry.fill("191");
  await picker.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("status").filter({ hasText: "Edition saved." })).toBeVisible();
  await expect(picker).toBeHidden();
  await expect(page.getByTestId("edition-text")).toHaveText(`Edition: ${COLLECTORS}`);
  await expect(bar(page).getByTestId("pages-of")).toHaveText("of 433 pages");
  await expect(bar(page).getByLabel("Current page")).toHaveValue("191");

  // an edition by hand; the page stays as it is ("Change without a page")
  await page.getByRole("button", { name: "Change the edition" }).click();
  await expect(picker).toBeVisible();
  await picker.getByRole("button", { name: "Enter by hand" }).click();
  await picker.getByLabel("Format").selectOption("paperback");
  await picker.getByLabel("Publisher").fill("Own Press");
  await picker.getByLabel("Year").fill("2020");
  await picker.getByLabel("Pages").fill("300");
  await picker.getByRole("button", { name: "Save" }).click();
  await expect(picker.getByTestId("edition-carry-text")).toHaveText("You are on page 191 of 433 (44 %).");
  await expect(picker.getByLabel("Continue on page")).toHaveValue("132");
  await picker.getByRole("button", { name: "Change without a page" }).click();
  await expect(page.getByRole("status").filter({ hasText: "Edition saved." })).toBeVisible();
  await expect(page.getByTestId("edition-text")).toHaveText("Edition: Paperback, Own Press 2020, 300 pages");
  await expect(bar(page).getByTestId("pages-of")).toHaveText("of 300 pages");

  // "No specific edition": the work's total again
  await page.getByRole("button", { name: "Change the edition" }).click();
  await expect(picker).toBeVisible();
  await picker.getByRole("button", { name: "No specific edition" }).click();
  await expect(page.getByRole("status").filter({ hasText: "No specific edition" })).toBeVisible();
  await expect(page.getByTestId("edition-text")).toHaveText("Edition: not set");
  await expect(bar(page).getByTestId("pages-of")).toHaveText("of 454 pages (estimate)");

  // the carried-over step read no pages: 200 pages in Stats (Q7)
  await page.goto("/stats");
  await hydrated(page);
  await expect(page.getByTestId("banked-tile-books").locator("dd").first()).toHaveText("200 pages");
});
