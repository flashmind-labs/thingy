// thingy.js for an HTML dashboard on Android. The page is the top window there, so what the
// shared script posts to its parent arrives here and goes on to the app.
import { pageRequest } from "../desktop/src/lists/dashboard-page-state.ts";
import "../desktop/src/lists/dashboard-bridge.ts";

declare const thingyNative: {
  postMessage(data: string): void;
  onmessage: ((event: MessageEvent<string>) => void) | null;
};

window.addEventListener("message", (event: MessageEvent<unknown>) => {
  if (event.source !== window) return;
  const request = pageRequest(event.data);
  if (request) thingyNative.postMessage(JSON.stringify(request));
});

thingyNative.onmessage = (event) =>
  window.postMessage(JSON.parse(event.data), "*");
