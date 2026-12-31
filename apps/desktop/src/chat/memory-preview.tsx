import { useEffect, useState, useSyncExternalStore, type RefObject } from "react";
import { invoke } from "../ui/tauri.ts";
import { MemoryTags } from "./sources-view.tsx";

const preference = "memory-preview";
export const RECALL_SENSITIVITY_EVENT = "recall-sensitivity";

export type RecallSensitivity = "off" | "strict" | "balanced" | "broad";

export function parseRecallSensitivity(value: unknown): RecallSensitivity | null {
  return value === "off" || value === "strict" || value === "balanced" || value === "broad" ? value : null;
}

function enabled() {
  try { return localStorage.getItem(preference) === "on"; } catch { return false; }
}

function subscribe(update: () => void) {
  window.addEventListener("storage", update);
  window.addEventListener(preference, update);
  return () => {
    window.removeEventListener("storage", update);
    window.removeEventListener(preference, update);
  };
}

export function MemoryPreviewSetting() {
  const active = useSyncExternalStore(subscribe, enabled);
  function toggle() {
    try { localStorage.setItem(preference, active ? "off" : "on"); } catch { return; }
    window.dispatchEvent(new Event(preference));
  }

  return <div className="dtoggle"><span><b>Preview memories</b><small>After a 400 ms pause, send your unsent draft to the server and embedding provider to find related memories.</small></span>
    <button type="button" className="dswitch" role="switch" aria-label="Preview memories" aria-checked={active} onClick={toggle} />
  </div>;
}

export function MemoryPreview({ field }: { field: RefObject<HTMLTextAreaElement | null> }) {
  const active = useSyncExternalStore(subscribe, enabled);
  const [hits, setHits] = useState<string[]>([]);

  useEffect(() => {
    const ask = field.current;
    if (!active || !ask) return;
    let timer = 0;
    let revision = 0;

    function clear() {
      revision++;
      window.clearTimeout(timer);
      setHits([]);
    }

    async function fetchPreview(draft: string, current: number) {
      if (ask?.value.trim() !== draft) return;
      try {
        const memories = await invoke<string[]>("preview_memories", { draft });
        if (current === revision && ask.value.trim() === draft) setHits([...new Set(memories)]);
      } catch {
        // A preview is optional, including on older servers.
      }
    }

    function edit(event: Event) {
      clear();
      const draft = ask?.value.trim();
      if (!draft || (event instanceof InputEvent && event.isComposing)) return;
      const current = revision;
      timer = window.setTimeout(() => { void fetchPreview(draft, current); }, 400);
    }

    function refresh() {
      clear();
      const draft = ask?.value.trim();
      if (!draft) return;
      void fetchPreview(draft, revision);
    }

    ask.addEventListener("input", edit);
    ask.addEventListener("compositionend", edit);
    ask.addEventListener("draft-replaced", clear);
    window.addEventListener(RECALL_SENSITIVITY_EVENT, refresh);
    return () => {
      clear();
      ask.removeEventListener("input", edit);
      ask.removeEventListener("compositionend", edit);
      ask.removeEventListener("draft-replaced", clear);
      window.removeEventListener(RECALL_SENSITIVITY_EVENT, refresh);
    };
  }, [active, field]);

  if (!active || !hits.length) return null;
  return <div className="memory-preview dmemories" role="group" aria-label="Related memories">
    <MemoryTags items={hits.map(content => ({ content }))} limit={2} />
  </div>;
}
