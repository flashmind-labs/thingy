// The connect screen: shown over the window while the app has no assistant, and from
// Settings to change it. Also the rows Settings shows of the assistant.
import { useEffect, useRef, useState, type FormEvent } from "react";
import { Scan } from "./scan.tsx";
import { AvatarFace } from "../ui/avatar.tsx";
import { writeClipboard } from "../ui/parts.ts";
import { invoke } from "../ui/tauri.ts";
import { BAD_ADDRESS, canChange, readAddress, readAssistant, type Assistant } from "./connect-state.ts";
import { LocalStart, useLocalServer } from "./local-view.tsx";

/// The two ways to have an assistant: a server it connects to, the default, or one on this Mac.
type Way = "server" | "this-mac";

/// A Copy button that says so for a moment.
function CopyButton({ text, id, label }: { text: string; id: string; label: string }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 1500);
    return () => clearTimeout(timer);
  }, [copied]);
  return <button type="button" className="dbtn small" id={id} aria-label={label} onClick={() => void writeClipboard(text).then(() => setCopied(true), e => console.warn(e))}>{copied ? "Copied" : "Copy"}</button>;
}

interface ConnectProps {
  /// Why a `thingy://assistant` link did not connect, empty when none failed.
  linkError: string;
  /// Leaves without connecting; null on first run, when there is nothing to go back to.
  back: (() => void) | null;
  /// Called once the app talks to the assistant at the pasted address.
  connected(): void;
}

export function ConnectView({ linkError, back, connected }: ConnectProps) {
  const [text, setText] = useState(""), [error, setError] = useState(linkError), [busy, setBusy] = useState(false);
  const [code, setCode] = useState("");
  const [local] = useLocalServer(), [way, setWay] = useState<Way>("server");
  const active = useRef(true);
  useEffect(() => { active.current = true; return () => { active.current = false; }; }, []);
  useEffect(() => { setError(linkError); }, [linkError]);

  const connect = (address: string, invitation: string) => {
    const read = readAddress(address);
    if (busy || read.kind === "empty") return;
    if (read.kind === "invalid") return setError(BAD_ADDRESS);
    setError("");
    setBusy(true);
    invoke("connect_assistant", { address: read.address, ...(invitation.trim() ? { code: invitation.trim() } : {}) }).then(
      () => { if (active.current) { setBusy(false); setText(""); connected(); } },
      e => { if (active.current) { setBusy(false); setError(String(e)); } },
    );
  };

  return <div className="dconnect" id="connect" role="dialog" aria-modal="true" aria-labelledby="connectTitle" data-tauri-drag-region="">
    <div className="dconnect-in">
      <AvatarFace mood="idle" />
      <h1 id="connectTitle">Set up your assistant</h1>
      {local?.available && <div className="dconnect-ways" role="group" aria-label="Where your assistant runs">
        <button type="button" className="dbtn" id="wayServer" aria-pressed={way === "server"} onClick={() => setWay("server")}>Connect to my server</button>
        <button type="button" className="dbtn" id="wayThisMac" aria-pressed={way === "this-mac"} onClick={() => setWay("this-mac")}>Run on this Mac</button>
      </div>}
      {way === "this-mac" && local ? <LocalStart local={local} connected={connected} /> : <>
        <p id="connectHow">Scan a trusted device invitation or the code from <code>thingy-server link</code> to connect immediately.</p>
        <Scan disabled={busy} onRead={scan => {
          if (!scan.address) {
            setCode(scan.code ?? "");
            setError("This QR code has no assistant address. Update Thingy on the other device and generate a new code.");
            return;
          }
          connect(scan.address, scan.code ?? "");
        }} />
        <form className="dconnect-paste" onSubmit={(event: FormEvent) => { event.preventDefault(); connect(text, code); }}>
          <label className={error ? "dfield err" : "dfield"}>Paste your assistant's address
            <input id="assistantAddress" autoComplete="off" spellCheck={false} placeholder="iroh:…" autoFocus value={text} disabled={busy} aria-invalid={!!error} aria-describedby="connectErr" onChange={e => { setText(e.currentTarget.value); setError(""); }} />
          </label>
          <label className="dfield">Invitation code
            <input autoComplete="off" placeholder="Optional" value={code} disabled={busy} onChange={e => setCode(e.currentTarget.value)} />
          </label>
          <button type="submit" className="dbtn" id="connectAssistant" disabled={busy || !text.trim()}>{busy ? "Connecting…" : "Connect"}</button>
        </form>
        <div className="derr" id="connectErr" role="alert">{error}</div>
      </>}
      {back && <button type="button" className="dbtn quiet" id="connectBack" onClick={back}>Back</button>}
    </div>
  </div>;
}

/// Settings' rows for the assistant: its address, with Change where the window can show the
/// connect screen, and this app's key.
export function AssistantRows({ change }: { change: (() => void) | null }) {
  const [assistant, setAssistant] = useState<Assistant | null>(null);
  useEffect(() => {
    let alive = true;
    invoke("assistant").then(value => { if (alive) setAssistant(readAssistant(value)); }, e => console.warn(e));
    return () => { alive = false; };
  }, []);
  if (!assistant) return null;
  const fixed = !canChange(assistant);
  const here = assistant.source === "this-mac";
  return <div className="dcard dassistant" id="assistantRows">
    <div className="dtoggle"><span><b>Your assistant</b><small className="dkey" id="assistantNow">{here ? "The server on this Mac" : assistant.address ?? "Not connected yet"}</small>{fixed && <small>Set by THINGY_SERVER_URL when the app started, so it cannot be changed here.</small>}</span>{change && !fixed && !here && <button type="button" className="dbtn" id="changeAssistant" onClick={change}>Change…</button>}</div>
    <div className="dtoggle"><span><b>This app's key</b><small className="dkey" id="settingsKey">{assistant.key}</small></span><CopyButton text={assistant.key} id="copySettingsKey" label="Copy this app's key" /></div>
  </div>;
}
