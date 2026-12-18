import { expect, test } from "@playwright/test";
import fs from "node:fs";
import path from "node:path";
import { launchApp } from "./fixtures/app";

// larp-more-better defaults to %LOCALAPPDATA%\larp-epoch3-frontier\cache-v06 unless
// LARP_CACHE_DIR is set, which is how several gigabytes land on the system drive.
// The report must find it, and moving it must keep the bytes and leave a junction.
test("a cache written outside the runner folder is found and moved", async () => {
  test.setTimeout(240_000);
  const local = fs.mkdtempSync(path.join(process.env.TEMP ?? "/tmp", "larp-e2e-local-"));
  const app = await launchApp({
    runners: [{ id: "larp-more-better", entry: "larp-launcher.exe" }],
    config: { selectedRunner: "larp-more-better" },
    env: { LOCALAPPDATA: local },
  });
  try {
    const { page } = app;
    // The folder the fork would write on the system drive.
    const stray = path.join(local, "larp-epoch3-frontier", "cache-v06", "shaders");
    fs.mkdirSync(stray, { recursive: true });
    fs.writeFileSync(path.join(stray, "pack.bin"), Buffer.alloc(4096, 7));

    await page.getByRole("button", { name: "Settings", exact: true }).waitFor({ timeout: 60_000 });
    const before = await page.evaluate(async () => {
      const invoke = (window as any).__TAURI_INTERNALS__.invoke;
      return invoke("cache_report_cmd", { force: true });
    });
    console.log("STRY", JSON.stringify(before.strays));
    expect(before.strays).toHaveLength(1);
    expect(before.strays[0].id).toBe("larp-epoch3-frontier");
    expect(before.strays[0].bytes).toBe(4096);
    expect(before.strays[0].runner).toBe("larp-more-better");
    expect(before.strays[0].target.toLowerCase()).toContain("larp-more-better");

    const after = await page.evaluate(async () => {
      const invoke = (window as any).__TAURI_INTERNALS__.invoke;
      return invoke("adopt_stray_cache", { id: "larp-epoch3-frontier" });
    });
    console.log("AFTER", JSON.stringify(after.strays));
    // The copy is whole, the original is a junction, and nothing is offered again.
    const target = before.strays[0].target;
    expect(fs.statSync(path.join(target, "cache-v06", "shaders", "pack.bin")).size).toBe(4096);
    expect(fs.realpathSync(path.join(local, "larp-epoch3-frontier"))).toBe(fs.realpathSync(target));
    expect(after.strays).toHaveLength(0);
  } finally {
    await app.close();
    fs.rmSync(local, { recursive: true, force: true });
  }
});
