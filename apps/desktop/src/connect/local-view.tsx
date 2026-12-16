// "Run on this Mac": the connect screen's panel that starts the server here, and Settings'
// rows that show it, switch between it and a server, and change its model key.
import { useEffect, useRef, useState, type FormEvent } from "react";
import { invoke, listen } from "../ui/tauri.ts";
import { AWAKE_NOTE, OPTIONAL_KEYS, OPTIONAL_KEYS_NOTE, isStarting, optionalKeyRow, readLocalStatus, readLocalView, statusLine, type LocalStatus, type LocalView, type OptionalKeyInfo } from "./local-state.ts";

/// The server on this Mac as Rust last said, kept up to date by its events. Null until read,
/// and when this app has no such command.
export function useLocalServer(): [LocalView | null, () => void] {
  const [view, setView] = useState<LocalView | null>(null);
  const read = () => { invoke("local_server").then(value => setView(readLocalView(value)), e => console.warn(e)); };
  useEffect(() => {
    let alive = true;
    invoke("local_server").then(value => { if (alive) setView(readLocalView(value)); }, e => console.warn(e));
    const stop = listen<unknown>("local-server", event => {
      const status = readLocalStatus(event.payload);
      if (alive && status) setView(now => now && { ...now, status });
    });
    return () => { alive = false; void stop.then(unlisten => unlisten()); };
  }, []);
  return [view, read];
}

/// A status as a dot and its words, with why it failed and the server's last lines.
function StatusRows({ status }: { status: LocalStatus }) {
  const line = statusLine(status);
  return <>
    <div className="dmuted dlocal-status" id="localStatus" role="status"><span className={line.dot === "ok" ? "ddot" : line.dot === "busy" ? "ddot dial" : `ddot ${line.dot}`} />{line.text}</div>
    {status.state === "failed" && <div className="dlocal-failed"><div className="derr" id="localError">{status.message}</div>{status.log.length > 0 && <pre className="dlocal-log" id="localLog" aria-label="The server's last lines">{status.log.join("\n")}</pre>}</div>}
  </>;
}

/// Calls a command while it runs, with its error in words.
function useAction(): [boolean, string, (command: string, args?: Record<string, unknown>) => Promise<boolean>, (error: string) => void] {
  const [busy, setBusy] = useState(false), [error, setError] = useState("");
  const active = useRef(true);
  useEffect(() => { active.current = true; return () => { active.current = false; }; }, []);
  const run = async (command: string, args?: Record<string, unknown>) => {
    setBusy(true);
    setError("");
    try { await invoke(command, args); return true; }
    catch (e) { if (active.current) setError(String(e)); return false; }
    finally { if (active.current) setBusy(false); }
  };
  return [busy, error, run, setError];
}

interface StartProps {
  local: LocalView;
  /// Called once the app talks to the server on this Mac.
  connected(): void;
}

/// The connect screen's "Run on this Mac": the model key, then Start.
export function LocalStart({ local, connected }: StartProps) {
  const [key, setKey] = useState("");
  const [busy, error, run] = useAction();
  const starting = busy || isStarting(local.status);
  const start = async (event: FormEvent) => {
    event.preventDefault();
    if (starting || (!local.hasKey && !key.trim())) return;
    if (await run("run_on_this_mac", { key: key.trim() || null })) { setKey(""); connected(); }
  };

  return <form className="dlocal-start" id="localStart" onSubmit={e => void start(e)}>
    <p>Thingy runs its own server on this Mac, with your chats and memories kept here. {AWAKE_NOTE}</p>
    <label className="dfield">Your OpenRouter key
      <input id="localKey" type="password" autoComplete="off" spellCheck={false} placeholder={local.hasKey ? "Saved in your Keychain" : "sk-or-…"} value={key} disabled={starting} onChange={e => setKey(e.currentTarget.value)} />
    </label>
    <small className="dmuted" id="localOptionalNote">{OPTIONAL_KEYS_NOTE}</small>
    <button type="submit" className="dbtn pri dconnect-create" id="startLocal" disabled={starting || (!local.hasKey && !key.trim())}>{starting ? "Starting…" : "Start"}</button>
    {(starting || local.status.state === "failed") && <StatusRows status={local.status} />}
    {error && local.status.state !== "failed" && <div className="derr" role="alert">{error}</div>}
  </form>;
}

interface RowsProps {
  /// Shows the connect screen, where a server's address is given; null where the window
  /// cannot show it.
  change: (() => void) | null;
}

/// Settings' rows for where Thingy runs: the mode with the switch, the local status and the key.
export function LocalServerRows({ change }: RowsProps) {
  const [local, refresh] = useLocalServer();
  const [key, setKey] = useState("");
  const [busy, error, run, setError] = useAction();
  if (!local?.available) return null;
  const here = local.mode === "this-mac", starting = busy || isStarting(local.status);

  const toRemote = async () => {
    if (!await run("use_remote_server")) return;
    refresh();
    const assistant = await invoke<{ address: string | null }>("assistant").catch(() => null);
    if (!assistant?.address) change?.();
  };
  const toLocal = async () => {
    if (!local.hasKey && !key.trim()) { setError("Paste your OpenRouter key below first."); return; }
    if (await run("run_on_this_mac", { key: key.trim() || null })) setKey("");
    refresh();
  };
  const saveKey = async () => {
    if (!key.trim()) return;
    if (await run("set_local_key", { key: key.trim() })) setKey("");
    refresh();
  };

  return <div className="dcard dlocal" id="localRows">
    <div className="dtoggle"><span><b>{here ? "Runs on this Mac" : "Runs on your server"}</b><small>{here ? AWAKE_NOTE : "Your server keeps routines and connected apps going while this Mac sleeps."}</small></span>
      {here
        ? <button type="button" className="dbtn" id="useRemote" disabled={starting} onClick={() => void toRemote()}>Use my server</button>
        : <button type="button" className="dbtn" id="useLocal" disabled={starting} onClick={() => void toLocal()}>Run on this Mac</button>}
    </div>
    {(here || starting || local.status.state === "failed") && <div className="dtoggle"><span><StatusRows status={local.status} /></span>{here && (local.status.state === "failed" || local.status.state === "stopped") && <button type="button" className="dbtn" id="restartLocal" disabled={starting} onClick={() => void run("restart_local_server").then(refresh)}>Try again</button>}</div>}
    <div className="dtoggle"><label className="dfield dlocal-key">OpenRouter key for this Mac
      <input id="localKeySetting" type="password" autoComplete="off" spellCheck={false} placeholder={local.hasKey ? "Saved in your Keychain" : "sk-or-…"} value={key} disabled={starting} onChange={e => { setKey(e.currentTarget.value); setError(""); }} />
    </label><button type="button" className="dbtn" id="saveLocalKey" disabled={starting || !key.trim()} onClick={() => void saveKey()}>Save</button></div>
    {OPTIONAL_KEYS.map(info => <OptionalKeyRow key={info.key} info={info} saved={local.savedKeys.includes(info.key)} disabled={starting} run={run} refresh={refresh} />)}
    {error && <div className="derr" id="localRowsErr" role="alert">{error}</div>}
  </div>;
}

interface OptionalKeyProps {
  info: OptionalKeyInfo;
  saved: boolean;
  disabled: boolean;
  run: (command: string, args?: Record<string, unknown>) => Promise<boolean>;
  refresh(): void;
}

/// An optional key with what it turns on: Save puts it in the Keychain, Remove takes it out,
/// and the server here starts again with the change.
function OptionalKeyRow({ info, saved, disabled, run, refresh }: OptionalKeyProps) {
  const [value, setValue] = useState("");
  const row = optionalKeyRow(saved, value);
  const set = async (next: string) => {
    if (await run("set_local_optional_key", { key: info.key, value: next })) setValue("");
    refresh();
  };

  return <div className="dtoggle"><label className="dfield dlocal-key">{info.label} (optional)
    <small className="dmuted">{info.enables}</small>
    <input id={`localKey-${info.key}`} type="password" autoComplete="off" spellCheck={false} placeholder={row.placeholder} value={value} disabled={disabled} onChange={e => setValue(e.currentTarget.value)} />
  </label>{row.canRemove
    ? <button type="button" className="dbtn" id={`removeLocalKey-${info.key}`} disabled={disabled} onClick={() => void set("")}>Remove</button>
    : <button type="button" className="dbtn" id={`saveLocalKey-${info.key}`} disabled={disabled || !row.canSave} onClick={() => void set(value.trim())}>Save</button>}</div>;
}
