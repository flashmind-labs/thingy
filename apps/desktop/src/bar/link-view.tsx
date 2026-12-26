import { useLayoutEffect, useRef, useState } from "react";
import { ICON } from "../ui/icons.tsx";
import { CopyButton } from "../ui/kit.tsx";
import { Scan } from "../connect/scan.tsx";
import { invoke } from "../ui/tauri.ts";
import type { LinkState, LinkView, PhoneInvite } from "./link.ts";

export type LinkScreen =
  | { kind: "loading" }
  | { kind: "error"; title: string; message: string }
  | { kind: "link"; state: LinkState; offer: LinkView; seconds: number; error: string; busy: boolean }
  | { kind: "join"; error: string; busy: boolean }
  | { kind: "joined"; name: string }
  | { kind: "invite"; invite: PhoneInvite; expired: boolean }
  | { kind: "revoked" };
export interface LinkActions {
  again(): void; here(): void; joinScreen(): void; join(code: string): void; back(): void; inviteAgain(): void; inviteBack(): void; startOver(): void;
}
export function LinkScreenView({ screen, actions }: { screen: LinkScreen; actions: LinkActions }) {
  const field = useRef<HTMLInputElement>(null);
  const [linkedDevice, setLinkedDevice] = useState<string | null>(null);
  const focus = screen.kind === "join";
  useLayoutEffect(() => { if (focus) field.current?.focus(); }, [screen.kind, screen.kind === "join" ? screen.error : ""]);
  if (screen.kind === "loading") return <div className="dwin"><div className="wait"><span className="dspin" /></div></div>;
  if (screen.kind === "error") return <div className="dwin"><h4>{screen.title}</h4><p className="derr">{screen.message}</p></div>;
  if (screen.kind === "revoked") return <div className="dwin"><h4>This computer was removed</h4><p>Your phone took this computer off the account. To use Thingy here again, start over with a new key and link it from the phone.</p><button className="dbtn pri" id="over" onClick={actions.startOver}>Start over</button></div>;
  if (screen.kind === "joined") return <div className="dwin"><h4>Joined</h4><p>This computer is now on {screen.name}'s account.</p></div>;
  if (screen.kind === "join") return <div className="dwin"><h4>Join an account</h4><Scan disabled={screen.busy} onRead={scan => { if (scan.code) actions.join(scan.code); }} /><label className={`dfield${screen.error ? " err" : ""} dwide`}>Join code<input key={screen.error} ref={field} id="jcode" className="mono" maxLength={20} autoComplete="off" spellCheck={false} placeholder="K7QM4-X9TRP" onKeyDown={e => { if (e.key === "Enter" && !screen.busy) actions.join(e.currentTarget.value); }} /><span className="note">{screen.error || "The code your other computer shows under Settings, Devices."}</span></label><p className="dfine">This computer's chats and memories move to that account.</p><div className="row dline"><button className="dbtn" id="jback" onClick={actions.back}>Back</button><button className="dbtn pri" id="jjoin" disabled={screen.busy} onClick={() => actions.join(field.current?.value ?? "")}>Join<kbd dangerouslySetInnerHTML={{ __html: ICON.ret }} /></button></div></div>;
  if (screen.kind === "invite") return <div className="dwin"><h4>Link a device</h4><p>On the new device, choose Scan QR code during setup. Only share this code with a device you trust.</p><div className={`qr${screen.expired ? " dim" : ""}`} id="iqr" dangerouslySetInnerHTML={{ __html: screen.invite.qr_svg }} /><div className="code big">{screen.invite.code}</div><p className="dfine" id="ileft">{screen.expired ? <>Code expired. <button className="dbtn quiet" id="inew" onClick={actions.inviteAgain}>New code</button></> : "A code lasts ten minutes."}</p><div className="dline"><button className="dbtn" id="iback" onClick={actions.inviteBack}>Back</button><CopyButton className="dbtn pri" id="icopy" text={screen.invite.code} label="Copy code" /></div><div className="dor"><span>or scan another device</span></div><Scan disabled={false} onRaw={async value => {
    const trimmed = value.trim();
    if (!trimmed.startsWith("thingy-link:")) return false;
    const name = await invoke<string>("approve_device_link", { value: trimmed });
    setLinkedDevice(name);
    return true;
  }} onRead={scan => { if (scan.code) actions.join(scan.code); }} />{linkedDevice && <p className="dfine" role="status">Linked {linkedDevice}.</p>}</div>;
  const { state, offer } = screen;
  const clock = `${Math.floor(screen.seconds / 60)}:${String(screen.seconds % 60).padStart(2, "0")}`;
  return <div className="dwin"><h4>{state === "linked" ? "Linked" : "Link to your phone"}</h4><p>{state === "linked" ? "This computer now sees your chats and memories." : "Scan with Thingy on your phone: Settings, Linked devices."}</p><div className={`qr${state === "waiting" ? "" : " dim"}`}><span style={{ display: "contents" }} dangerouslySetInnerHTML={{ __html: offer.qr_svg }} />{state !== "waiting" && <div className="over">{state === "expired" ? "Code expired" : <span style={{ display: "grid", justifyItems: "center", gap: 6 }}><span style={{ width: 44, height: 44, borderRadius: "50%", background: "var(--accent)", color: "#fff", display: "grid", placeItems: "center" }} dangerouslySetInnerHTML={{ __html: ICON.check }} />Linked</span>}</div>}</div>{state === "waiting" ? <><div className="code">{offer.code}</div><div className="wait"><span className="dspin" />Waiting for phone…</div><p className="dfine">Code expires in <span id="count" style={{ fontVariantNumeric: "tabular-nums" }}>{clock}</span></p></> : state === "expired" ? <><button className="dbtn pri" id="again" onClick={actions.again}>New code</button><p className="dfine">A code lasts ten minutes.</p></> : null}{state !== "linked" && <><div className="dor"><span>or</span></div><button className="dbtn pri" id="here" disabled={screen.busy} onClick={actions.here}>Use Thingy on this computer</button>{screen.error && <p className="derr">{screen.error}</p>}<p className="dfine">Starts an account on this computer. You can link your phone to it later.</p><button className="dbtn quiet" id="havecode" onClick={actions.joinScreen}>Have a join code?</button></>}</div>;
}
