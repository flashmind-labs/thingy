import { useEffect, useRef, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { Bot } from "../desktop/src/lists/bots-state.ts";

export function call<T>(cmd: string, request: object = {}) {
  return invoke<T>(cmd, { request });
}

/// What every settings screen gets from the app.
export type Screen = {
  /** Runs `action` with the screen locked, and shows what went wrong. */
  run: (action: () => Promise<void>) => Promise<void>;
  busy: boolean;
  back: () => void;
};
export type ListScreen = Screen & {
  bots: Bot[];
  openChat: (id: string, title: string, bot: string | null) => Promise<void>;
};

export type Read<T> = {
  data: T | null;
  error: string;
  reload: () => Promise<void>;
};
/// What `read` gives, kept on screen while it is read again.
export function useRead<T>(read: () => Promise<T>): Read<T> {
  const [data, set] = useState<T | null>(null);
  const [error, fail] = useState("");
  const latest = useRef(0);
  async function reload() {
    const mine = ++latest.current;
    try {
      const next = await read();
      if (mine !== latest.current) return;
      set(next);
      fail("");
    } catch (e) {
      if (mine === latest.current) fail(String(e));
    }
  }
  useEffect(() => {
    void reload();
    return () => {
      latest.current++;
    };
  }, []);
  return { data, error, reload };
}

/// Draws `from` once it is read; until then, that it loads or why it did not.
export function Loaded<T>({
  from,
  children,
}: {
  from: Read<T>;
  children: (data: T) => ReactNode;
}) {
  if (from.data !== null) return children(from.data);
  if (!from.error)
    return (
      <div className="work-status" role="status">
        Loading…
      </div>
    );
  return (
    <div className="page-error" role="alert">
      <p>{from.error}</p>
      <button className="dbtn" onClick={() => void from.reload()}>
        Retry
      </button>
    </div>
  );
}
