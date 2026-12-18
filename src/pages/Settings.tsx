import { useEffect, useState } from "react";
import type { ReactNode } from "react";
import { AlertTriangle, Check, FolderInput, FolderOpen, Plus, RefreshCw, Trash2 } from "lucide-react";
import { api, errorText } from "@/lib/api";
import { bytes } from "@/lib/format";
import type {
  CacheReport,
  Config,
  DiskInfo,
  DriverCache,
  EnvRow,
  ForeignInstall,
  SharedStatus,
} from "@/lib/types";
import type { Launcher } from "@/lib/useLauncher";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader } from "@/components/ui/card";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Progress } from "@/components/ui/progress";
import { Switch } from "@/components/ui/switch";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";

export function Settings({ launcher }: { launcher: Launcher }) {
  const { boot } = launcher;
  const [form, setForm] = useState<Config | null>(boot?.config ?? null);
  const [saving, setSaving] = useState(false);
  const [moveOpen, setMoveOpen] = useState(false);
  const [moveTarget, setMoveTarget] = useState<string | null>(null);
  const [movePath, setMovePath] = useState("");
  const [targetDisk, setTargetDisk] = useState<DiskInfo | null>(null);
  const [probing, setProbing] = useState(false);
  const [autosaving, setAutosaving] = useState(false);
  const [installs, setInstalls] = useState<ForeignInstall[] | null>(null);
  const [inspecting, setInspecting] = useState<string | null>(null);
  const [importOpen, setImportOpen] = useState(false);
  const [importTarget, setImportTarget] = useState<ForeignInstall | null>(null);
  const [importing, setImporting] = useState(false);
  const [shared, setShared] = useState<SharedStatus | null>(null);
  const [cacheReport, setCacheReport] = useState<CacheReport | null>(null);
  const [tab, setTab] = useState("game");
  const [driverCache, setDriverCache] = useState<DriverCache | null>(null);
  const [movingCache, setMovingCache] = useState(false);
  const [movingStray, setMovingStray] = useState<string | null>(null);
  const [sharing, setSharing] = useState(false);
  const [copying, setCopying] = useState<string | null>(null);

  useEffect(() => {
    const handler = (event: Event) => {
      const target = (event as CustomEvent<string>).detail;
      if (target) setTab(target);
    };
    window.addEventListener("larp-tour-tab", handler);
    return () => window.removeEventListener("larp-tour-tab", handler);
  }, []);

  const loadStorageInfo = launcher.loadStorageInfo;
  const storageLoading = launcher.storageLoading;
  useEffect(() => {
    let alive = true;
    void loadStorageInfo().then((info) => {
      if (!alive) return;
      setShared(info.shared);
      setDriverCache(info.driver);
      setCacheReport(info.cache);
    });
    return () => {
      alive = false;
    };
  }, [loadStorageInfo]);

  const moveCacheTo = async (target: string) => {
    setMovingCache(true);
    try {
      const report = await api.moveDriverCache(target);
      setDriverCache(report);
      launcher.toast("success", `Shader cache moved to ${report.target}`);
    } catch (error) {
      launcher.toast("error", errorText(error));
    } finally {
      setMovingCache(false);
    }
  };

  const browseCacheMove = async () => {
    const picked = await api.pickFolder();
    if (picked) await moveCacheTo(picked);
  };

  // A fork that wrote its cache outside its folder (larp-more-better and
  // %LOCALAPPDATA%\larp-epoch3-frontier): move it beside the runner.
  const adoptStray = async (id: string) => {
    setMovingStray(id);
    try {
      const report = await api.adoptStrayCache(id);
      setCacheReport(report);
      launcher.toast("success", "Cache moved — the runner keeps using it from its new folder.");
    } catch (error) {
      launcher.toast("error", errorText(error));
    } finally {
      setMovingStray(null);
    }
  };

  const straysBlock = cacheReport?.strays.length ? (
    <div className="space-y-2 border-t border-border/60 pt-2">
      <p className="text-[11.5px] text-amber">
        Written outside the runner folder, on the system drive:
      </p>
      {cacheReport.strays.map((stray) => (
        <div key={stray.id} className="flex flex-wrap items-center justify-between gap-2">
          <span className="min-w-0 flex-1 text-[11.5px] text-muted-foreground">
            <span className="text-foreground/90">{stray.label}</span>{" "}
            <span className="tabular-nums">{bytes(stray.bytes)}</span> at{" "}
            <span className="break-all font-mono">{stray.path}</span>
          </span>
          <Button
            variant="secondary"
            size="sm"
            title={stray.target}
            loading={movingStray === stray.id}
            disabled={!!movingStray}
            onClick={() => void adoptStray(stray.id)}
          >
            <FolderInput />
            Move off C:
          </Button>
        </div>
      ))}
      <p className="text-[11px] text-muted-foreground">
        The files are copied beside the runner, checked, and a junction is left behind, so the
        fork keeps its cache and nothing is recompiled. From then on the launcher points the fork
        at the new folder on every start.
      </p>
    </div>
  ) : null;

  const linkShared = async () => {
    setSharing(true);
    try {
      const report = await api.enableSharedSaves();
      setShared(report);
      launcher.toast(
        "success",
        report.backup ? `Linked. Saves backed up to ${report.backup}` : "Linked.",
      );
    } catch (error) {
      launcher.toast("error", errorText(error));
    } finally {
      setSharing(false);
      await launcher.refresh();
    }
  };

  const copySavesInto = async (id: string) => {
    setCopying(id);
    try {
      const report = await api.refreshSaveCopy(id);
      setShared(report);
      const name = boot?.runners.find((runner) => runner.id === id)?.name ?? id;
      launcher.toast(
        "success",
        report.backup
          ? `Copied the saves into ${name}. Its previous store is at ${report.backup}`
          : `Copied the saves into ${name}.`,
      );
    } catch (error) {
      launcher.toast("error", errorText(error));
    } finally {
      setCopying(null);
    }
  };

  useEffect(() => {
    let alive = true;
    api
      .scanInstalls()
      .then((list) => alive && setInstalls(list))
      .catch(() => alive && setInstalls([]));
    return () => {
      alive = false;
    };
  }, []);

  useEffect(() => {
    if (boot && !form) setForm(boot.config);
  }, [boot, form]);

  if (!boot || !form) return null;

  const update = (patch: Partial<Config>) =>
    setForm((current) => (current ? { ...current, ...patch } : current));
  const dirty = JSON.stringify(form) !== JSON.stringify(boot.config);

  const save = async () => {
    setSaving(true);
    const saved = await launcher.saveSettings(form);
    if (saved) {
      setForm(saved);
      launcher.toast("success", "Settings saved.");
    }
    setSaving(false);
  };

  // Autosave: anything the user changes is written after a short pause, so the
  // page never sits on a stale "unsaved" state (and a failed write keeps the
  // dirty marker up).
  const saveSettings = launcher.saveSettings;
  useEffect(() => {
    if (!boot || !form) return;
    if (JSON.stringify(form) === JSON.stringify(boot.config)) return;
    const timer = window.setTimeout(async () => {
      setAutosaving(true);
      const saved = await saveSettings(form);
      if (saved) setForm(saved);
      setAutosaving(false);
    }, 700);
    return () => window.clearTimeout(timer);
  }, [form, boot?.config, saveSettings]);

  const saveNow = async (patch: Partial<Config>) => {
    update(patch);
    await launcher.saveSettings(patch);
  };

  const browseFolder = async () => {
    try {
      const picked = await api.pickFolder();
      if (picked) update({ gameDir: picked });
    } catch (error) {
      launcher.toast("error", errorText(error));
    }
  };

  const browseExe = async () => {
    try {
      const picked = await api.pickExecutable();
      if (picked) update({ gameExe: picked });
    } catch (error) {
      launcher.toast("error", errorText(error));
    }
  };

  const setEnv = (rows: EnvRow[]) => update({ envOverrides: rows });

  const applyRecommendation = async () => {
    const saved = await launcher.applyRecommendation();
    if (saved) setForm(saved);
  };

  const probeMove = async (path: string) => {
    if (!path.trim()) return;
    setProbing(true);
    try {
      const info = await api.diskInfo(path);
      setTargetDisk(info);
      setMoveTarget(path);
    } catch (error) {
      launcher.toast("error", errorText(error));
    } finally {
      setProbing(false);
    }
  };

  const startMove = () => {
    setMoveOpen(true);
    setTargetDisk(null);
    setMoveTarget(null);
    setMovePath("");
  };

  const browseMove = async () => {
    const picked = await api.pickFolder();
    if (picked) {
      setMovePath(picked);
      await probeMove(picked);
    }
  };

  const confirmMove = async () => {
    const target = moveTarget ?? movePath.trim();
    if (!target) return;
    if (target !== moveTarget) {
      await probeMove(target);
      return;
    }
    const report = await launcher.moveDataFolder(target);
    if (report) setMoveOpen(false);
  };

  const hardware = launcher.hardware;

  const openImport = async (path: string) => {
    setInspecting(path);
    try {
      const info = await api.inspectInstall(path);
      setImportTarget(info);
      setImportOpen(true);
    } catch (error) {
      launcher.toast("error", errorText(error));
    } finally {
      setInspecting(null);
    }
  };

  const browseImport = async () => {
    try {
      const picked = await api.pickFolder();
      if (picked) await openImport(picked);
    } catch (error) {
      launcher.toast("error", errorText(error));
    }
  };

  const startImport = async () => {
    if (!importTarget) return;
    setImporting(true);
    try {
      await api.importInstall(importTarget.path);
      await launcher.refresh();
      setImportOpen(false);
      setInstalls(await api.scanInstalls().catch(() => []));
      launcher.toast("success", `Using ${importTarget.runnerName} from its own folder. You can play now.`);
    } catch (error) {
      launcher.toast("error", errorText(error));
    } finally {
      setImporting(false);
    }
  };

  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto max-w-[920px] px-7 py-6">
        <header className="mb-6 flex items-end justify-between gap-4">
          <div>
            <h1 className="text-[22px] font-semibold tracking-tight">Settings</h1>
            <p className="mt-1 text-[13px] text-muted-foreground">
              Game location, launch profile and launcher behaviour.
            </p>
          </div>
          <div className="flex items-center gap-2">
            <span
              className={
                autosaving ? "text-xs text-muted-foreground" : dirty ? "text-xs text-amber" : "text-xs text-emerald/80"
              }
            >
              {autosaving ? "Saving…" : dirty ? "Unsaved changes" : "Saved"}
            </span>
            <Button variant="default" disabled={!dirty} loading={saving} onClick={() => void save()}>
              <Check />
              Save
            </Button>
          </div>
        </header>

        <Tabs
          value={tab}
          className="space-y-5"
          onValueChange={(next) => {
            setTab(next);
            // These panes show live disk state; refresh when the user opens them.
            // The launcher reuses a 30s-old measurement, so this is cheap.
            if (next === "advanced") {
              void loadStorageInfo().then((info) => setShared(info.shared));
            }
            if (next === "storage") {
              void loadStorageInfo().then((info) => {
                setDriverCache(info.driver);
                setCacheReport(info.cache);
              });
            }
          }}
        >
          <TabsList className="grid w-full max-w-[550px] grid-cols-5">
            <TabsTrigger value="game">Game</TabsTrigger>
            <TabsTrigger value="performance">Performance</TabsTrigger>
            <TabsTrigger value="advanced">Advanced</TabsTrigger>
            <TabsTrigger value="storage">Storage</TabsTrigger>
            <TabsTrigger value="about">About</TabsTrigger>
          </TabsList>

          <TabsContent value="game" className="space-y-5">
          <Card data-tour="settings-game">
            <CardHeader className="pb-3">
              <h2 className="text-[15px] font-semibold">Game</h2>
              <p className="text-xs text-muted-foreground">
                The runner is pointed at this folder on every launch.
              </p>
            </CardHeader>
            <CardContent className="space-y-4 pt-0">
              <Field
                label="Game folder"
                hint="The folder that contains your game executable. Written to game-dir.txt for packages that read it."
              >
                <div className="flex gap-2">
                  <Input
                    aria-label="Game folder"
                    value={form.gameDir}
                    placeholder="C:\\Games\\Your Game"
                    onChange={(event) => update({ gameDir: event.target.value })}
                  />
                  <Button variant="secondary" onClick={() => void browseFolder()}>
                    <FolderOpen />
                    Browse
                  </Button>
                </div>
              </Field>

              <Field
                label="Game executable"
                hint="The .exe inside the game folder. Some runners use it to start the title directly."
              >
                <div className="flex gap-2">
                  <Input
                    aria-label="Game executable"
                    value={form.gameExe}
                    placeholder="C:\\Games\\Your Game\\game.exe"
                    onChange={(event) => update({ gameExe: event.target.value })}
                  />
                  <Button variant="secondary" onClick={() => void browseExe()}>
                    <FolderOpen />
                    Browse
                  </Button>
                </div>
              </Field>

              {form.gameDir && !form.gameExe && (
                <p className="rounded-lg border border-amber/25 bg-amber/[0.06] px-3 py-2 text-xs text-amber/90">
                  Pick the game executable too, so the launcher can verify the setup before starting.
                </p>
              )}
            </CardContent>
          </Card>

          <Card data-tour="settings-profile">
            <CardHeader className="pb-3">
              <h2 className="text-[15px] font-semibold">Launch profile</h2>
              <p className="text-xs text-muted-foreground">
                Console and GPU presets are applied to every launch.
              </p>
            </CardHeader>
            <CardContent className="grid grid-cols-1 gap-5 pt-0 md:grid-cols-2">
              <Field
                label="Console mode"
                hint="Series S renders at 1080p, Series X at 4K. Runner default leaves it to the package."
              >
                <ToggleGroup
                  type="single"
                  value={form.consoleMode}
                  onValueChange={(value) => value && update({ consoleMode: value as Config["consoleMode"] })}
                  className="w-fit"
                >
                  <ToggleGroupItem value="x" aria-label="Series X">
                    Series X
                  </ToggleGroupItem>
                  <ToggleGroupItem value="s" aria-label="Series S">
                    Series S
                  </ToggleGroupItem>
                  <ToggleGroupItem value="off" aria-label="Runner default">
                    Default
                  </ToggleGroupItem>
                </ToggleGroup>
              </Field>
              <Field label="GPU profile" hint="Selects the recommended environment for your graphics card.">
                <ToggleGroup
                  type="single"
                  value={form.gpu}
                  onValueChange={(value) => value && update({ gpu: value as Config["gpu"] })}
                  className="w-fit"
                >
                  <ToggleGroupItem value="nvidia" aria-label="NVIDIA">
                    NVIDIA
                  </ToggleGroupItem>
                  <ToggleGroupItem value="amd" aria-label="AMD Radeon">
                    AMD Radeon
                  </ToggleGroupItem>
                </ToggleGroup>
              </Field>
            </CardContent>
          </Card>
          </TabsContent>

          <TabsContent value="performance" className="space-y-5">
          <Card>
            <CardHeader className="flex-row items-start justify-between pb-3">
              <div>
                <h2 className="text-[15px] font-semibold">Recommended setup</h2>
                <p className="text-xs text-muted-foreground">Detected on this PC, applied to every launch.</p>
              </div>
              <Button variant="ghost" size="sm" onClick={() => void launcher.refreshHardware(true)}>
                <RefreshCw />
                Refresh
              </Button>
            </CardHeader>
            <CardContent className="pt-0">
              {!hardware ? (
                <p className="rounded-lg border border-dashed border-border px-4 py-5 text-center text-xs text-muted-foreground">
                  Detecting hardware…
                </p>
              ) : (
                <>
                  <div className="grid grid-cols-2 gap-3 md:grid-cols-3">
                    <Spec label="GPU" value={hardware.hardware.gpu || "Unknown"} />
                    <Spec
                      label="VRAM"
                      value={hardware.hardware.vramMb > 0 ? `${(hardware.hardware.vramMb / 1024).toFixed(0)} GB` : "Unknown"}
                    />
                    <Spec label="Driver" value={hardware.hardware.driver || "—"} />
                    <Spec
                      label="CPU"
                      value={
                        hardware.hardware.cpu
                          ? `${hardware.hardware.cpu} · ${hardware.hardware.cores}C/${hardware.hardware.threads}T`
                          : "Unknown"
                      }
                    />
                    <Spec
                      label="RAM"
                      value={hardware.hardware.ramGb > 0 ? `${hardware.hardware.ramGb} GB` : "Unknown"}
                    />
                    <Spec
                      label="OS"
                      value={
                        hardware.hardware.os
                          ? `${hardware.hardware.os.replace("Microsoft ", "")} · ${hardware.hardware.osBuild}`
                          : "Unknown"
                      }
                    />
                    <Spec
                      label="HAGS"
                      value={hardware.hardware.hags === null ? "Unknown" : hardware.hardware.hags ? "On" : "Off"}
                    />
                    <Spec
                      label="Page file"
                      value={
                        hardware.hardware.pageFileAuto
                          ? "System managed"
                          : hardware.hardware.pageFileMaxMb > 0
                            ? `${(hardware.hardware.pageFileMaxMb / 1024).toFixed(0)} GB max`
                            : "Unknown"
                      }
                    />
                  </div>

                  <div className="mt-4 rounded-lg border border-primary/20 bg-primary/[0.05] p-4">
                    <p className="flex items-center gap-2 text-[13px] font-medium">
                      <Badge variant="cyan" className="px-1.5 py-0">
                        Recommended
                      </Badge>
                      {hardware.recommendation.headline}
                    </p>
                    <ul className="mt-2 space-y-1">
                      {hardware.recommendation.notes.map((note, index) => (
                        <li key={index} className="flex gap-2 text-xs leading-5 text-muted-foreground">
                          <span className="mt-[7px] size-1 shrink-0 rounded-full bg-primary/60" />
                          {note}
                        </li>
                      ))}
                      {hardware.recommendation.notes.length === 0 && (
                        <li className="text-xs text-muted-foreground">
                          Your hardware fits the default profile; no special options needed.
                        </li>
                      )}
                    </ul>

                    {hardware.recommendation.settings.length > 0 && (
                      <div className="mt-3 space-y-1 rounded-md border border-border/70 bg-background/40 px-3 py-2">
                        <p className="text-[10.5px] uppercase tracking-wide text-muted-foreground">Apply writes</p>
                        {hardware.recommendation.settings.map((item, index) => (
                          <p
                            key={index}
                            className="flex flex-wrap items-baseline gap-x-2 text-[11.5px] leading-5"
                            title={item.why}
                          >
                            <span className="w-[78px] shrink-0 font-mono text-[10.5px] text-muted-foreground">
                              {item.file}
                            </span>
                            <span className="font-mono">{item.key}</span>
                            <span className="text-muted-foreground">=</span>
                            <span className="font-mono text-foreground">{item.value}</span>
                          </p>
                        ))}
                      </div>
                    )}
                  </div>

                  <div className="mt-3 flex items-center justify-between gap-3">
                    <p className="text-[11.5px] text-muted-foreground">
                      Sets the console profile and GPU profile, then writes the recommended keys into the selected
                      runner's own files (the stream budget needs a runner that has options.ini, such as LarpCity).
                      Your game folder is kept.
                    </p>
                    <Button variant="default" onClick={() => void applyRecommendation()}>
                      <Check />
                      Apply
                    </Button>
                  </div>
                </>
              )}
            </CardContent>
          </Card>
          </TabsContent>

          <TabsContent value="advanced" className="space-y-5">
          <Card>
            <CardHeader className="flex-row items-start justify-between pb-3">
              <div>
                <h2 className="text-[15px] font-semibold">Environment variables</h2>
                <p className="text-xs text-muted-foreground">
                  Applied to every launch. Your values win over a runner's defaults.
                </p>
              </div>
              <Button
                variant="ghost"
                size="sm"
                onClick={() => setEnv([...form.envOverrides, { name: "", value: "" }])}
              >
                <Plus />
                Add
              </Button>
            </CardHeader>
            <CardContent className="pt-0">
              {form.envOverrides.length === 0 ? (
                <p className="rounded-lg border border-dashed border-border px-4 py-5 text-center text-xs text-muted-foreground">
                  No overrides. The runner's own recommended settings are used.
                </p>
              ) : (
                <div className="space-y-2">
                  {form.envOverrides.map((row, index) => (
                    <div key={index} className="flex items-center gap-2">
                      <Input
                        className="font-mono text-xs"
                        value={row.name}
                        placeholder="LARP_VARIABLE"
                        onChange={(event) => {
                          const next = [...form.envOverrides];
                          next[index] = { ...row, name: event.target.value.toUpperCase() };
                          setEnv(next);
                        }}
                      />
                      <span className="text-muted-foreground">=</span>
                      <Input
                        className="font-mono text-xs"
                        value={row.value}
                        placeholder="value"
                        onChange={(event) => {
                          const next = [...form.envOverrides];
                          next[index] = { ...row, value: event.target.value };
                          setEnv(next);
                        }}
                      />
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label="Remove this variable"
                        onClick={() => setEnv(form.envOverrides.filter((_, i) => i !== index))}
                      >
                        <Trash2 />
                      </Button>
                    </div>
                  ))}
                </div>
              )}
            </CardContent>
          </Card>

          <Card>
            <CardHeader className="pb-3">
              <h2 className="text-[15px] font-semibold">Advanced</h2>
              <p className="text-xs text-muted-foreground">Fine tuning for power users.</p>
            </CardHeader>
            <CardContent className="space-y-4 pt-0">
              <Field
                label="Extra arguments"
                hint="Appended to the runner's own command line. The packaged .cmd scripts build their own arguments, so use options.ini for those."
              >
                <Input
                  className="font-mono text-xs"
                  value={form.extraArgs}
                  placeholder="--console series-x --stream-budget 3000"
                  onChange={(event) => update({ extraArgs: event.target.value })}
                />
              </Field>

              <Field
                label="GitHub token (optional)"
                hint="Anonymous GitHub API calls are capped at 60 an hour per IP, shared by every app on the machine. A personal access token needs no scopes for public repositories and raises that to 5 000, so update and mod checks stop running out."
              >
                <Input
                  className="font-mono text-xs"
                  type="password"
                  value={form.githubToken}
                  placeholder="ghp_… / github_pat_…"
                  onChange={(event) => update({ githubToken: event.target.value })}
                />
              </Field>

              <ToggleRow
                title="Check for updates on start"
                description="Asks GitHub once when the launcher opens."
                checked={form.autoCheckUpdates}
                onChange={(value) => void saveNow({ autoCheckUpdates: value })}
              />
              <ToggleRow
                title="Reduce motion"
                description="Turns off the small transitions and animations."
                checked={form.reducedMotion}
                onChange={(value) => void saveNow({ reducedMotion: value })}
              />
            </CardContent>
          </Card>

          <Card>
            <CardHeader className="pb-3">
              <h2 className="text-[15px] font-semibold">About</h2>
              <p className="text-xs text-muted-foreground">Larp Launcher 0.2.0</p>
            </CardHeader>
            <CardContent className="pt-0">
              <p className="text-xs leading-6 text-muted-foreground">
                A fast, self-healing runner launcher. Downloads are size-checked and SHA-256 verified when the release
                publishes a digest, installs keep your saves, mods and cache, and the console streams straight into
                this window.
              </p>
              <p className="mt-2 text-[11.5px] text-muted-foreground">
                No game files, keys or SDKs are included or downloaded.
              </p>
              <Button variant="secondary" size="sm" className="mt-3" onClick={launcher.openOnboarding}>
                Show the welcome tour
              </Button>
            </CardContent>
          </Card>
          <Card data-tour="shared-saves">
            <CardHeader className="flex-row items-start justify-between pb-3">
              <div>
                <h2 className="text-[15px] font-semibold">Shared saves &amp; shader cache</h2>
                <p className="text-xs text-muted-foreground">
                  Every installed fork can read one 7952987A save store: one runner's folder owns
                  it and the rest link to it. No LarpCity install required.
                </p>
              </div>
              {shared?.linked && (
                <Badge variant="emerald" dot>
                  Linked
                </Badge>
              )}
            </CardHeader>
            <CardContent className="space-y-3 pt-0 text-[12.5px] leading-5">
              {!shared ? (
                <p className="text-muted-foreground">Checking…</p>
              ) : !shared.available ? (
                <p className="text-muted-foreground">{shared.detail}</p>
              ) : shared.linked ? (
                <>
                  <p className="text-muted-foreground">
                    Every linked runner — and its own launcher through{" "}
                    <span className="font-mono text-foreground/90">%LOCALAPPDATA%\larp</span> — reads
                    and writes{" "}
                    <span className="font-mono text-foreground/90">{shared.canonical}\data</span>.
                    Where LarpCity is installed, VODKA also shares its pipeline cache; a fork with
                    its own cache layout (larp-more-better's cache-v06) keeps that local. A snapshot
                    of the saves is taken before each launch (the last five are kept), and only one
                    runner can run at a time while they share the store.
                  </p>
                  {shared.backup && (
                    <p className="text-[11.5px] text-muted-foreground">
                      Pre-link copy:{" "}
                      <span className="font-mono text-foreground/80">{shared.backup}</span>
                    </p>
                  )}
                </>
              ) : (
                <>
                  <p className="text-muted-foreground">{shared.detail}</p>
                  <p className="text-[11.5px] text-muted-foreground">
                    The store owner's saves are copied to a timestamped backup under the launcher's
                    data folder first. Its saves win on conflict; saves that exist only in another
                    fork are merged in. VODKA's shader cache is shared in place where LarpCity is
                    installed. Each fork keeps its own settings.ini.
                  </p>
                  <Button onClick={() => void linkShared()} loading={sharing}>
                    <FolderInput />
                    Link runners together
                  </Button>
                </>
              )}

              {shared?.copies.map((id) => {
                const name = boot.runners.find((runner) => runner.id === id)?.name ?? id;
                return (
                  <div key={id} className="rounded-lg border border-border bg-background/40 p-3">
                    <p className="text-[11.5px] leading-5 text-muted-foreground">
                      <span className="text-foreground/90">{name}</span> refuses linked folders: its
                      own launcher rejects a junction inside its install and exits with
                      <span className="font-mono"> link</span>. Copy the saves into it instead — its
                      current store is backed up first.
                    </p>
                    <Button
                      variant="secondary"
                      size="sm"
                      className="mt-2"
                      loading={copying === id}
                      onClick={() => void copySavesInto(id)}
                    >
                      <FolderInput />
                      Copy saves into {name}
                    </Button>
                  </div>
                );
              })}
            </CardContent>
          </Card>
          </TabsContent>

          <TabsContent value="storage" className="space-y-5">
          <Card data-tour="storage-import">
            <CardHeader className="flex-row items-start justify-between pb-3">
              <div>
                <h2 className="text-[15px] font-semibold">Use an existing install</h2>
                <p className="text-xs text-muted-foreground">
                  Already have a larpcity folder from another launcher? Use it where it sits — nothing is copied or
                  moved, and both launchers keep working.
                </p>
              </div>
              <Button variant="secondary" size="sm" loading={!!inspecting} onClick={() => void browseImport()}>
                <FolderOpen />
                Browse…
              </Button>
            </CardHeader>
            <CardContent className="space-y-2 pt-0">
              {installs === null && (
                <p className="rounded-lg border border-dashed border-border px-4 py-4 text-center text-xs text-muted-foreground">
                  Looking for community folders…
                </p>
              )}
              {installs?.length === 0 && (
                <p className="rounded-lg border border-dashed border-border px-4 py-4 text-center text-xs text-muted-foreground">
                  Nothing found in the usual places (your game's cnf folder, %LOCALAPPDATA%\CNF-Larp). Use Browse… and
                  pick the folder that contains series-x.cmd.
                </p>
              )}
              {installs?.map((item) => (
                <div
                  key={item.path}
                  className="flex items-center gap-3 rounded-lg border border-border bg-background/40 px-3 py-2"
                >
                  <div className="min-w-0 flex-1">
                    <p className="flex items-center gap-2 text-[12.5px]">
                      <span className="truncate font-medium">{item.runnerName}</span>
                      {item.version && (
                        <span className="shrink-0 font-mono text-[11px] text-muted-foreground">{item.version}</span>
                      )}
                      {item.hasMods && <Badge variant="neutral">mods</Badge>}
                    </p>
                    <p className="truncate font-mono text-[11px] text-muted-foreground" title={item.path}>
                      {item.path}
                    </p>
                  </div>
                  {item.alreadyInstalled ? (
                    <div className="flex items-center gap-2">
                      <Badge variant="emerald">In use</Badge>
                    </div>
                  ) : (
                    <div className="flex items-center gap-2">
                      {item.inUseElsewhere && (
                        <Badge variant="neutral" className="hidden sm:inline-flex">
                          switch
                        </Badge>
                      )}
                      <Button
                        variant="soft"
                        size="sm"
                        loading={inspecting === item.path}
                        onClick={() => void openImport(item.path)}
                      >
                        Use
                      </Button>
                    </div>
                  )}
                </div>
              ))}
            </CardContent>
          </Card>

          <Card data-tour="storage-data">
            <CardHeader className="pb-3">
              <h2 className="text-[15px] font-semibold">Storage</h2>
              <p className="text-xs text-muted-foreground">Everything the launcher owns lives here.</p>
            </CardHeader>
            <CardContent className="space-y-2 pt-0">
              <PathRow label="Launcher data" path={boot.paths.root} onOpen={() => void api.openFolder("root")} />
              <PathRow
                label="Installed runners"
                path={boot.paths.runners}
                onOpen={() => void api.openFolder("runners")}
              />
              <PathRow label="Logs" path={boot.paths.logs} onOpen={() => void api.openFolder("logs")} />
              <PathRow
                label="Download cache"
                path={`${boot.paths.dataRoot}\\downloads`}
                onOpen={() => void api.openFolder("downloads")}
              />

              <div className="rounded-lg border border-border bg-background/40 p-3">
                <div className="flex items-start justify-between gap-3">
                  <div className="min-w-0">
                    <p className="text-[10.5px] uppercase tracking-wide text-muted-foreground">Data folder</p>
                    <p className="truncate font-mono text-[11.5px] text-foreground/80" title={boot.paths.dataRoot}>
                      {boot.paths.dataRoot}
                    </p>
                  </div>
                  <Button
                    variant="secondary"
                    size="sm"
                    loading={probing}
                    onClick={() => void startMove()}
                  >
                    <FolderInput />
                    Move…
                  </Button>
                </div>

                {launcher.disk && launcher.disk.totalBytes > 0 && (
                  <>
                    <Progress
                      className="mt-3"
                      value={
                        ((launcher.disk.totalBytes - launcher.disk.freeBytes) / launcher.disk.totalBytes) * 100
                      }
                      tone={launcher.disk.lowSpace ? "amber" : "cyan"}
                    />
                    <div className="mt-1.5 flex items-center justify-between text-[11px] text-muted-foreground">
                      <span>
                        {bytes(launcher.disk.freeBytes)} free of {bytes(launcher.disk.totalBytes)}
                      </span>
                      {launcher.disk.lowSpace && (
                        <span className="text-amber">low space</span>
                      )}
                    </div>
                  </>
                )}

                {launcher.disk?.warnings.map((warning, index) => (
                  <p
                    key={index}
                    className="mt-2 flex items-start gap-2 rounded-md border border-amber/25 bg-amber/[0.06] px-2.5 py-1.5 text-[11.5px] leading-5 text-amber/90"
                  >
                    <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
                    {warning}
                  </p>
                ))}

                {launcher.disk?.mediaType === "hdd" && (
                  <p className="mt-2 text-[11px] text-muted-foreground">Media: mechanical drive</p>
                )}
              </div>

              <p className="pt-1 text-[11.5px] leading-5 text-muted-foreground">
                Installs are staged next to the runner folder and swapped in only after extraction succeeds, so an
                interrupted update never leaves a half-written runner.
              </p>
            </CardContent>
          </Card>
          <Card data-tour="storage-cache">
            <CardHeader className="flex-row items-start justify-between pb-3">
              <div>
                <h2 className="text-[15px] font-semibold">Shader &amp; pipeline cache</h2>
                <p className="text-xs text-muted-foreground">
                  Where every fork writes compiled pipelines and shader translations.
                </p>
              </div>
              {cacheReport?.linked && (
                <Badge variant="emerald" dot>
                  Shared
                </Badge>
              )}
            </CardHeader>
            <CardContent className="space-y-3 pt-0 text-[12.5px] leading-5">
              {!cacheReport ? (
                <p className="text-muted-foreground">
                  {storageLoading ? "Calculating…" : "Checking…"}
                </p>
              ) : !cacheReport.path ? (
                <div className="space-y-3">
                  <p className="text-muted-foreground">{cacheReport.note}</p>
                  {straysBlock}
                </div>
              ) : (
                <>
                  <p className="text-muted-foreground">
                    <span className="font-medium text-foreground/90">{bytes(cacheReport.bytes)}</span>{" "}
                    at <span className="font-mono text-foreground/80">{cacheReport.path}</span>
                  </p>
                  <div className="space-y-1">
                    {cacheReport.sections.map((section) => (
                      <div key={section.name} className="flex items-baseline justify-between gap-3">
                        <span className="font-mono text-[11.5px] text-foreground/80">{section.name}</span>
                        <span className="text-[11.5px] tabular-nums text-muted-foreground">
                          {bytes(section.bytes)}
                          {section.modifiedUnix > 0 &&
                            ` · last write ${new Date(section.modifiedUnix * 1000).toLocaleString()}`}
                        </span>
                      </div>
                    ))}
                  </div>
                  <div className="space-y-1 border-t border-border/60 pt-2">
                    {cacheReport.runners.map((runner) => (
                      <p key={runner.id} className="text-[11.5px] text-muted-foreground">
                        <span className="text-foreground/90">{runner.name}</span>
                        {" → "}
                        <span className="font-mono">
                          {runner.cacheShared ? cacheReport.path : runner.cacheDir}
                        </span>
                        {!runner.cacheShared && (
                          <span className="text-amber"> (separate folder — not sharing)</span>
                        )}
                      </p>
                    ))}
                  </div>
                  {straysBlock}
                  <p className="text-[11.5px] text-muted-foreground">{cacheReport.note}</p>
                </>
              )}
            </CardContent>
          </Card>

          <Card>
            <CardHeader className="flex-row items-start justify-between pb-3">
              <div>
                <h2 className="text-[15px] font-semibold">NVIDIA shader cache</h2>
                <p className="text-xs text-muted-foreground">
                  The graphics driver's own compiled-shader store — separate from the runner's
                  pipeline cache, and usually the fastest-growing folder on the system drive.
                </p>
              </div>
              {driverCache && (
                <Badge variant={driverCache.moved ? "emerald" : "amber"} dot>
                  {driverCache.moved ? "elsewhere" : "system drive"}
                </Badge>
              )}
            </CardHeader>
            <CardContent className="space-y-2 pt-0 text-[12.5px] leading-5">
              {!driverCache ? (
                <p className="text-muted-foreground">
                  {storageLoading
                    ? "Calculating…"
                    : "Not created yet — start a game once, then come back here."}
                </p>
              ) : (
                <>
                  <p className="text-muted-foreground">
                    <span className="font-medium text-foreground/90">{bytes(driverCache.bytes)}</span>{" "}
                    at <span className="font-mono text-foreground/80">{driverCache.path}</span>
                  </p>
                  <p className="text-muted-foreground">
                    {driverCache.drive || "Its drive"} has{" "}
                    <span className={driverCache.low ? "font-medium text-amber" : "text-foreground/90"}>
                      {bytes(driverCache.free)} free
                    </span>{" "}
                    of {bytes(driverCache.total)}.
                  </p>
                  {driverCache.moved && (
                    <p className="text-[11.5px] text-muted-foreground">
                      Really stored at{" "}
                      <span className="font-mono text-foreground/80">{driverCache.target}</span>.
                    </p>
                  )}
                  {driverCache.low && (
                    <p className="text-[11.5px] text-amber">
                      That drive is nearly full — the driver cache only grows, so move it to a
                      roomier one.
                    </p>
                  )}
                  <div className="flex flex-wrap gap-2">
                    {driverCache.low && (() => {
                      const roomy = driverCache.volumes.find(
                        (volume) =>
                          !volume.current && volume.free > driverCache.bytes + 2 * 1024 ** 3,
                      );
                      return roomy ? (
                        <Button
                          loading={movingCache}
                          onClick={() => void moveCacheTo(`${roomy.root}\NvidiaDXCache`)}
                        >
                          <FolderInput />
                          Move to {roomy.root} ({bytes(roomy.free)} free)
                        </Button>
                      ) : null;
                    })()}
                    <Button variant="secondary" loading={movingCache} onClick={() => void browseCacheMove()}>
                      <FolderOpen />
                      Choose folder…
                    </Button>
                  </div>
                  <p className="text-[11.5px] text-muted-foreground">
                    Moving it leaves a junction behind, so the driver keeps writing there. The
                    cache is regenerable; no saves are involved. Close the game first.
                  </p>
                </>
              )}
            </CardContent>
          </Card>
          </TabsContent>

          <TabsContent value="about" className="space-y-5">
          <Card>
            <CardHeader className="pb-3">
              <h2 className="text-[15px] font-semibold">Larp Launcher</h2>
              <p className="text-xs text-muted-foreground">
                Version {__APP_VERSION__}
              </p>
            </CardHeader>
            <CardContent className="space-y-3">
              {launcher.appUpdate ? (
                <div className="space-y-2">
                  <p className="text-sm">
                    Update available: <strong>{launcher.appUpdate.version}</strong>
                  </p>
                  {launcher.appUpdate.body && (
                    <p className="text-xs text-muted-foreground whitespace-pre-wrap">
                      {launcher.appUpdate.body}
                    </p>
                  )}
                  <Button
                    onClick={() => void launcher.installAppUpdate()}
                    disabled={launcher.appUpdateInstalling}
                  >
                    {launcher.appUpdateInstalling ? "Installing…" : "Download & Install"}
                  </Button>
                </div>
              ) : (
                <div className="flex items-center gap-2">
                  <Button
                    variant="outline"
                    size="sm"
                    onClick={() => void launcher.checkAppUpdate()}
                    disabled={launcher.appUpdateChecking}
                  >
                    <RefreshCw
                      className={`h-4 w-4 mr-1 ${launcher.appUpdateChecking ? "animate-spin" : ""}`}
                    />
                    Check for launcher updates
                  </Button>
                  {!launcher.appUpdateChecking && (
                    <span className="text-xs text-muted-foreground">Up to date</span>
                  )}
                </div>
              )}
            </CardContent>
          </Card>

          <Card>
            <CardHeader className="pb-3">
              <h2 className="text-[15px] font-semibold">Links</h2>
            </CardHeader>
            <CardContent className="space-y-2 text-sm">
              <p>
                Source:{" "}
                <a
                  href="https://github.com/atef1995/LarpLauncher"
                  target="_blank"
                  rel="noreferrer"
                  className="underline"
                >
                  github.com/atef1995/LarpLauncher
                </a>
              </p>
              <p>License: GPL-3.0-only</p>
            </CardContent>
          </Card>
          </TabsContent>
        </Tabs>

        <Dialog open={moveOpen} onOpenChange={(open) => !launcher.moving && setMoveOpen(open)}>
          <DialogContent className="max-w-lg">
            <DialogHeader>
              <DialogTitle>Move launcher data</DialogTitle>
              <DialogDescription>
                Runners, downloads, logs, config and the install records all move together. A small
                location.json stays in AppData so the launcher can find the new folder.
              </DialogDescription>
            </DialogHeader>

            <div className="space-y-3">
              <div className="space-y-2">
                <Label htmlFor="move-target">New location</Label>
                <div className="flex gap-2">
                  <Input
                    id="move-target"
                    value={movePath}
                    spellCheck={false}
                    placeholder="D:\LarpLauncherData"
                    onChange={(event) => setMovePath(event.target.value)}
                    onBlur={() => void probeMove(movePath)}
                  />
                  <Button variant="secondary" onClick={() => void browseMove()}>
                    <FolderOpen />
                    Browse…
                  </Button>
                </div>
                {probing && <p className="text-[11.5px] text-muted-foreground">Checking…</p>}
              </div>

              {targetDisk && (
                <>
                  <div className="grid grid-cols-2 gap-3">
                    <Spec label="Free space" value={`${bytes(targetDisk.freeBytes)} of ${bytes(targetDisk.totalBytes)}`} />
                    <Spec label="Data to move" value={bytes(targetDisk.dataSizeBytes)} />
                  </div>
                  {targetDisk.totalBytes > 0 && (
                    <Progress
                      value={((targetDisk.totalBytes - targetDisk.freeBytes) / targetDisk.totalBytes) * 100}
                      tone={targetDisk.lowSpace ? "amber" : "cyan"}
                    />
                  )}

                  {targetDisk.warnings.map((warning, index) => (
                    <p
                      key={index}
                      className="flex items-start gap-2 rounded-md border border-amber/25 bg-amber/[0.06] px-2.5 py-2 text-[11.5px] leading-5 text-amber/90"
                    >
                      <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
                      {warning}
                    </p>
                  ))}

                  {!targetDisk.writable && (
                    <p className="rounded-md border border-destructive/25 bg-destructive/[0.07] px-2.5 py-2 text-[11.5px] text-destructive/90">
                      That folder is not writable.
                    </p>
                  )}
                  {!targetDisk.enoughSpace && targetDisk.dataSizeBytes > 0 && (
                    <p className="rounded-md border border-destructive/25 bg-destructive/[0.07] px-2.5 py-2 text-[11.5px] text-destructive/90">
                      Not enough room to move {bytes(targetDisk.dataSizeBytes)} there.
                    </p>
                  )}
                </>
              )}

              {launcher.moving && (
                <div className="space-y-1.5">
                  <Progress
                    value={launcher.moving.total > 0 ? (launcher.moving.done / launcher.moving.total) * 100 : 0}
                    indeterminate={launcher.moving.total === 0}
                  />
                  <p className="text-[11px] tabular-nums text-muted-foreground">
                    {bytes(launcher.moving.done)} / {bytes(launcher.moving.total)}
                  </p>
                </div>
              )}
            </div>

            <DialogFooter>
              <Button variant="ghost" disabled={!!launcher.moving} onClick={() => setMoveOpen(false)}>
                Cancel
              </Button>
              <Button
                variant="default"
                loading={!!launcher.moving}
                disabled={
                  !targetDisk?.writable ||
                  targetDisk.enoughSpace === false ||
                  !moveTarget
                }
                onClick={() => void confirmMove()}
              >
                <FolderInput />
                Move here
              </Button>
            </DialogFooter>
          </DialogContent>
        </Dialog>

        <Dialog open={importOpen} onOpenChange={(open) => !importing && setImportOpen(open)}>
          <DialogContent className="max-w-lg">
            <DialogHeader>
              <DialogTitle>Use {importTarget?.runnerName} in place</DialogTitle>
              <DialogDescription>
                The launcher will run this folder where it is. Nothing is copied or moved, and the other launcher keeps
                working.
              </DialogDescription>
            </DialogHeader>

            {importTarget && (
              <div className="space-y-3">
                <div className="rounded-lg border border-border bg-secondary/30 px-3 py-2">
                  <p className="text-[10.5px] uppercase tracking-wide text-muted-foreground">Source folder</p>
                  <p className="truncate font-mono text-[11.5px]" title={importTarget.path}>
                    {importTarget.path}
                  </p>
                </div>

                <div className="grid grid-cols-2 gap-3">
                  <Spec label="Version" value={importTarget.version || "unknown"} />
                  <Spec
                    label="Size"
                    value={`${bytes(importTarget.sizeBytes)} · ${importTarget.fileCount.toLocaleString()} files`}
                  />
                </div>

                {importTarget.inUseElsewhere && (
                  <p className="rounded-lg border border-amber/25 bg-amber/[0.06] px-3 py-2 text-[11.5px] leading-5 text-amber/90">
                    {importTarget.runnerName} currently runs from{" "}
                    <span className="font-mono">{importTarget.activeDir}</span>. Using this folder switches it here
                    {importTarget.activeIsManaged
                      ? ", and the launcher's own copy there is left on disk."
                      : "; the other folder is left alone."}
                  </p>
                )}

                <p className="text-[11.5px] leading-5 text-muted-foreground">
                  Play runs {importTarget.entry} from this folder. Saves, mods and cache stay exactly where they are.
                  Uninstalling forgets the folder and leaves your files alone.
                </p>
              </div>
            )}

            <DialogFooter>
              <Button variant="ghost" disabled={importing} onClick={() => setImportOpen(false)}>
                Cancel
              </Button>
              <Button
                variant="default"
                loading={importing}
                disabled={!importTarget || importTarget.alreadyInstalled}
                onClick={() => void startImport()}
              >
                <FolderInput />
                {importTarget?.inUseElsewhere ? "Switch to this folder" : "Use this folder"}
              </Button>
            </DialogFooter>
          </DialogContent>
        </Dialog>
      </div>
    </div>
  );
}

function Field({
  label,
  hint,
  children,
  className,
}: {
  label: string;
  hint?: string;
  children: ReactNode;
  className?: string;
}) {
  return (
    <div className={className}>
      <Label className="mb-1.5 block">{label}</Label>
      {children}
      {hint && <p className="mt-1.5 text-[11.5px] leading-5 text-muted-foreground">{hint}</p>}
    </div>
  );
}

function ToggleRow({
  title,
  description,
  checked,
  onChange,
}: {
  title: string;
  description: string;
  checked: boolean;
  onChange: (next: boolean) => void;
}) {
  return (
    <div className="flex items-center justify-between gap-4 rounded-lg border border-border bg-background/40 px-3.5 py-3">
      <div className="min-w-0">
        <p className="text-[13px]">{title}</p>
        <p className="text-[11.5px] text-muted-foreground">{description}</p>
      </div>
      <Switch checked={checked} onCheckedChange={onChange} aria-label={title} />
    </div>
  );
}

function Spec({ label, value }: { label: string; value: string }) {
  return (
    <div className="rounded-lg border border-border bg-background/40 px-3 py-2">
      <span className="block text-[10px] uppercase tracking-wide text-muted-foreground">{label}</span>
      <span className="mt-0.5 block truncate text-xs text-foreground/90" title={value}>
        {value}
      </span>
    </div>
  );
}

function PathRow({ label, path, onOpen }: { label: string; path: string; onOpen: () => void }) {
  return (
    <div className="flex items-center gap-3 rounded-lg border border-border bg-background/40 px-3 py-2">
      <span className="w-[132px] shrink-0 text-[10.5px] uppercase tracking-wide text-muted-foreground">
        {label}
      </span>
      <span className="min-w-0 flex-1 truncate font-mono text-[11.5px] text-foreground/80" title={path}>
        {path}
      </span>
      <Button variant="ghost" size="icon-sm" onClick={onOpen} aria-label={`Open ${label}`}>
        <FolderOpen />
      </Button>
    </div>
  );
}
