// The sheet that sets up what the assistant needs to use this Mac, one permission at a time. It
// opens at launch when "See and control the screen" is on and something is missing, and from
// Settings > General any time. While it is open it checks every POLL_MS what macOS grants.
import { useEffect, useSyncExternalStore } from "react";
import { invoke, listen } from "../ui/tauri.ts";
import { ICONS } from "../ui/icons.tsx";
import { openSheet } from "../ui/parts.ts";
import {
  type ChromeState, type Permission, type Setup, type SetupEvent, NONE, START, STEPS, type StepState,
  allGranted, offersReopen, permissionName, readChrome, readChromeNeed, readGranted, readPermissions, step, stepState,
  watchesChrome,
} from "./mac-access-state.ts";

/// How often the open sheet asks what macOS grants.
const POLL_MS = 1500;

const ignore = () => {};

/// Listens for permissions the app finds missing, and opens the sheet for them.
export function mountMacAccess() {
  // The launch's ask may come before the window listens, so the window reads what is missing
  // once it does, and again whenever it comes to the front.
  const check = () => void invoke<unknown>("desktop_access").then(list => send({ kind: "needed", missing: readPermissions(list) })).catch(ignore);
  void listen<unknown>("desktop-access", ({ payload }) => {
    send({ kind: "needed", missing: readPermissions(payload) });
    const chrome = readChromeNeed(payload);
    if (chrome) send({ kind: "chrome", state: chrome });
  }).then(check).catch(ignore);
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
  const sheet = openSheet("Set up Mac access", "am-sheet ma-sheet", { onClose: () => { if (shown === sheet) { shown = null; send({ kind: "dismiss" }); } } });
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

  // While Chrome waits for a switch, check it again until the switch is on.
  const chrome = now.kind === "open" ? now.chrome : "unchecked";
  useEffect(() => {
    if (!watchesChrome(chrome)) return;
    const timer = window.setInterval(checkChrome, CHROME_POLL_MS);
    window.addEventListener("focus", checkChrome);
    return () => { window.clearInterval(timer); window.removeEventListener("focus", checkChrome); };
  }, [chrome]);

  if (now.kind !== "open") return null;
  const done = allGranted(now.granted);
  return <>
    <div className="am-head"><b>Set up Mac access</b><kbd>esc</kbd></div>
    <p className="am-sub">{done ? "Thingy has all four. When you ask, the assistant can see the screen, use the mouse and keyboard and work with your files, and Thingy hears you in live mode." : "macOS needs four switches turned on for Thingy, one at a time. Allow asks macOS or opens the right page of System Settings."}</p>
    <ol className="ma-steps">
      {STEPS.map((permission, index) => <Step key={permission} permission={permission} number={index + 1} state={stepState(now, permission)} />)}
      <ChromeStep number={STEPS.length + 1} state={now.chrome} />
    </ol>
    {!(now.granted.ScreenRecording && now.granted.FullDiskAccess) && <p className="ma-note">After Screen Recording or Full Disk Access is on, macOS may ask to quit and reopen Thingy. Choose Quit and Reopen{offersReopen(now) ? ", or reopen it here" : ""}.</p>}
    <div className="ma-foot">
      {offersReopen(now) && <button type="button" className="dbtn" onClick={() => void invoke("desktop_relaunch").catch(ignore)}>Reopen Thingy</button>}
      <button type="button" className={done ? "dbtn pri" : "dbtn quiet"} onClick={() => send({ kind: "dismiss" })}>{done ? "Done" : "Not now"}</button>
    </div>
  </>;
}

const PURPOSE: Record<Permission, string> = { Accessibility: "Lets the assistant use the mouse and keyboard.", ScreenRecording: "Lets the assistant see the screen.", FullDiskAccess: "Lets the assistant's commands use files in any folder.", Microphone: "Lets Thingy hear you in live mode." };

/// Allow on a step: the microphone is asked for by macOS's own prompt the first time.
export function allowPermission(permission: Permission) {
  switch (permission) {
    case "Microphone": return invoke("desktop_allow_microphone");
    case "FullDiskAccess": return invoke("desktop_allow_full_disk");
    case "Accessibility": case "ScreenRecording": return invoke("desktop_open_settings", { permission });
  }
}
const HINT: Record<StepState, string> = { todo: "Press Allow, then turn on Thingy in the list.", asked: "Turn on Thingy in the list in System Settings.", done: "On" };

function Step({ permission, number, state }: { permission: Permission; number: number; state: StepState }) {
  const name = permissionName(permission);
  return <li className="ma-step" data-state={state} aria-label={`${name}: ${state === "done" ? "on" : "off"}`}>
    <span className="ma-mark" aria-hidden="true">{state === "done" ? ICONS.check : number}</span>
    <span className="ma-text"><b>{name}</b><small>{state === "done" ? PURPOSE[permission] : `${PURPOSE[permission]} ${HINT[state]}`}</small></span>
    {state === "done"
      ? <span className="ma-on">On</span>
      : <button type="button" className={state === "todo" ? "dbtn pri small" : "dbtn small"} aria-label={`Allow ${name}`} onClick={() => { send({ kind: "asked", permission }); void allowPermission(permission).catch(ignore); }}>{state === "todo" ? "Allow" : "Open again"}</button>}
  </li>;
}

// ---------- Chrome, optional ----------

/// How often the sheet checks Chrome while the user turns a switch on; each check is an Apple Event.
const CHROME_POLL_MS = 3000;

function checkChrome() {
  void invoke<unknown>("desktop_chrome").then(payload => {
    const state = readChrome(payload);
    if (state) send({ kind: "chrome", state });
  }).catch(ignore);
}

const CHROME_HINT: Record<ChromeState, string> = {
  unchecked: "Lets the assistant read and use pages in Chrome by what is on them, faster than with screenshots. Check asks Chrome, and macOS asks you to allow it.",
  Ready: "The assistant can read and use pages in Chrome.",
  Automation: "Allow Thingy to control Google Chrome: turn on Google Chrome under Thingy in System Settings, Automation.",
  ChromeJavaScript: "In Chrome's menu bar, choose View > Developer > Allow JavaScript from Apple Events. Turn on tries it for you.",
  NotRunning: "Open a website in Chrome, then check again.",
  Failed: "Chrome did not answer. Is Google Chrome installed?",
};

function ChromeStep({ number, state }: { number: number; state: ChromeState }) {
  const done = state === "Ready";
  const action = (): { label: string; run: () => void } => {
    switch (state) {
      case "Automation": return { label: "Open Settings", run: () => void invoke("desktop_open_settings", { permission: "Automation" }).catch(ignore) };
      case "ChromeJavaScript": return { label: "Turn on", run: () => void invoke("desktop_open_settings", { permission: "ChromeJavaScript" }).then(checkChrome).catch(ignore) };
      case "unchecked": case "NotRunning": case "Failed": case "Ready": return { label: state === "unchecked" ? "Check" : "Check again", run: checkChrome };
    }
  };
  const { label, run } = action();
  return <li className="ma-step" data-state={done ? "done" : state === "unchecked" ? "todo" : "asked"} aria-label={`Chrome pages: ${done ? "on" : "off"}`}>
    <span className="ma-mark" aria-hidden="true">{done ? ICONS.check : number}</span>
    <span className="ma-text"><b>Chrome pages (optional)</b><small>{CHROME_HINT[state]}</small></span>
    {done
      ? <span className="ma-on">On</span>
      : <button type="button" className={state === "unchecked" ? "dbtn small" : "dbtn pri small"} aria-label={`${label} Chrome pages`} onClick={run}>{label}</button>}
  </li>;
}
