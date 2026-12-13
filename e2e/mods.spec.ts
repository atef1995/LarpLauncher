import { expect, test } from "@playwright/test";
import fs from "node:fs";
import path from "node:path";
import { launchApp } from "./fixtures/app";

test("the mods browser lists the catalogue, filters by search and switches sort", async () => {
  const app = await launchApp();
  try {
    const { page } = app;

    // No runner yet: the page states the prerequisite instead of showing a grid.
    await page.getByRole("button", { name: "Mods", exact: true }).click();
    await expect(page.getByRole("heading", { name: "Mods" })).toBeVisible();
    await expect(page.getByText("Install a runner before browsing mods.")).toBeVisible();

    // A runner install is just its entry point on disk (bootstrap, no state.json).
    // `app.home` is already the launcher's data root under LARP_HOME.
    const runnerDir = path.join(app.home, "runners", "larp-nvidia");
    fs.mkdirSync(runnerDir, { recursive: true });
    fs.writeFileSync(path.join(runnerDir, "series-x.cmd"), "@echo off\r\n");
    await page.reload();

    await page.getByRole("button", { name: "Mods", exact: true }).click();
    const cards = page.locator("article[data-mod-id]");
    await expect(cards.first()).toBeVisible({ timeout: 30_000 });
    const total = await cards.count();
    expect(total).toBeGreaterThan(0);

    // Search narrows the grid locally, without a backend round trip.
    await page.getByLabel("Search mods").fill("zzz-nothing-matches");
    await expect(page.getByText("No mod matches that search.")).toBeVisible();
    await page.getByLabel("Search mods").fill("");
    await expect(cards).toHaveCount(total);

    // Every sort tab keeps the whole catalogue (stats are empty under LARP_E2E,
    // so ordering falls back to the alphabetical pre-sort).
    for (const tab of ["Newest", "A–Z", "Most popular"]) {
      await page.getByRole("tab", { name: tab }).click();
      await expect(cards).toHaveCount(total);
    }
    await page.getByRole("tab", { name: "A–Z" }).click();
    const names = await cards.locator("h3").allInnerTexts();
    const alphabetically = [...names].sort((a, b) => {
      const left = a.toLowerCase();
      const right = b.toLowerCase();
      return left < right ? -1 : left > right ? 1 : 0;
    });
    expect(names).toEqual(alphabetically);
  } finally {
    await app.close();
  }
});