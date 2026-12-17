import { useState } from "react";
import {
  Download,
  FolderOpen,
  MoreVertical,
  Play,
  RefreshCw,
  SlidersHorizontal,
  Sparkles,
  Square,
  Terminal,
  Trash2,
  X,
} from "lucide-react";
import { cn } from "@/lib/utils";
import { bytes, percent, timeAgo } from "@/lib/format";
import type { ProgressEvent, RunnerView, UpdateInfo } from "@/lib/types";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Progress } from "@/components/ui/progress";
import { Spinner } from "@/components/ui/spinner";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";

const accents: Record<string, { text: string; dot: string; border: string; from: string }> = {
  cyan: { text: "text-primary", dot: "bg-primary", border: "hover:border-primary/35", from: "from-primary/10" },
  amber: { text: "text-amber", dot: "bg-amber", border: "hover:border-amber/35", from: "from-amber/10" },
  violet: { text: "text-violet", dot: "bg-violet", border: "hover:border-violet/35", from: "from-violet/10" },
  emerald: { text: "text-emerald", dot: "bg-emerald", border: "hover:border-emerald/35", from: "from-emerald/10" },
};

const kindLabel: Record<string, string> = {
  release_zip: "Prebuilt package",
  release_asset: "Single binary",
  source: "Built from source",
};

const busyLabel: Record<string, string> = {
  installing: "Installing",
  updating: "Updating",
  building: "Building",
  downloading: "Downloading",
  importing: "Importing",
};

function statusOf(runner: RunnerView, update: UpdateInfo | undefined) {
  if (runner.state === "running" || runner.running) {
    return { label: "Running", variant: "emerald" as const, pulse: true };
  }
  if (runner.busy || busyLabel[runner.state]) {
    return { label: busyLabel[runner.state] ?? "Working", variant: "cyan" as const, pulse: true };
  }
  if (runner.state === "error") {
    return { label: "Failed", variant: "destructive" as const, pulse: false };
  }
  if (runner.installed) {
    // An adopted folder is updated in place too: the overlay keeps its warm
    // shader cache, while a fresh managed install would recompile everything.
    return update?.hasUpdate
      ? { label: "Update available", variant: "amber" as const, pulse: false }
      : { label: "Ready", variant: "emerald" as const, pulse: false };
  }
  return { label: "Not installed", variant: "neutral" as const, pulse: false };
}

export function RunnerCard({
  runner,
  update,
  progress,
  selected,
  active,
  onSelect,
  onSettings,
  onFrameGen,
  onRuntimes,
  onPlay,
  onStop,
  onInstall,
  onCancel,
  onOpenFolder,
  onShowLogs,
  onRemove,
}: {
  runner: RunnerView;
  update?: UpdateInfo;
  progress?: ProgressEvent;
  /** Card currently shown in the console below. */
  selected?: boolean;
  /** Runner the launcher will start — highlighted for the user. */
  active?: boolean;
  /** Clicking the card shows its console and makes it the active runner. */
  onSelect: () => void;
  onSettings: () => void;
  onFrameGen: () => void;
  /** Fetch the runner's optional DLLs (D3D12/SDL3/...); only some profiles ship it. */
  onRuntimes: () => void;
  onPlay: () => void;
  onStop: () => void;
  onInstall: (forceFull: boolean) => void;
  onCancel: () => void;
  onOpenFolder: () => void;
  onShowLogs: () => void;
  onRemove: () => void;
}) {
  const [confirmRemove, setConfirmRemove] = useState(false);
  const accent = accents[runner.accent] ?? accents.cyan;
  const adopted = runner.source === "adopted";
  const status = statusOf(runner, update);
  const busy = runner.busy || !!busyLabel[runner.state];
  const downloading = progress?.phase === "download" || progress?.phase === "import";
  const pct = progress ? percent(progress.received, progress.total) : 0;

  return (
    <article
      onClick={onSelect}
      className={cn(
        "group relative flex cursor-pointer flex-col overflow-hidden rounded-xl border bg-card p-5 transition-colors",
        active
          ? "border-primary/55 ring-1 ring-primary/25"
          : selected
            ? "border-border"
            : "border-border/70",
        accent.border,
      )}
    >
      <div
        className={cn(
          "pointer-events-none absolute -right-16 -top-20 size-44 rounded-full bg-gradient-to-br to-transparent opacity-60 blur-2xl transition-opacity group-hover:opacity-100",
          accent.from,
        )}
      />

      <div className="relative flex items-start justify-between gap-3">
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <span className={cn("size-2 shrink-0 rounded-full", accent.dot)} />
            <h3 className="truncate text-[15px] font-semibold">{runner.name}</h3>
            {active && (
              <Badge variant="cyan" className="shrink-0 px-1.5 py-0 text-[10px] uppercase tracking-wide">
                Active
              </Badge>
            )}
          </div>
          <p className="mt-1 line-clamp-2 text-[12.5px] leading-5 text-muted-foreground">
            {runner.tagline}
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-1" onClick={(event) => event.stopPropagation()}>
          <Badge variant={status.variant} dot pulse={status.pulse}>
            {status.label}
          </Badge>
          {busy && <Spinner className="size-3.5 text-muted-foreground" />}
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button variant="ghost" size="icon-sm" aria-label="More actions">
                <MoreVertical />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="w-[190px]">
              <DropdownMenuItem onSelect={onShowLogs}>
                <Terminal />
                Show console
              </DropdownMenuItem>
              <DropdownMenuItem onSelect={onOpenFolder}>
                <FolderOpen />
                Open install folder
              </DropdownMenuItem>
              {runner.installed && !runner.ownLauncher && (
                <DropdownMenuItem onSelect={onSettings}>
                  <SlidersHorizontal />
                  Settings…
                </DropdownMenuItem>
              )}
              {runner.installed && runner.runtimes && !busy && !runner.running && (
                <DropdownMenuItem onSelect={onRuntimes}>
                  <Download />
                  {runner.runtimesReady ? "Reinstall runtimes" : "Install runtimes"}
                </DropdownMenuItem>
              )}
              {runner.installed && !runner.ownLauncher && (
                <DropdownMenuItem onSelect={onFrameGen}>
                  <Sparkles />
                  DLSS frame generation…
                </DropdownMenuItem>
              )}
              {runner.installed && !busy && !runner.running && !adopted && (
                <DropdownMenuItem onSelect={() => onInstall(true)}>
                  <RefreshCw />
                  Reinstall (full)
                </DropdownMenuItem>
              )}
              {runner.installed && !busy && !runner.running && (
                <>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem
                    variant="destructive"
                    onSelect={(event) => {
                      event.preventDefault();
                      setConfirmRemove(true);
                    }}
                  >
                    <Trash2 />
                    Remove…
                  </DropdownMenuItem>
                </>
              )}
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      </div>

      <div className="relative mt-3 flex flex-wrap items-center gap-x-3 gap-y-1 text-[11.5px] text-muted-foreground">
        {runner.tag && (
          <span className="rounded bg-white/[0.04] px-1.5 py-0.5 font-mono text-[11px] text-foreground/80">
            {runner.tag}
          </span>
        )}
        {runner.installed && update?.hasUpdate && update.latestTag && (
          <span className={cn("font-medium", accent.text)}>new: {update.latestTag}</span>
        )}
        <span>{kindLabel[runner.kind] ?? runner.kind}</span>
        {adopted && <span className="text-primary/80">· in place</span>}
        {update?.error && (
          <span className="text-amber" title={update.error}>
            · update check failed
          </span>
        )}
        {runner.sizeHint && <span>· {runner.sizeHint}</span>}
      </div>

      {runner.installed && runner.runtimes && !runner.runtimesReady && (
        <p className="relative mt-2 text-[11.5px] leading-5 text-amber">
          Runtimes missing — install them from this card's menu before playing.
        </p>
      )}

      {runner.note && !runner.error && (
        <p className="relative mt-2 line-clamp-2 text-[11.5px] leading-5 text-muted-foreground">
          {runner.note}
        </p>
      )}

      {runner.error && (
        <p className="relative mt-3 rounded-lg border border-destructive/25 bg-destructive/[0.07] px-2.5 py-2 text-[11.5px] leading-5 text-destructive/90">
          {runner.error}
        </p>
      )}

      {busy && (
        <div className="relative mt-3 space-y-1.5">
          <Progress value={pct} indeterminate={!downloading} />
          <div className="flex justify-between text-[11px] tabular-nums text-muted-foreground">
            <span>
              {downloading
                ? `${bytes(progress?.received ?? 0)} / ${bytes(progress?.total ?? 0)}`
                : "Working…"}
            </span>
            {downloading && <span>{pct.toFixed(0)}%</span>}
          </div>
        </div>
      )}

      {confirmRemove && (
        <div
          className="relative mt-3 flex items-center gap-2 rounded-lg border border-destructive/30 bg-destructive/[0.07] px-3 py-2"
          onClick={(event) => event.stopPropagation()}
        >
          <span className="flex-1 text-[11.5px] text-destructive/90">
            {adopted
              ? `Stop using ${runner.name}? Your files stay where they are.`
              : `Remove ${runner.name} and its files?`}
          </span>
          <Button
            variant="destructive"
            size="sm"
            onClick={() => {
              setConfirmRemove(false);
              onRemove();
            }}
          >
            Remove
          </Button>
          <Button variant="ghost" size="sm" onClick={() => setConfirmRemove(false)}>
            Cancel
          </Button>
        </div>
      )}

      <div className="relative mt-4 flex items-center gap-2 border-t border-border pt-3.5">
        {busy ? (
          <Button variant="secondary" size="md" onClick={onCancel}>
            <X />
            Cancel
          </Button>
        ) : runner.running ? (
          <Button variant="destructive" size="md" onClick={onStop}>
            <Square />
            Stop
          </Button>
        ) : runner.installed ? (
          <>
            <Button variant="play" size="md" onClick={onPlay} className="min-w-[92px]">
              <Play className="fill-current" />
              {runner.ownLauncher ? "Open launcher" : "Play"}
            </Button>
            {update?.hasUpdate && (
              <Button variant="soft" size="md" onClick={() => onInstall(false)}>
                <Download />
                Update
              </Button>
            )}
          </>
        ) : (
          <Button variant="soft" size="md" onClick={() => onInstall(false)}>
            <Download />
            {runner.kind === "source" ? "Build & install" : "Install"}
          </Button>
        )}

        <div className="ml-auto flex items-center gap-2 text-[11px] text-muted-foreground">
          {runner.installed && runner.installedAt && <span>{timeAgo(runner.installedAt)}</span>}
        </div>
      </div>
    </article>
  );
}
