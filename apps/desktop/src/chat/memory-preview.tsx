import { useEffect, useState, useSyncExternalStore, type RefObject } from "react";
import { invoke } from "../ui/tauri.ts";
import { MemoryTags } from "./sources-view.tsx";

const preference = "memory-preview";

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

    function edit(event: Event) {
      clear();
      const draft = ask?.value.trim();
      if (!draft || (event instanceof InputEvent && event.isComposing)) return;
      const current = revision;
      timer = window.setTimeout(async () => {
        if (ask?.value.trim() !== draft) return;
        try {
          const memories = await invoke<string[]>("preview_memories", { draft });
          if (current === revision && ask.value.trim() === draft) setHits([...new Set(memories)]);
        } catch {
          // A preview is optional, including on older servers.
        }
      }, 400);
    }

    ask.addEventListener("input", edit);
    ask.addEventListener("compositionend", edit);
    ask.addEventListener("draft-replaced", clear);
    return () => {
      clear();
      ask.removeEventListener("input", edit);
      ask.removeEventListener("compositionend", edit);
      ask.removeEventListener("draft-replaced", clear);
    };
  }, [active, field]);

  if (!active || !hits.length) return null;
  return <div className="memory-preview dmemories" role="group" aria-label="Related memories">
    <MemoryTags items={hits.map(content => ({ content }))} limit={2} />
  </div>;
}
