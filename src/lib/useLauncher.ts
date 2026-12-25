import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { Update } from "@tauri-apps/plugin-updater";
import { toast as sonner } from "sonner";
import { api, errorText } from "./api";
import { bytes } from "./format";
import type {
  BenchReport,
  Bootstrap,
  CacheReport,
  CrashReport,
  DiskInfo,
  DriverCache,
  HardwareReply,
  LogEntry,
  LogLine,
  ModSort,
  ModUpdate,
  ModView,
  MoveProgress,
  MoveReport,
  ProgressEvent,
  SettingsPatch,
  SharedStatus,
  StatusEvent,
  UpdateInfo,
} from "./types";

const MAX_LINES = 1500;

export type StorageInfo = {
  shared: SharedStatus | null;
  driver: DriverCache | null;
  cache: CacheReport | null;
};

export type ToastKind = "success" | "error" | "info";

export function useLauncher() {
  const [boot, setBoot] = useState<Bootstrap | null>(null);
  const [logs, setLogs] = useState<Record<string, LogEntry[]>>({});
  const [progress, setProgress] = useState<Record<string, ProgressEvent>>({});
  const [updates, setUpdates] = useState<Record<string, UpdateInfo>>({});
  const [mods, setMods] = useState<ModView[]>([]);
  const [modsSort, setSort] = useState<ModSort>("popular");
  const [modsLoading, setModsLoading] = useState(false);
  const [modBusy, setModBusy] = useState<Record<string, boolean>>({});
  const [modUpdates, setModUpdates] = useState<ModUpdate[]>([]);
  const [updatingMods, setUpdatingMods] = useState(false);
  const [appUpdate, setAppUpdate] = useState<Update | null>(null);
  const [appUpdateChecking, setAppUpdateChecking] = useState(false);
  const [appUpdateInstalling, setAppUpdateInstalling] = useState(false);
  const [checking, setChecking] = useState(false);
  const [fatal, setFatal] = useState<string | null>(null);
  const [crash, setCrash] = useState<CrashReport | null>(null);
  const [hardware, setHardware] = useState<HardwareReply | null>(null);
  const [bench, setBench] = useState<BenchReport | null>(null);
  const [benchLoading, setBenchLoading] = useState(false);
  const benchTried = useRef(false);
  const [disk, setDisk] = useState<DiskInfo | null>(null);
  const [moving, setMoving] = useState<MoveProgress | null>(null);

  const refreshTimer = useRef<number | null>(null);
  const autoChecked = useRef(false);
  const [storageLoading, setStorageLoading] = useState(false);
  const storageRef = useRef<StorageInfo>({ shared: null, driver: null, cache: null });
  const storageInflight = useRef<Promise<StorageInfo> | null>(null);

  const toast = useCallback((kind: ToastKind, text: string) => {
    if (kind === "error") sonner.error(text);
    else if (kind === "success") sonner.success(text);
    else sonner.info(text);
  }, []);

  const refresh = useCallback(async () => {
    try {
      const next = await api.bootstrap();
      setBoot(next);
      setFatal(null);
      return next;
    } catch (error) {
      setFatal(errorText(error));
      return null;
    }
  }, []);

  const scheduleRefresh = useCallback(() => {
    if (refreshTimer.current !== null) window.clearTimeout(refreshTimer.current);
    refreshTimer.current = window.setTimeout(() => {
      refreshTimer.current = null;
      void refresh();
    }, 160);
  }, [refresh]);

  /// One fetch for the three storage panes, always live: only the folder sizes
  /// are expensive, and the backend already memoises those for 30s. Callers that
  /// overlap share the same promise, so a remount cannot queue a second walk.
  const loadStorageInfo = useCallback(async (force = false): Promise<StorageInfo> => {
    if (storageInflight.current) return storageInflight.current;

    setStorageLoading(true);
    const run = (async () => {
      const [shared, driver, cache] = await Promise.all([
        api.sharedSaves().catch(() => null),
        api.driverCacheInfo(force).catch(() => null),
        api.cacheReport(force).catch(() => null),
      ]);
      const next: StorageInfo = { shared, driver, cache };
      storageRef.current = next;
      return next;
    })();

    storageInflight.current = run;
    try {
      return await run;
    } finally {
      storageInflight.current = null;
      setStorageLoading(false);
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  useEffect(() => {
    const pending: Array<Promise<UnlistenFn>> = [];

    pending.push(
      listen<LogLine>("log", (event) => {
        const { runnerId, line, stream } = event.payload;
        setLogs((current) => {
          const list = current[runnerId] ?? [];
          const entry: LogEntry = { line, stream, at: Date.now() };
          const next =
            list.length >= MAX_LINES ? list.slice(list.length - MAX_LINES + 1) : list.slice();
          next.push(entry);
          return { ...current, [runnerId]: next };
        });
      }),
    );

    pending.push(
      listen<ProgressEvent>("progress", (event) => {
        setProgress((current) => ({ ...current, [event.payload.runnerId]: event.payload }));
      }),
    );

    pending.push(
      listen<StatusEvent>("runner-status", (event) => {
        const { runnerId, state } = event.payload;
        if (state === "idle" || state === "error") {
          setProgress((current) => {
            if (!(runnerId in current)) return current;
            const next = { ...current };
            delete next[runnerId];
            return next;
          });
        }
        scheduleRefresh();
      }),
    );

    pending.push(
      listen<CrashReport>("crash", (event) => {
        setCrash(event.payload);
      }),
    );

    pending.push(
      listen<MoveProgress>("move-progress", (event) => {
        setMoving(event.payload);
      }),
    );

    return () => {
      for (const item of pending) {
        item.then((off) => off()).catch(() => undefined);
      }
    };
  }, [scheduleRefresh]);

  const saveSettings = useCallback(
    async (patch: SettingsPatch) => {
      try {
        const config = await api.saveSettings(patch);
        setBoot((current) => (current ? { ...current, config } : current));
        return config;
      } catch (error) {
        toast("error", errorText(error));
        return null;
      }
    },
    [toast],
  );

  /// Saves the machine's console/GPU profile and writes every recommended ini
  /// value to the runner the user actually runs. The recommended LarpCity build
  /// is only switched to when nothing else is installed: pressing Apply must not
  /// pull a VODKA owner off their runner.
  const applyRecommendation = useCallback(async () => {
    const reply = hardware;
    if (!reply) return null;
    const rec = reply.recommendation;
    const gpu = rec.runnerId === "larp-amd" ? "amd" : "nvidia";

    const isInstalled = (id: string) =>
      !!boot?.runners.find((runner) => runner.id === id)?.installed;
    const selected = boot?.config.selectedRunner ?? "";
    const target = isInstalled(selected)
      ? selected
      : isInstalled(rec.runnerId)
        ? rec.runnerId
        : rec.runnerId;
    const switchRunner = target !== selected;

    const saved = await saveSettings({
      consoleMode: rec.consoleMode as "off" | "x" | "s",
      gpu,
      ...(switchRunner ? { selectedRunner: target } : {}),
    });
    if (!saved) return null;

    if (!isInstalled(target)) {
      toast("info", "Profile saved. Install the runner, then apply again to write the ini settings.");
      return saved;
    }

    try {
      const applied = await api.applyRecommendation(target);
      const applied_summary =
        applied.changes.length > 0
          ? `Applied to ${target}: ${applied.changes.join(", ")}.`
          : `${target} already matches the recommendation.`;
      const skipped_summary =
        applied.skipped.length > 0
          ? ` Left alone: ${applied.skipped.join(", ")}.`
          : "";
      toast(
        applied.changes.length > 0 || applied.skipped.length === 0 ? "success" : "info",
        applied_summary + skipped_summary,
      );
    } catch (error) {
      toast("error", errorText(error));
    }
    return saved;
  }, [hardware, boot, saveSettings, toast]);

  const install = useCallback(
    async (id: string, forceFull = false, parent?: string) => {
      try {
        await api.install(id, forceFull, parent);
        toast("success", forceFull ? "Reinstalled." : "Install finished.");
      } catch (error) {
        const message = errorText(error);
        if (!message.toLowerCase().includes("cancelled")) toast("error", message);
      } finally {
        setProgress((current) => {
          const next = { ...current };
          delete next[id];
          return next;
        });
        await refresh();
      }
    },
    [refresh, toast],
  );

  // First-run tour: open once when the saved config has not seen it yet.
  const [onboarding, setOnboarding] = useState(false);
  const finishOnboarding = useCallback(async () => {
    setOnboarding(false);
    await saveSettings({ onboardingDone: true });
  }, [saveSettings]);
  const openOnboarding = useCallback(() => setOnboarding(true), []);
  const firstRunChecked = useRef(false);
  useEffect(() => {
    if (!boot || firstRunChecked.current) return;
    firstRunChecked.current = true;
    if (!boot.config.onboardingDone) setOnboarding(true);
  }, [boot]);

  const installRuntimes = useCallback(
    async (id: string) => {
      toast("info", "Fetching runtimes — progress is in the console.");
      try {
        await api.installRuntimes(id);
        toast("success", "Runtimes installed.");
      } catch (error) {
        const message = errorText(error);
        if (!message.toLowerCase().includes("cancelled")) toast("error", message);
      } finally {
        await refresh();
      }
    },
    [refresh, toast],
  );

  // A fresh install asks where it should live; updates and reinstalls stay in
  // the folder the runner already uses.
  const [installPrompt, setInstallPrompt] = useState<{ id: string; forceFull: boolean } | null>(
    null,
  );
  const startInstall = useCallback(
    (id: string, forceFull = false) => {
      const runner = boot?.runners.find((item) => item.id === id);
      if (runner?.installed) {
        void install(id, forceFull);
      } else {
        setInstallPrompt({ id, forceFull });
      }
    },
    [boot, install],
  );
  const closeInstall = useCallback(() => setInstallPrompt(null), []);

  const cancelInstall = useCallback(
    async (id: string) => {
      try {
        await api.cancelInstall(id);
        toast("info", "Cancelling…");
      } catch (error) {
        toast("error", errorText(error));
      }
    },
    [toast],
  );

  const launch = useCallback(
    async (id: string) => {
      try {
        await api.launch(id);
        scheduleRefresh();
      } catch (error) {
        toast("error", errorText(error));
      }
    },
    [scheduleRefresh, toast],
  );

  const stop = useCallback(
    async (id: string) => {
      try {
        await api.stop(id);
        scheduleRefresh();
      } catch (error) {
        toast("error", errorText(error));
      }
    },
    [scheduleRefresh, toast],
  );

  const uninstall = useCallback(
    async (id: string) => {
      try {
        await api.uninstall(id);
        toast("info", "Runner removed.");
        await refresh();
      } catch (error) {
        toast("error", errorText(error));
      }
    },
    [refresh, toast],
  );

  const loadMods = useCallback(
    async (runnerId: string, sort: ModSort = modsSort, refresh = false) => {
      if (!runnerId) {
        setMods([]);
        return;
      }
      setModsLoading(true);
      try {
        setMods(await api.mods(runnerId, sort, refresh));
      } catch (error) {
        setMods([]);
        toast("error", errorText(error));
      } finally {
        setModsLoading(false);
      }
    },
    [modsSort, toast],
  );

  /// One place to hold a mod's in-flight flag, so install and remove cannot
  /// leave a card spinning forever.
  const withModBusy = useCallback(
    async (modId: string, run: () => Promise<unknown>, after?: () => Promise<void>) => {
      setModBusy((current) => ({ ...current, [modId]: true }));
      try {
        await run();
        if (after) await after();
      } finally {
        setModBusy((current) => {
          const next = { ...current };
          delete next[modId];
          return next;
        });
      }
    },
    [],
  );

  const installMod = useCallback(
    async (runnerId: string, modId: string) =>
      withModBusy(
        modId,
        async () => {
          const tag = await api.installMod(runnerId, modId);
          toast("success", `Mod installed (${tag}). Close and reopen the runner to load it.`);
        },
        () => loadMods(runnerId, modsSort),
      ).catch((error) => toast("error", errorText(error))),
    [loadMods, modsSort, toast, withModBusy],
  );

  const uninstallMod = useCallback(
    async (runnerId: string, modId: string) =>
      withModBusy(
        modId,
        async () => {
          const touched = await api.uninstallMod(runnerId, modId);
          toast("info", `Mod removed (${touched} file${touched === 1 ? "" : "s"}).`);
        },
        () => loadMods(runnerId, modsSort),
      ).catch((error) => toast("error", errorText(error))),
    [loadMods, modsSort, toast, withModBusy],
  );

  /// Which installed mods (and the script hook) are behind their projects.
  const loadModUpdates = useCallback(async (runnerId: string) => {
    if (!runnerId) {
      setModUpdates([]);
      return;
    }
    try {
      setModUpdates(await api.modUpdates(runnerId));
    } catch {
      setModUpdates([]);
    }
  }, []);

  const updateMod = useCallback(
    async (runnerId: string, modId: string) =>
      withModBusy(
        modId,
        async () => {
          const tag = await api.updateMod(runnerId, modId);
          toast("success", `Mod updated (${tag}). Close and reopen the runner to load it.`);
        },
        async () => {
          await loadMods(runnerId, modsSort);
          await loadModUpdates(runnerId);
        },
      ).catch((error) => toast("error", errorText(error))),
    [loadModUpdates, loadMods, modsSort, toast, withModBusy],
  );

  /// Updates every mod and hook of the runner that is behind in one go.
  const updateAllMods = useCallback(
    async (runnerId: string) => {
      setUpdatingMods(true);
      try {
        const report = await api.updateMods(runnerId);
        const done = report.updated.length;
        const failed = report.failed.length;
        if (done === 0 && failed === 0) {
          toast("info", "Every mod is up to date.");
        } else if (failed > 0) {
          toast(
            "error",
            `${done} updated, ${failed} failed — the console names the cause.`,
          );
        } else {
          toast("success", `${done} mod${done === 1 ? "" : "s"} updated. Close and reopen the runner.`);
        }
        await loadMods(runnerId, modsSort, true);
        await loadModUpdates(runnerId);
      } catch (error) {
        toast("error", errorText(error));
      } finally {
        setUpdatingMods(false);
      }
    },
    [loadModUpdates, loadMods, modsSort, toast],
  );

  const openUrl = useCallback(
    async (url: string) => {
      try {
        await api.openUrl(url);
      } catch (error) {
        toast("error", errorText(error));
      }
    },
    [toast],
  );

  const checkUpdates = useCallback(
    async (silent = false) => {
      setChecking(true);
      try {
        const list = await api.checkUpdates();
        const map: Record<string, UpdateInfo> = {};
        for (const item of list) map[item.id] = item;
        setUpdates(map);
        const available = list.filter((item) => item.hasUpdate).length;
        // A runner whose release list could not be read is not "up to date":
        // a DMCA-blocked or moved repo answers with an error instead of tags.
        const failures = list.filter((item) => !!item.error);
        const nameOf = (id: string) => boot?.runners.find((runner) => runner.id === id)?.name ?? id;
        if (!silent) {
          if (available > 0) {
            toast("info", `${available} update${available === 1 ? "" : "s"} available.`);
          } else if (failures.length > 0) {
            toast(
              "error",
              `Could not check ${failures.map((item) => nameOf(item.id)).join(", ")}: ${failures[0].error}`,
            );
          } else {
            toast("success", "Everything is up to date.");
          }
          if (available > 0 && failures.length > 0) {
            toast(
              "error",
              `${failures.map((item) => nameOf(item.id)).join(", ")} could not be checked: ${failures[0].error}`,
            );
          }
        }
      } catch (error) {
        if (!silent) toast("error", errorText(error));
      } finally {
        setChecking(false);
      }
    },
    [toast, boot],
  );

  const clearLog = useCallback((id: string) => {
    setLogs((current) => ({ ...current, [id]: [] }));
  }, []);

  const refreshHardware = useCallback(
    async (force = false) => {
      try {
        setHardware(await api.hardwareInfo(force));
      } catch (error) {
        toast("error", errorText(error));
      }
    },
    [toast],
  );

  // PortWatch VI's FPS table for this GPU. Optional telemetry: a failed read
  // must never toast the user, it just leaves the panel hidden.
  const loadBench = useCallback(async (force = false) => {
    benchTried.current = true;
    setBenchLoading(true);
    try {
      setBench(await api.portwatchBenchmarks(force));
    } catch {
      setBench(null);
    } finally {
      setBenchLoading(false);
    }
  }, []);

  const clearCache = useCallback(
    async (id: string) => {
      try {
        const freed = await api.clearCache(id);
        toast("success", `Shader cache cleared (${bytes(freed)} freed).`);
        return true;
      } catch (error) {
        toast("error", errorText(error));
        return false;
      }
    },
    [toast],
  );

  const dismissCrash = useCallback(() => setCrash(null), []);

  const refreshDisk = useCallback(
    async (path?: string) => {
      const target = path ?? boot?.paths.dataRoot;
      if (!target) return null;
      try {
        const info = await api.diskInfo(target);
        setDisk(info);
        return info;
      } catch (error) {
        toast("error", errorText(error));
        return null;
      }
    },
    [boot?.paths.dataRoot, toast],
  );

  const moveDataFolder = useCallback(
    async (target: string): Promise<MoveReport | null> => {
      setMoving({ done: 0, total: 0 });
      try {
        const report = await api.moveDataFolder(target);
        await refresh();
        await refreshDisk(report.to);
        toast("success", `Moved ${bytes(report.movedBytes)} to ${report.to}.`);
        return report;
      } catch (error) {
        toast("error", errorText(error));
        return null;
      } finally {
        setMoving(null);
      }
    },
    [refresh, refreshDisk, toast],
  );

  const seedLog = useCallback((id: string, lines: string[]) => {
    setLogs((current) => {
      if ((current[id]?.length ?? 0) > 0) return current;
      return {
        ...current,
        [id]: lines.map((line) => ({ line, stream: "launcher", at: Date.now() })),
      };
    });
  }, []);

  // The runner Play uses: mods install into it, and the sidebar names it.
  const activeRunner = useMemo(() => {
    if (!boot) return undefined;
    return (
      boot.runners.find((item) => item.id === boot.config.selectedRunner) ??
      boot.runners.find((item) => item.installed)
    );
  }, [boot]);

  // Downloads a specific release and relaunches. The release is passed in so a
  // notification captured before the state update still installs what it named.
  const runInstall = useCallback(
    async (update: Update | null) => {
      if (!update) return;
      setAppUpdateInstalling(true);
      try {
        await api.installAppUpdate(update);
        // relaunch happens inside installAppUpdate; this line is unreachable
      } catch (error) {
        toast("error", errorText(error));
        setAppUpdateInstalling(false);
      }
    },
    [toast],
  );

  const installAppUpdate = useCallback(() => runInstall(appUpdate), [runInstall, appUpdate]);

  // Is there a newer launcher? Plugin-based check with in-app install. A newer
  // release is announced as a notification, so it is noticed even when the
  // sidebar badge goes unread at launch.
  const checkAppUpdate = useCallback(
    async (silent = false) => {
      setAppUpdateChecking(true);
      try {
        const update = await api.checkAppUpdate();
        setAppUpdate(update);
        if (update) {
          sonner.info(`Launcher ${update.version} is available`, {
            id: "app-update",
            description: "Download and install it now — the launcher restarts when it finishes.",
            duration: 15_000,
            action: {
              label: "Install update",
              onClick: () => void runInstall(update),
            },
          });
        } else if (!silent) {
          toast("success", "Launcher is up to date.");
        }
      } catch (error) {
        if (!silent) toast("error", errorText(error));
      } finally {
        setAppUpdateChecking(false);
      }
    },
    [runInstall, toast],
  );

  // One automatic update check per session, when the user allows it.
  useEffect(() => {
    if (!boot || autoChecked.current) return;
    autoChecked.current = true;
    if (boot.config.autoCheckUpdates) {
      void checkUpdates(true);
      void checkAppUpdate(true);
    }
  }, [boot, checkUpdates, checkAppUpdate]);

  // Detect the hardware once; Settings can force a refresh.
  useEffect(() => {
    if (!boot || hardware) return;
    void refreshHardware(false);
  }, [boot, hardware, refreshHardware]);

  // Benchmarks come from the network once the hardware is known.
  useEffect(() => {
    if (!boot || benchTried.current) return;
    void loadBench(false);
  }, [boot, loadBench]);

  // Free space on the data drive, for the low-space warning.
  useEffect(() => {
    if (!boot || disk) return;
    void refreshDisk();
  }, [boot, disk, refreshDisk]);

  return {
    boot,
    activeRunner,
    fatal,
    logs,
    progress,
    updates,
    checking,
    appUpdate,
    checkAppUpdate,
    mods,
    modsSort,
    setSort,
    modsLoading,
    modBusy,
    modUpdates,
    updatingMods,
    loadMods,
    loadModUpdates,
    installMod,
    updateMod,
    updateAllMods,
    uninstallMod,
    openUrl,
    crash,
    hardware,
    bench,
    benchLoading,
    loadBench,
    disk,
    moving,
    storageLoading,
    loadStorageInfo,
    refresh,
    saveSettings,
    applyRecommendation,
    install,
    installRuntimes,
    onboarding,
    openOnboarding,
    finishOnboarding,
    installPrompt,
    startInstall,
    closeInstall,
    cancelInstall,
    launch,
    stop,
    uninstall,
    checkUpdates,
    clearLog,
    seedLog,
    toast,
    refreshHardware,
    refreshDisk,
    moveDataFolder,
    clearCache,
    dismissCrash,
    appUpdateChecking,
    appUpdateInstalling,
    installAppUpdate,
  };
}

export type Launcher = ReturnType<typeof useLauncher>;
