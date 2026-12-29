// The requests that the reader allowed a dashboard to make, each for exactly that request. This
// device keeps them, so a dashboard asks once and not at each start.

const KEPT = "thingy.dashboardRequests";

function kept(): Record<string, string[]> {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(KEPT) ?? "{}");
    if (typeof saved !== "object" || saved === null) return {};
    return Object.fromEntries(Object.entries(saved).filter((entry): entry is [string, string[]] => Array.isArray(entry[1]) && entry[1].every(key => typeof key === "string")));
  } catch {
    return {};
  }
}

function keep(all: Record<string, string[]>) {
  // Not kept, the dashboard asks again.
  try { localStorage.setItem(KEPT, JSON.stringify(all)); } catch (error) { console.warn("keeping a dashboard's requests:", error); }
}

/// The yeses of dashboard `id`, by request.
export function yesOf(id: string) {
  return {
    has: (request: string) => Object.hasOwn(kept(), id) && kept()[id].includes(request),
    add: (requests: Iterable<string>) => {
      const all = kept();
      all[id] = [...new Set([...Object.hasOwn(all, id) ? all[id] : [], ...requests])];
      keep(all);
    },
  };
}

/// A dashboard that was deleted keeps none.
export function forgetYesOf(id: string) {
  const all = kept();
  if (!Object.hasOwn(all, id)) return;
  delete all[id];
  keep(all);
}
