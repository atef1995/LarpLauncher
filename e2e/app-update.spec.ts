import { expect, test } from "@playwright/test";
import { launchApp } from "./fixtures/app";

// LARP_APP_UPDATE_FIXTURE stands in for the GitHub release the launcher would
// otherwise ask about, so the badge is covered without publishing anything.
test("a newer release shows an update badge in the sidebar", async () => {
  const app = await launchApp({ env: { LARP_APP_UPDATE_FIXTURE: "v9.9.9" } });
  try {
    const badge = app.page.getByRole("button", { name: /Update v9\.9\.9/ });
    await expect(badge).toBeVisible({ timeout: 20_000 });
    await expect(badge).toHaveAttribute("title", "Fixture release");
    await expect(app.page.getByRole("button", { name: /Update v9\.9\.9/ })).toContainText(
      "Download the new installer",
    );
  } finally {
    await app.close();
  }
});

test("the running version shows no badge", async () => {
  const app = await launchApp({ env: { LARP_APP_UPDATE_FIXTURE: "v0.0.1" } });
  try {
    // The sidebar renders the version from bootstrap, not a hardcoded string.
    await expect(app.page.getByText(/^v\d+\.\d+\.\d+$/)).toBeVisible({ timeout: 20_000 });
    await expect(app.page.getByRole("button", { name: /^Update v/ })).toHaveCount(0);
  } finally {
    await app.close();
  }
});