import { RefreshCw, TrendingUp } from "lucide-react";
import { cn } from "@/lib/utils";
import { timeAgo } from "@/lib/format";
import type { BenchReport } from "@/lib/types";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";

const fps = (value: number | null) => (value === null ? "—" : value.toFixed(1));

/**
 * PortWatch VI's FPS table for the GPU this machine has. The numbers are the
 * site's estimates (anchored on an RTX 4070, no frame generation), not
 * measurements taken here, so the header says so.
 */
export function BenchmarkPanel({
  report,
  loading,
  refresh,
  installed = [],
}: {
  report: BenchReport | null;
  loading: boolean;
  refresh: () => void;
  /** PortWatch build slugs this install has, so their rows can be marked. */
  installed?: string[];
}) {
  if (!report || !report.available) {
    return (
      <div className="mb-4 flex items-center justify-between gap-3 rounded-2xl border border-border bg-card/60 px-4 py-2.5 text-[12px] text-muted-foreground">
        <span>
          {loading
            ? "Reading PortWatch VI…"
            : (report?.reason ?? "PortWatch VI benchmarks are unavailable right now.")}
        </span>
        <Button variant="ghost" size="sm" loading={loading} onClick={refresh}>
          <RefreshCw /> Retry
        </Button>
      </div>
    );
  }

  const board = new Map(report.leaderboard.map((row) => [row.slug, row]));
  const fetchedAt = new Date(report.fetched * 1000).toISOString();

  return (
    <section className="mb-4 rounded-2xl border border-border bg-card/60">
      <header className="flex flex-wrap items-center justify-between gap-2 border-b border-border/70 px-4 py-2.5">
        <div className="flex items-center gap-2">
          <TrendingUp className="h-4 w-4 text-primary" />
          <span className="text-[13px] font-medium">{report.gpu} on PortWatch VI</span>
          {report.best && <Badge variant="cyan">best: {report.best}</Badge>}
        </div>
        <div className="flex items-center gap-2 text-[11px] text-muted-foreground">
          <span>community estimates, no frame generation</span>
          <span>· {timeAgo(fetchedAt)}</span>
          <Button variant="ghost" size="icon-sm" loading={loading} onClick={refresh} title="Refresh">
            <RefreshCw />
          </Button>
        </div>
      </header>
      <table className="w-full text-left text-[12px]">
        <thead className="text-[10px] uppercase tracking-wider text-muted-foreground">
          <tr>
            <th className="py-2 pl-4 pr-2 font-medium">Build</th>
            <th className="px-2 py-2 font-medium">Score</th>
            <th className="px-2 py-2 font-medium">1080p</th>
            <th className="px-2 py-2 font-medium">1440p</th>
            <th className="px-2 py-2 font-medium">1440p RT</th>
            <th className="px-2 py-2 pr-4 font-medium">VRAM</th>
          </tr>
        </thead>
        <tbody className="divide-y divide-border/60">
          {report.builds.map((build) => {
            const row = board.get(build.slug);
            return (
              <tr key={build.slug}>
                <td className="py-2 pl-4 pr-2">
                  <div className="flex items-center gap-2">
                    <span className="font-medium">{build.name}</span>
                    {row?.status === "DMCA 451" && <Badge variant="destructive">DMCA 451</Badge>}
                    {installed.includes(build.slug) && <Badge variant="secondary">installed</Badge>}
                    {report.best && build.name === report.best && (
                      <Badge variant="emerald">best pick</Badge>
                    )}
                  </div>
                </td>
                <td className="px-2 py-2 tabular-nums">
                  {row?.score === null || row?.score === undefined
                    ? "—"
                    : `${row.score.toFixed(1)}%`}
                </td>
                <td className="px-2 py-2 tabular-nums text-primary">{fps(build.fps1080)}</td>
                <td className="px-2 py-2 tabular-nums">{fps(build.fps1440)}</td>
                <td className="px-2 py-2 tabular-nums text-muted-foreground">
                  {fps(build.fps1440Rt)}
                </td>
                <td className="px-2 py-2 pr-4">
                  <span className={cn(build.vramFit === "Fits" ? "text-emerald" : "text-amber")}>
                    {build.vramFit || "—"}
                    {build.vramGb !== null && ` · ${build.vramGb} GB`}
                  </span>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </section>
  );
}
