import { chromium, type Browser, type Page } from "@playwright/test";
import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";

export type TestApp = {
  page: Page;
  browser: Browser;
  /** Isolated "new user" world: game files, temp data root, launcher home. */
  root: string;
  home: string;
  gameDir: string;
  close: () => Promise<void>;
};

const EXE = path.resolve("src-tauri/target/debug/larp-launcher.exe");

async function freePort(): Promise<number> {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.unref();
    server.on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      const port = typeof address === "object" && address ? address.port : 0;
      server.close(() => resolve(port));
    });
  });
}

async function waitForCdp(port: number, timeoutMs = 90_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(`http://127.0.0.1:${port}/json/version`);
      if (response.ok) return;
    } catch {
      // not up yet
    }
    await new Promise((resolve) => setTimeout(resolve, 250));
  }
  throw new Error(`the launcher never exposed CDP on port ${port}`);
}

/**
 * Launches the real binary as a brand-new user would experience it: an empty
 * LARP_HOME, a fake game folder, no network needed. LARP_E2E skips the
 * single-instance guard so several isolated instances can run side by side.
 */
export async function launchApp(setup?: {
  game?: boolean;
  dismissOnboarding?: boolean;
  env?: Record<string, string>;
  /** Merged into the seeded config.json (e.g. `selectedRunner`). */
  config?: Record<string, unknown>;
  /** Runner folders to seed before launch: an install is just its entry file. */
  runners?: Array<{ id: string; entry: string }>;
}): Promise<TestApp> {
  if (!fs.existsSync(EXE)) {
    throw new Error(`${EXE} is missing. Run "npm run e2e:build" first.`);
  }
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "larp-e2e-"));
  const home = path.join(root, "home");
  const gameDir = path.join(root, "game");
  fs.mkdirSync(home, { recursive: true });
  fs.mkdirSync(gameDir, { recursive: true });

  if (setup?.game !== false) {
    fs.writeFileSync(path.join(gameDir, "game_scarlett_master.exe"), "stub");
  }
  for (const runner of setup?.runners ?? []) {
    const dir = path.join(home, "LarpLauncher", "runners", runner.id);
    fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(path.join(dir, runner.entry), "@echo off\r\n");
  }
  if (setup?.dismissOnboarding !== false) {
    // The tour is covered by its own test; every other scenario starts past it.
    const homeRoot = path.join(home, "LarpLauncher");
    fs.mkdirSync(homeRoot, { recursive: true });
    fs.writeFileSync(
      path.join(homeRoot, "config.json"),
      JSON.stringify({ onboardingDone: true, ...setup?.config }, null, 2),
    );
  }

  const port = await freePort();
  const env = {
    ...process.env,
    LARP_HOME: home,
    LARP_E2E: "1",
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    WEBVIEW2_USER_DATA_FOLDER: path.join(root, "webview2"),
    ...setup?.env,
  };
  const child: ChildProcess = spawn(EXE, [], { env, stdio: "ignore" });

  let browser: Browser | null = null;
  try {
    await waitForCdp(port);
    browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
    const context = browser.contexts()[0];
    const page = context.pages()[0] ?? (await context.waitForEvent("page"));
    await page.waitForLoadState("domcontentloaded");
    return {
      page,
      browser,
      root,
      home: path.join(home, "LarpLauncher"),
      gameDir,
      close: async () => {
        try {
          await browser?.close();
        } catch {
          // already gone
        }
        try {
          execFileSync("taskkill", ["/T", "/F", "/PID", String(child.pid)], {
            stdio: "ignore",
          });
        } catch {
          // exited on its own
        }
        await removeTree(root);
      },
    };
  } catch (error) {
    try {
      execFileSync("taskkill", ["/T", "/F", "/PID", String(child.pid)], { stdio: "ignore" });
    } catch {
      // ignore
    }
    // Never mask the real launch failure with an EBUSY from WebView2's profile.
    await removeTree(root);
    throw error;
  }
}

/** WebView2's profile files are released asynchronously after the process dies. */
async function removeTree(root: string): Promise<void> {
  for (let attempt = 0; attempt < 20; attempt++) {
    try {
      fs.rmSync(root, { recursive: true, force: true, maxRetries: 0 });
      return;
    } catch {
      await new Promise((resolve) => setTimeout(resolve, 500));
    }
  }
  console.warn(`left behind ${root} (WebView2 still holds it)`);
}

/** Creates a community-install-looking folder another launcher could own. */
export function makeCommunityInstall(
  gameDir: string,
  name = "CNF-Test",
  exitCode = 1,
): string {
  const dir = path.join(gameDir, "cnf", name);
  fs.mkdirSync(path.join(dir, "data", "7952987A", "saves"), { recursive: true });
  fs.writeFileSync(path.join(dir, "BUILD.txt"), "LarpCity v9.9.9-test\n");
  fs.writeFileSync(
    path.join(dir, "options.ini"),
    ["# test options", "frame_rate = 60", "stream_budget = default", ""].join("\n"),
  );
  fs.writeFileSync(
    path.join(dir, "data", "7952987A", "settings.ini"),
    ["[picture]", "upscaler = off", ""].join("\n"),
  );
  for (const script of ["series-x.cmd", "series-s.cmd"]) {
    fs.writeFileSync(path.join(dir, script), `@echo off\r\nexit /b ${exitCode}\r\n`);
  }
  return dir;
}

/** A VODKA-shaped folder: the launcher only looks for vodka.exe here. */
export function makeVodkaInstall(gameDir: string): string {
  const dir = path.join(gameDir, "cnf", "Vodka");
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, "vodka.exe"), "stub");
  fs.writeFileSync(path.join(dir, "vodka-launcher.exe"), "stub");
  return dir;
}
