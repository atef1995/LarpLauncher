import { useEffect, useState } from "react";
import { Download, FolderOpen } from "lucide-react";
import { api } from "@/lib/api";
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
import { Input } from "@/components/ui/input";

/**
 * Fresh installs need a home. Updates and reinstalls never ask — they stay in
 * the folder the runner already uses.
 */
export function InstallDialog({ launcher }: { launcher: Launcher }) {
  const prompt = launcher.installPrompt;
  const runner = launcher.boot?.runners.find((item) => item.id === prompt?.id);
  const [parent, setParent] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!prompt || !launcher.boot) return;
    setParent(launcher.boot.config.installParent || launcher.boot.paths.runners);
  }, [prompt, launcher.boot]);

  if (!prompt || !launcher.boot || !runner) return null;

  const trimmed = parent.trim().replace(/[\\/]+$/, "");
  const finalPath = trimmed.toLowerCase().endsWith(prompt.id.toLowerCase())
    ? trimmed
    : `${trimmed}\\${prompt.id}`;

  const browse = async () => {
    const picked = await api.pickFolder();
    if (picked) setParent(picked);
  };

  const confirm = async () => {
    setBusy(true);
    await launcher.install(prompt.id, prompt.forceFull, trimmed || undefined);
    setBusy(false);
    launcher.closeInstall();
  };

  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : launcher.closeInstall())}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Install {runner.name}</DialogTitle>
          <DialogDescription>
            Choose where it goes. The download and its temporary files are staged beside it, so
            nothing heavy lands on the system drive.
          </DialogDescription>
        </DialogHeader>
        <div className="space-y-2">
          <label className="text-xs font-medium text-muted-foreground" htmlFor="install-parent">
            Destination folder
          </label>
          <div className="flex gap-2">
            <Input
              id="install-parent"
              value={parent}
              spellCheck={false}
              onChange={(event) => setParent(event.target.value)}
              placeholder={launcher.boot.paths.runners}
            />
            <Button variant="secondary" onClick={() => void browse()}>
              <FolderOpen />
              Browse…
            </Button>
          </div>
          <p className="text-xs text-muted-foreground">
            Installs to <span className="font-mono text-foreground/90">{finalPath}</span>
          </p>
          {runner.sizeHint && (
            <p className="text-xs text-muted-foreground">
              About {runner.sizeHint} once unpacked. Free space is checked by the install itself.
            </p>
          )}
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={launcher.closeInstall} disabled={busy}>
            Cancel
          </Button>
          <Button onClick={() => void confirm()} loading={busy} disabled={!trimmed}>
            <Download />
            Install
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
