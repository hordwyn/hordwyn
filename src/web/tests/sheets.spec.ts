import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test, expect, type Browser, type Page } from "./fixtures";
import { expectNoA11yViolations, hydrated, PASSWORD, signUp } from "./helpers";

// Score sheets (1.2.0, package I, #28; DEC-976..982): a sheet is built on its page (the
// example file's grid with modules and a formula, given as JSON, then named in the form), the
// preview computes as the server does; a co-op play is scored with it in the play dialog and
// the total lands in the Plays tab with the records per category; the play reaches a linked
// person with the sheet and the stored total. Own accounts and an own game; neutral labels.

type Member = { page: Page; id: string; close: () => Promise<void> };

async function member(browser: Browser, username: string, display: string): Promise<Member> {
  const context = await browser.newContext();
  const page = await context.newPage();
  const r = await page.request.post("/api/v1/auth/sign-up", {
    data: { username, display_name: display, password: PASSWORD },
  });
  expect(r.status(), await r.text()).toBe(201);
  return { page, id: (await r.json()).user.id, close: () => context.close() };
}

const GRID: Record<string, string> = {
  "Goals Red": "30",
  "Goals Yellow": "25",
  "Goals Green": "20",
  "Goals Blue": "13",
  "Goals Grey": "10",
  "Flags Red": "12",
  "Flags Yellow": "9",
  "Flags Green": "6",
  "Longest Blue": "14",
  "Longest Grey": "10",
};

test("a sheet is built, scores a co-op play, counts on the Plays tab and reaches a linked person", async ({ page, browser }) => {
  test.setTimeout(240_000);
  const n = Date.now();
  const anna = await member(browser, `sheetanna${n}`, "Anna Sheet");
  await signUp(page, `sheetrobin${n}`, "Robin Sheet");
  // robin's entry "Anna" is anna's account (she accepts, adding robin back)
  const entry = await (await page.request.post("/api/v1/companions", { data: { name: "Anna" } })).json();
  expect((await page.request.post(`/api/v1/companions/${entry.id}/link-requests`, { data: { username: `sheetanna${n}` } })).status()).toBe(201);
  const reqs = await (await anna.page.request.get("/api/v1/link-requests")).json();
  expect((await anna.page.request.post(`/api/v1/link-requests/${reqs[reqs.length - 1].id}/accept`, { data: { add_to_people: true } })).status()).toBe(200);
  const game = await (await page.request.post("/api/v1/items", { data: { kind: "board_game", title: `Tile table ${n}`, year: 2023 } })).json();

  // the builder: the example's definition as JSON, the name changed in the form
  await page.goto(`/sheets/new?item=${game.id}`);
  await hydrated(page);
  await expect(page.getByRole("heading", { level: 1, name: "New score sheet" })).toBeVisible();
  const file = JSON.parse(readFileSync(join(__dirname, "../../../docs/modules/ROOT/attachments/score-sheet-example.json"), "utf8"));
  const builder = page.getByTestId("sheet-builder");
  await builder.getByText("The sheet as JSON").click();
  await builder.getByTestId("sb-json").fill(JSON.stringify(file.sheet));
  await builder.getByTestId("sb-json-apply").click();
  await builder.getByLabel("Name").first().fill(`Tile sheet ${n}`);
  // the preview computes as the server will: 98 + 51 = 149
  const preview = builder.getByTestId("sb-preview");
  for (const [label, value] of Object.entries(GRID)) {
    await preview.getByLabel(label, { exact: true }).fill(value);
  }
  await expect(preview.getByTestId("se-row-sum-table-goals")).toHaveText("98");
  await expect(preview.getByTestId("se-row-sum-table-flags")).toHaveText("27");
  await expect(preview.getByTestId("se-out-table-sum_flags")).toHaveText("51");
  await expect(preview.getByTestId("sheet-totals")).toHaveText("Total: 149");
  // a gated module with a formula: length 9 gives 7 more
  await preview.getByLabel("Extra D").check();
  await preview.getByLabel("Line length").fill("9");
  await expect(preview.getByTestId("se-out-table-line_points")).toHaveText("7");
  await expect(preview.getByTestId("sheet-totals")).toHaveText("Total: 156");
  // making a sheet needs the CC0 agreement
  await expect(builder.getByTestId("sb-save")).toBeDisabled();
  await builder.getByLabel(/I wrote this sheet myself/).check();
  await expectNoA11yViolations(page, "sheet builder");
  await builder.getByTestId("sb-save").click();
  await expect(builder.getByText("Saved as version 1.")).toBeVisible();

  // the play dialog with the sheet: the total of the table is everybody's score
  await page.goto(`/items/${game.id}`);
  await hydrated(page);
  await page.getByRole("button", { name: "Want to play" }).click();
  await page.getByTestId("action-bar").getByRole("button", { name: "Log a play" }).click();
  const sheet = page.getByRole("dialog", { name: "Log a play" });
  await expect(sheet).toBeVisible();
  const people = sheet.getByRole("combobox", { name: "Add a person" });
  await people.fill("Anna");
  await people.press("Enter");
  await sheet.getByLabel("Score sheet").selectOption({ label: `Tile sheet ${n}` });
  await expect(sheet.getByTestId("sheet-entry")).toBeVisible();
  for (const [label, value] of Object.entries(GRID)) {
    await sheet.getByLabel(label, { exact: true }).fill(value);
  }
  await expect(sheet.getByTestId("sheet-totals")).toHaveText("Total: 149");
  await sheet.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("status").filter({ hasText: "Logged: Play" })).toBeVisible();

  // the Plays tab: the scores, and the records with the sheet
  await page.getByRole("tab", { name: "Plays" }).click();
  const plays = page.getByTestId("ip-plays");
  await expect(plays).toContainText("You 149, Anna 149");
  const records = page.getByTestId("ip-sheet-records");
  await expect(records).toContainText(`Records with Tile sheet ${n}`);
  await expect(records.getByRole("row").filter({ hasText: "Goals Red (best (highest))" })).toContainText("30");
  await expect(records.getByRole("row").filter({ hasText: "Total" }).filter({ hasNotText: "(" })).toContainText("149");
  await expect(page.getByTestId("ip-sheet-list")).toContainText(`Tile sheet ${n}`);

  // the linked person has her copy with the sheet and the stored total
  await expect
    .poll(async () => {
      const p = await (await anna.page.request.get(`/api/v1/items/${game.id}/page`)).json();
      return p.plays?.[0]?.sheet?.scored?.table?.total ?? null;
    }, { timeout: 20_000 })
    .toBe(149);
  const hers = await (await anna.page.request.get(`/api/v1/items/${game.id}/page`)).json();
  expect(hers.plays[0].participants.find((x: { is_me: boolean }) => x.is_me).score).toBe(149);
  // she may open the sheet but not change it; she can make her own version
  await anna.page.goto(`/sheets/${hers.plays[0].sheet.sheet_id}`);
  await hydrated(anna.page);
  await expect(anna.page.getByTestId("sheet-about")).toContainText("Made by Robin Sheet");
  await expect(anna.page.getByTestId("sheet-builder")).toHaveCount(0);
  await expect(anna.page.getByTestId("sheet-copy")).toBeDisabled();
  await anna.close();
});

// Part 2 (DEC-978, DEC-983, DEC-984): a campaign sheet of generic blocks; the steps of three plays
// of one step each, placed on the track by clicks, reach the first station, which unlocks a module and ticks a checklist item; the campaign page
// shows it and the play dialog fills in the next game number and the unlocked module.
test("a campaign moves a station per ladder and fills in the next play", async ({ page }) => {
  test.setTimeout(180_000);
  const n = Date.now();
  await signUp(page, `camprobin${n}`, "Robin Camp");
  const post = async (path: string, data: object) => {
    const r = await page.request.post(`/api/v1${path}`, { data });
    expect(r.status(), await r.text()).toBeLessThan(300);
    return r.json();
  };
  const game = await post("/items", { kind: "board_game", title: `Camp table ${n}`, year: 2023 });
  const anna = await post("/companions", { name: "Anna" });
  const group = await post("/game-groups", { name: `Weekend ${n}`, members: [anna.id] });
  const perGame = await post("/score-sheets", {
    item_id: game.id,
    cc0: true,
    definition: {
      default_language: "en",
      name: { en: `Per game ${n}` },
      result: { winner: "none", coop: true },
      modules: [{ key: "extra", label: { en: "Extra" } }],
      fields: [
        { key: "score", label: { en: "Points" }, type: "number", scope: "table" },
        { key: "bonus", label: { en: "Bonus" }, type: "count", points: 2, scope: "table", module: "extra" },
      ],
    },
  });
  const run = await post("/score-sheets", {
    item_id: game.id,
    cc0: true,
    definition: {
      kind: "campaign",
      default_language: "en",
      name: { en: `Long run ${n}` },
      campaign: {
        ladder: { rows: [{ at: 0, label: { en: "0-99" }, steps: 1 }, { at: 140, label: { en: "140" }, steps: 4 }] },
        track: {
          start: "start",
          stations: [
            { key: "start", label: { en: "Start" } },
            { key: "first", label: { en: "First box" }, unlocks: [{ type: "module", key: "extra" }, { type: "item", key: "i1" }] },
          ],
          paths: [{ from: "start", to: "first", steps: 3 }],
        },
        checklist: [{ key: "g1", label: { en: "Group one" }, items: [{ key: "i1", label: { en: "Item one" } }] }],
      },
    },
  });
  const campaign = await post("/campaigns", {
    sheet_id: run.summary.id,
    game_sheet_id: perGame.summary.id,
    group_id: group.id,
    name: `Our run ${n}`,
    started_on: "2026-01-01",
  });
  const companions = await (await page.request.get("/api/v1/companions")).json();
  const me = companions.find((c: { is_self: boolean }) => c.is_self).id;
  for (let day = 1; day <= 3; day++) {
    await post(`/items/${game.id}/plays`, {
      started_at: `2026-03-0${day}T20:00:00Z`,
      players: [{ companion_id: me }, { companion_id: anna.id }],
      game_group_id: group.id,
      sheet: { sheet_id: perGame.summary.id, version: 1, inputs: { table: { score: 20 + day } } },
    });
  }

  await page.goto(`/campaigns/${campaign.id}`);
  await hydrated(page);
  await expect(page.getByRole("heading", { level: 1, name: `Our run ${n}` })).toBeVisible();
  // the group places its steps: one per play, clicked on the track
  await expect(page.getByTestId("campaign-open")).toContainText("Play no. 1 has 1 steps to place");
  for (let step = 1; step <= 3; step++) {
    await page.getByRole("button", { name: `Start - First box, step ${step}`, exact: true }).click();
    await expect(page.getByRole("button", { name: `Start - First box, step ${step}`, exact: true })).toHaveAttribute("aria-pressed", "true");
  }
  await expect(page.getByTestId("campaign-open")).toHaveCount(0);
  await expect(page.getByTestId("campaign-reached")).toContainText("First box: reached in play 3");
  await expect(page.getByTestId("campaign-checklist").getByLabel("Item one")).toBeChecked();
  await expect(page.getByTestId("campaign-ladder").getByRole("row").filter({ hasText: "0-99" })).toContainText("1, 2, 3");
  await expect(page.getByTestId("campaign-plays")).toContainText("No. 3");
  await expectNoA11yViolations(page, "campaign page");

  // the next play of the group with the sheet: game no. 4, the unlocked module ticked
  await page.goto(`/items/${game.id}`);
  await hydrated(page);
  await page.getByTestId("action-bar").getByRole("button", { name: "Log a play" }).click();
  const sheet = page.getByRole("dialog", { name: "Log a play" });
  await expect(sheet).toBeVisible();
  await sheet.getByTestId("play-groups").getByRole("button", { name: `Weekend ${n}` }).click();
  await sheet.getByLabel("Score sheet").selectOption({ label: `Per game ${n}` });
  await expect(sheet.getByLabel("Game no.")).toHaveValue("4");
  await expect(sheet.getByLabel("Extra")).toBeChecked();
  await sheet.getByLabel("Points").fill("10");
  await sheet.getByLabel("Bonus").fill("3");
  await expect(sheet.getByTestId("sheet-totals")).toHaveText("Total: 16");
  await sheet.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("status").filter({ hasText: "Logged: Play" })).toBeVisible();
  await page.getByRole("tab", { name: "Plays" }).click();
  await expect(page.getByTestId("ip-campaign-list")).toContainText(`Our run ${n}`);
  await expect(page.getByTestId("ip-campaign-list")).toContainText("4 plays");
});
