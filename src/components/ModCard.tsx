import { ArrowUpCircle, ExternalLink, RotateCcw, Star, Trash2 } from "lucide-react";
import type { ModUpdate, ModView } from "@/lib/types";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";

export function ModCard({
  mod,
  busy,
  update,
  onInstall,
  onUpdate,
  onRemove,
  onOpenSite,
}: {
  mod: ModView;
  busy: boolean;
  /// Set when the project published something newer than the installed tag.
  update?: ModUpdate | null;
  onInstall: () => void;
  onUpdate: () => void;
  onRemove: () => void;
  onOpenSite: () => void;
}) {
  const blocked = !mod.path;

  return (
    <article
      data-mod-id={mod.id}
      className="flex flex-col rounded-xl border border-border bg-card/70 p-4 transition-colors hover:border-border/80"
    >
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <h3 className="truncate text-[14px] font-semibold tracking-tight">{mod.name}</h3>
          <p className="mt-0.5 truncate text-[11.5px] text-muted-foreground">by {mod.author}</p>
        </div>
        <div className="flex shrink-0 items-center gap-1 text-[11.5px] text-muted-foreground">
          <Star className="size-3.5" />
          {mod.stars}
        </div>
      </div>

      <p className="mt-2 line-clamp-2 text-[12.5px] leading-5 text-muted-foreground">{mod.summary}</p>

      <div className="mt-2 flex flex-wrap items-center gap-1.5">
        {mod.tags.map((tag) => (
          <Badge key={tag} variant="secondary" className="px-1.5 py-0 text-[10.5px]">
            {tag}
          </Badge>
        ))}
        {mod.installed && (
          <Badge variant="emerald" dot className="px-1.5 py-0 text-[10.5px]">
            Installed
          </Badge>
        )}
        {mod.needsReinstall && (
          <Badge variant="amber" dot className="px-1.5 py-0 text-[10.5px]">
            Needs reinstall
          </Badge>
        )}
        {update && !update.needsReinstall && (
          <Badge variant="cyan" dot className="px-1.5 py-0 text-[10.5px]">
            {update.installedTag || "installed"} → {update.latestTag || "newer"}
          </Badge>
        )}
      </div>

      {mod.note && <p className="mt-2 text-[11.5px] leading-5 text-amber/90">{mod.note}</p>}

      <div className="mt-3 flex items-center gap-2 pt-1">
        {mod.installed ? (
          <>
            {update && (
              <Button
                size="sm"
                loading={busy}
                onClick={onUpdate}
                title={`${update.installedTag} → ${update.latestTag}`}
              >
                <ArrowUpCircle />
                {update.needsReinstall ? "Repair" : "Update"}
              </Button>
            )}
            <Button variant="secondary" size="sm" onClick={onRemove} disabled={busy}>
              <Trash2 />
              Remove
            </Button>
          </>
        ) : (
          <Button size="sm" loading={busy} onClick={onInstall} disabled={blocked}>
            {mod.needsReinstall ? <RotateCcw /> : null}
            {mod.needsReinstall ? "Reinstall" : "Install"}
          </Button>
        )}
        <Button variant="ghost" size="sm" className="ml-auto" onClick={onOpenSite}>
          <ExternalLink />
          Source
        </Button>
      </div>
    </article>
  );
}