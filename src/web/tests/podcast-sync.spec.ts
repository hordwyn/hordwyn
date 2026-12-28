import { test, expect } from "./fixtures";
import { expectNoA11yViolations, expectReflow, hydrated, signUp } from "./helpers";

// Settings > Integrations, "Podcast sync (AntennaPod)" (#37): the server address and user
// name to enter, a device password shown once, AntennaPod's calls in the gpodder.net shape
// signing in with it (and never with the account password), a feed no podcast is found for
// waiting with Find it and Ignore, revoking the password; axe and reflow at 360 px. The test
// instance has no Podcast Index key, so every feed waits for the person.

const PAGE = "/settings/integrations";

test("the podcast sync card: device password, AntennaPod's calls, waiting feed, revoke", async ({ page }) => {
  test.setTimeout(90_000);
  const user = `pod${Date.now()}`;
  await signUp(page, user);
  await page.goto(PAGE);
  await hydrated(page);
  const card = page.getByTestId("podcast-sync");
  await expect(card.getByRole("heading", { level: 2, name: "Podcast sync (AntennaPod)" })).toBeVisible();
  await expect(card.getByLabel("User name")).toHaveValue(user);
  await expect(card.getByLabel("Server", { exact: true })).toHaveValue(/^http/);

  await card.getByLabel("Device name").fill("Pixel");
  await card.getByRole("button", { name: "Make a device password" }).click();
  const key = card.getByLabel("Device password", { exact: true });
  await expect(key).toHaveValue(/^[a-z0-9]{5}(-[a-z0-9]{5}){3}$/);
  const password = await key.inputValue();
  await expect(card).toContainText("Shown once.");
  await expect(card.getByTestId("ps-passwords")).toContainText("Pixel");
  await expect(card.getByTestId("ps-passwords")).toContainText("Not used yet");
  await expectNoA11yViolations(page, "podcast sync");
  await expectReflow(page, "podcast sync");

  // AntennaPod: login, its device, a subscription (HTTP Basic, the docs' shapes)
  const basic = (pass: string) => `Basic ${Buffer.from(`${user}:${pass}`).toString("base64")}`;
  const auth = { authorization: basic(password) };
  let r = await page.request.post(`/api/2/auth/${user}/login.json`, { headers: auth });
  expect(r.status()).toBe(200);
  expect(r.headers()["set-cookie"]).toContain("sessionid=");
  r = await page.request.post(`/api/2/auth/${user}/login.json`, {
    headers: { authorization: basic("correct horse battery") },
  });
  expect(r.status()).toBe(401);
  r = await page.request.post(`/api/2/devices/${user}/pixel.json`, {
    headers: auth, data: { caption: "AntennaPod on Pixel", type: "mobile" },
  });
  expect(r.status()).toBe(200);
  r = await page.request.post(`/api/2/subscriptions/${user}/pixel.json`, {
    headers: auth, data: { add: ["https://feeds.example.org/e2e-unknown.xml"], remove: [] },
  });
  expect(r.status()).toBe(200);
  expect(typeof (await r.json()).timestamp).toBe("number");

  // the job matched nothing (no podcast source on the test instance): the feed waits
  const feeds = card.getByTestId("ps-waiting-feeds");
  await expect(feeds).toContainText("https://feeds.example.org/e2e-unknown.xml", { timeout: 30_000 });
  await expect(card.getByTestId("ps-devices")).toContainText("AntennaPod on Pixel");
  await expect(card.getByTestId("ps-counts")).toContainText("1 subscriptions, 0 matched");
  await expect(feeds.getByRole("button", { name: "Find a match" })).toBeVisible();
  await feeds.getByRole("button", { name: "Ignore" }).click();
  await expect(card.getByTestId("ps-waiting-feeds")).toHaveCount(0);

  // revoking signs AntennaPod out
  await card.getByTestId("ps-passwords").getByRole("button", { name: "Revoke" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Revoke" }).click();
  await expect(card.getByTestId("ps-passwords")).toHaveCount(0);
  r = await page.request.get(`/api/2/devices/${user}.json`, { headers: auth });
  expect(r.status()).toBe(401);
});
