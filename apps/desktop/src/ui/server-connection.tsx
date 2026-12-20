import { useState } from "react";
import { create } from "zustand";
import { latest, onShownChange, STALE } from "./active.ts";
import { createDocumentScope } from "./document-root.tsx";
import { invoke, listen } from "./tauri.ts";

export const useReconnecting = create<boolean>(() => false);

/// Each window listens before reading the initial state. A newer event
/// supersedes any snapshot still crossing the native bridge.
export function mountServerConnection() {
  const snapshot = latest();
  const scope = createDocumentScope<"connection">();
  scope.set([{ slot: "connection", host: document.body, content: <ServerConnection /> }]);

  async function read() {
    const value = await snapshot.run(invoke("server_connection", { retry: false }));
    if (value !== STALE) useReconnecting.setState(value === true);
  }

  void listen<boolean>("server-reconnecting", ({ payload }) => {
    snapshot.cancel();
    useReconnecting.setState(payload);
  }).then(read).catch(console.warn);
  onShownChange(shown => { if (shown) void read().catch(console.warn); });
}

function ServerConnection() {
  return useReconnecting() ? <ReconnectBar /> : null;
}

function ReconnectBar() {
  const [retrying, setRetrying] = useState(false);

  async function retry() {
    setRetrying(true);
    try {
      await invoke("server_connection", { retry: true });
    } catch (error) {
      console.warn(error);
    } finally {
      setRetrying(false);
    }
  }

  return <div className="server-reconnect" data-tauri-drag-region="">
    <div role="alert" data-tauri-drag-region="">
      <span className="dspin" aria-hidden="true" />
      <strong>Disconnected</strong>
      <span>Reconnecting<span className="server-name"> to Thingy Server</span>…</span>
    </div>
    <button className="dbtn" disabled={retrying} onClick={() => void retry()}>Retry now</button>
  </div>;
}
