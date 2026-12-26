import { useEffect, useRef } from "react";

type Entry = { id: number; onBack: () => void };

const stack: Entry[] = [];
let nextId = 1;
let pushed = false;
let ignoringPop = 0;
let listening = false;
let syncQueued = false;

function scheduleSync() {
  if (syncQueued || typeof window === "undefined") return;
  syncQueued = true;
  queueMicrotask(() => {
    syncQueued = false;
    // The step back asked for last is still on its way: it would take a new entry with it.
    if (ignoringPop > 0) return;
    if (stack.length > 0 && !pushed) {
      window.history.pushState({ thingyBack: true }, "");
      pushed = true;
    } else if (stack.length === 0 && pushed) {
      pushed = false;
      ignoringPop++;
      window.history.back();
    }
  });
}

function handlePopState() {
  if (ignoringPop > 0) {
    ignoringPop--;
    scheduleSync();
    return;
  }
  pushed = false;
  const top = stack[stack.length - 1];
  if (top) {
    top.onBack();
  }
  scheduleSync();
}

function ensureListener() {
  if (listening || typeof window === "undefined") return;
  listening = true;
  window.addEventListener("popstate", handlePopState);
}

/// Registers `onBack` on the LIFO Android/browser back stack while `active` is true.
/// Keeps one history sentinel pushed whenever any page, sheet or drawer can go back,
/// so Android's native edge back gesture pops the topmost view instead of exiting the app.
export function useBackHandler(active: boolean, onBack: () => void) {
  const ref = useRef(onBack);
  ref.current = onBack;

  useEffect(() => {
    if (!active) return;
    ensureListener();
    const id = nextId++;
    stack.push({ id, onBack: () => ref.current() });
    scheduleSync();
    return () => {
      const idx = stack.findIndex((entry) => entry.id === id);
      if (idx >= 0) stack.splice(idx, 1);
      scheduleSync();
    };
  }, [active]);
}
