import { useState } from "react";
import type { BackgroundWork, LiveEngine, LiveEngineInfo, MacSettings, NoticeVoice, PauseLength, PrivacyShield } from "./settings.ts";
import { blockApp, unblockApp } from "./privacy-state.ts";
import { screenOptionsShown, withGroup, type MacAccess } from "./mac-settings-state.ts";
import { afterPick, isPicked, languageOptions, speakingLabel, speakingNote, type LanguageCode, type LanguageOption, type SpeakingLanguages } from "./speaking-state.ts";
import { Combo, type ComboAfterPick } from "./combo-view.tsx";

interface Props {
  settings: MacSettings; server: boolean; busy: ReadonlySet<string>;
  autostart(enabled: boolean): void; voice(choice: NoticeVoice): void; pause(enabled: boolean): void; pauseLength(length: PauseLength): void; engines: LiveEngineInfo[] | null; engine(engine: LiveEngine): void; speak(enabled: boolean): void; sounds(enabled: boolean): void; macAccess(access: MacAccess): void; privacy(shield: PrivacyShield): void; background(background: BackgroundWork): void; avatar(enabled: boolean): void; shortcuts(): void;
  /// Opens the Mac access setup; null where the window has none.
  macSetup: (() => void) | null; report(): void;
  /// The languages the user speaks to Thingy; null until the server answered, or when it has no such setting.
  speaking: SpeakingLanguages | null;
  /// Why the server refused the last pick.
  speakingError: string | null;
  languages(picked: LanguageCode[]): void;
}
const voices: [NoticeVoice, string][] = [["ask", "Ask first"], ["aloud", "Read aloud right away"], ["off", "Off"]];
const pauses: [PauseLength, string][] = [["short", "0.6 s"], ["normal", "1 s"], ["long", "1.5 s"]];
const voiceNotes: Record<NoticeVoice, string> = { ask: "Shown by the assistant on screen with Play when you are here and not on a call", aloud: "Read aloud when you are here and not on a call", off: "Notification only" };
export function GeneralView(p: Props) {
  const s = p.settings;
  return <><div className="dtoggle"><span><b>Launch at login</b><small>Keep Thingy in the tray after a restart</small></span><button type="button" className="dswitch" role="switch" id="autostart" aria-label="Launch at login" aria-checked={s.autostart} disabled={p.busy.size > 0} onClick={() => p.autostart(!s.autostart)} /></div>
    <div className="dtoggle"><span><b>Show the assistant on screen</b><small>{s.show_avatar ? "A little robot in the corner: click it to talk, drag it anywhere" : "It only comes up while you talk or a message arrives"}</small></span><button type="button" className="dswitch" role="switch" id="showAvatar" aria-label="Show the assistant on screen" aria-checked={s.show_avatar} disabled={p.busy.size > 0} onClick={() => p.avatar(!s.show_avatar)} /></div>
    {p.server && s.mac && <MacAccessSetting access={s.mac_access} busy={p.busy.size > 0} change={p.macAccess} />}
    {p.server && s.mac && screenOptionsShown(s.mac_access) && p.macSetup && <div className="dtoggle"><span><b>Set up Mac access</b><small>Accessibility and Screen Recording, step by step</small></span><button className="dbtn" id="setUpMac" onClick={p.macSetup}>Set up…</button></div>}
    {p.server && s.mac && screenOptionsShown(s.mac_access) && s.background && <BackgroundSetting work={s.background} busy={p.busy.size > 0} change={p.background} />}
    {p.server && s.mac && screenOptionsShown(s.mac_access) && s.privacy && <PrivacySetting shield={s.privacy} busy={p.busy.size > 0} change={p.privacy} />}
    {p.server && <><div className="dtoggle"><span><b>Voice notes</b><small>{voiceNotes[s.notice_voice] ?? ""}</small></span></div><div className="dchips dgap" role="radiogroup" aria-label="Voice notes">{voices.map(([key, label]) => <button key={key} className="dchip" role="radio" aria-checked={s.notice_voice === key} aria-pressed={s.notice_voice === key} data-vn={key} disabled={p.busy.size > 0} onClick={() => p.voice(key)}>{label}</button>)}</div>
      <div className="dtoggle"><span><b>When I stop talking</b><small>{s.send_on_pause ? "Sends after a short pause. Saying “send” sends at once." : "Pauses never send. Say “send” or “stop” when you are done."}</small></span></div><div className="dchips dgap" role="radiogroup" aria-label="When I stop talking"><button className="dchip" role="radio" aria-checked={s.send_on_pause} aria-pressed={s.send_on_pause} data-pause="1" disabled={p.busy.size > 0} onClick={() => p.pause(true)}>Send when I stop talking</button><button className="dchip" role="radio" aria-checked={!s.send_on_pause} aria-pressed={!s.send_on_pause} data-pause="0" disabled={p.busy.size > 0} onClick={() => p.pause(false)}>Wait until I say “send”</button></div>
      {s.send_on_pause && <><div className="dtoggle"><span><b>Pause before sending</b><small>How long you stay quiet before live mode sends what you said</small></span></div><div className="dchips dgap" role="radiogroup" aria-label="Pause before sending">{pauses.map(([key, label]) => { const on = (s.pause_length ?? "normal") === key; return <button key={key} className="dchip" role="radio" aria-checked={on} aria-pressed={on} data-wait={key} disabled={p.busy.size > 0} onClick={() => p.pauseLength(key)}>{label}</button>; })}</div></>}</>}
    {p.server && p.speaking && <SpeakingLanguagesSetting speaking={p.speaking} busy={p.busy.size > 0} error={p.speakingError} pick={p.languages} />}
    {p.server && p.engines && p.engines.length > 1 && <LiveEngines engines={p.engines} picked={s.live_engine ?? "eleven_labs"} busy={p.busy.size > 0} pick={p.engine} />}
    {p.server && <div className="dtoggle"><span><b>Speak replies</b><small>{s.speak_replies ? "Live mode reads Thingy's replies aloud" : "Replies show as a short line by the assistant on screen"}</small></span><button type="button" className="dswitch" role="switch" id="speakReplies" aria-label="Speak replies" aria-checked={s.speak_replies === true} disabled={p.busy.size > 0} onClick={() => p.speak(s.speak_replies !== true)} /></div>}
    {p.server && <div className="dtoggle"><span><b>Voice sounds</b><small>{s.voice_sounds !== false ? "Short, quiet sounds when live mode is ready, takes a request, is done or stops" : "Live mode stays silent apart from Thingy's voice"}</small></span><button type="button" className="dswitch" role="switch" id="voiceSounds" aria-label="Voice sounds" aria-checked={s.voice_sounds !== false} disabled={p.busy.size > 0} onClick={() => p.sounds(s.voice_sounds === false)} /></div>}
    <div className="dtoggle"><span><b>Keyboard shortcuts</b><small>Every shortcut, by where it works</small></span><button className="dbtn" id="openShortcuts" onClick={p.shortcuts}>Show…</button></div><div className="dtoggle"><span><b>Report a problem</b><small>Collect logs and send them to us</small></span><button className="dbtn" id="openReport" onClick={p.report}>Report…</button></div>
  </>;
}

/// What the assistant may do on this Mac: running commands and using files needs no permission and shows nothing on
/// screen, apart from seeing the screen and using the mouse and keyboard.
function MacAccessSetting(p: { access: MacAccess; busy: boolean; change(access: MacAccess): void }) {
  const { commands, screen } = p.access;
  return <><div className="dtoggle"><span><b>Run commands and use files</b><small>{commands ? "When you ask, Thingy runs commands and reads or saves files on this Mac" : "Thingy cannot run commands or use files on this Mac"}</small></span><button type="button" className="dswitch" role="switch" id="macCommands" aria-label="Run commands and use files" aria-checked={commands} disabled={p.busy} onClick={() => p.change(withGroup(p.access, "commands", !commands))} /></div>
    <div className="dtoggle"><span><b>See and control the screen</b><small>{screen ? "When you ask, Thingy can see the screen and use the mouse and keyboard" : "Thingy cannot see the screen or use the mouse and keyboard"}</small></span><button type="button" className="dswitch" role="switch" id="macScreen" aria-label="See and control the screen" aria-checked={screen} disabled={p.busy} onClick={() => p.change(withGroup(p.access, "screen", !screen))} /></div>
  </>;
}

/// Working in the background: on, the assistant works in another app while the user keeps their pointer, keyboard
/// and front window; bringing an app forward lets it take the front when an action cannot be done otherwise.
function BackgroundSetting(p: { work: BackgroundWork; busy: boolean; change(work: BackgroundWork): void }) {
  return <><div className="dtoggle"><span><b>Work in the background</b><small>{p.work.on ? "You keep your mouse, keyboard and window; Thingy works in the app beside you" : "Thingy brings the app it uses to the front and may move the pointer for a moment"}</small></span><button type="button" className="dswitch" role="switch" id="backgroundWork" aria-label="Work in the background" aria-checked={p.work.on} disabled={p.busy} onClick={() => p.change({ ...p.work, on: !p.work.on })} /></div>
    {p.work.on && <div className="dtoggle"><span><b>Bring apps forward when needed</b><small>{p.work.bring_forward ? "When a step needs the real pointer, such as a drag, Thingy brings the app forward" : "When a step needs the real pointer, Thingy stops and tells you instead"}</small></span><button type="button" className="dswitch" role="switch" id="bringForward" aria-label="Bring apps forward when needed" aria-checked={p.work.bring_forward} disabled={p.busy} onClick={() => p.change({ ...p.work, bring_forward: !p.work.bring_forward })} /></div>}
  </>;
}

/// The privacy shield: on, blocked apps stay out of screenshots and are never read, and
/// password fields and secrets are masked before the screen leaves this Mac.
function PrivacySetting(p: { shield: PrivacyShield; busy: boolean; change(shield: PrivacyShield): void }) {
  const [adding, setAdding] = useState("");
  const add = () => {
    const next = blockApp(p.shield, adding);
    if (next !== p.shield) p.change(next);
    setAdding("");
  };
  return <><div className="dtoggle"><span><b>Privacy shield</b><small>{p.shield.on ? "Passwords, keys and card numbers are masked, and the apps below are never seen, before anything leaves this Mac" : "Screenshots and screen reads go out as they are"}</small></span><button type="button" className="dswitch" role="switch" id="privacyShield" aria-label="Privacy shield" aria-checked={p.shield.on} disabled={p.busy} onClick={() => p.change({ ...p.shield, on: !p.shield.on })} /></div>
    {p.shield.on && <><div className="dchips dgap" role="list" aria-label="Blocked apps">{p.shield.blocked.map(app => <button key={app} className="dchip" role="listitem" data-blocked={app} aria-label={`Unblock ${app}`} title="Unblock" disabled={p.busy} onClick={() => p.change(unblockApp(p.shield, app))}>{app} ×</button>)}</div>
      <form className="dtoggle" onSubmit={e => { e.preventDefault(); add(); }}><label className="dfield"><span>Block an app</span><input id="blockApp" maxLength={120} placeholder="App name, such as Signal" autoComplete="off" spellCheck={false} value={adding} disabled={p.busy} onChange={e => setAdding(e.currentTarget.value)} /></label><button type="submit" className="dbtn" id="addBlocked" disabled={p.busy || adding.trim() === ""}>Block</button></form></>}
  </>;
}

/// The live engines the server offers; one it has not set up shows what it needs and cannot be picked.
function LiveEngines(p: { engines: LiveEngineInfo[]; picked: LiveEngine; busy: boolean; pick(engine: LiveEngine): void }) {
  const shown = p.engines.filter(e => e.engine !== "unknown");
  const picked = shown.find(e => e.engine === p.picked);
  return <><div className="dtoggle"><span><b>Live engine</b><small>{picked?.configured === false ? picked.hint : "What hears you and answers in live mode"}</small></span></div>
    <div className="dchips dgap" role="radiogroup" aria-label="Live engine">{shown.map(e => <button key={e.engine} className="dchip" role="radio" aria-checked={p.picked === e.engine} aria-pressed={p.picked === e.engine} data-engine={e.engine} title={e.configured ? e.name : e.hint} disabled={p.busy || !e.configured} onClick={() => p.pick(e.engine)}>{e.configured ? e.name : `${e.name} (${e.hint.replace(/^Needs /, "needs ")})`}</button>)}</div></>;
}

/// The languages Thingy listens for: a dropdown of Automatic and the languages, each pick
/// adding or taking one out; Automatic clears them.
function SpeakingLanguagesSetting(p: { speaking: SpeakingLanguages; busy: boolean; error: string | null; pick(picked: LanguageCode[]): void }) {
  const picked = p.speaking.languages;
  const label = speakingLabel(p.speaking);
  const search = (query: string) => {
    const options = languageOptions(p.speaking, query);
    return { options, note: options.length ? null : <div className="dcombo-note">No language matches.</div> };
  };
  const pick = (option: LanguageOption): ComboAfterPick => {
    p.pick(afterPick(picked, option));
    return "stay";
  };

  return <div className="dtoggle"><span><b>Speaking language</b><small>{p.error ?? speakingNote(p.speaking)}</small></span>
    <Combo id="speakingLanguage" label={`Speaking language: ${label}`} field={<span>{label}</span>} listLabel="Speaking language" searchLabel="Search languages" placeholder="Search languages"
      locked={p.busy} multiple size="dcombo-narrow" search={search} optionKey={option => option.kind === "automatic" ? "auto" : option.choice.code}
      selected={option => isPicked(picked, option)} row={option => <span className="dcombo-name"><b>{option.kind === "automatic" ? "Automatic" : option.choice.name}</b></span>}
      heading={() => null} pick={pick} />
  </div>;
}
