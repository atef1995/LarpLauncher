import { driver, type DriveStep, type Driver } from "driver.js";
import "driver.js/dist/driver.css";

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

async function waitFor(selector: string, timeout = 4000): Promise<void> {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    if (document.querySelector(selector)) return;
    await sleep(50);
  }
}

function navigate(page: "home" | "runners" | "settings") {
  window.dispatchEvent(new CustomEvent("larp-tour-page", { detail: page }));
}

function openTab(tab: "game" | "performance" | "advanced" | "storage") {
  window.dispatchEvent(new CustomEvent("larp-tour-tab", { detail: tab }));
}

let cancelled = false;

function segment(steps: DriveStep[], doneText = "Next"): Promise<void> {
  return new Promise((resolve) => {
    const tour: Driver = driver({
      showProgress: true,
      allowClose: true,
      overlayOpacity: 0.62,
      stagePadding: 6,
      stageRadius: 10,
      popoverClass: "larp-tour",
      nextBtnText: "Next",
      prevBtnText: "Back",
      doneBtnText: doneText,
      onCloseClick: () => {
        cancelled = true;
      },
      onDestroyed: () => resolve(),
      steps,
    });
    tour.drive();
  });
}

/**
 * Guided first-run tour. Driver.js can only highlight elements that already
 * exist, so the tour is split into segments: each navigates the app to a page
 * (and Settings tab) first, then waits for its anchors before driving.
 */
export async function runTour(onDone: () => void): Promise<void> {
  cancelled = false;

  await segment([
    {
      popover: {
        title: "Welcome to Larp Launcher",
        description:
          "One window to install, verify, update and launch larpcity-family runners (LarpCity, ReVIctory, VODKA). Downloads are SHA-256 checked and installs are swapped in atomically. No game files are bundled.",
      },
    },
    {
      element: '[data-tour="brand"]',
      popover: {
        title: "Your launcher",
        description:
          "Version, runner count and the game-folder chip live here. Everything the launcher owns — settings, logs, runners, downloads — sits in one data folder that Storage can move to another drive.",
        side: "right",
        align: "start",
      },
    },
    {
      element: '[data-tour="nav-runners"]',
      popover: {
        title: "Runners",
        description:
          "Install a prebuilt runner (it asks where to put it) or adopt a folder another launcher already made. Each card has settings, its own console, and VODKA's runtime download.",
        side: "right",
        align: "center",
      },
    },
    {
      element: '[data-tour="nav-settings"]',
      popover: {
        title: "Settings",
        description:
          "Game, Performance, Advanced and Storage. The next steps visit the important ones.",
        side: "right",
        align: "center",
      },
    },
    {
      element: '[data-tour="home-hero"]',
      popover: {
        title: "Ready when you are",
        description:
          "Quick Play starts the selected runner, or points you at Install when nothing is set up yet. A bad exit opens the crash dialog with the log's real cause.",
        side: "bottom",
        align: "start",
      },
    },
  ]);
  if (cancelled) return onDone();

  navigate("runners");
  await sleep(300);
  await waitFor('[data-tour="runners-header"]');
  await segment([
    {
      element: '[data-tour="runners-header"]',
      popover: {
        title: "Your runners",
        description:
          "Every profile appears here: prebuilt LarpCity (NVIDIA/AMD), ReVIctory, VODKA, or your own adopted folders. Install asks for a destination; updates and reinstalls keep the current folder.",
        side: "bottom",
        align: "start",
      },
    },
    {
      element: '[data-tour="nav-settings"]',
      popover: {
        title: "Next: point it at the game",
        description: "Settings → Game is where the runner finds your game folder and executable.",
        side: "right",
        align: "center",
      },
    },
  ]);
  if (cancelled) return onDone();

  navigate("settings");
  openTab("game");
  await sleep(300);
  await waitFor('[data-tour="settings-game"]');
  await segment([
    {
      element: '[data-tour="settings-game"]',
      popover: {
        title: "Game folder and executable",
        description:
          "Set the folder that holds game_scarlett_master.exe. The launcher writes it wherever the runner expects it, so configure.cmd is never needed.",
        side: "right",
        align: "start",
      },
    },
    {
      element: '[data-tour="settings-profile"]',
      popover: {
        title: "Launch profile",
        description:
          "Series S is the 1080p preset, Series X the 4K one; GPU profile picks the recommended environment. Changes autosave.",
        side: "right",
        align: "start",
      },
    },
  ]);
  if (cancelled) return onDone();

  openTab("storage");
  await sleep(250);
  await waitFor('[data-tour="storage-import"]');
  await segment([
    {
      element: '[data-tour="storage-import"]',
      popover: {
        title: "Adopt an existing install",
        description:
          "If another launcher already installed a runner, use it where it sits: nothing is copied or moved, and both launchers keep working.",
        side: "bottom",
        align: "start",
      },
    },
    {
      element: '[data-tour="storage-data"]',
      popover: {
        title: "One data folder",
        description:
          "Settings, records, runners, downloads and logs move together. Moving leaves a small pointer in AppData so the launcher always finds them.",
        side: "bottom",
        align: "start",
      },
    },
    {
      element: '[data-tour="storage-cache"]',
      popover: {
        title: "Shader & pipeline cache",
        description:
          "This is the folder every fork writes compiled pipelines to, with per-section sizes and last-write times. Pipeline blobs are build-specific, so each fork compiles its own set once and loads it afterwards.",
        side: "top",
        align: "start",
      },
    },
  ]);
  if (cancelled) return onDone();

  openTab("advanced");
  await sleep(250);
  await waitFor('[data-tour="shared-saves"]');
  await segment([
    {
      element: '[data-tour="shared-saves"]',
      popover: {
        title: "Share saves and cache",
        description:
          "Links VODKA's saves and cache to LarpCity's (junctions), backs the saves up first and snapshots them before each launch. Only one fork can run at a time while they share the store.",
        side: "top",
        align: "start",
      },
    },
    {
      popover: {
        title: "That's the tour",
        description:
          "Storage can move the data folder or the NVIDIA driver cache, Advanced holds environment overrides, and every runner card has a settings editor. Open this tour again from Settings → About.",
      },
    },
  ], "Start playing");
  navigate("home");
  onDone();
}
