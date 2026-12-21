import type { App, McpServer } from "./apps.ts";

function Placeholder() { return <div className="dskel-rows"><div className="dskel" style={{ width: "78%" }} /></div>; }
export function AppsOverview({ apps, servers, open }: { apps: App[] | null; servers?: McpServer[] | null; open(): void }) {
  if (!apps) return <Placeholder />;
  const connected = [
    ...apps.filter(app => app.connected).map(app => app.name),
    ...(servers ?? []).filter(server => server.connected).map(server => server.name),
  ];
  return <div className="dtoggle"><span><b>Connected apps</b><small>{connected.length ? `${connected.length} connected: ${connected.join(", ")}` : "Fastmail, Composio and custom apps"}</small></span><button className="dbtn" id="apps" onClick={open}>Manage…</button></div>;
}
