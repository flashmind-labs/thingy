import type { App } from "./apps.ts";

function Placeholder() { return <div className="dskel-rows"><div className="dskel" style={{ width: "78%" }} /></div>; }
export function AppsOverview({ apps, open }: { apps: App[] | null; open(): void }) {
  if (!apps) return <Placeholder />;
  const connected = apps.filter(app => app.connected).map(app => app.name);
  return <div className="dtoggle"><span><b>Connected apps</b><small>{connected.length ? `${connected.length} connected: ${connected.join(", ")}` : "Gmail, Calendar, Notion and more"}</small></span><button className="dbtn" id="apps" onClick={open}>Manage…</button></div>;
}
