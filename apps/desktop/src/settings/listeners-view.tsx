import { useEffect, useRef, useState } from "react";
import { Channel, invoke } from "../ui/tauri.ts";
import { windowHooks } from "../bar/core.ts";
import { Icon } from "../ui/icons.tsx";
import { IconAction, Spinner } from "../ui/kit.tsx";
import type { Cron } from "../lists/routines.ts";
import { NEW_WATCH, heard, stateText, wakesText, watchText, type Listener, type Watch, type WatchEvent } from "./listeners-state.ts";

/// How often the page reads how the listeners are doing.
const REFRESH_MS = 3000;

/// Settings > Listeners: each with how it is doing, and its stream live. A click opens the
/// chat of the routine it starts. It changes nothing: the assistant sets them up.
export function ListenersView({ listeners, update }: { listeners: Listener[]; update(list: Listener[]): void }) {
  const [routines, setRoutines] = useState<ReadonlyMap<string, string>>(new Map());
  // One stream at a time: the app keeps one open.
  const [watched, setWatched] = useState<string | null>(null);

  useEffect(() => {
    let open = true, timer: ReturnType<typeof setTimeout>;

    const read = async () => {
      // One missed read keeps what is shown.
      const [next, crons] = await Promise.all([
        invoke<Listener[] | null>("list_listeners").catch(() => null),
        invoke<Cron[] | null>("list_crons").catch(() => null),
      ]);
      if (!open) return;
      if (next !== null) update(next);
      if (crons !== null) setRoutines(new Map(crons.map(({ id, label }) => [id, label])));
      timer = setTimeout(() => void read(), REFRESH_MS);
    };
    void read();

    return () => { open = false; clearTimeout(timer); };
    // The page reads for as long as it is open, whatever it draws meanwhile.
  }, []);

  return <>
    <div className="dmuted dmodels-intro">Thingy keeps a connection open to each stream and starts a routine when something you chose happens. It uses no model while it waits. Ask Thingy in a chat to add, change or stop one.</div>
    {listeners.length === 0
      ? <div className="dmuted">No listeners yet. Try asking “Tell me when something changes on this stream”.</div>
      : <><div className="dsec-title"><h3>Your listeners</h3></div><div className="dfrows new">{listeners.map(listener => <ListenerRow key={listener.id} listener={listener} routine={routines.get(listener.routine_id) ?? null}
        watching={watched === listener.id} watch={on => setWatched(on ? listener.id : null)} />)}</div></>}
  </>;
}

/// One listener: where it connects, how it is doing and what it did.
function ListenerRow({ listener, routine, watching, watch }: { listener: Listener; routine: string | null; watching: boolean; watch(on: boolean): void }) {
  const [opening, setOpening] = useState(false);
  const [error, setError] = useState("");
  const canOpen = routine !== null && !opening;
  const facts = [
    listener.last_event_at === null ? "No events yet" : `Last event ${formatTime(listener.last_event_at)}`,
    ...listener.enabled ? [wakesText(listener)] : [],
  ].join(" · ");

  const openChat = async () => {
    setOpening(true);
    setError("");

    try {
      const chat = await invoke<string>("open_cron_chat", { id: listener.routine_id });
      windowHooks?.openChat(chat);
    } catch (failure) {
      setError(String(failure));
    } finally {
      setOpening(false);
    }
  };

  return <div className="dsecret-row" role="group" aria-label={listener.name}>
    <div className="dsecret-top">
      <Icon name="listener" size={16} />
      {/* The button beside it does the same for the keyboard. */}
      <span className="tt" style={canOpen ? { cursor: "pointer" } : undefined} onClick={canOpen ? () => void openChat() : undefined}>
        <b>{listener.name}</b>
        <small>{listener.source}</small>
        <small className={listener.state === "needs_user" ? "derr" : undefined}>
          {listener.state === "connected" && <span className="ddot connected" aria-hidden="true" />}
          {stateText(listener)}
        </small>
        <small>{`Starts ${routine ?? "its routine"} for ${listener.starts_for}`}</small>
        <small>{facts}</small>
        {error && <small className="derr" role="alert">{error}</small>}
      </span>
      {routine !== null && <IconAction icon="chat" label="Open chat" disabled={opening} run={() => void openChat()} />}
      {listener.can_watch && <IconAction icon={watching ? "x" : "play"} label={watching ? "Stop watching" : "Watch live"} disabled={false} run={() => watch(!watching)} />}
    </div>
    {watching && <LiveStream id={listener.id} />}
  </div>;
}

/// What a listener's stream says, for as long as it is shown.
function LiveStream({ id }: { id: string }) {
  const [watch, setWatch] = useState<Watch>(NEW_WATCH);
  const open = useRef(true);

  useEffect(() => {
    open.current = true;
    const tell = (event: WatchEvent) => { if (open.current) setWatch(shown => heard(shown, event)); };
    const channel = new Channel<WatchEvent>();
    channel.onmessage = tell;
    invoke("watch_listener", { id, onEvent: channel }).catch((error: unknown) => tell({ ended: { why: String(error) } }));

    return () => {
      open.current = false;
      void invoke("stop_watching_listener").catch(error => console.warn("closing a watched stream:", error));
    };
  }, [id]);

  return <div className="dlisten" role="group" aria-label="Live">
    <span className="dmuted" role="status">{watch.state !== "ended" && <Spinner />} {watchText(watch)}</span>
    {watch.messages.length > 0 && <div className="dlisten-messages">{watch.messages.map(({ number, text }) => <pre className="dmono" key={number}>{text}</pre>)}</div>}
  </div>;
}

function formatTime(ms: number): string {
  return new Date(ms).toLocaleString(undefined, { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
}
