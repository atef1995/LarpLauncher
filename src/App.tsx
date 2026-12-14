import { useEffect, useRef, useState } from "react";
import { Sidebar, type Page } from "@/components/Sidebar";
import { CrashDialog } from "@/components/CrashDialog";
import { InstallDialog } from "@/components/InstallDialog";
import { Toaster } from "@/components/ui/sonner";
import { TooltipProvider } from "@/components/ui/tooltip";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { useLauncher } from "@/lib/useLauncher";
import { runTour } from "@/lib/tour";
import icon from "@/assets/icon.png";
import { Home } from "@/pages/Home";
import { Mods } from "@/pages/Mods";
import { Runners } from "@/pages/Runners";
import { Settings } from "@/pages/Settings";

export default function App() {
  const launcher = useLauncher();
  const [page, setPage] = useState<Page>("home");
  const tourStarted = useRef(false);

  useEffect(() => {
    if (!launcher.onboarding || tourStarted.current) return;
    tourStarted.current = true;
    const timer = window.setTimeout(() => {
      void runTour(() => {
        tourStarted.current = false;
        void launcher.finishOnboarding();
      });
    }, 350);
    return () => window.clearTimeout(timer);
  }, [launcher.onboarding, launcher.finishOnboarding]);

  // The Driver.js tour asks the app to switch pages between segments.
  useEffect(() => {
    const handler = (event: Event) => {
      const target = (event as CustomEvent<Page>).detail;
      if (target) setPage(target);
    };
    window.addEventListener("larp-tour-page", handler);
    return () => window.removeEventListener("larp-tour-page", handler);
  }, []);

  return (
    <TooltipProvider delayDuration={250}>
      {!launcher.boot ? (
        <Splash error={launcher.fatal} onRetry={() => void launcher.refresh()} />
      ) : (
        <div
          className={cn(
            "app-bg flex h-screen w-screen overflow-hidden text-foreground",
            launcher.boot.config.reducedMotion && "reduced-motion",
          )}
        >
          <Sidebar
            page={page}
            onNavigate={setPage}
            gameDir={launcher.boot.config.gameDir}
            installed={launcher.boot.runners.filter((runner) => runner.installed).length}
            total={launcher.boot.runners.length}
            updates={Object.values(launcher.updates).filter((item) => item.hasUpdate).length}
            appVersion={launcher.boot.appVersion}
            appUpdate={launcher.appUpdate}
            onInstallUpdate={() => void launcher.installAppUpdate()}
            activeRunner={launcher.activeRunner?.name ?? null}
          />
          <main className="relative flex h-screen min-w-0 flex-1 flex-col overflow-hidden">
            {page === "home" && <Home launcher={launcher} onNavigate={setPage} />}
            {page === "runners" && <Runners launcher={launcher} />}
            {page === "mods" && <Mods launcher={launcher} />}
            {page === "settings" && <Settings launcher={launcher} />}
          </main>
          <Toaster />
          <InstallDialog launcher={launcher} />
          {launcher.crash && (
            <CrashDialog
              report={launcher.crash}
              onClose={launcher.dismissCrash}
              onClearCache={() => launcher.clearCache(launcher.crash!.runnerId)}
              onToast={launcher.toast}
            />
          )}
        </div>
      )}
    </TooltipProvider>
  );
}

function Splash({ error, onRetry }: { error: string | null; onRetry: () => void }) {
  return (
    <div className="app-bg grid h-screen w-screen place-items-center px-6">
      <div className="w-full max-w-md text-center">
        <img src={icon} alt="" className="mx-auto size-14 rounded-xl ring-1 ring-inset ring-white/10" />
        <h1 className="mt-4 text-lg font-semibold tracking-tight">Larp Launcher</h1>
        {error ? (
          <>
            <p className="mt-2 text-[13px] leading-6 text-destructive/90">{error}</p>
            <Button variant="secondary" className="mt-4" onClick={onRetry}>
              Try again
            </Button>
          </>
        ) : (
          <p className="mt-2 text-[13px] text-muted-foreground">Starting…</p>
        )}
      </div>
    </div>
  );
}
