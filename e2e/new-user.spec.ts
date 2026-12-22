import { expect, test, type Page } from "@playwright/test";
import fs from "node:fs";
import path from "node:path";
import { launchApp, makeCommunityInstall, makeVodkaInstall, type TestApp } from "./fixtures/app";

/** Fills the Game tab the way a fresh user would and waits for autosave. */
async function configureGame(app: TestApp) {
  await app.page.getByRole("button", { name: "Settings", exact: true }).click();
  await app.page.getByLabel("Game folder", { exact: true }).fill(app.gameDir);
  await app.page
    .getByLabel("Game executable", { exact: true })
    .fill(path.join(app.gameDir, "game_scarlett_master.exe"));
  await expect(app.page.getByText("Saved", { exact: true })).toBeVisible({ timeout: 15_000 });
}

/** Settings is remounted so its install scan picks up the saved game folder. */
async function openStorage(app: TestApp) {
  await app.page.getByRole("button", { name: "Runners", exact: true }).click();
  await app.page.getByRole("button", { name: "Settings", exact: true }).click();
  await app.page.getByRole("tab", { name: "Storage" }).click();
}

async function adopt(app: TestApp, folderName: string) {
  const row = app.page
    .locator("div")
    .filter({ hasText: folderName })
    .filter({ has: app.page.getByRole("button", { name: "Use", exact: true }) })
    .last();
  await row.getByRole("button", { name: "Use", exact: true }).click();
  await app.page.getByRole("button", { name: "Use this folder" }).click();
  await expect(app.page.getByRole("button", { name: "Use this folder" })).toBeHidden();
}

test("a brand-new user gets the Driver.js guided tour", async () => {
  const app = await launchApp({ dismissOnboarding: false });
  try {
    const { page } = app;
    const popover = page.locator(".driver-popover");
    await expect(popover).toBeVisible();
    await expect(popover).toContainText("Welcome to Larp Launcher");

    for (let step = 0; step < 20; step++) {
      if (await popover.getByRole("button", { name: "Start playing" }).count()) break;
      await popover.getByRole("button", { name: "Next" }).click();
    }
    await expect(popover).toContainText("That's the tour");
    await popover.getByRole("button", { name: "Start playing" }).click();
    await expect(popover).toBeHidden();

    const configPath = path.join(app.home, "config.json");
    for (let attempt = 0; attempt < 40 && !fs.existsSync(configPath); attempt++) {
      await page.waitForTimeout(150);
    }
    const config = JSON.parse(fs.readFileSync(configPath, "utf8"));
    expect(config.onboardingDone).toBe(true);
  } finally {
    await app.close();
  }
});

test("a new user configures the game, adopts an existing install and autosaves settings", async () => {
  const app = await launchApp();
  try {
    const { page } = app;
    await expect(page.getByRole("heading", { name: "Ready when you are" })).toBeVisible();

    await configureGame(app);
    expect(fs.existsSync(path.join(app.home, "config.json"))).toBe(true);
    const config = JSON.parse(fs.readFileSync(path.join(app.home, "config.json"), "utf8"));
    expect(config.gameDir).toBe(app.gameDir);

    makeCommunityInstall(app.gameDir);
    await openStorage(app);

    await expect(page.getByText("CNF-Test").first()).toBeVisible({ timeout: 30_000 });
    await adopt(app, "CNF-Test");

    await page.getByRole("button", { name: "Runners", exact: true }).click();
    const card = page.locator("article").filter({ hasText: "LarpCity (NVIDIA)" });
    await expect(card.getByText("Ready", { exact: true })).toBeVisible();
    await expect(card.getByText("in place")).toBeVisible();

    const record = JSON.parse(fs.readFileSync(path.join(app.home, "state.json"), "utf8"));
    expect(record["larp-nvidia"].source).toBe("adopted");
    expect(record["larp-nvidia"].exeRel).toBe("series-x.cmd");
  } finally {
    await app.close();
  }
});

test("a runner that exits non-zero opens the crash dialog with real advice", async () => {
  const app = await launchApp();
  try {
    const { page } = app;
    await configureGame(app);
    makeCommunityInstall(app.gameDir, "CNF-Test", 1);
    await openStorage(app);
    await adopt(app, "CNF-Test");

    await page.getByRole("button", { name: "Runners", exact: true }).click();
    const card = page.locator("article").filter({ hasText: "LarpCity (NVIDIA)" });
    await card.getByRole("button", { name: "Play", exact: true }).click();

    const crash = page.getByRole("dialog").filter({ hasText: "crashed" });
    await expect(crash).toBeVisible({ timeout: 60_000 });
    await expect(crash).toContainText("Runner exited with code 1");
    await expect(crash).toContainText("Read the last lines of the log");
    await crash.getByRole("button", { name: "Close", exact: true }).last().click();
    await expect(crash).toBeHidden();

    // The launcher writes a report the user can attach to a bug report.
    const logs = path.join(app.home, "logs");
    expect(fs.readdirSync(logs).some((name) => name.startsWith("crash-"))).toBe(true);
  } finally {
    await app.close();
  }
});

test("the runner settings editor reads and rewrites options.ini", async () => {
  const app = await launchApp();
  try {
    const { page } = app;
    await configureGame(app);
    const dir = makeCommunityInstall(app.gameDir);
    await openStorage(app);
    await adopt(app, "CNF-Test");

    await page.getByRole("button", { name: "Runners", exact: true }).click();
    const card = page.locator("article").filter({ hasText: "LarpCity (NVIDIA)" });
    await card.getByRole("button", { name: "More actions" }).click();
    await page.getByRole("menuitem", { name: "Settings…" }).click();

    const dialog = page.getByRole("dialog").filter({ hasText: "Settings" });
    const frameRate = dialog.locator("select").first();
    await expect(frameRate).toBeVisible();
    await frameRate.selectOption("30");
    await dialog.getByRole("button", { name: "Save" }).click();
    await expect(dialog).toBeHidden();

    expect(fs.readFileSync(path.join(dir, "options.ini"), "utf8")).toContain("frame_rate = 30");
  } finally {
    await app.close();
  }
});

test("moving the data folder carries config, records and logs and leaves a pointer", async () => {
  const app = await launchApp();
  try {
    const { page } = app;
    await configureGame(app);
    makeCommunityInstall(app.gameDir);
    await openStorage(app);
    await adopt(app, "CNF-Test");

    const target = path.join(app.root, "moved-data");
    fs.mkdirSync(target, { recursive: true });
    await page.getByRole("tab", { name: "Storage" }).click();
    await page.getByRole("button", { name: /Move/ }).first().click();
    const dialog = page.getByRole("dialog").filter({ hasText: "Move launcher data" });
    await dialog.getByPlaceholder("D:\\LarpLauncherData").fill(target);
    await dialog.getByPlaceholder("D:\\LarpLauncherData").press("Tab");
    await expect(dialog.getByText("Free space")).toBeVisible();
    await dialog.getByRole("button", { name: "Move here" }).click();
    await expect(dialog).toBeHidden({ timeout: 60_000 });

    expect(fs.existsSync(path.join(target, "config.json"))).toBe(true);
    expect(fs.existsSync(path.join(target, "state.json"))).toBe(true);
    expect(fs.existsSync(path.join(target, "logs"))).toBe(true);
    const pointer = JSON.parse(fs.readFileSync(path.join(app.home, "location.json"), "utf8"));
    expect(path.resolve(pointer.root)).toBe(path.resolve(target));
  } finally {
    await app.close();
  }
});

test("shared saves link LarpCity and VODKA folders and keep a backup", async () => {
  const app = await launchApp();
  try {
    const { page } = app;
    await configureGame(app);
    const larp = makeCommunityInstall(app.gameDir);
    const vodka = makeVodkaInstall(app.gameDir);
    // VODKA already has a save of its own, so linking must back it up first.
    fs.mkdirSync(path.join(vodka, "data", "7952987A", "saves"), { recursive: true });
    fs.writeFileSync(path.join(vodka, "data", "7952987A", "saves", "slot1"), "vodka-save");
    await openStorage(app);
    await adopt(app, "CNF-Test");
    await adopt(app, "Vodka");

    await page.getByRole("tab", { name: "Advanced" }).click();
    await page.getByRole("button", { name: "Link runners together" }).click();
    await expect(page.getByText("Linked", { exact: true })).toBeVisible({ timeout: 30_000 });

    expect(fs.existsSync(path.join(larp, "data", "7952987A"))).toBe(true);
    // VODKA's data\7952987A is now a junction into LarpCity's folder.
    expect(fs.lstatSync(path.join(vodka, "data", "7952987A")).isSymbolicLink()).toBe(true);

    const backups = path.join(app.home, "backups");
    const stamped = fs.readdirSync(backups).find((name) => name.startsWith("shared-saves-"));
    expect(stamped).toBeTruthy();
    // VODKA's own save was copied to that backup before the folder was linked.
    expect(
      fs.readFileSync(path.join(backups, stamped!, "vodka-data", "saves", "slot1"), "utf8"),
    ).toBe("vodka-save");
  } finally {
    await app.close();
  }
});

test("the install dialog remembers a destination and can be cancelled", async () => {
  const app = await launchApp();
  try {
    const { page } = app;
    await configureGame(app);
    await page.getByRole("button", { name: "Runners", exact: true }).click();

    const vodkaCard = page.locator("article").filter({ hasText: "VODKA" });
    await vodkaCard.getByRole("button", { name: "Install", exact: true }).click();

    const dialog = page.getByRole("dialog").filter({ hasText: "Install VODKA" });
    await expect(dialog).toBeVisible();
    const input = dialog.getByLabel("Destination folder");
    await expect(input).toHaveValue(path.join(app.home, "runners"));
    await dialog.getByLabel("Destination folder").fill(path.join(app.root, "installs"));
    await expect(dialog.getByText(/Installs to/)).toContainText(/vodka/i);
    await dialog.getByRole("button", { name: "Cancel" }).click();
    await expect(dialog).toBeHidden();
    // Cancelling must not create anything.
    expect(fs.existsSync(path.join(app.root, "installs"))).toBe(false);
  } finally {
    await app.close();
  }
});
