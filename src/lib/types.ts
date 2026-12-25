export type EnvRow = { name: string; value: string };

export type Config = {
  gameDir: string;
  gameExe: string;
  consoleMode: "x" | "s" | "off";
  gpu: "nvidia" | "amd";
  autoCheckUpdates: boolean;
  envOverrides: EnvRow[];
  extraArgs: string;
  selectedRunner: string;
  /** Empty = %LOCALAPPDATA%\LarpLauncher. */
  dataRoot: string;
  /** Remembered parent folder for custom installs; empty = the data folder. */
  installParent: string;
  reducedMotion: boolean;
  /** Optional GitHub token: 60 → 5 000 API requests an hour. */
  githubToken: string;
  /** The first-run tour was finished or skipped. */
  onboardingDone: boolean;
};

export type SettingsPatch = Partial<Config>;

export type RunnerKind = "release_zip" | "release_asset" | "source";

export type RunnerView = {
  id: string;
  name: string;
  tagline: string;
  repo: string;
  kind: RunnerKind;
  accent: "cyan" | "amber" | "violet" | "emerald" | string;
  note: string;
  sizeHint: string;
  installed: boolean;
  tag: string;
  installedAt: string;
  state: string;
  error: string | null;
  running: boolean;
  busy: boolean;
  entry: string;
  exePath: string;
  installDir: string;
  /** "release" | "overlay" | "source" | "custom" | "adopted" (used in place). */
  source: string;
  /** The profile ships a runtime downloader (VODKA's D3D12/DLSS/SDL3 fetch). */
  runtimes: boolean;
  /** Every file that launch needs is present. */
  runtimesReady: boolean;
  /** Play opens the runner's own GUI launcher instead of starting it directly. */
  ownLauncher: boolean;
  /** PortWatch VI build this runner is, when the site tracks it. */
  benchmark: string;
};

/** One row of PortWatch VI's per-GPU FPS table. */
export type BuildBench = {
  slug: string;
  name: string;
  fps1080: number | null;
  fps1440: number | null;
  fps1440Rt: number | null;
  /** "Fits" | "Tight" | "" */
  vramFit: string;
  vramGb: number | null;
};

/** One row of the site's top-7 leaderboard. */
export type LeaderRow = {
  rank: number;
  slug: string;
  name: string;
  repo: string;
  version: string;
  score: number | null;
  buildwatch: number | null;
  fps4070: number | null;
  vramGb: number | null;
  /** "Live" | "DMCA 451" */
  status: string;
};

/** PortWatch VI's reading for the GPU in this machine. */
export type BenchReport = {
  available: boolean;
  gpu: string;
  slug: string;
  best: string;
  builds: BuildBench[];
  leaderboard: LeaderRow[];
  /** Unix seconds. */
  fetched: number;
  reason: string;
};

export type CacheSection = { name: string; bytes: number; modifiedUnix: number };
export type RunnerCache = {
  id: string;
  name: string;
  installDir: string;
  cacheDir: string;
  cacheShared: boolean;
  dataDir: string;
  dataShared: boolean;
};
export type StrayCache = {
  id: string;
  label: string;
  path: string;
  target: string;
  bytes: number;
  runner: string;
};

export type CacheReport = {
  path: string;
  bytes: number;
  linked: boolean;
  sections: CacheSection[];
  runners: RunnerCache[];
  /** Caches a fork wrote outside its folder, typically on the system drive. */
  strays: StrayCache[];
  note: string;
};

export type Volume = { root: string; free: number; total: number; current: boolean };

export type DriverCache = {
  path: string;
  bytes: number;
  target: string;
  moved: boolean;
  drive: string;
  free: number;
  total: number;
  low: boolean;
  volumes: Volume[];
};

export type SharedStatus = {
  available: boolean;
  linked: boolean;
  canonical: string;
  detail: string;
  backup: string;
  /** Installed forks that cannot use a linked folder; they get a copy instead. */
  copies: string[];
};

export type PathsView = { root: string; dataRoot: string; runners: string; logs: string };

export type Bootstrap = {
  config: Config;
  runners: RunnerView[];
  paths: PathsView;
  appVersion: string;
};

export type UpdateInfo = {
  id: string;
  latestTag: string | null;
  hasUpdate: boolean;
  error: string | null;
  /** The release's own shader-cache note; empty when it says nothing about it. */
  cacheNote: string;
};

export type AppUpdate = {
  current: string;
  latest: string;
  hasUpdate: boolean;
  url: string;
  installer: string;
  published: string;
  notes: string;
  error: string | null;
};

export type LogLine = { runnerId: string; line: string; stream: "launcher" | "cmd" | "game" | string };

export type ProgressEvent = {
  runnerId: string;
  phase: string;
  received: number;
  total: number;
};

export type StatusEvent = { runnerId: string; state: string; error: string | null };

export type LogEntry = { line: string; stream: string; at: number };

export type HardwareInfo = {
  gpu: string;
  gpuVendor: "nvidia" | "amd" | "intel" | "unknown" | string;
  vramMb: number;
  driver: string;
  cpu: string;
  cores: number;
  threads: number;
  ramGb: number;
  os: string;
  osBuild: number;
  windows11: boolean;
  hags: boolean | null;
  pageFileAuto: boolean;
  pageFileMaxMb: number;
  detectionNote: string;
};

export type RecSetting = {
  file: string;
  key: string;
  value: string;
  why: string;
};

export type Recommendation = {
  runnerId: string;
  consoleMode: "x" | "s" | string;
  streamBudget: number | null;
  headline: string;
  notes: string[];
  settings: RecSetting[];
};

export type AppliedRecommendation = {
  changes: string[];
  skipped: string[];
};

export type HardwareReply = {
  hardware: HardwareInfo;
  recommendation: Recommendation;
};

export type CrashReport = {
  runnerId: string;
  runnerName: string;
  code: number;
  codeHex: string;
  title: string;
  summary: string;
  causes: string[];
  actions: string[];
  logTail: string[];
  at: string;
  reportPath: string;
};

export type SettingRow = {
  section: string;
  key: string;
  value: string;
  values: string[];
  help: string;
};

export type RunnerSettings = {
  optionsPath: string;
  settingsPath: string;
  options: SettingRow[];
  picture: SettingRow[];
  layer: SettingRow[];
  hasSettings: boolean;
};

export type SettingPatch = { file: string; key: string; value: string };

export type FrameGenStatus = {
  eligible: boolean;
  enabled: boolean;
  reason: string;
  streamline: boolean;
  unlocker: boolean;
  launcherHooks: boolean;
  upscaler: string;
  frameGenerator: string;
  frameGeneration: string;
  script: string | null;
  revertScript: string | null;
  canEnable: boolean;
  canRevert: boolean;
  /** The DLSS / Streamline files frame generation reads are all present. */
  dlssFiles: boolean;
  /** Missing files, as `dlss\nvngx_dlssg.dll` style paths. */
  missingFiles: string[];
  /** Another installed runner carries every missing file. */
  canInstallFiles: boolean;
  /** Runner id the missing files would be copied from. */
  filesSource: string;
  /** What to do instead when the package has no enable-dlss-fg.ps1 ("" when it has one). */
  scriptHint: string;
};

export type ForeignInstall = {
  path: string;
  runnerId: string;
  runnerName: string;
  entry: string;
  version: string;
  sizeBytes: number;
  cacheBytes: number;
  fileCount: number;
  hasData: boolean;
  hasMods: boolean;
  alreadyInstalled: boolean;
  activeDir: string;
  inUseElsewhere: boolean;
  activeIsManaged: boolean;
};

export type DiskInfo = {
  path: string;
  exists: boolean;
  writable: boolean;
  totalBytes: number;
  freeBytes: number;
  driveType: "fixed" | "removable" | "network" | "cdrom" | "unknown" | string;
  mediaType: "ssd" | "hdd" | "unknown" | string;
  warnings: string[];
  lowSpace: boolean;
  dataSizeBytes: number;
  enoughSpace: boolean;
};

export type MoveReport = {
  from: string;
  to: string;
  movedBytes: number;
  freeBytes: number;
};

export type MoveProgress = { done: number; total: number };

export type ModView = {
  id: string;
  name: string;
  author: string;
  summary: string;
  repo: string;
  homepage: string;
  tags: string[];
  /** Install-time advice shown on the card. */
  note: string;
  /** GitHub stars — the only popularity signal this stack has. */
  stars: number;
  /** ISO-8601 repo creation date; "Newest" sorts on this. */
  created: string;
  installed: boolean;
  /** Installed before, but its files are gone (a runner update wiped them). */
  needsReinstall: boolean;
  installedTag: string;
  /** Runner folder the mod installs into; empty when that runner is missing. */
  path: string;
  /** "mod" or "runtime": a prerequisite is shown above the browser, not in it. */
  role: string;
  /** Runner paths this entry occupies once installed (prerequisites only). */
  files: string[];
};

export type ModSort = "popular" | "new" | "name";

/** An installed mod whose project published something newer. */
export type ModUpdate = {
  id: string;
  name: string;
  role: string;
  installedTag: string;
  latestTag: string;
  /** Its files are gone (a runner update wiped them): reinstall, not update. */
  needsReinstall: boolean;
};

export type ModUpdateReport = {
  updated: Array<{ id: string; tag: string }>;
  /** `tag` carries the error message for these. */
  failed: Array<{ id: string; tag: string }>;
};
