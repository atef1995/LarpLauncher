import { useEffect, useState } from "react";
import { AlertTriangle, Check, Download, Sparkles, Undo2, X } from "lucide-react";

import { api, errorText } from "@/lib/api";
import type { FrameGenStatus } from "@/lib/types";
import type { Launcher } from "@/lib/useLauncher";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { cn } from "@/lib/utils";

type Target = { id: string; name: string };

function StatusRow({ ok, label, detail }: { ok: boolean; label: string; detail?: string }) {
  return (
    <div className="flex items-center gap-2 px-1 py-1">
      {ok ? (
        <Check className="size-3.5 shrink-0 text-emerald" />
      ) : (
        <X className="size-3.5 shrink-0 text-muted-foreground" />
      )}
      <span className={cn("text-[12px]", ok ? "text-foreground" : "text-muted-foreground")}>{label}</span>
      {detail && <span className="ml-auto font-mono text-[10.5px] text-muted-foreground">{detail}</span>}
    </div>
  );
}

export function FrameGenDialog({
  launcher,
  target,
  onClose,
}: {
  launcher: Launcher;
  target: Target | null;
  onClose: () => void;
}) {
  const [data, setData] = useState<FrameGenStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<"enable" | "disable" | "files" | null>(null);

  useEffect(() => {
    if (!target) return;
    setData(null);
    setError(null);
    api
      .frameGenStatus(target.id)
      .then(setData)
      .catch((reason) => setError(errorText(reason)));
  }, [target]);

  const run = async (action: "enable" | "disable") => {
    if (!target) return;
    setBusy(action);
    setError(null);
    try {
      const next =
        action === "enable" ? await api.enableFrameGen(target.id) : await api.disableFrameGen(target.id);
      setData(next);
      launcher.toast(
        "success",
        action === "enable"
          ? "Frame generation is set up. Launch and check the console for the DLSS-G line."
          : "Frame generation reverted to the layer's own generator.",
      );
      if (action === "enable") launcher.toast("info", "The setup script's output is in the runner console.");
    } catch (reason) {
      setError(errorText(reason));
    } finally {
      setBusy(null);
    }
  };

  const installFiles = async () => {
    if (!target) return;
    setBusy("files");
    setError(null);
    try {
      const next = await api.installFrameGenFiles(target.id);
      setData(next);
      launcher.toast(
        next.dlssFiles ? "success" : "error",
        next.dlssFiles
          ? "Frame-generation DLLs are in place."
          : `Some files are still missing: ${next.missingFiles.join(", ")}`,
      );
    } catch (reason) {
      setError(errorText(reason));
    } finally {
      setBusy(null);
    }
  };

  const sourceName = data?.filesSource
    ? launcher.boot?.runners.find((runner) => runner.id === data.filesSource)?.name ?? data.filesSource
    : "";

  return (
    <Dialog open={target !== null} onOpenChange={(open) => !busy && !open && onClose()}>
      <DialogContent className="max-w-lg">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <Sparkles className="size-4 text-primary" />
            {target ? `${target.name} · DLSS frame generation` : "DLSS frame generation"}
          </DialogTitle>
          <DialogDescription>
            Installs the MFG unlocker route: NVIDIA's Streamline runtime plus the bundled unlocker. On RTX 20/30 it
            enables DLSS-G the driver refuses; on RTX 40/50 it lifts frame generation above 2x. The bundled
            enable-dlss-fg.ps1 does the download and file work.
          </DialogDescription>
        </DialogHeader>

        {error && (
          <p className="flex items-start gap-2 rounded-lg border border-destructive/30 bg-destructive/[0.07] px-3 py-2 text-[11.5px] leading-5 text-destructive">
            <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
            {error}
          </p>
        )}

        {!data && !error && <p className="py-6 text-center text-xs text-muted-foreground">Checking the install…</p>}

        {data && (
          <div className="space-y-3">
            <p
              className={cn(
                "rounded-lg border px-3 py-2 text-[11.5px] leading-5",
                data.eligible
                  ? "border-primary/25 bg-primary/[0.05] text-foreground"
                  : "border-border bg-secondary/40 text-muted-foreground",
              )}
            >
              {data.reason}
            </p>

            <div className="divide-y divide-border/60 rounded-lg border border-border bg-background/40 px-2">
              <StatusRow ok={data.streamline} label="Streamline runtime" detail="bin\streamline" />
              <StatusRow
                ok={data.dlssFiles}
                label="Frame-generation DLLs"
                detail={data.dlssFiles ? "in place" : `${data.missingFiles.length} missing`}
              />
              <StatusRow ok={data.unlocker} label="MFG unlocker" detail="bin\mfg\winmm.dll" />
              <StatusRow ok={data.launcherHooks} label="launcher.ps1 hooks" detail="LARP_MFG_UNLOCKER" />
              <StatusRow
                ok={data.enabled}
                label="Frame generation"
                detail={`${data.upscaler || "?"} · ${data.frameGenerator || "?"} · ${data.frameGeneration || "?"}`}
              />
            </div>

            {data.enabled && (
              <p className="text-[11.5px] leading-5 text-muted-foreground">
                Enabled. After a run, logs\play.log should show "DLSS Frame Generation switched on=true"; if the times
                between presents match the frame time, the card is not gaining from it — revert and use MVFG 2x instead.
              </p>
            )}
            {!data.enabled && data.eligible && !data.canEnable && (
              <p className="text-[11.5px] leading-5 text-amber/90">
                This install has no enable-dlss-fg.ps1 (the older package predates it). Update the runner, then enable.
              </p>
            )}
            {!data.dlssFiles && (
              <div className="rounded-lg border border-amber/25 bg-amber/[0.06] px-3 py-2 text-[11.5px] leading-5 text-amber/90">
                <p>
                  Missing{" "}
                  <span className="font-mono">{data.missingFiles.join(", ")}</span>.{" "}
                  {data.canInstallFiles
                    ? `They can be copied from ${sourceName} — no download.`
                    : "No installed runner carries them: install or update LarpCity or larp-more-better, which ship the files."}
                </p>
                {data.canInstallFiles && (
                  <Button
                    variant="secondary"
                    size="sm"
                    className="mt-2"
                    loading={busy === "files"}
                    disabled={!!busy}
                    onClick={() => void installFiles()}
                  >
                    <Download />
                    Install frame-gen DLLs
                  </Button>
                )}
              </div>
            )}
            {data.canEnable && (
              <p className="text-[11.5px] leading-5 text-muted-foreground">
                Enabling downloads the Streamline release from NVIDIA's GitHub, copies the seven DLLs, installs the
                unlocker DLL and writes the two launcher lines. settings.ini is set to dlss · dlss · 2x.
              </p>
            )}
          </div>
        )}

        <DialogFooter>
          <Button variant="ghost" disabled={!!busy} onClick={onClose}>
            Close
          </Button>
          {data?.canRevert && (
            <Button variant="secondary" loading={busy === "disable"} disabled={!!busy} onClick={() => void run("disable")}>
              <Undo2 />
              Revert
            </Button>
          )}
          {data && !data.enabled && (
            <Button
              variant="default"
              loading={busy === "enable"}
              disabled={!data.canEnable || !!busy}
              onClick={() => void run("enable")}
            >
              <Sparkles />
              Enable
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
