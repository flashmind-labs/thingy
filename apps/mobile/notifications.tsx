import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { NoticesView } from "../desktop/src/center/notices-view.tsx";
import {
  alertIds,
  find,
  markRead,
  rows,
  unreadIds,
  without,
  type Alert,
  type Item,
} from "../desktop/src/center/notices-state.ts";

type ServerAlert = Omit<Alert, "at"> & {
  at: { secs_since_epoch: number; nanos_since_epoch: number };
};

export function useNotifications() {
  const [items, update] = useState<Item[]>([]);
  const version = useRef(0);

  async function load() {
    const current = ++version.current;
    const alerts = await invoke<ServerAlert[]>("alerts_list", {
      request: {},
    }).catch(() => null);
    if (!alerts || current !== version.current) return;
    const next = alerts.map(({ at, ...alert }) => ({
      ...alert,
      at: at.secs_since_epoch * 1000 + Math.floor(at.nanos_since_epoch / 1e6),
    }));
    update((list) => rows(next, list));
  }

  function change(action: "alerts_read" | "alerts_dismiss", ids: string[]) {
    if (!ids.length) return;
    const server = alertIds(items, ids);
    const apply = action === "alerts_read" ? markRead : without;
    update((list) => apply(list, ids));
    if (!server.length) return;
    version.current++;
    void invoke(action, { request: { ids: server } }).catch(load);
  }

  return { items, update, load, change };
}

export function Notifications({
  notices,
  visit,
}: {
  notices: ReturnType<typeof useNotifications>;
  visit: (item: Item, reply: string | null) => Promise<void>;
}) {
  const [open, show] = useState(false);
  const [id, select] = useState<string | null>(null);
  const host = useRef<HTMLDivElement>(null);
  const { items, change } = notices;
  const shown = find(items, id);

  function close() {
    show(false);
    select(null);
  }

  useEffect(() => {
    if (!open) return;
    function outside(e: PointerEvent) {
      if (e.target instanceof Node && !host.current?.contains(e.target))
        close();
    }
    function escape(e: KeyboardEvent) {
      if (e.key !== "Escape") return;
      if (id) select(null);
      else close();
    }
    document.addEventListener("pointerdown", outside);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", outside);
      document.removeEventListener("keydown", escape);
    };
  }, [open, id]);

  return (
    <div ref={host} className="nt">
      <NoticesView
        items={items}
        open={open}
        shown={shown}
        toggle={() => {
          if (open) return close();
          show(true);
          change("alerts_read", unreadIds(items));
        }}
        back={() => select(null)}
        dismiss={(ids) => {
          select(null);
          change("alerts_dismiss", ids);
        }}
        openItem={(item) => {
          if (!item.read) change("alerts_read", [item.id]);
          if (item.kind === "alert") select(item.id);
          else {
            close();
            void visit(item, null);
          }
        }}
        reply={(item, text) => {
          if (!text.trim()) return;
          close();
          void visit(item, text.trim());
        }}
      />
    </div>
  );
}
