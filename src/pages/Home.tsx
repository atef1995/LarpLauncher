import { useEffect, useState } from "react";
import {
  ChevronRight,
  Cpu,
  Download,
  Gamepad2,
  HardDrive,
  Info,
  Layers,
  Play,
  RefreshCw,
  Sparkles,
  Square,
} from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { api } from "@/lib/api";
import { cn } from "@/lib/utils";
import { bytes, percent, shortPath, timeAgo } from "@/lib/format";
import type { Launcher } from "@/lib/useLauncher";
import type { Page } from "@/components/Sidebar";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader } from "@/components/ui/card";
import { Progress } from "@/components/ui/progress";

export function Home({ launcher, onNavigate }: { launcher: Launcher; onNavigate: (page: Page) => void }) {
  const { boot, logs, progress, updates, seedLog } = launcher;
  const hardware = launcher.hardware;
  const [applyingRec, setApplyingRec] = useState(false);

  const selected = boot
    ? boot.runners.find((runner) => runner.id === boot.config.selectedRunner) ??
      boot.runners.find((runner) => runner.installed) ??
      boot.runners[0]
    : undefined;

  const rec = hardware?.recommendation ?? null;
  const recGpu = rec ? (rec.runnerId === "larp-amd" ? "amd" : "nvidia") : null;
  // Hide once the machine profile is saved. The runner is not part of this:
  // Apply writes to whichever runner is installed, it does not switch people
  // off VODKA onto the recommended LarpCity build.
  const recApplied =
    !!rec &&
    !!boot &&
    boot.config.consoleMode === rec.consoleMode &&
    boot.config.gpu === recGpu;
  const recChips = rec
    ? rec.settings.filter((item) => ["stream_budget", "texture_detail", "upscaler"].includes(item.key))
    : [];

  const applyRecommended = async () => {
    setApplyingRec(true);
    try {
      await launcher.applyRecommendation();
    } finally {
      setApplyingRec(false);
    }
  };

  useEffect(() => {
    if (!selected) return;
    if ((logs[selected.id]?.length ?? 0) > 0) return;
    api
      .readLogs(selected.id)
      .then((lines) => seedLog(selected.id, lines.slice(-40)))
      .catch(() => undefined);
  }, [selected?.id]);

  if (!boot) return null;

  const { config, runners } = boot;
  const installed = runners.filter((runner) => runner.installed).length;
  const available = Object.values(updates).filter((item) => item.hasUpdate).length;
  const gameReady = Boolean(config.gameDir && config.gameExe);

  if (!selected) {
    return (
      <div className="grid h-full place-items-center p-8">
        <p className="text-muted-foreground">No runners are configured.</p>
      </div>
    );
  }

  const busy = selected.busy;
  const progressValue = progress[selected.id];
  const recent = (logs[selected.id] ?? []).slice(-7);

  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto max-w-[1100px] px-7 py-6">
        <header className="mb-6 flex items-end justify-between gap-4" data-tour="home-hero">
          <div>
            <h1 className="text-[22px] font-semibold tracking-tight">Ready when you are</h1>
            <p className="mt-1 text-[13px] text-muted-foreground">
              {gameReady
                ? "Everything is set up. Pick a runner and launch."
                : "Set your game folder once, then install and play."}
            </p>
          </div>
          <Button
            variant="secondary"
            loading={launcher.checking}
            onClick={() => void launcher.checkUpdates()}
          >
            <RefreshCw />
            Check updates
          </Button>
        </header>

        {!gameReady && (
          <div className="mb-5 flex flex-wrap items-center gap-3 rounded-xl border border-amber/25 bg-amber/[0.06] px-4 py-3">
            <Gamepad2 className="size-5 text-amber" />
            <div className="min-w-0 flex-1">
              <p className="text-[13px] font-medium">Game folder not set</p>
              <p className="text-xs text-muted-foreground">
                Point the launcher at the folder that holds your game executable.
              </p>
            </div>
            <Button size="sm" onClick={() => onNavigate("settings")}>
              Choose folder
            </Button>
          </div>
        )}

        {launcher.disk && launcher.disk.warnings.length > 0 && (
          <div className="mb-5 flex flex-wrap items-center gap-3 rounded-xl border border-amber/25 bg-amber/[0.06] px-4 py-3">
            <HardDrive className="size-5 text-amber" />
            <div className="min-w-0 flex-1">
              <p className="text-[13px] font-medium">
                {launcher.disk.lowSpace ? "Data drive is low on space" : "Data folder warning"}
              </p>
              <p className="text-xs text-muted-foreground">{launcher.disk.warnings[0]}</p>
            </div>
            <Button size="sm" variant="secondary" onClick={() => onNavigate("settings")}>
              Move data
            </Button>
          </div>
        )}

        {rec && !recApplied && (
          <div className="mb-5 rounded-xl border border-primary/25 bg-primary/[0.05] px-4 py-3">
            <div className="flex flex-wrap items-start justify-between gap-3">
              <div className="min-w-0">
                <p className="flex flex-wrap items-center gap-2 text-[13px] font-medium">
                  <Badge variant="cyan" className="px-1.5 py-0">
                    Recommended
                  </Badge>
                  {rec.headline}
                </p>
                <div className="mt-2 flex flex-wrap gap-1.5">
                  {recChips.map((item) => (
                    <span
                      key={item.key}
                      className="rounded border border-border bg-background/60 px-1.5 py-0.5 font-mono text-[10.5px] text-muted-foreground"
                      title={item.why}
                    >
                      {item.key} = {item.value}
                    </span>
                  ))}
                </div>
                <p className="mt-2 text-[11.5px] leading-5 text-muted-foreground">
                  Matched to your {hardware?.hardware.gpu || "GPU"}
                  {hardware?.hardware.vramMb
                    ? ` · ${(hardware.hardware.vramMb / 1024).toFixed(0)} GB VRAM`
                    : ""}
                  . Also writes the layer's texture, upscaler, frame-generation and NVIDIA CVV
                  settings.
                </p>
                {rec.settings.some((item) => item.key === "console") && (
                  <p className="mt-1 text-[11px] text-muted-foreground">
                    Series {boot?.config.consoleMode === "s" ? "S" : "X"} is written to options.ini
                    for runners whose Play is an .exe (larp-more-better); .cmd runners get it on
                    their command line.
                  </p>
                )}
              </div>
              <div className="flex shrink-0 items-center gap-2">
                <Button variant="secondary" size="sm" onClick={() => onNavigate("settings")}>
                  Details
                </Button>
                <Button size="sm" loading={applyingRec} onClick={() => void applyRecommended()}>
                  <Sparkles />
                  Apply
                </Button>
              </div>
            </div>
          </div>
        )}

        <div className="rounded-xl bg-gradient-to-br from-primary/35 via-border to-violet/25 p-px">
          <div className="relative overflow-hidden rounded-[calc(var(--radius)-1px)] bg-card p-6">
            <div className="pointer-events-none absolute -right-24 -top-28 size-64 rounded-full bg-primary/[0.07] blur-3xl" />
            <div className="relative flex flex-wrap items-start justify-between gap-6">
              <div className="min-w-0 flex-1">
                <Badge variant="cyan" dot pulse={busy}>
                  Quick play
                </Badge>
                <h2 className="mt-3 text-[26px] font-semibold tracking-tight">{selected.name}</h2>
                <p className="mt-1 max-w-lg text-[13px] leading-6 text-muted-foreground">
                  {selected.tagline}
                </p>

                <div className="mt-4 flex flex-wrap items-center gap-x-4 gap-y-1.5 text-xs text-muted-foreground">
                  <span className="flex items-center gap-1.5">
                    <span
                      className={cn(
                        "size-1.5 rounded-full",
                        selected.running ? "bg-emerald" : selected.installed ? "bg-primary" : "bg-muted-foreground",
                      )}
                    />
                    {selected.running
                      ? "Running"
                      : selected.installed
                        ? `Installed${selected.tag ? ` · ${selected.tag}` : ""}`
                        : "Not installed"}
                  </span>
                  {selected.tag && <span className="font-mono">{selected.tag}</span>}
                  {selected.sizeHint && <span>{selected.sizeHint}</span>}
                  <span>
                    Console:{" "}
                    {config.consoleMode === "off" ? "runner default" : `Series ${config.consoleMode.toUpperCase()}`}
                  </span>
                  <span>GPU: {config.gpu === "amd" ? "AMD" : "NVIDIA"}</span>
                </div>

                {busy && progressValue && (
                  <div className="mt-4 max-w-sm space-y-1.5">
                    <Progress
                      value={percent(progressValue.received, progressValue.total)}
                      indeterminate={progressValue.phase !== "download"}
                    />
                    <p className="text-[11.5px] tabular-nums text-muted-foreground">
                      {bytes(progressValue.received)} / {bytes(progressValue.total)}
                    </p>
                  </div>
                )}
              </div>

              <div className="flex w-[208px] flex-col gap-2">
                {selected.running ? (
                  <Button variant="destructive" size="lg" className="w-full" onClick={() => void launcher.stop(selected.id)}>
                    <Square />
                    Stop game
                  </Button>
                ) : selected.installed ? (
                  <Button
                    variant="play"
                    size="lg"
                    className="w-full"
                    onClick={() => void launcher.launch(selected.id)}
                  >
                    <Play className="fill-current" />
                    {selected.ownLauncher ? "Open launcher" : "Play"}
                  </Button>
                ) : (
                  <Button size="lg" className="w-full" onClick={() => void launcher.startInstall(selected.id)}>
                    <Download />
                    {selected.kind === "source" ? "Build & install" : "Install"}
                  </Button>
                )}

                {selected.installed && !selected.running && updates[selected.id]?.hasUpdate && (
                  <>
                    <Button variant="secondary" className="w-full" onClick={() => void launcher.startInstall(selected.id)}>
                      <Download />
                      Update to {updates[selected.id]?.latestTag}
                    </Button>
                    {updates[selected.id]?.cacheNote && (
                      <p className="rounded-md border border-amber/25 bg-amber/[0.06] px-2.5 py-1.5 text-[11.5px] leading-5 text-amber/90">
                        Shader cache: {updates[selected.id]?.cacheNote}
                      </p>
                    )}
                  </>
                )}
                {selected.installed && !selected.running && !updates[selected.id]?.hasUpdate && (
                  <Button variant="secondary" className="w-full" onClick={() => void launcher.startInstall(selected.id, true)}>
                    <RefreshCw />
                    Reinstall
                  </Button>
                )}
                <Button
                  variant="ghost"
                  size="sm"
                  className="justify-start px-1 text-xs text-muted-foreground hover:bg-transparent hover:text-foreground"
                  onClick={() => onNavigate("runners")}
                >
                  Switch runner
                  <ChevronRight className="size-3.5" />
                </Button>
              </div>
            </div>
          </div>
        </div>

        <div className="mt-5 grid grid-cols-2 gap-3 lg:grid-cols-4">
          <StatTile
            label="Runners ready"
            value={`${installed}/${runners.length}`}
            hint={installed === runners.length ? "all installed" : "pick one to install"}
            icon={Layers}
          />
          <StatTile
            label="Updates"
            value={available > 0 ? `${available} available` : "Up to date"}
            hint={available > 0 ? "open Runners to update" : "checked against GitHub"}
            icon={Download}
            tone={available > 0 ? "amber" : "emerald"}
          />
          <StatTile
            label="Console profile"
            value={config.consoleMode === "off" ? "Default" : `Series ${config.consoleMode.toUpperCase()}`}
            hint={
              config.consoleMode === "s"
                ? "1080p output"
                : config.consoleMode === "x"
                  ? "4K output"
                  : "runner decides"
            }
            icon={Gamepad2}
          />
          <StatTile
            label="GPU profile"
            value={config.gpu === "amd" ? "AMD Radeon" : "NVIDIA"}
            hint={launcher.hardware?.hardware.gpu ?? "recommended environment"}
            icon={Cpu}
          />
        </div>

        <div className="mt-6 grid grid-cols-1 gap-4 xl:grid-cols-5">
          <Card className="xl:col-span-3">
            <CardHeader className="flex-row items-end justify-between pb-2">
              <div>
                <h2 className="text-[15px] font-semibold">Runners</h2>
                <p className="mt-0.5 text-xs text-muted-foreground">Prebuilt packages and source builds</p>
              </div>
              <Button variant="ghost" size="sm" onClick={() => onNavigate("runners")}>
                Open
                <ChevronRight className="size-3.5" />
              </Button>
            </CardHeader>
            <CardContent className="pt-0">
              <ul className="divide-y divide-border/70">
                {runners.map((runner) => (
                  <li key={runner.id} className="flex items-center gap-3 py-2.5">
                    <span
                      className={cn(
                        "size-1.5 shrink-0 rounded-full",
                        runner.running ? "bg-emerald" : runner.installed ? "bg-primary" : "bg-muted-foreground/60",
                      )}
                    />
                    <div className="min-w-0 flex-1">
                      <p className="truncate text-[13px]">{runner.name}</p>
                      <p className="truncate text-[11.5px] text-muted-foreground">
                        {runner.installed
                          ? `${runner.tag || "installed"}${runner.installedAt ? ` · ${timeAgo(runner.installedAt)}` : ""}`
                          : runner.tagline}
                      </p>
                    </div>
                    {updates[runner.id]?.hasUpdate && <Badge variant="amber">update</Badge>}
                    <Button
                      variant={runner.installed ? "secondary" : "ghost"}
                      size="sm"
                      onClick={() => {
                        if (runner.installed) void launcher.launch(runner.id);
                        else onNavigate("runners");
                      }}
                    >
                      {runner.installed
                        ? runner.ownLauncher
                          ? "Open"
                          : "Play"
                        : "Set up"}
                    </Button>
                  </li>
                ))}
              </ul>
            </CardContent>
          </Card>

          <Card className="xl:col-span-2">
            <CardHeader className="pb-2">
              <h2 className="text-[15px] font-semibold">Recent activity</h2>
              <p className="text-xs text-muted-foreground">{selected.name}</p>
            </CardHeader>
            <CardContent className="pt-0">
              <div className="h-[188px] overflow-hidden rounded-lg border border-border bg-background/60 p-3 font-mono text-[11.5px] leading-[1.7]">
                {recent.length === 0 ? (
                  <p className="select-none text-muted-foreground">
                    Nothing yet. Install or play to see output here.
                  </p>
                ) : (
                  recent.map((entry, index) => (
                    <div
                      key={`${entry.at}-${index}`}
                      className={cn("truncate", entry.stream === "launcher" ? "text-primary/75" : "text-muted-foreground")}
                      title={entry.line}
                    >
                      {entry.line}
                    </div>
                  ))
                )}
              </div>
              {config.gameDir && (
                <p className="mt-3 flex items-center gap-1.5 truncate text-[11.5px] text-muted-foreground" title={config.gameDir}>
                  <Info className="size-3.5 shrink-0" />
                  Game: {shortPath(config.gameDir, 40)}
                </p>
              )}
            </CardContent>
          </Card>
        </div>
      </div>
    </div>
  );
}

function StatTile({
  label,
  value,
  hint,
  icon: Icon,
  tone = "cyan",
}: {
  label: string;
  value: string;
  hint: string;
  icon: LucideIcon;
  tone?: "cyan" | "emerald" | "amber";
}) {
  const color = { cyan: "text-primary", emerald: "text-emerald", amber: "text-amber" }[tone];
  return (
    <div className="rounded-xl border border-border bg-card/60 p-4">
      <div className="flex items-center justify-between">
        <span className="text-[10.5px] uppercase tracking-wide text-muted-foreground">{label}</span>
        <Icon className={cn("size-4", color)} />
      </div>
      <p className="mt-2 truncate text-base font-semibold">{value}</p>
      <p className="mt-0.5 truncate text-[11.5px] text-muted-foreground">{hint}</p>
    </div>
  );
}
