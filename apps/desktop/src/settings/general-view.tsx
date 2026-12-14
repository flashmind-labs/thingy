import type { MacSettings, NoticeVoice } from "./settings.ts";

interface Props {
  settings: MacSettings; server: boolean; busy: ReadonlySet<string>;
  autostart(enabled: boolean): void; voice(choice: NoticeVoice): void; pause(enabled: boolean): void; shortcuts(): void; report(): void;
}
const voices: [NoticeVoice, string][] = [["ask", "Ask first"], ["aloud", "Read aloud right away"], ["off", "Off"]];
const voiceNotes: Record<NoticeVoice, string> = { ask: "Shown by the orb with Play when you are here and not on a call", aloud: "Read aloud when you are here and not on a call", off: "Notification only" };
export function GeneralView(p: Props) {
  const s = p.settings;
  return <><div className="dtoggle"><span><b>Launch at login</b><small>Keep Thingy in the tray after a restart</small></span><button type="button" className="dswitch" role="switch" id="autostart" aria-label="Launch at login" aria-checked={s.autostart} disabled={p.busy.size > 0} onClick={() => p.autostart(!s.autostart)} /></div>
    {p.server && <><div className="dtoggle"><span><b>Voice notes</b><small>{voiceNotes[s.notice_voice] ?? ""}</small></span></div><div className="dchips dgap" role="radiogroup" aria-label="Voice notes">{voices.map(([key, label]) => <button key={key} className="dchip" role="radio" aria-checked={s.notice_voice === key} aria-pressed={s.notice_voice === key} data-vn={key} disabled={p.busy.size > 0} onClick={() => p.voice(key)}>{label}</button>)}</div>
      <div className="dtoggle"><span><b>When I stop talking</b><small>{s.send_on_pause ? "Sends after a short pause. Saying “send” sends at once." : "Pauses never send. Say “send” or “stop” when you are done."}</small></span></div><div className="dchips dgap" role="radiogroup" aria-label="When I stop talking"><button className="dchip" role="radio" aria-checked={s.send_on_pause} aria-pressed={s.send_on_pause} data-pause="1" disabled={p.busy.size > 0} onClick={() => p.pause(true)}>Send when I stop talking</button><button className="dchip" role="radio" aria-checked={!s.send_on_pause} aria-pressed={!s.send_on_pause} data-pause="0" disabled={p.busy.size > 0} onClick={() => p.pause(false)}>Wait until I say “send”</button></div></>}
    <div className="dtoggle"><span><b>Keyboard shortcuts</b><small>Every shortcut, by where it works</small></span><button className="dbtn" id="openShortcuts" onClick={p.shortcuts}>Show…</button></div><div className="dtoggle"><span><b>Report a problem</b><small>Collect logs and send them to us</small></span><button className="dbtn" id="openReport" onClick={p.report}>Report…</button></div>
  </>;
}
