// Thingy's avatar, the pager: a coral pager with a green pixel screen for a face. It floats on the
// desktop in its own window, and sits in the sidebar, beside the prompt and on the welcome screen.
import { useEffect, useRef, type RefObject } from "react";
import type { Mood } from "../avatar/avatar-state.ts";

/// What Thingy's face in the app shows: at rest, or working on a reply.
export type Face = "idle" | "thinking";

/// Thingy's face. It is decoration: the text beside it says what Thingy is doing. A `still` face does not blink.
export function AvatarFace({ mood, className = "", still = false, color = null }: { mood: Face; className?: string; still?: boolean; color?: string | null }) {
  return <Robot mood={mood === "thinking" ? "working" : "idle"} className={className ? `davatar ${className}` : "davatar"} still={still} color={color} />;
}

/// Thingy as the app icon draws it: a coral pager with a green pixel screen for a face, on a 64 grid.
export function Robot({ mood, className = "", still = false, color = null }: { mood: Mood; className?: string; still?: boolean; color?: string | null }) {
  const body = useRef<SVGSVGElement>(null);
  const eyes = useRef<SVGGElement>(null);
  useIdleLife(still ? null : mood, body, eyes);
  return <svg ref={body} className={className ? `bot ${mood} ${className}` : `bot ${mood}`} data-bot-color={color ?? undefined} width="56" height="56" viewBox="0 0 64 64" aria-hidden="true">
    {mood === "listening" && <><circle className="ping" cx="35" cy="6" r="4" /><circle className="ping late" cx="35" cy="6" r="4" /></>}
    <g className="antenna">
      <rect x="31" y="6" width="3" height="10" rx="1.5" fill="var(--bot-dark)" transform="rotate(14 32 16)" />
      <circle cx="35" cy="6" r="4" fill="var(--bot)" />
    </g>
    <rect x="25" y="13" width="14" height="6" rx="3" fill="var(--bot-dark)" />
    <rect x="4" y="29" width="7" height="15" rx="3" fill="var(--bot-dark)" />
    <rect x="53" y="29" width="7" height="15" rx="3" fill="var(--bot-dark)" />
    <rect x="8" y="16" width="48" height="42" rx="14" fill="var(--bot)" />
    <path d="M8.58 26A14 14 0 0 1 22 16H42A14 14 0 0 1 55.42 26Z" fill="var(--bot-light)" opacity=".35" />
    <rect x="15" y="22" width="34" height="28" rx="7" fill="var(--bot-screen)" />
    <rect x="17" y="24" width="30" height="5" rx="2.5" fill="#fff" opacity=".12" />
    <Screen mood={mood} eyes={eyes} />
  </svg>;
}

/// How often the robot blinks at rest; every third blink it bobs too.
const BLINK_EVERY = 4200;
const BLINK: Keyframe[] = [{ transform: "scaleY(1)" }, { transform: "scaleY(0.1)" }, { transform: "scaleY(1)" }];
const BOB: Keyframe[] = [{ transform: "translateY(0)" }, { transform: "translateY(-3px)" }, { transform: "translateY(0)" }];
const EASE = "cubic-bezier(0.22, 1, 0.36, 1)";

/// At rest the robot blinks and now and then bobs, each a short one-off animation from a slow timer: the window is
/// up all day, and a loop that never ends keeps the page drawing.
function useIdleLife(mood: Mood | null, body: RefObject<SVGSVGElement | null>, eyes: RefObject<SVGGElement | null>) {
  useEffect(() => {
    if (mood !== "idle" || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    let beat = 0;
    const tick = setInterval(() => {
      if (document.hidden) return;
      eyes.current?.animate(BLINK, { duration: 220, easing: EASE });
      if (++beat % 3 === 0) body.current?.animate(BOB, { duration: 3200, easing: EASE });
    }, BLINK_EVERY);
    return () => clearInterval(tick);
  }, [mood, body, eyes]);
}

/// The pixels on the robot's screen for `mood`.
function Screen({ mood, eyes }: { mood: Mood; eyes: RefObject<SVGGElement | null> }) {
  switch (mood) {
    case "idle": return <>
      <g className="eyes" ref={eyes}><rect x="22" y="29" width="4" height="6" /><rect x="38" y="29" width="4" height="6" /></g>
      <g><rect x="26" y="39" width="2" height="2" /><rect x="28" y="41" width="8" height="2" /><rect x="36" y="39" width="2" height="2" /></g>
    </>;
    case "listening":
    case "speaking": return <>
      <g className="blink"><rect x="22" y="27" width="4" height="5" /><rect x="38" y="27" width="4" height="5" /></g>
      <g className="meter">{[23, 27, 31, 35, 39].map(x => <rect key={x} className="lv" x={x} y="35" width="2.4" height="10" rx="1" />)}</g>
    </>;
    case "working": return <>
      <g className="look"><rect x="22" y="28" width="4" height="4" /><rect x="38" y="28" width="4" height="4" /></g>
      <g>{[26, 31, 36].map(x => <rect key={x} className="dot" x={x} y="39" width="3" height="3" />)}</g>
    </>;
  }
}
