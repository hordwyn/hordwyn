import { test, expect } from "./fixtures";
import { ADMIN, expectNoA11yViolations, hydrated, signIn } from "./helpers";

// #34 the task executor: an admin runs a dry run on Admin > Tasks, the run page shows it done
// with its count, the apply asks for the dry run's number (a task that deletes), runs, and
// both runs are in the list and the audit log. One run at a time on the instance: only this
// spec starts tasks, and its steps run in one test.

test("an admin runs a dry run, then applies it after typing its number", async ({ page }) => {
  test.setTimeout(120_000);
  await signIn(page, ADMIN);
  await page.goto("/admin/tasks");
  await hydrated(page);
  await expect(page.getByRole("heading", { level: 1, name: "Tasks" })).toBeVisible();
  await expect(page.getByTestId("task-card")).toHaveCount(7);
  const card = page.locator('[data-testid="task-card"][data-task="orphaned_sessions"]');
  await expect(card.getByRole("heading", { name: "Orphaned sessions" })).toBeVisible();
  await expect(card).toContainText("cli sessions orphaned");
  await expectNoA11yViolations(page, "tasks");

  // the dry run: its run page reads itself again until it is done
  await card.getByRole("button", { name: "Dry run of Orphaned sessions" }).click();
  await expect(page).toHaveURL(/\/admin\/tasks\/[0-9a-f-]{36}$/);
  const dry = page.url();
  await hydrated(page);
  const run = page.getByTestId("task-run");
  await expect(run).toHaveAttribute("data-state", "done", { timeout: 30_000 });
  await expect(page.getByTestId("task-report")).toContainText("nothing to do");
  await expect(page.getByTestId("task-counts")).toContainText("Sessions");
  await expectNoA11yViolations(page, "dry run");

  // the apply: the dialog wants the dry run's number before it lets it run
  await page.getByRole("button", { name: "Apply", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Apply the task?" });
  await expect(dialog).toContainText("Type 0 to confirm");
  const go = dialog.getByRole("button", { name: "Apply", exact: true });
  await dialog.getByLabel("Number from the dry run").fill("7");
  await expect(go).toBeDisabled();
  await dialog.getByLabel("Number from the dry run").fill("0");
  await go.click();
  await expect(page).not.toHaveURL(dry);
  await expect(page).toHaveURL(/\/admin\/tasks\/[0-9a-f-]{36}$/);
  await hydrated(page);
  await expect(page.getByTestId("task-run")).toHaveAttribute("data-state", "done", { timeout: 30_000 });
  await expect(page.getByTestId("task-run").getByText("Apply", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Apply", exact: true })).toHaveCount(0);

  // the list and the audit log
  await page.getByRole("link", { name: "All tasks" }).click();
  await hydrated(page);
  await expect(page.getByTestId("task-run-row").first()).toContainText("Orphaned sessions (Apply)");
  await expect(card).toContainText("Last: Apply by e2eadmin");
  await page.goto("/admin/audit?action=task.finished");
  await hydrated(page);
  await expect(page.getByTestId("audit-row").filter({ hasText: "Task finished" }).first()).toBeVisible();
});
