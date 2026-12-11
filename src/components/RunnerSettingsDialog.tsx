import { useEffect, useMemo, useState } from "react";
import { AlertTriangle, Save, SlidersHorizontal } from "lucide-react";

import { api, errorText } from "@/lib/api";
import type { RunnerSettings, SettingPatch, SettingRow } from "@/lib/types";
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
import { cn } from "@/lib/utils";

type Target = { id: string; name: string };

function Row({
  row,
  file,
  value,
  onChange,
}: {
  row: SettingRow;
  file: string;
  value: string;
  onChange: (value: string) => void;
}) {
  return (
    <div className="flex items-center gap-3 rounded-md px-1 py-1.5" title={row.help}>
      <div className="min-w-0 flex-1">
        <p className="truncate font-mono text-[11.5px]">{row.key}</p>
      </div>
      {row.values.length > 0 ? (
        <div className="relative shrink-0">
          <select
            value={value}
            onChange={(event) => onChange(event.target.value)}
            aria-label={`${file} ${row.key}`}
            className={cn(
              "h-8 w-[172px] cursor-pointer appearance-none rounded-md border border-border bg-secondary px-2 pr-6",
              "text-[12px] text-foreground outline-none focus-visible:ring-2 focus-visible:ring-primary/40",
            )}
          >
            {row.values.map((option) => (
              <option key={option} value={option}>
                {option}
              </option>
            ))}
          </select>
          <span className="pointer-events-none absolute right-2 top-1/2 -translate-y-1/2 text-[9px] text-muted-foreground">
            ▼
          </span>
        </div>
      ) : (
        <Input
          value={value}
          onChange={(event) => onChange(event.target.value)}
          aria-label={`${file} ${row.key}`}
          className="h-8 w-[172px] shrink-0 text-[12px]"
        />
      )}
    </div>
  );
}

function Section({
  title,
  file,
  rows,
  values,
  onChange,
}: {
  title: string;
  file: string;
  rows: SettingRow[];
  values: Record<string, string>;
  onChange: (file: string, key: string, value: string) => void;
}) {
  if (rows.length === 0) return null;
  return (
    <div>
      <p className="mb-1 px-1 text-[10.5px] uppercase tracking-wide text-muted-foreground">{title}</p>
      <div className="divide-y divide-border/60 rounded-lg border border-border bg-background/40 px-2">
        {rows.map((row) => (
          <Row
            key={`${file}:${row.key}`}
            row={row}
            file={file}
            value={values[`${file}:${row.key}`] ?? row.value}
            onChange={(value) => onChange(file, row.key, value)}
          />
        ))}
      </div>
    </div>
  );
}

export function RunnerSettingsDialog({
  launcher,
  target,
  onClose,
}: {
  launcher: Launcher;
  target: Target | null;
  onClose: () => void;
}) {
  const [data, setData] = useState<RunnerSettings | null>(null);
  const [values, setValues] = useState<Record<string, string>>({});
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (!target) return;
    setData(null);
    setValues({});
    setError(null);
    api
      .readRunnerSettings(target.id)
      .then(setData)
      .catch((reason) => setError(errorText(reason)));
  }, [target]);

  const patches = useMemo<SettingPatch[]>(() => {
    if (!data) return [];
    const rows: SettingRow[] = [...data.options, ...data.picture, ...data.layer];
    return rows
      .filter((row) => {
        const file = row.section === "options.ini" ? "options.ini" : "settings.ini";
        return values[`${file}:${row.key}`] !== undefined && values[`${file}:${row.key}`] !== row.value;
      })
      .map((row) => ({
        file: row.section === "options.ini" ? "options.ini" : "settings.ini",
        key: row.key,
        value: values[`${row.section === "options.ini" ? "options.ini" : "settings.ini"}:${row.key}`],
      }));
  }, [data, values]);

  const save = async () => {
    if (!target) return;
    setSaving(true);
    setError(null);
    try {
      const changes = await api.writeRunnerSettings(target.id, patches);
      launcher.toast(
        "success",
        changes.length > 0 ? `Saved ${changes.length} setting${changes.length === 1 ? "" : "s"}.` : "Nothing changed.",
      );
      onClose();
    } catch (reason) {
      setError(errorText(reason));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog open={target !== null} onOpenChange={(open) => !saving && !open && onClose()}>
      <DialogContent className="max-w-xl">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <SlidersHorizontal className="size-4 text-primary" />
            {target ? `${target.name} settings` : "Runner settings"}
          </DialogTitle>
          <DialogDescription>
            Read from options.ini and the layer's settings.ini. Changed values are written back as they are and apply
            at the next launch.
          </DialogDescription>
        </DialogHeader>

        {error && (
          <p className="flex items-start gap-2 rounded-lg border border-destructive/30 bg-destructive/[0.07] px-3 py-2 text-[11.5px] leading-5 text-destructive">
            <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
            {error}
          </p>
        )}

        {!data && !error && <p className="py-6 text-center text-xs text-muted-foreground">Reading settings…</p>}

        {data && (
          <div className="max-h-[56vh] space-y-4 overflow-y-auto pr-1">
            {!data.hasSettings && (
              <p className="rounded-lg border border-amber/25 bg-amber/[0.06] px-3 py-2 text-[11.5px] leading-5 text-amber/90">
                The layer's settings.ini appears after the game has run once — only options.ini is editable until then.
              </p>
            )}
            <Section
              title="options.ini"
              file="options.ini"
              rows={data.options}
              values={values}
              onChange={(file, key, value) => setValues((current) => ({ ...current, [`${file}:${key}`]: value }))}
            />
            {data.hasSettings && (
              <>
                <Section
                  title="settings.ini · picture"
                  file="settings.ini"
                  rows={data.picture}
                  values={values}
                  onChange={(file, key, value) => setValues((current) => ({ ...current, [`${file}:${key}`]: value }))}
                />
                <Section
                  title="settings.ini · layer"
                  file="settings.ini"
                  rows={data.layer}
                  values={values}
                  onChange={(file, key, value) => setValues((current) => ({ ...current, [`${file}:${key}`]: value }))}
                />
              </>
            )}
            <p className="px-1 font-mono text-[10.5px] leading-4 text-muted-foreground">
              {data.optionsPath}
              {data.hasSettings ? `\n${data.settingsPath}` : ""}
            </p>
          </div>
        )}

        <DialogFooter>
          <Button variant="ghost" disabled={saving} onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant="default"
            loading={saving}
            disabled={!data || patches.length === 0}
            onClick={() => void save()}
          >
            <Save />
            Save {patches.length > 0 ? `${patches.length} change${patches.length === 1 ? "" : "s"}` : ""}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
