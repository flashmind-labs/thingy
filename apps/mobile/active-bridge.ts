// Whether the phone app is on screen, for the shared views that run a
// clock. The desktop's own `active.ts` listens to its native windows.
export const paneShown = () => document.visibilityState === "visible";

export function onShownChange(fn: (shown: boolean) => void) {
  document.addEventListener("visibilitychange", () => fn(paneShown()));
}
