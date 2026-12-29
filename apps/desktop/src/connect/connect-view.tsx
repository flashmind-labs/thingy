// The connect screen: shown over the window while the app has no assistant, and from
// Settings to change it. Also the rows Settings shows of the assistant.
import { useEffect, useRef, useState, type FormEvent } from "react";
import { Scan } from "./scan.tsx";
import { AvatarFace } from "../ui/avatar.tsx";
import { writeClipboard } from "../ui/parts.ts";
import { invoke } from "../ui/tauri.ts";
import { BAD_ADDRESS, canChange, readAddress, readAssistant, readInvitation, type Assistant } from "./connect-state.ts";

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
  /// The invitation link that was opened, empty when none was.
  invitation: string;
  /// Leaves without connecting; null on first run, when there is nothing to go back to.
  back: (() => void) | null;
  /// Called once the app talks to the assistant at the pasted address.
  connected(): void;
}

export function ConnectView({ linkError, invitation, back, connected }: ConnectProps) {
  const [text, setText] = useState(invitation), [error, setError] = useState(linkError), [busy, setBusy] = useState(false);
  /// The invitation code, null until the user has one to give.
  const [code, setCode] = useState<string | null>(readInvitation(invitation)), [help, setHelp] = useState(false);
  const active = useRef(true);
  useEffect(() => { active.current = true; return () => { active.current = false; }; }, []);
  useEffect(() => { setError(linkError); }, [linkError]);

  // A link opened while the screen shows.
  useEffect(() => {
    if (!invitation) return;
    setText(invitation);
    setCode(readInvitation(invitation));
  }, [invitation]);
  const invited = readInvitation(text) !== null;

  const connect = (address: string, joinCode: string) => {
    const read = readAddress(address);
    if (busy || read.kind === "empty") return;
    if (read.kind === "invalid") return setError(BAD_ADDRESS);
    setError("");
    setBusy(true);
    invoke("connect_assistant", { address: read.address, ...(joinCode.trim() ? { code: joinCode.trim() } : {}) }).then(
      () => { if (active.current) { setBusy(false); setText(""); connected(); } },
      e => { if (active.current) { setBusy(false); setError(String(e)); } },
    );
  };

  return <div className="dconnect" id="connect" role="dialog" aria-modal="true" aria-labelledby="connectTitle" data-tauri-drag-region="">
    <div className="dconnect-in">
      <AvatarFace mood="idle" />
      <h1 id="connectTitle">Hi, I am Thingy</h1>
      <p id="connectHow">{invited
        ? "You are invited to someone's server. You get an account of your own; they run the computer it is kept on."
        : "I live on your own server, so your chats and memory stay with you. Where can I find it?"}</p>
      <form className="dconnect-paste" onSubmit={(event: FormEvent) => { event.preventDefault(); connect(text, code ?? ""); }}>
        <label className={error ? "dfield err" : "dfield"}>Server address
          <input id="assistantAddress" autoComplete="off" spellCheck={false} placeholder="iroh:…" autoFocus value={text} disabled={busy} aria-invalid={!!error} aria-describedby="connectErr" onChange={e => {
            const typed = e.currentTarget.value, joinCode = readInvitation(typed);
            setText(typed);
            setError("");
            if (joinCode !== null) setCode(joinCode);
          }} />
        </label>
        {code !== null && <label className="dfield">Invitation code
          <input autoComplete="off" placeholder="From a device that is already linked" value={code} disabled={busy} onChange={e => setCode(e.currentTarget.value)} />
        </label>}
        <div className="derr" id="connectErr" role="alert">{error}</div>
        <button type="submit" className="dbtn pri" id="connectAssistant" disabled={busy || !text.trim()}>{busy ? "Connecting…" : invited ? "Join" : "Connect"}</button>
      </form>
      <Scan main={false} disabled={busy} onRead={scan => {
        if (!scan.address) {
          setCode(scan.code ?? "");
          setError("This QR code has no assistant address. Update Thingy on the other device and generate a new code.");
          return;
        }
        connect(scan.address, scan.code ?? "");
      }} />
      <div className="dconnect-more">
        {code === null && <button type="button" onClick={() => setCode("")}>I have an invitation code</button>}
        <button type="button" aria-expanded={help} onClick={() => setHelp(!help)}>I have no server yet</button>
      </div>
      {help && <div className="dconnect-help">
        <span>On a computer that stays on, with Docker, fill in <code>config.toml</code> in Thingy's folder and start the server:</span>
        <pre>docker compose up -d</pre>
        <span>Then print its address and paste it above:</span>
        <pre>docker compose exec server thingy-server link /etc/thingy/config.toml</pre>
      </div>}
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
  return <div className="dcard dassistant" id="assistantRows">
    <div className="dtoggle"><span><b>Your assistant</b><small className="dkey" id="assistantNow">{assistant.address ?? "Not connected yet"}</small>{fixed && <small>Set by THINGY_SERVER_URL when the app started, so it cannot be changed here.</small>}</span>{change && !fixed && <button type="button" className="dbtn" id="changeAssistant" onClick={change}>Change…</button>}</div>
    <div className="dtoggle"><span><b>This app's key</b><small className="dkey" id="settingsKey">{assistant.key}</small></span><CopyButton text={assistant.key} id="copySettingsKey" label="Copy this app's key" /></div>
  </div>;
}
