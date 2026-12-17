import { expect, test } from "@playwright/test";
import fs from "node:fs";
import path from "node:path";
import { launchApp } from "./fixtures/app";

const write = (file: string, body: string) => {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, body);
};

test("apply writes each key into the ini the runner has", async () => {
  test.setTimeout(240_000);
  const app = await launchApp({
    runners: [
      { id: "larp-nvidia", entry: "series-x.cmd" },
      { id: "larp-more-better", entry: "larp-launcher.exe" },
      { id: "vodka", entry: "vodka.exe" },
    ],
    config: { selectedRunner: "vodka" },
  });
  try {
    const { page, home } = app;
    const lmb = path.join(home, "runners", "larp-more-better");
    const vodka = path.join(home, "runners", "vodka");
    const lmbOptions = path.join(lmb, "options.ini");
    const lmbSettings = path.join(lmb, "data", "7952987A", "settings.ini");
    const vodkaSettings = path.join(vodka, "data", "7952987A", "settings.ini");

    write(lmbOptions, "frame_rate = menu\r\nstream_budget = default\r\nkept_textures = default\r\n");
    write(
      lmbSettings,
      "upscaler = default\r\nframe_generator = default\r\nframe_generation = default\r\nnvapi_cvv = default\r\nkeep_graphics_pipelines = default\r\ntexture_detail = default\r\n",
    );
    // VODKA ships no options.ini; frame_rate lives in its settings.ini.
    write(
      vodkaSettings,
      "frame_rate = 30\r\nupscaler = default\r\nframe_generator = default\r\nframe_generation = default\r\nkeep_graphics_pipelines = default\r\ntexture_detail = default\r\n",
    );

    await page.getByRole("button", { name: "Settings", exact: true }).waitFor({ timeout: 60_000 });

    const lmbResult = await page.evaluate(async () => {
      const invoke = (window as any).__TAURI_INTERNALS__.invoke;
      return invoke("apply_recommendation", { id: "larp-more-better" });
    });
    console.log("LMB", JSON.stringify(lmbResult));
    const consoleChange = (lmbResult.changes as string[]).find((line) =>
      line.startsWith("console = "),
    );
    if (!consoleChange) throw new Error(`no console change in ${JSON.stringify(lmbResult)}`);
    expect(lmbResult.changes).toContain("frame_rate = 60");
    expect(fs.readFileSync(lmbOptions, "utf8")).toContain(consoleChange);
    expect(fs.readFileSync(lmbOptions, "utf8")).toContain("frame_rate = 60");
    expect(fs.readFileSync(lmbSettings, "utf8")).toContain("upscaler = dlss");

    const vodkaResult = await page.evaluate(async () => {
      const invoke = (window as any).__TAURI_INTERNALS__.invoke;
      return invoke("apply_recommendation", { id: "vodka" });
    });
    console.log("VODKA", JSON.stringify(vodkaResult));
    // No options.ini: frame_rate lands in settings.ini instead of being skipped.
    expect(vodkaResult.changes).toContain("frame_rate = 60");
    expect(fs.readFileSync(vodkaSettings, "utf8")).toContain("frame_rate = 60");
    // A key this package lacks is reported, not silently dropped.
    expect((vodkaResult.skipped as string[]).join(" ")).toContain("stream_budget");
  } finally {
    await app.close();
  }
});

test("playing the exe fork writes the console it was set to", async () => {
  test.setTimeout(240_000);
  const app = await launchApp({
    runners: [{ id: "larp-more-better", entry: "larp-launcher.exe" }],
    config: { selectedRunner: "larp-more-better", consoleMode: "s" },
  });
  try {
    const { page, home } = app;
    const options = path.join(home, "runners", "larp-more-better", "options.ini");
    write(options, "frame_rate = menu\r\n");
    await page.getByRole("button", { name: "Settings", exact: true }).waitFor({ timeout: 60_000 });
    // The stub entry cannot execute; the write happens before the spawn attempt.
    await page.evaluate(async () => {
      const invoke = (window as any).__TAURI_INTERNALS__.invoke;
      try {
        await invoke("launch_runner", { id: "larp-more-better" });
      } catch {
        /* the stub is not a real exe */
      }
    });
    expect(fs.readFileSync(options, "utf8")).toContain("console = series-s");
  } finally {
    await app.close();
  }
});
