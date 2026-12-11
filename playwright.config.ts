import { defineConfig } from "@playwright/test";

// The app is a Windows desktop binary; tests attach to its WebView2 over CDP.
// One worker: every test owns an isolated app instance and data folder.
export default defineConfig({
  testDir: "./e2e",
  timeout: 120_000,
  expect: { timeout: 20_000 },
  fullyParallel: false,
  // Each test owns an isolated LARP_HOME and CDP port, so a local run can
  // parallelise; CI keeps one worker for stable timings.
  workers: process.env.CI ? 1 : 2,
  retries: process.env.CI ? 1 : 0,
  reporter: process.env.CI ? [["list"], ["github"]] : [["list"]],
});
