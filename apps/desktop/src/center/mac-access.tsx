// A prompt at the bottom of the main window when the assistant tried to use this Mac and a
// permission it needs is off, with a button to the right page of System Settings.
import { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { invoke, listen } from "../ui/tauri.ts";
import { type Permission, accessLine, permissionName, readPermissions } from "./mac-access-state.ts";

const ignore = () => {};

/// Draws the prompt into its own place in the window.
export function mountMacAccess() {
  const host = document.createElement("div");
  host.className = "macaccess-host";
  document.body.append(host);
  createRoot(host).render(<MacAccess />);
}

function MacAccess() {
  const [needed, setNeeded] = useState<Permission[]>([]);
  const [dismissed, setDismissed] = useState(false);

  useEffect(() => {
    let closed = false;
    let stop: (() => void) | null = null;
    // Granted in System Settings: coming back to the window clears what is on now.
    const check = () => void invoke<unknown>("desktop_access").then(list => { if (!closed) setNeeded(readPermissions(list)); }).catch(ignore);
    void listen<unknown>("desktop-access", ({ payload }) => { setNeeded(readPermissions(payload)); setDismissed(false); })
      .then(unlisten => { if (closed) unlisten(); else stop = unlisten; }).catch(ignore);
    window.addEventListener("focus", check);
    check();
    return () => { closed = true; stop?.(); window.removeEventListener("focus", check); };
  }, []);

  if (dismissed || !needed.length) return null;
  return <div className="macaccess" role="alert">
    <span className="macaccess-t">{accessLine(needed)}</span>
    {needed.map(permission => <button key={permission} type="button" className="dbtn pri small" onClick={() => void invoke("desktop_open_settings", { permission }).catch(ignore)}>Open {permissionName(permission)}</button>)}
    <button type="button" className="dbtn quiet small" onClick={() => setDismissed(true)}>Not now</button>
  </div>;
}
