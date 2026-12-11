import { AlertTriangle, Check, Copy, FolderOpen, RefreshCw, Sparkles, X } from "lucide-react";
import { useMemo } from "react";
import { api } from "@/lib/api";
import type { CrashReport } from "@/lib/types";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";

export function CrashDialog({
  report,
  onClose,
  onClearCache,
  onToast,
}: {
  report: CrashReport;
  onClose: () => void;
  onClearCache: () => Promise<boolean>;
  onToast: (kind: "success" | "error" | "info", text: string) => void;
}) {
  const cacheWorthy = useMemo(() => {
    // Clearing the cache only helps a failed shader/pipeline compile; the
    // package's guide says it does nothing for a device removal.
    const title = report.title.toLowerCase();
    const text = [...report.causes, ...report.actions].join(" ").toLowerCase();
    return (
      title.includes("shader") ||
      text.includes("shader compile") ||
      text.includes("pipeline compile")
    );
  }, [report]);

  const copy = () => {
    const text = [
      "Larp Launcher crash report",
      `Runner: ${report.runnerName} (${report.runnerId})`,
      `Code: ${report.codeHex} (${report.code}) at ${report.at}`,
      `Result: ${report.title}`,
      "",
      report.summary,
      "",
      "Likely causes:",
      ...report.causes.map((cause) => `  - ${cause}`),
      "",
      "Suggested actions:",
      ...report.actions.map((action) => `  - ${action}`),
      "",
      "Log tail:",
      ...report.logTail.map((line) => `  ${line}`),
    ].join("\n");
    void navigator.clipboard
      .writeText(text)
      .then(() => onToast("success", "Crash report copied."))
      .catch(() => onToast("error", "Could not copy the report."));
  };

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent showClose={false} className="max-w-3xl gap-0 p-0">
        <DialogHeader className="flex-row items-start gap-3 border-b border-border px-6 py-5">
          <div className="grid size-10 shrink-0 place-items-center rounded-lg bg-destructive/10 ring-1 ring-inset ring-destructive/25">
            <AlertTriangle className="size-5 text-destructive" />
          </div>
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-2">
              <DialogTitle>{report.runnerName} crashed</DialogTitle>
              <Badge variant="destructive">{report.codeHex}</Badge>
            </div>
            <DialogDescription className="mt-1 text-[12.5px]">{report.title}</DialogDescription>
          </div>
          <Button
            variant="ghost"
            size="icon-sm"
            onClick={onClose}
            aria-label="Close"
            className="-mr-1 -mt-1"
          >
            <X />
          </Button>
        </DialogHeader>

        <div className="min-h-0 flex-1 overflow-y-auto px-6 py-5">
          <p className="text-[13px] leading-6 text-muted-foreground">{report.summary}</p>

          <div className="mt-5 grid grid-cols-1 gap-4 md:grid-cols-2">
            <section className="rounded-lg border border-border bg-secondary/30 p-4">
              <h3 className="mb-2 flex items-center gap-2 text-[10.5px] font-medium uppercase tracking-wide text-amber">
                <AlertTriangle className="size-3.5" />
                Likely cause
              </h3>
              <ul className="space-y-1.5">
                {report.causes.map((cause, index) => (
                  <li key={index} className="flex gap-2 text-[12.5px] leading-5 text-foreground/80">
                    <span className="mt-[7px] size-1 shrink-0 rounded-full bg-amber/70" />
                    {cause}
                  </li>
                ))}
              </ul>
            </section>

            <section className="rounded-lg border border-border bg-secondary/30 p-4">
              <h3 className="mb-2 flex items-center gap-2 text-[10.5px] font-medium uppercase tracking-wide text-primary">
                <Sparkles className="size-3.5" />
                What to try
              </h3>
              <ul className="space-y-1.5">
                {report.actions.map((action, index) => (
                  <li key={index} className="flex gap-2 text-[12.5px] leading-5 text-foreground/80">
                    <Check className="mt-[3px] size-3 shrink-0 text-primary/80" />
                    {action}
                  </li>
                ))}
              </ul>
            </section>
          </div>

          {report.logTail.length > 0 && (
            <details className="mt-4 rounded-lg border border-border bg-background/60">
              <summary className="cursor-pointer select-none px-4 py-2.5 text-xs text-muted-foreground hover:text-foreground">
                Log tail ({report.logTail.length} lines)
              </summary>
              <pre className="max-h-56 overflow-auto border-t border-border px-4 py-3 font-mono text-[11.5px] leading-[1.65] text-muted-foreground">
                {report.logTail.slice(-60).join("\n")}
              </pre>
            </details>
          )}

          {report.reportPath && (
            <p className="mt-3 truncate font-mono text-[11px] text-muted-foreground" title={report.reportPath}>
              Saved to {report.reportPath}
            </p>
          )}
        </div>

        <footer className="flex flex-wrap items-center gap-2 border-t border-border bg-secondary/20 px-6 py-4">
          {cacheWorthy && (
            <Button
              variant="secondary"
              onClick={async () => {
                const ok = await onClearCache();
                if (ok) onClose();
              }}
            >
              <RefreshCw />
              Clear shader cache
            </Button>
          )}
          <Button variant="ghost" onClick={() => void api.openFolder("logs")}>
            <FolderOpen />
            Open logs
          </Button>
          <Button variant="ghost" onClick={copy}>
            <Copy />
            Copy report
          </Button>
          <Button variant="default" className="ml-auto" onClick={onClose}>
            Close
          </Button>
        </footer>
      </DialogContent>
    </Dialog>
  );
}
