import { Copy, FolderOpen, Trash2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { cn } from "@/lib/utils";
import type { LogEntry } from "@/lib/types";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";

export function LogConsole({
  title,
  subtitle,
  lines,
  emptyText,
  onClear,
  onOpenFolder,
  onCopy,
  className,
}: {
  title: string;
  subtitle?: string;
  lines: LogEntry[];
  emptyText: string;
  onClear?: () => void;
  onOpenFolder?: () => void;
  onCopy?: () => void;
  className?: string;
}) {
  const bodyRef = useRef<HTMLDivElement | null>(null);
  const [pinned, setPinned] = useState(true);

  useEffect(() => {
    if (!pinned) return;
    const body = bodyRef.current;
    if (body) body.scrollTop = body.scrollHeight;
  }, [lines, pinned]);

  const onScroll = () => {
    const body = bodyRef.current;
    if (!body) return;
    const distance = body.scrollHeight - body.scrollTop - body.clientHeight;
    setPinned(distance < 32);
  };

  return (
    <div
      className={cn(
        "flex min-h-0 flex-col overflow-hidden rounded-xl border border-border bg-background/70",
        className,
      )}
    >
      <header className="flex items-center gap-2 border-b border-border px-4 py-2.5">
        <div className="min-w-0 flex-1">
          <div className="truncate text-xs font-medium text-foreground">{title}</div>
          {subtitle && (
            <div className="truncate font-mono text-[10.5px] text-muted-foreground">{subtitle}</div>
          )}
        </div>
        <span className="text-[10.5px] tabular-nums text-muted-foreground">{lines.length} lines</span>
        {!pinned && (
          <Button
            variant="outline"
            size="sm"
            className="h-6 px-2 text-[10.5px]"
            onClick={() => {
              setPinned(true);
              const body = bodyRef.current;
              if (body) body.scrollTop = body.scrollHeight;
            }}
          >
            Jump to end
          </Button>
        )}
        {onCopy && (
          <Tooltip>
            <TooltipTrigger asChild>
              <Button variant="ghost" size="icon-sm" onClick={onCopy} aria-label="Copy the log">
                <Copy />
              </Button>
            </TooltipTrigger>
            <TooltipContent>Copy the log</TooltipContent>
          </Tooltip>
        )}
        {onOpenFolder && (
          <Tooltip>
            <TooltipTrigger asChild>
              <Button
                variant="ghost"
                size="icon-sm"
                onClick={onOpenFolder}
                aria-label="Open the log folder"
              >
                <FolderOpen />
              </Button>
            </TooltipTrigger>
            <TooltipContent>Open the log folder</TooltipContent>
          </Tooltip>
        )}
        {onClear && (
          <Tooltip>
            <TooltipTrigger asChild>
              <Button variant="ghost" size="icon-sm" onClick={onClear} aria-label="Clear the log">
                <Trash2 />
              </Button>
            </TooltipTrigger>
            <TooltipContent>Clear the log</TooltipContent>
          </Tooltip>
        )}
      </header>

      <div
        ref={bodyRef}
        onScroll={onScroll}
        className="min-h-0 flex-1 overflow-y-auto px-4 py-3 font-mono text-[12px] leading-[1.6]"
      >
        {lines.length === 0 ? (
          <p className="select-none text-muted-foreground">{emptyText}</p>
        ) : (
          lines.map((entry, index) => (
            <div
              key={`${entry.at}-${index}`}
              className={cn(
                "whitespace-pre-wrap break-words",
                entry.stream === "launcher" && "text-primary/80",
                entry.stream === "cmd" && "text-muted-foreground",
                entry.stream === "game" && "text-foreground/75",
                /error|failed|exception|panic|fatal/i.test(entry.line) && "text-destructive/90",
              )}
            >
              <span className="mr-2 select-none text-muted-foreground/40">
                {entry.stream === "game" ? "│" : entry.stream === "cmd" ? "$" : "·"}
              </span>
              {entry.line}
            </div>
          ))
        )}
      </div>
    </div>
  );
}
