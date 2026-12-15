// The sheet that sets up what the assistant needs to use this Mac, one permission at a time. It
// opens at launch when "Let Thingy use this Mac" is on and something is missing, and from
// Settings > General any time. While it is open it checks every POLL_MS what macOS grants.
import { useEffect, useSyncExternalStore } from "react";
import { invoke, listen } from "../ui/tauri.ts";
import { ICONS } from "../ui/icons.tsx";
import { openSheet } from "../ui/parts.ts";
import {
  type Permission, type Setup, type SetupEvent, NONE, START, STEPS, type StepState,
  allGranted, offersReopen, permissionName, readGranted, readPermissions, step, stepState,
} from "./mac-access-state.ts";

/// How often the open sheet asks what macOS grants.
const POLL_MS = 1500;

const ignore = () => {};

/// Listens for permissions the app finds missing, and opens the sheet for them.
export function mountMacAccess() {
  // The launch's ask may come before the window listens, so the window reads what is missing
  // once it does, and again whenever it comes to the front.
  const check = () => void invoke<unknown>("desktop_access").then(list => send({ kind: "needed", missing: readPermissions(list) })).catch(ignore);
  void listen<unknown>("desktop-access", ({ payload }) => send({ kind: "needed", missing: readPermissions(payload) })).then(check).catch(ignore);
  window.addEventListener("focus", check);
}

/// Settings > General's Set up Mac access: the sheet, whatever was dismissed before.
export function openMacAccess() {
  void invoke<unknown>("desktop_permissions")
    .then(payload => send({ kind: "open", granted: readGranted(payload) ?? NONE }))
    .catch(ignore);
}

// ---------- The sheet's state ----------

let setup: Setup = START;
let shown: { close(): void } | null = null;
const watchers = new Set<() => void>();

function send(event: SetupEvent) {
  const was = setup;
  setup = step(setup, event);
  if (setup === was) return;
  for (const watcher of watchers) watcher();

  if (setup.kind === "open" && !shown) show();
  else if (setup.kind === "closed" && shown) {
    const sheet = shown;
    shown = null;
    sheet.close();
  }
}

function show() {
  // Esc or a click beside the sheet is Not now.
  const sheet = openSheet("Let Thingy use this Mac", "am-sheet ma-sheet", { onClose: () => { if (shown === sheet) { shown = null; send({ kind: "dismiss" }); } } });
  shown = sheet;
  sheet.render(<SetupSheet />);
}

function watch(watcher: () => void) {
  watchers.add(watcher);
  return () => { watchers.delete(watcher); };
}

// ---------- The sheet ----------

function SetupSheet() {
  const now = useSyncExternalStore(watch, () => setup);

  useEffect(() => {
    const check = () => void invoke<unknown>("desktop_permissions").then(payload => {
      const granted = readGranted(payload);
      if (granted) send({ kind: "checked", granted });
    }).catch(ignore);
    const timer = window.setInterval(check, POLL_MS);
    window.addEventListener("focus", check);
    check();
    return () => { window.clearInterval(timer); window.removeEventListener("focus", check); };
  }, []);

  if (now.kind !== "open") return null;
  const done = allGranted(now.granted);
  return <>
    <div className="am-head"><b>Let Thingy use this Mac</b><kbd>esc</kbd></div>
    <p className="am-sub">{done ? "Thingy has all three. When you ask, the assistant can see the screen and use the mouse and keyboard, and Thingy hears you while you hold Option." : "macOS needs three switches turned on for Thingy, one at a time. Allow asks macOS or opens the right page of System Settings."}</p>
    <ol className="ma-steps">{STEPS.map((permission, index) => <Step key={permission} permission={permission} number={index + 1} state={stepState(now, permission)} />)}</ol>
    {!now.granted.ScreenRecording && <p className="ma-note">After Screen Recording is on, macOS may ask to quit and reopen Thingy. Choose Quit and Reopen{offersReopen(now) ? ", or reopen it here" : ""}.</p>}
    <div className="ma-foot">
      {offersReopen(now) && <button type="button" className="dbtn" onClick={() => void invoke("desktop_relaunch").catch(ignore)}>Reopen Thingy</button>}
      <button type="button" className={done ? "dbtn pri" : "dbtn quiet"} onClick={() => send({ kind: "dismiss" })}>{done ? "Done" : "Not now"}</button>
    </div>
  </>;
}

const PURPOSE: Record<Permission, string> = { Accessibility: "Lets the assistant use the mouse and keyboard.", ScreenRecording: "Lets the assistant see the screen.", Microphone: "Lets Thingy hear you while you hold Option." };

/// Allow on a step: the microphone is asked for by macOS's own prompt the first time.
const allow = (permission: Permission) => permission === "Microphone"
  ? invoke("desktop_allow_microphone")
  : invoke("desktop_open_settings", { permission });
const HINT: Record<StepState, string> = { todo: "Press Allow, then turn on Thingy in the list.", asked: "Turn on Thingy in the list in System Settings.", done: "On" };

function Step({ permission, number, state }: { permission: Permission; number: number; state: StepState }) {
  const name = permissionName(permission);
  return <li className="ma-step" data-state={state} aria-label={`${name}: ${state === "done" ? "on" : "off"}`}>
    <span className="ma-mark" aria-hidden="true">{state === "done" ? ICONS.check : number}</span>
    <span className="ma-text"><b>{name}</b><small>{state === "done" ? PURPOSE[permission] : `${PURPOSE[permission]} ${HINT[state]}`}</small></span>
    {state === "done"
      ? <span className="ma-on">On</span>
      : <button type="button" className={state === "todo" ? "dbtn pri small" : "dbtn small"} aria-label={`Allow ${name}`} onClick={() => { send({ kind: "asked", permission }); void allow(permission).catch(ignore); }}>{state === "todo" ? "Allow" : "Open again"}</button>}
  </li>;
}
