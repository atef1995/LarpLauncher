import { expect, test } from "@playwright/test";
import fs from "node:fs";
import path from "node:path";
import { launchApp } from "./fixtures/app";

// The update check itself needs GitHub; the fixture variable feeds plan_updates
// so the banner, the version badge and the buttons can be exercised offline.
const UPDATES = [
  {
    id: "kerosene",
    name: "Kerosene",
    role: "mod",
    installedTag: "v1.4.0",
    latestTag: "v1.5.0",
    needsReinstall: false,
  },
  {
    id: "palmline",
    name: "Palmline",
    role: "mod",
    installedTag: "v0.9.0",
    latestTag: "v0.9.0",
    needsReinstall: true,
  },
];

test("installed mods show their updates and the bulk action", async () => {
  test.setTimeout(240_000);
  const app = await launchApp({
    env: { LARP_E2E_MOD_UPDATES: JSON.stringify(UPDATES) },
  });
  try {
    const { page, home } = app;
    // A runner install is just its entry file on disk.
    const runnerDir = path.join(home, "runners", "larp-nvidia");
    fs.mkdirSync(runnerDir, { recursive: true });
    fs.writeFileSync(path.join(runnerDir, "series-x.cmd"), "@echo off\r\n");

    await page.reload();
    await page.getByRole("button", { name: "Mods", exact: true }).click();

    // Bulk banner names both entries and offers one click.
    await expect(page.getByText("2 mod updates available")).toBeVisible({ timeout: 30_000 });
    await expect(page.getByText(/Kerosene v1\.4\.0 → v1\.5\.0/)).toBeVisible();
    await expect(page.getByRole("button", { name: "Update all" })).toBeVisible();

    // The card itself carries the version jump.
    const kerosene = page.locator('article[data-mod-id="kerosene"]');
    await expect(kerosene.getByText("v1.4.0 → v1.5.0")).toBeVisible();
  } finally {
    await app.close();
  }
});
