import { useEffect, useMemo, useState } from "react";
import { ArrowUpCircle, PackageSearch, RefreshCw, Search, ShieldAlert, ShieldCheck } from "lucide-react";
import type { Launcher } from "@/lib/useLauncher";
import type { ModSort } from "@/lib/types";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Spinner } from "@/components/ui/spinner";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { ModCard } from "@/components/ModCard";

const TABS: Array<{ value: ModSort; label: string }> = [
  { value: "popular", label: "Most popular" },
  { value: "new", label: "Newest" },
  { value: "name", label: "A–Z" },
];

export function Mods({ launcher }: { launcher: Launcher }) {
  const {
    boot,
    activeRunner,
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
  } = launcher;
  const [query, setQuery] = useState("");

  // Mods always install into the active runner — the one Play uses — so a mod
  // can never land in a runner the user is not playing. If that runner is not
  // installed yet, fall back to one that is rather than erroring on load.
  const installed = useMemo(
    () => boot?.runners.filter((item) => item.installed) ?? [],
    [boot],
  );
  const runner = activeRunner?.installed ? activeRunner : installed[0];

  useEffect(() => {
    if (runner) {
      void loadMods(runner.id, modsSort);
      void loadModUpdates(runner.id);
    }
  }, [runner?.id, modsSort]);

  // Lookups for the cards and the hook strip.
  const updateOf = useMemo(() => {
    const map = new Map<string, (typeof modUpdates)[number]>();
    for (const entry of modUpdates) map.set(entry.id, entry);
    return map;
  }, [modUpdates]);
  const modUpdatesOnly = modUpdates.filter((entry) => entry.role !== "runtime");
  const hookUpdate = modUpdates.find((entry) => entry.role === "runtime");

  // A prerequisite (ViceHook) is state, not a card: it gets its own strip.
  const hook = mods.find((mod) => mod.role === "runtime");

  const shown = useMemo(() => {
    const needle = query.trim().toLowerCase();
    const browsable = mods.filter((mod) => mod.role !== "runtime");
    if (!needle) return browsable;
    return browsable.filter((mod) =>
      [mod.name, mod.author, mod.summary, ...mod.tags].some((value) =>
        value.toLowerCase().includes(needle),
      ),
    );
  }, [mods, query]);

  return (
    <div className="flex h-full min-h-0 flex-col px-7 pb-5 pt-6">
      <header className="mb-4 flex flex-wrap items-end justify-between gap-3">
        <div>
          <h1 className="text-[22px] font-semibold tracking-tight">Mods</h1>
          <p className="mt-1 text-[13px] text-muted-foreground">
            {runner
              ? `Installs into ${runner.name}'s folder, next to ${runner.entry || "its launcher"}. Close the runner first.`
              : "Install a runner first — mods load inside it."}
          </p>
        </div>
        <div className="flex items-center gap-2">
          <div className="relative">
            <Search className="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
            <Input
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder="Search mods"
              aria-label="Search mods"
              className="h-9 w-[220px] pl-8"
            />
          </div>
          <Button
            variant="secondary"
            loading={modsLoading}
            disabled={!runner}
            onClick={() => runner && void loadMods(runner.id, modsSort, true)}
          >
            <RefreshCw />
            Refresh
          </Button>
        </div>
      </header>

      {hook && runner && (
        <div
          className={
            hook.installed
              ? "mb-4 flex items-center gap-3 rounded-xl border border-emerald/25 bg-emerald/5 px-4 py-3"
              : "mb-4 flex items-center gap-3 rounded-xl border border-amber/30 bg-amber/5 px-4 py-3"
          }
        >
          {hook.installed ? (
            <ShieldCheck className="size-5 shrink-0 text-emerald" />
          ) : (
            <ShieldAlert className="size-5 shrink-0 text-amber" />
          )}
          <div className="min-w-0 flex-1">
            <p className="text-[13px] font-medium">
              {hook.installed
                ? "Script hook ready"
                : "Mods need the ViceHook script hook"}
            </p>
            <p className="mt-0.5 truncate text-[11.5px] text-muted-foreground">
              {hook.installed
                ? `${hook.files.join(", ")} in the runner's mods folder.`
                : "Installing any mod installs it for you; you can also do it now."}
            </p>
          </div>
          {!hook.installed && (
            <Button
              size="sm"
              loading={Boolean(modBusy[hook.id])}
              onClick={() => runner && void installMod(runner.id, hook.id)}
            >
              Install ViceHook
            </Button>
          )}
          {hook.installed && hookUpdate && (
            <Button
              size="sm"
              loading={Boolean(modBusy[hook.id])}
              onClick={() => runner && void updateMod(runner.id, hook.id)}
              title={`${hookUpdate.installedTag} → ${hookUpdate.latestTag}`}
            >
              Update hook
            </Button>
          )}
          <Button
            variant="ghost"
            size="sm"
            onClick={() => void openUrl(hook.homepage || `https://github.com/${hook.repo}`)}
          >
            Details
          </Button>
        </div>
      )}

      {runner && modUpdatesOnly.length > 0 && (
        <div className="mb-4 flex flex-wrap items-center gap-3 rounded-xl border border-primary/25 bg-primary/[0.05] px-4 py-3">
          <ArrowUpCircle className="size-5 shrink-0 text-primary" />
          <div className="min-w-0 flex-1">
            <p className="text-[13px] font-medium">
              {modUpdatesOnly.length} mod update{modUpdatesOnly.length === 1 ? "" : "s"} available
            </p>
            <p className="mt-0.5 text-[11.5px] text-muted-foreground">
              {modUpdatesOnly
                .map(
                  (entry) =>
                    `${entry.name} ${entry.installedTag || "?"} → ${entry.latestTag || "newer"}`,
                )
                .join(" · ")}
            </p>
          </div>
          <Button
            size="sm"
            loading={updatingMods}
            onClick={() => runner && void updateAllMods(runner.id)}
          >
            Update all
          </Button>
        </div>
      )}

      <Tabs value={modsSort} onValueChange={(value) => setSort(value as ModSort)} className="mb-4">
        <TabsList>
          {TABS.map((tab) => (
            <TabsTrigger key={tab.value} value={tab.value}>
              {tab.label}
            </TabsTrigger>
          ))}
        </TabsList>
      </Tabs>

      <div className="min-h-0 flex-1 overflow-y-auto pr-1">
        {!runner ? (
          <Empty
            title="Install a runner before browsing mods."
            body="Mods sit in a runner's own folder. Install one from the Runners page."
          />
        ) : modsLoading && mods.length === 0 ? (
          <div className="flex items-center gap-2 text-[13px] text-muted-foreground">
            <Spinner /> Loading the catalogue…
          </div>
        ) : shown.length === 0 ? (
          <Empty
            title={
              mods.length === 0 ? "No mods in the catalogue yet." : "No mod matches that search."
            }
            body={
              mods.length === 0
                ? "The shipped index is empty. Add entries to src-tauri/mods.json."
                : "Try a shorter word, or clear the search."
            }
          />
        ) : (
          <div className="grid grid-cols-1 gap-4 pb-2 lg:grid-cols-2 xl:grid-cols-3">
            {shown.map((mod) => (
              <ModCard
                key={mod.id}
                mod={mod}
                busy={Boolean(modBusy[mod.id])}
                update={updateOf.get(mod.id) ?? null}
                // A stale record is fixed by installing again: the manifest entry
                // is replaced and any surviving original backups are kept.
                onInstall={() => runner && void installMod(runner.id, mod.id)}
                onUpdate={() => runner && void updateMod(runner.id, mod.id)}
                onRemove={() => runner && void uninstallMod(runner.id, mod.id)}
                onOpenSite={() => void openUrl(mod.homepage || `https://github.com/${mod.repo}`)}
              />
            ))}
          </div>
        )}
      </div>

      <footer className="mt-3 flex shrink-0 items-center gap-2 text-[11.5px] text-muted-foreground">
        <Badge variant="secondary" className="px-1.5 py-0 text-[10.5px]">
          {shown.length} of {mods.length}
        </Badge>
        Popularity is GitHub stars; “Newest” is the repository creation date.
      </footer>
    </div>
  );
}

function Empty({ title, body }: { title: string; body: string }) {
  return (
    <div className="grid place-items-center rounded-xl border border-dashed border-border p-10 text-center">
      <PackageSearch className="size-6 text-muted-foreground" />
      <p className="mt-3 text-[13.5px] font-medium">{title}</p>
      <p className="mt-1 max-w-sm text-[12px] text-muted-foreground">{body}</p>
    </div>
  );
}