import { invoke } from "@tauri-apps/api/core";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import type {
  AppliedRecommendation,
  BenchReport,
  Bootstrap,
  CacheReport,
  Config,
  DiskInfo,
  DriverCache,
  ForeignInstall,
  FrameGenStatus,
  HardwareReply,
  ModSort,
  ModUpdate,
  ModUpdateReport,
  ModView,
  MoveReport,
  RunnerSettings,
  SettingPatch,
  SettingsPatch,
  SharedStatus,
  UpdateInfo,
} from "./types";

export const api = {
  bootstrap: () => invoke<Bootstrap>("bootstrap"),

  portwatchBenchmarks: (force = false) =>
    invoke<BenchReport>("portwatch_benchmarks", { force }),

  saveSettings: (patch: SettingsPatch) =>
    invoke<Config>("save_settings", { patch }),

  pickExecutable: () => invoke<string | null>("pick_executable"),
  pickFolder: () => invoke<string | null>("pick_folder"),

  install: (id: string, forceFull = false, parent?: string) =>
    invoke<void>("install_runner", { id, forceFull, parent }),

  installRuntimes: (id: string) => invoke<void>("install_runtimes", { id }),

  driverCacheInfo: (force = false) => invoke<DriverCache | null>("driver_cache_info", { force }),
  moveDriverCache: (target: string) => invoke<DriverCache>("move_driver_cache", { target }),

  cacheReport: (force = false) => invoke<CacheReport>("cache_report_cmd", { force }),
  adoptStrayCache: (id: string) => invoke<CacheReport>("adopt_stray_cache", { id }),

  sharedSaves: () => invoke<SharedStatus>("shared_saves"),
  enableSharedSaves: () => invoke<SharedStatus>("enable_shared_saves"),
  refreshSaveCopy: (id: string) => invoke<SharedStatus>("refresh_save_copy", { id }),

  cancelInstall: (id: string) => invoke<void>("cancel_install", { id }),

  launch: (id: string) => invoke<number>("launch_runner", { id }),

  stop: (id: string) => invoke<void>("stop_runner", { id }),

  uninstall: (id: string) => invoke<void>("uninstall_runner", { id }),

  checkUpdates: () => invoke<UpdateInfo[]>("check_updates"),

  openFolder: (which: "install" | "logs" | "root" | "downloads" | "game" | "runners", id?: string) =>
    invoke<void>("open_folder", { id: id ?? null, which }),

  mods: (runnerId: string, sort: ModSort, refresh = false) =>
    invoke<ModView[]>("mods_catalog", { runnerId, sort, refresh }),

  installMod: (runnerId: string, modId: string) =>
    invoke<string>("install_mod", { runnerId, modId }),

  uninstallMod: (runnerId: string, modId: string) =>
    invoke<number>("uninstall_mod", { runnerId, modId }),

  modUpdates: (runnerId: string) => invoke<ModUpdate[]>("mod_updates", { runnerId }),

  updateMod: (runnerId: string, modId: string) =>
    invoke<string>("update_mod", { runnerId, modId }),

  updateMods: (runnerId: string) => invoke<ModUpdateReport>("update_mods", { runnerId }),

  openUrl: (url: string) => invoke<void>("open_url", { url }),

  readLogs: (id: string) => invoke<string[]>("read_logs", { id }),

  runnerDisk: (id: string) => invoke<number>("runner_disk", { id }),

  hardwareInfo: (force = false) => invoke<HardwareReply>("hardware_info", { force }),

  applyRecommendation: (id: string) => invoke<AppliedRecommendation>("apply_recommendation", { id }),

  readRunnerSettings: (id: string) => invoke<RunnerSettings>("read_runner_settings", { id }),
  writeRunnerSettings: (id: string, patches: SettingPatch[]) =>
    invoke<string[]>("write_runner_settings", { id, patches }),

  frameGenStatus: (id: string) => invoke<FrameGenStatus>("frame_gen_status", { id }),
  enableFrameGen: (id: string) => invoke<FrameGenStatus>("enable_frame_generation", { id }),
  installFrameGenFiles: (id: string) =>
    invoke<FrameGenStatus>("install_frame_gen_files", { id }),
  disableFrameGen: (id: string) => invoke<FrameGenStatus>("disable_frame_generation", { id }),

  clearCache: (id: string) => invoke<number>("clear_cache", { id }),

  diskInfo: (path: string) => invoke<DiskInfo>("disk_info", { path }),
  moveDataFolder: (target: string) => invoke<MoveReport>("move_data_folder", { target }),

  scanInstalls: () => invoke<ForeignInstall[]>("scan_installs"),
  inspectInstall: (path: string) => invoke<ForeignInstall>("inspect_install", { path }),
  importInstall: (path: string) => invoke<ForeignInstall>("import_install", { path }),

  checkAppUpdate: async (): Promise<Update | null> => {
    const update = await check();
    return update;
  },

  installAppUpdate: async (update: Update): Promise<void> => {
    await update.downloadAndInstall((event) => {
      switch (event.event) {
        case "Started":
          console.log("Update download started", event.data.contentLength);
          break;
        case "Progress":
          console.log("Update chunk", event.data.chunkLength);
          break;
        case "Finished":
          console.log("Update download finished");
          break;
      }
    });
    await relaunch();
  },
};

/** Turns a Tauri command rejection into a readable message. */
export function errorText(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  if (error && typeof error === "object" && "message" in error) {
    return String((error as { message: unknown }).message);
  }
  return String(error);
}
