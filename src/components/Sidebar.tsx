import { ArrowDownToLine, ChevronRight, House, Layers, Package, Settings } from "lucide-react";
import icon from "@/assets/icon.png";
import { cn } from "@/lib/utils";
import { shortPath } from "@/lib/format";
import { Badge } from "@/components/ui/badge";
import type { AppUpdate } from "@/lib/types";

export type Page = "home" | "runners" | "mods" | "settings";

const items: Array<{ id: Page; label: string; icon: typeof House }> = [
  { id: "home", label: "Home", icon: House },
  { id: "runners", label: "Runners", icon: Layers },
  { id: "mods", label: "Mods", icon: Package },
  { id: "settings", label: "Settings", icon: Settings },
];

export function Sidebar({
  page,
  onNavigate,
  gameDir,
  installed,
  total,
  updates,
  appVersion,
  appUpdate,
  onInstallUpdate,
  activeRunner,
}: {
  page: Page;
  onNavigate: (page: Page) => void;
  gameDir: string;
  installed: number;
  total: number;
  updates: number;
  appVersion: string;
  appUpdate: AppUpdate | null;
  onInstallUpdate: (url: string) => void;
  activeRunner: string | null;
}) {
  return (
    <aside className="flex w-[232px] shrink-0 flex-col border-r border-border bg-card/60 px-3 py-4">
      <div className="mb-6 flex items-center gap-2.5 px-2" data-tour="brand">
        <img
          src={icon}
          alt=""
          className="size-9 rounded-lg ring-1 ring-inset ring-white/10"
        />
        <div className="min-w-0">
          <div className="truncate text-sm font-semibold tracking-tight">Larp Launcher</div>
          <div className="text-[11px] text-muted-foreground">v{appVersion}</div>
        </div>
      </div>

      {appUpdate?.hasUpdate && (
        <button
          type="button"
          onClick={() => onInstallUpdate(appUpdate.installer || appUpdate.url)}
          title={appUpdate.notes || `Larp Launcher ${appUpdate.latest} is available`}
          className={cn(
            "mb-3 flex items-center gap-2.5 rounded-lg border border-emerald/30 bg-emerald/10 px-2.5 py-2 text-left transition-colors",
            "hover:border-emerald/50 hover:bg-emerald/15",
            "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
          )}
        >
          <ArrowDownToLine className="size-4 shrink-0 text-emerald" />
          <span className="min-w-0 flex-1">
            <span className="block text-[12px] font-medium leading-tight">
              Update {appUpdate.latest}
            </span>
            <span className="block truncate text-[10.5px] text-muted-foreground">
              Download the new installer
            </span>
          </span>
        </button>
      )}

      <nav className="flex flex-col gap-1" aria-label="Main">
        {items.map((item) => {
          const active = page === item.id;
          const Icon = item.icon;
          return (
            <button
              key={item.id}
              type="button"
              data-tour={`nav-${item.id}`}
              onClick={() => onNavigate(item.id)}
              aria-current={active ? "page" : undefined}
              className={cn(
                "group relative flex items-center gap-2.5 rounded-lg px-3 py-2 text-[13px] font-medium transition-colors",
                "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
                active
                  ? "bg-secondary text-foreground"
                  : "text-muted-foreground hover:bg-accent hover:text-foreground",
              )}
            >
              <Icon className={cn("size-4", active && "text-primary")} />
              {item.label}
              {item.id === "runners" && updates > 0 && (
                <Badge className="ml-auto px-1.5 py-0 text-[10.5px]" variant="default">
                  {updates}
                </Badge>
              )}
            </button>
          );
        })}
      </nav>

      <div className="mt-auto space-y-3">
        <button
          type="button"
          data-tour="active-runner"
          onClick={() => onNavigate("runners")}
          title={activeRunner ? `Mods install into ${activeRunner}` : undefined}
          className="flex w-full items-center gap-2 rounded-lg border border-border bg-card/50 px-3 py-2 text-left transition-colors hover:bg-accent focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          <span className="text-[10.5px] uppercase tracking-wide text-muted-foreground">
            Active
          </span>
          <Badge
            variant={activeRunner ? "default" : "outline"}
            className="ml-auto max-w-[128px] px-1.5 py-0 text-[10.5px]"
          >
            <span className="truncate">{activeRunner ?? "none"}</span>
          </Badge>
        </button>

        <div className="rounded-lg border border-border bg-card/70 p-3">
          <div className="flex items-center justify-between text-[10.5px] uppercase tracking-wide text-muted-foreground">
            <span>Runners</span>
            <span className="text-foreground/80">
              {installed}/{total}
            </span>
          </div>
          <div className="mt-2 h-1 overflow-hidden rounded-full bg-white/5">
            <div
              className="h-full rounded-full bg-gradient-to-r from-primary to-emerald transition-[width] duration-300"
              style={{ width: `${total ? (installed / total) * 100 : 0}%` }}
            />
          </div>
        </div>

        <button
          type="button"
          data-tour="nav-settings"
          onClick={() => onNavigate("settings")}
          className="flex w-full items-center gap-2 rounded-lg border border-border bg-card/50 px-3 py-2.5 text-left transition-colors hover:bg-accent focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          <span className={cn("size-1.5 shrink-0 rounded-full", gameDir ? "bg-emerald" : "bg-amber")} />
          <span className="min-w-0 flex-1">
            <span className="block text-[10.5px] uppercase tracking-wide text-muted-foreground">
              {gameDir ? "Game folder" : "Game not set"}
            </span>
            <span className="block truncate text-[11.5px] text-foreground/80" title={gameDir || undefined}>
              {gameDir ? shortPath(gameDir, 26) : "Choose it in Settings"}
            </span>
          </span>
          <ChevronRight className="size-3.5 text-muted-foreground" />
        </button>
      </div>
    </aside>
  );
}
