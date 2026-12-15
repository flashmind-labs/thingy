import type { Hint, HintAction } from "./hints.ts";

export interface HintViewModel {
  items: readonly Hint[];
  window: boolean;
  link: readonly ["off" | "bad", string] | null;
  /// Whether the avatar is on screen, for its Show / Hide button; null for no button.
  avatar: boolean | null;
  /// Whether live mode is on, for its Live button; null for no button.
  live: boolean | null;
}

export function HintView({ value, slim = false }: { value: HintViewModel; slim?: boolean }) {
  return <div className={`dhints${slim ? " slim" : ""}`}>{value.items.map(([key, text], index) => <span className={index >= 2 ? "lo" : undefined} key={`${key}:${index}`}><kbd dangerouslySetInnerHTML={{ __html: key }} />{text}</span>)}{value.window && <button className="win" onClick={() => act("window")}><kbd>⌘O</kbd>open in window</button>}{value.live !== null && <button className="win" id="liveToggle" aria-pressed={value.live} onClick={() => act("live")}><kbd>⌥ ⌥</kbd>{value.live ? "Leave live" : "Live"}</button>}{value.avatar !== null && <button className="win" id="avatarToggle" aria-pressed={value.avatar} onClick={() => act("avatar")}>{value.avatar ? "Hide avatar" : "Show avatar"}</button>}{value.link && <button className="st" onClick={() => act("link")}><span className={`ddot ${value.link[0]}`} />{value.link[1]}</button>}</div>;
}

// The bar's chat modules load with the first click, so a view drawn alone keeps a small graph.
const act = (action: HintAction) => void import("./hints.ts").then(hints => hints.runHint(action));
