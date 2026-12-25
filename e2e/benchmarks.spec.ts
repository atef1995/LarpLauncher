import { expect, test } from "@playwright/test";
import { launchApp } from "./fixtures/app";

// The panel reads portwatchvi.org through the Rust core, so the page must end
// up in one of three honest states: a table for this GPU, "no page for this
// card", or "could not be read". Anything else (blank area, crash) fails.
test("the runners page reports PortWatch VI benchmarks or says why it cannot", async () => {
  const app = await launchApp({
    runners: [
      { id: "larp-nvidia", entry: "series-x.cmd" },
      // Proves the new PortWatch entry is a real, installable runner card.
      { id: "clancy", entry: "Clancy Launcher.exe" },
      { id: "darner", entry: "darner.exe" },
    ],
  });
  try {
    const { page } = app;
    await page.getByRole("button", { name: "Runners", exact: true }).click();

    const table = page.getByRole("columnheader", { name: "1440p RT" });
    // Anything except a resolved state (still spinning) fails the test.
    const reason = page.getByText(/PortWatch VI (could not be read|does not publish a page)/);
    await expect(table.or(reason).first()).toBeVisible({ timeout: 60_000 });

    // The runner added from the PortWatch top 7 is on the page either way.
    // Heading, not text: the panel lists the same names in its table.
    await expect(page.getByRole("heading", { name: "Clancy", exact: true })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Darner", exact: true })).toBeVisible();

    if (await table.isVisible()) {
      // The site always lists at least a handful of builds for a covered card.
      await expect(page.locator("tbody tr")).not.toHaveCount(0);
      await expect(page.getByText(/on PortWatch VI/)).toBeVisible();
    }
  } finally {
    await app.close();
  }
});
