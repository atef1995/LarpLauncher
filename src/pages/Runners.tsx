import { useEffect, useRef, useState } from "react";
import { RefreshCw } from "lucide-react";
import { api, errorText } from "@/lib/api";
import type { Launcher } from "@/lib/useLauncher";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { LogConsole } from "@/components/LogConsole";
import { BenchmarkPanel } from "@/components/BenchmarkPanel";
import { RunnerCard } from "@/components/RunnerCard";
import { FrameGenDialog } from "@/components/FrameGenDialog";
import { RunnerSettingsDialog } from "@/components/RunnerSettingsDialog";

export function Runners({ launcher }: { launcher: Launcher }) {
  const { boot, logs, progress, updates, checking } = launcher;
  const [activeId, setActiveId] = useState<string>("");
  const [settingsFor, setSettingsFor] = useState<{ id: string; name: string } | null>(null);
  const [frameGenFor, setFrameGenFor] = useState<{ id: string; name: string } | null>(null);
  const seeded = useRef<Set<string>>(new Set());

  const runners = boot?.runners ?? [];
  const active = runners.find((runner) => runner.id === activeId) ?? runners[0];
  // Same resolution as Home so the highlight always matches what Play starts.
  const current = boot
    ? boot.runners.find((runner) => runner.id === boot.config.selectedRunner) ??
      boot.runners.find((runner) => runner.installed) ??
      boot.runners[0]
    : undefined;
  const available = Object.values(updates).filter((item) => item.hasUpdate).length;

  useEffect(() => {
    if (!active || seeded.current.has(active.id)) return;
    seeded.current.add(active.id);
    api
      .readLogs(active.id)
      .then((lines) => launcher.seedLog(active.id, lines))
      .catch(() => undefined);
  }, [active?.id]);

  if (!boot || !active) return null;

  const openFolder = (which: "install" | "logs", id?: string) => {
    api.openFolder(which, id).catch((error) => launcher.toast("error", errorText(error)));
  };

  // Clicking a card shows its console and makes it the runner Play will start.
  const selectRunner = (id: string, name: string) => {
    setActiveId(id);
    if (id === current?.id) return;
    void launcher.saveSettings({ selectedRunner: id }).then((saved) => {
      if (saved) launcher.toast("success", `${name} is now the active runner.`);
    });
  };

  const activeLines = logs[active.id] ?? [];

  return (
    <div className="flex h-full min-h-0 flex-col px-7 pb-5 pt-6">
      <header className="mb-4 flex flex-wrap items-end justify-between gap-3" data-tour="runners-header">
        <div>
          <h1 className="text-[22px] font-semibold tracking-tight">Runners</h1>
          <p className="mt-1 text-[13px] text-muted-foreground">
            Installs are verified and swapped in atomically. Saves, mods and cache survive updates.
          </p>
        </div>
        <div className="flex items-center gap-2">
          {available > 0 && (
            <Badge variant="amber" dot pulse>
              {available} update{available === 1 ? "" : "s"}
            </Badge>
          )}
          <Button variant="secondary" loading={checking} onClick={() => void launcher.checkUpdates()}>
            <RefreshCw />
            Check updates
          </Button>
        </div>
      </header>

      <BenchmarkPanel
        report={launcher.bench ?? null}
        loading={launcher.benchLoading}
        refresh={() => void launcher.loadBench(true)}
        installed={runners.filter((runner) => runner.installed && runner.benchmark).map((runner) => runner.benchmark)}
      />

      <div className="min-h-0 flex-1 overflow-y-auto pr-1">
        <div className="grid grid-cols-1 gap-4 pb-2 lg:grid-cols-2">
          {runners.map((runner) => (
            <RunnerCard
              key={runner.id}
              runner={runner}
              update={updates[runner.id]}
              progress={progress[runner.id]}
              selected={runner.id === active.id}
              active={runner.id === current?.id}
              onSelect={() => selectRunner(runner.id, runner.name)}
              onSettings={() => setSettingsFor({ id: runner.id, name: runner.name })}
              onFrameGen={() => setFrameGenFor({ id: runner.id, name: runner.name })}
              onRuntimes={() => void launcher.installRuntimes(runner.id)}
              onPlay={() => void launcher.launch(runner.id)}
              onStop={() => void launcher.stop(runner.id)}
              onInstall={(force) => void launcher.startInstall(runner.id, force)}
              onCancel={() => void launcher.cancelInstall(runner.id)}
              onOpenFolder={() => openFolder("install", runner.id)}
              onShowLogs={() => setActiveId(runner.id)}
              onRemove={() => void launcher.uninstall(runner.id)}
            />
          ))}
        </div>
      </div>

      <div className="mt-3 shrink-0">
        <LogConsole
          className="h-[264px]"
          title={`${active.name} · console`}
          subtitle={active.exePath}
          lines={activeLines}
          emptyText="No output yet. Install, update or play to stream the runner's output here."
          onClear={() => launcher.clearLog(active.id)}
          onOpenFolder={() => openFolder("logs")}
          onCopy={() => {
            void navigator.clipboard
              .writeText(activeLines.map((entry) => entry.line).join("\n"))
              .then(() => launcher.toast("success", "Console copied."))
              .catch(() => launcher.toast("error", "Could not copy the console."));
          }}
        />
      </div>

      <RunnerSettingsDialog launcher={launcher} target={settingsFor} onClose={() => setSettingsFor(null)} />
      <FrameGenDialog launcher={launcher} target={frameGenFor} onClose={() => setFrameGenFor(null)} />
    </div>
  );
}
