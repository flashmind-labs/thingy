// An HTML dashboard: the page the assistant wrote, in a sandboxed frame. The page gets its
// declared data, the skin's colors and nothing else of the app.
import { useEffect, useMemo, useRef, useState } from "react";
import { Spinner } from "../ui/kit.tsx";
import { skinChanged } from "../ui/skin.ts";
import { AskToRead } from "../ui/openui-asks.tsx";
import { invoke } from "../ui/tauri.ts";
import { yesOf } from "./dashboard-yes.ts";
import type { Dashboard } from "./dashboards-state.ts";
import { pageRequest, THEME_TOKENS, type PageAnswer, type PageRequest, type PageTheme } from "./dashboard-page-state.ts";

function theme(): PageTheme {
  const style = getComputedStyle(document.documentElement);
  const tokens = Object.fromEntries(THEME_TOKENS.map(name => [name, style.getPropertyValue(`--${name}`).trim()]));
  return { dark: style.colorScheme === "dark", tokens };
}

/// Whether the user just clicked in `frame`. A webview before Safari 16.4 only tells that the
/// frame has the focus.
function clicked(frame: HTMLIFrameElement): boolean {
  return "userActivation" in navigator ? navigator.userActivation.isActive : document.activeElement === frame;
}

/// Runs what a page asked for and hands back the JSON, as text.
function run(id: string, request: Extract<PageRequest, { call: number }>): Promise<string> {
  return request.kind === "thingy-data"
    ? invoke<string>("query_dashboard_data", { id, name: request.name })
    : invoke<string>("query_dashboard_tool", { tool: "fetch_json", arguments: JSON.stringify({ url: request.url }) });
}

type Page = { state: "opening" } | { state: "open"; src: string } | { state: "failed"; error: string };

/// Data that the page waits for, by the name it declared.
interface Read { name: string; run(): void }

/// The page of `dashboard`. A new `key` loads it again.
export function DashboardPage({ dashboard: { id, title, updated_at } }: { dashboard: Dashboard }) {
  const [page, setPage] = useState<Page>({ state: "opening" });
  const [reads, setReads] = useState<readonly Read[]>([]);
  // A save can put another query under a name, and the app does not see which one it is. So a yes is
  // for the dashboard as it was saved then.
  const yes = useMemo(() => yesOf(id), [id]), saved = useRef(updated_at), requestOf = (name: string) => JSON.stringify(["page data", name, saved.current]);
  const frame = useRef<HTMLIFrameElement | null>(null);

  useEffect(() => {
    let left = false;
    const post = (answer: PageAnswer) => { if (!left) frame.current?.contentWindow?.postMessage(answer, "*"); };
    const paint = () => { post({ kind: "thingy-theme", theme: theme() }); };

    const onMessage = (event: MessageEvent<unknown>) => {
      if (!frame.current || event.source !== frame.current.contentWindow) return;
      const request = pageRequest(event.data);

      switch (request?.kind) {
        case "thingy-ready":
          paint();
          break;
        case "thingy-open":
          // Only right after a click in the page, so a script cannot open links by itself.
          if (clicked(frame.current)) invoke("open_url", { url: request.url }).catch(() => {});
          break;
        case "thingy-data":
        case "thingy-json": {
          const { call } = request;
          const answer = async () => {
            // The page can send what it reads anywhere. Public JSON it could read by itself.
            if (request.kind === "thingy-data") {
              const { name } = request;
              // It can have been saved anew since it opened, or since the yes.
              saved.current = (await invoke<Dashboard>("get_dashboard", { id })).updated_at;
              if (!yes.has(requestOf(name))) return setReads(waiting => [...waiting, { name, run: tell }]);
            }

            post({ kind: "thingy-answer", call, ok: true, json: await run(id, request) });
          };
          const tell = () => { answer().catch((error: unknown) => { post({ kind: "thingy-answer", call, ok: false, error: String(error) }); }); };

          tell();
          break;
        }
        case undefined:
          break;
      }
    };

    window.addEventListener("message", onMessage);
    skinChanged.add(paint);
    invoke<string>("open_dashboard_page", { id }).then(
      src => { if (!left) setPage({ state: "open", src }); },
      (error: unknown) => { if (!left) setPage({ state: "failed", error: String(error) }); },
    );

    return () => {
      left = true;
      window.removeEventListener("message", onMessage);
      skinChanged.delete(paint);
    };
  }, [id]);

  const names = [...new Set(reads.map(read => read.name))];
  const allow = () => {
    yes.add(names.map(requestOf));
    setReads([]);
    for (const read of reads) read.run();
  };

  switch (page.state) {
    case "opening":
      return <div className="dash-state"><Spinner dot /> Loading dashboard</div>;
    case "failed":
      return <div className="dash-state err">{page.error}</div>;
    case "open":
      return <>{names.length > 0 && <AskToRead names={names} allow={allow} />}<iframe ref={frame} className="dash-frame" title={title} src={page.src} sandbox="allow-scripts allow-forms" referrerPolicy="no-referrer" /></>;
  }
}
