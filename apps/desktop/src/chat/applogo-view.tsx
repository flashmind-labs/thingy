import { useEffect, useRef, useState, type CSSProperties } from "react";
import { type AppLogo as Logo, appFor, logoFor } from "./approvals.ts";
import { Icon } from "../ui/icons.tsx";
import { invoke } from "../ui/tauri.ts";

/// The logo of the app `app` names, or a plain app mark when it has none or it fails to load.
export function AppLogo({ app, style, onReady }: { app: string; style?: CSSProperties; onReady?: () => void }) {
  const [result, setResult] = useState<{ app: string; logo: string | null; failed: boolean } | null>(null);
  const ready = useRef(onReady);
  ready.current = onReady;
  useEffect(() => {
    let active = true;
    void loadAppLogo(app).then(logo => { if (active) { setResult({ app, logo, failed: false }); ready.current?.(); } });
    return () => { active = false; };
  }, [app]);
  const shown = result?.app === app ? result : null;
  const logo = shown && !shown.failed ? shown.logo : null;
  return <span className={`dapp${logo ? " logo" : ""}`} data-app={app} style={style}>{logo ? <img src={logo} alt="" onError={() => setResult(current => current?.app === app ? { app, logo, failed: true } : current)} /> : shown ? <Icon name="app" /> : null}</span>;
}

/// The name of the app `app` names, such as "Google Calendar" for `googlecalendar`, once the list of apps is in;
/// `app` itself until then, or when no app has it.
export function useAppName(app: string): string {
  const [name, setName] = useState<{ app: string; name: string } | null>(null);
  useEffect(() => {
    let active = true;
    void listApps().then(list => { if (active) setName({ app, name: appFor(list, app)?.name ?? app }); });
    return () => { active = false; };
  }, [app]);
  return name?.app === app ? name.name : app;
}

// A failed list is retried when another logo mounts.
let apps: Promise<Logo[]> | null = null;
function listApps(): Promise<Logo[]> {
  return apps ??= invoke<Logo[]>("list_apps").catch(() => { apps = null; return []; });
}
async function loadAppLogo(app: string) {
  return logoFor(await listApps(), app);
}
