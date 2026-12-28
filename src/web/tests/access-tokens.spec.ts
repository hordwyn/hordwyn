import { test, expect, request as newRequest } from "./fixtures";
import { expectNoA11yViolations, expectReflow, hydrated, signUp } from "./helpers";

// Settings > Integrations, "Access tokens" (#38): a read-only token made (the sign-up's
// proof is fresh), its value shown once, used as `Authorization: Bearer` from a client
// without the browser's cookies (own lists only, no writes, no account routes), its row
// with "last used", revoked; axe and reflow at 360 px.

const PAGE = "/settings/integrations";

test("access tokens: make one, see it once, use it, revoke it", async ({ page, baseURL }) => {
  test.setTimeout(90_000);
  const user = `pat${Date.now()}`;
  await signUp(page, user);
  // a list of this person, to read with the token
  let r = await page.request.post("/api/v1/lists", { data: { name: "Token list" } });
  expect(r.status()).toBe(201);
  await page.goto(PAGE);
  await hydrated(page);
  const card = page.getByTestId("access-tokens");
  await expect(card.getByRole("heading", { level: 2, name: "Access tokens" })).toBeVisible();

  await card.getByLabel("Token name").fill("Home dashboard");
  await card.getByRole("button", { name: "Make a token" }).click();
  const value = card.getByLabel("Token", { exact: true });
  await expect(value).toHaveValue(/^pat_[A-Za-z0-9_-]{43}$/);
  const token = await value.inputValue();
  await expect(card).toContainText("Shown once.");
  const list = card.getByTestId("at-list");
  await expect(list).toContainText("Home dashboard");
  await expect(list).toContainText("Read only");
  await expect(list).toContainText("not used yet");
  await expect(list).toContainText(`${token.slice(0, 8)}...`);
  await expectNoA11yViolations(page, "access tokens");
  await expectReflow(page, "access tokens");

  // a client of its own: no cookies, only the token
  const client = await newRequest.newContext({
    baseURL,
    extraHTTPHeaders: { authorization: `Bearer ${token}` },
  });
  r = await client.get("/api/v1/lists");
  expect(r.status()).toBe(200);
  expect((await r.json()).map((l: { name: string }) => l.name)).toEqual(["Token list"]);
  r = await client.post("/api/v1/lists", { data: { name: "Nope" } });
  expect(r.status()).toBe(403);
  expect((await r.json()).code).toBe("token_read_only");
  r = await client.get("/api/v1/access-tokens");
  expect(r.status()).toBe(403);
  expect((await r.json()).code).toBe("token_not_allowed");

  // the row says it was used (after a reload: the list is read again)
  await page.reload();
  await hydrated(page);
  await expect(card.getByTestId("at-list")).toContainText("last used");
  await expect(card.getByLabel("Token", { exact: true })).toHaveCount(0);

  await card.getByTestId("at-list").getByRole("button", { name: "Revoke" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Revoke" }).click();
  await expect(card.getByTestId("at-list")).toHaveCount(0);
  r = await client.get("/api/v1/lists");
  expect(r.status()).toBe(401);
  await client.dispose();
});
