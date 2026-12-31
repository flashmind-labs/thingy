import { MemoryPreviewSetting, type RecallSensitivity } from "../chat/memory-preview.tsx";
import { MemoryBackendSetting } from "../lists/memory-backend.tsx";
import type { MemoryBackendSettings } from "../lists/memory-backend-state.ts";
import { useState, type ReactNode } from "react";
import type { VoiceJob, VoiceModels } from "./voice-models-state.ts";
import { VoiceModelRows, type VoiceSaving } from "./voice-models-view.tsx";
import type { BackgroundWork, MacSettings, NoticeVoice, PauseLength, PrivacyShield } from "./settings.ts";
import { blockApp, unblockApp } from "./privacy-state.ts";
import { screenOptionsShown, withGroup, type MacAccess } from "./mac-settings-state.ts";
import { dictationLabel, dictationNote, dictationOptions, languageOf, type DictationOption, type PhoneDictation, type PhoneDictationSaving, type SpeechLanguage } from "./phone-dictation-state.ts";
import { afterPick, isPicked, languageOptions, speakingLabel, speakingNote, type LanguageCode, type LanguageOption, type SpeakingLanguages } from "./speaking-state.ts";
import { MOBILE } from "../ui/platform.ts";
import { Combo, type ComboAfterPick } from "./combo-view.tsx";

interface GeneralProps {
  settings: MacSettings;
  linked: boolean;
  memoryBackend: MemoryBackendSettings | null;
  today: string;
  onMemoryBackendSaved(next: MemoryBackendSettings | null): void;
  busy: ReadonlySet<string>;
  autostart(enabled: boolean): void; avatar(enabled: boolean): void; shortcuts(): void; report(): void;
  recall: RecallSensitivity | null; recallBusy: boolean; recallError: string | null;
  pickRecall(sensitivity: RecallSensitivity): void;
}

const recallSensitivities: readonly [RecallSensitivity, string][] = [
  ["off", "Off"],
  ["strict", "Strict"],
  ["balanced", "Balanced"],
  ["broad", "Broad"],
];
const recallNotes: Record<RecallSensitivity, string> = {
  off: "Do not add related memories on their own. Thingy can still search memories when needed.",
  strict: "Only include memories that closely match your message",
  balanced: "Include memories that clearly match your message",
  broad: "Include looser related matches too",
};

/// General: what is true of the whole app, then where to get help.
export function GeneralView(p: GeneralProps) {
  const s = p.settings;
  return <>{!MOBILE && <Group title="Startup">
      <div className="dtoggle"><span><b>Launch at login</b><small>Keep Thingy in the tray after a restart</small></span><button type="button" className="dswitch" role="switch" id="autostart" aria-label="Launch at login" aria-checked={s.autostart} disabled={p.busy.size > 0} onClick={() => p.autostart(!s.autostart)} /></div>
      <div className="dtoggle"><span><b>Show the assistant on screen</b><small>{s.show_avatar ? "A little robot in the corner: click it to talk, drag it anywhere" : "It only comes up while you talk or a message arrives"}</small></span><button type="button" className="dswitch" role="switch" id="showAvatar" aria-label="Show the assistant on screen" aria-checked={s.show_avatar} disabled={p.busy.size > 0} onClick={() => p.avatar(!s.show_avatar)} /></div>
    </Group>}
    {(!MOBILE || p.recall !== null) && <Group title="Chat">
      {!MOBILE && <MemoryPreviewSetting />}
      {p.recall !== null && <>
        <div className="dtoggle"><span><b>Recall sensitivity</b><small>{recallNotes[p.recall]}</small></span></div>
        <div className="dchips dgap" role="radiogroup" aria-label="Recall sensitivity">
          {recallSensitivities.map(([key, label]) => {
            const on = p.recall === key;
            return <button key={key} type="button" className="dchip" role="radio" aria-checked={on} aria-pressed={on} data-recall={key} disabled={p.recallBusy} onClick={() => p.pickRecall(key)}>{label}</button>;
          })}
        </div>
        {p.recallError && <div className="derr" role="alert">{p.recallError}</div>}
      </>}
    </Group>}
    {p.linked && p.memoryBackend !== null && <Group title="Memories">
      <MemoryBackendSetting settings={p.memoryBackend} today={p.today} onSaved={p.onMemoryBackendSaved} />
    </Group>}
    <Group title="Help">
      {!MOBILE && <div className="dtoggle"><span><b>Keyboard shortcuts</b><small>Every shortcut, by where it works</small></span><button className="dbtn" id="openShortcuts" onClick={p.shortcuts}>Show…</button></div>}
      <div className="dtoggle"><span><b>Report a problem</b><small>Collect logs and send them to us</small></span><button className="dbtn" id="openReport" onClick={p.report}>Report…</button></div>
    </Group></>;
}

interface ComputerProps {
  settings: MacSettings; busy: ReadonlySet<string>;
  macAccess(access: MacAccess): void; background(background: BackgroundWork): void;
  privacy(shield: PrivacyShield): void;
  /// Opens the Mac access setup; null where the window has none.
  macSetup: (() => void) | null;
}

/// Computer: what the assistant may do on this Mac. The screen's options and the privacy shield sit under its switch
/// and show only while the screen is allowed. The Mac access setup shows once, under the first switch that is on.
export function ComputerView(p: ComputerProps) {
  const s = p.settings, busy = p.busy.size > 0;
  const { commands, screen } = s.mac_access;
  const setup = p.macSetup && <div className="dtoggle"><span><b>Set up Mac access</b><small>Files, screen and microphone, step by step</small></span><button className="dbtn" id="setUpMac" onClick={p.macSetup}>Set up…</button></div>;
  return <><Group title="Commands and files">
      <div className="dtoggle"><span><b>Run commands and use files</b><small>{commands ? "When you ask, Thingy runs commands and reads or saves files on this Mac" : "Thingy cannot run commands or use files on this Mac"}</small></span><button type="button" className="dswitch" role="switch" id="macCommands" aria-label="Run commands and use files" aria-checked={commands} disabled={busy} onClick={() => p.macAccess(withGroup(s.mac_access, "commands", !commands))} /></div>
      {commands && setup && <div className="dset-nest">{setup}</div>}
    </Group>
    <Group title="Screen">
      <div className="dtoggle"><span><b>See and control the screen</b><small>{screen ? "When you ask, Thingy can see the screen and use the mouse and keyboard" : "Thingy cannot see the screen or use the mouse and keyboard"}</small></span><button type="button" className="dswitch" role="switch" id="macScreen" aria-label="See and control the screen" aria-checked={screen} disabled={busy} onClick={() => p.macAccess(withGroup(s.mac_access, "screen", !screen))} /></div>
      {screenOptionsShown(s.mac_access) && ((!commands && setup) || s.background) && <div className="dset-nest">
        {!commands && setup}
        {s.background && <BackgroundSetting work={s.background} busy={busy} change={p.background} />}
      </div>}
    </Group>
    {screenOptionsShown(s.mac_access) && s.privacy && <PrivacySetting shield={s.privacy} busy={busy} change={p.privacy} />}</>;
}

interface VoiceProps {
  settings: MacSettings; busy: ReadonlySet<string>;
  /// Whether live mode is enabled on this build; off, live-mode controls stay hidden.
  live: boolean;
  voice(choice: NoticeVoice): void; pause(enabled: boolean): void; pauseLength(length: PauseLength): void; speak(enabled: boolean): void; sounds(enabled: boolean): void;
  /// The languages the user speaks to Thingy; null until the server answered, or when it has no such setting.
  speaking: SpeakingLanguages | null;
  /// Why the server refused the last pick.
  speakingError: string | null;
  languages(picked: LanguageCode[]): void;
  /// Where dictation is written; null where the phone cannot do it, and on a computer.
  phoneDictation: PhoneDictation | null;
  phoneDictationSaving: PhoneDictationSaving;
  /// Writes dictation on this phone in `language`, or on the server for null.
  pickPhoneDictation(language: SpeechLanguage | null): void;
  /// What hears the user and what reads aloud; null when the server has no such setting.
  voiceModels: VoiceModels | null;
  /// The voice pick the server is saving, or why it refused the last.
  voiceSaving: VoiceSaving;
  /// Picks a voice model; null goes back to the server's own.
  pickVoiceModel(job: VoiceJob, model: string | null, voice: string | null): void;
}
const voices: [NoticeVoice, string][] = [["ask", "Ask first"], ["aloud", "Read aloud right away"], ["off", "Off"]];
const pauses: [PauseLength, string][] = [["short", "0.6 s"], ["normal", "1 s"], ["long", "1.5 s"]];
const voiceNotes: Record<NoticeVoice, string> = { ask: "Shown by the assistant on screen with Play when you are here and not on a call", aloud: "Read aloud when you are here and not on a call", off: "Notification only" };

/// Voice: what hears and speaks, how Thingy listens, how it answers in live mode, and how it reads out notes.
export function VoiceView(p: VoiceProps) {
  const s = p.settings, busy = p.busy.size > 0;
  return <>{p.voiceModels && <Group title="Models"><div className="djobs-box"><div className="djobs"><VoiceModelRows models={p.voiceModels} saving={p.voiceSaving} pick={p.pickVoiceModel} /></div></div></Group>}
    {(p.speaking || p.live || p.phoneDictation) && <Group title="Listening">
      {p.phoneDictation && <PhoneDictationSetting dictation={p.phoneDictation} saving={p.phoneDictationSaving} pick={p.pickPhoneDictation} />}
      {p.speaking && <SpeakingLanguagesSetting speaking={p.speaking} busy={busy} error={p.speakingError} pick={p.languages} />}
      {p.live && <><div className="dtoggle"><span><b>When I stop talking</b><small>{s.send_on_pause ? "Sends after a short pause. Saying “send” sends at once." : "Pauses never send. Say “send” or “stop” when you are done."}</small></span></div><div className="dchips dgap" role="radiogroup" aria-label="When I stop talking"><button className="dchip" role="radio" aria-checked={s.send_on_pause} aria-pressed={s.send_on_pause} data-pause="1" disabled={busy} onClick={() => p.pause(true)}>Send when I stop talking</button><button className="dchip" role="radio" aria-checked={!s.send_on_pause} aria-pressed={!s.send_on_pause} data-pause="0" disabled={busy} onClick={() => p.pause(false)}>Wait until I say “send”</button></div>
      {s.send_on_pause && <div className="dset-nest"><div className="dtoggle"><span><b>Pause before sending</b><small>How long you stay quiet before live mode sends what you said</small></span></div><div className="dchips dgap" role="radiogroup" aria-label="Pause before sending">{pauses.map(([key, label]) => { const on = (s.pause_length ?? "normal") === key; return <button key={key} className="dchip" role="radio" aria-checked={on} aria-pressed={on} data-wait={key} disabled={busy} onClick={() => p.pauseLength(key)}>{label}</button>; })}</div></div>}</>}
    </Group>}
    {p.live && <Group title="Live mode">
      <div className="dtoggle"><span><b>Speak replies</b><small>{s.speak_replies ? "Live mode reads Thingy's replies aloud" : "Replies show in live mode's panel"}</small></span><button type="button" className="dswitch" role="switch" id="speakReplies" aria-label="Speak replies" aria-checked={s.speak_replies === true} disabled={busy} onClick={() => p.speak(s.speak_replies !== true)} /></div>
      <div className="dtoggle"><span><b>Voice sounds</b><small>{s.voice_sounds !== false ? "Short, quiet sounds when live mode is ready, takes a request, is done or stops" : "Live mode stays silent apart from Thingy's voice"}</small></span><button type="button" className="dswitch" role="switch" id="voiceSounds" aria-label="Voice sounds" aria-checked={s.voice_sounds !== false} disabled={busy} onClick={() => p.sounds(s.voice_sounds === false)} /></div>
    </Group>}
    <Group title="Notes">
      <div className="dtoggle"><span><b>Voice notes</b><small>{voiceNotes[s.notice_voice] ?? ""}</small></span></div><div className="dchips dgap" role="radiogroup" aria-label="Voice notes">{voices.map(([key, label]) => <button key={key} className="dchip" role="radio" aria-checked={s.notice_voice === key} aria-pressed={s.notice_voice === key} data-vn={key} disabled={busy} onClick={() => p.voice(key)}>{label}</button>)}</div>
    </Group></>;
}

/// A titled group of rows within a page.
/// A titled card of rows; `action` sits at the right of the title.
export function Group({ title, action = null, children }: { title: string; action?: ReactNode; children: ReactNode }) {
  const heading = <h3 className="dset-gh">{title}</h3>;
  return <div className="dset-group" role="group" aria-label={title}>{action ? <div className="dset-ghrow">{heading}{action}</div> : heading}{children}</div>;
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
  return <><Group title="Shield">
      <div className="dtoggle"><span><b>Privacy shield</b><small>{p.shield.on ? "Passwords, keys and card numbers are masked, and the apps below are never seen, before anything leaves this Mac" : "Screenshots and screen reads go out as they are"}</small></span><button type="button" className="dswitch" role="switch" id="privacyShield" aria-label="Privacy shield" aria-checked={p.shield.on} disabled={p.busy} onClick={() => p.change({ ...p.shield, on: !p.shield.on })} /></div>
    </Group>
    {p.shield.on && <Group title="Blocked apps">
      <div className="dset-blocked">
        {p.shield.blocked.length > 0 && <ul aria-label="Blocked apps">{p.shield.blocked.map(app => <li key={app}><span>{app}</span><button type="button" className="dset-unblock" data-blocked={app} aria-label={`Unblock ${app}`} title="Unblock" disabled={p.busy} onClick={() => p.change(unblockApp(p.shield, app))}>×</button></li>)}</ul>}
        <form onSubmit={e => { e.preventDefault(); add(); }}><input id="blockApp" aria-label="Block an app" maxLength={120} placeholder="Block an app, such as Signal" autoComplete="off" spellCheck={false} value={adding} disabled={p.busy} onChange={e => setAdding(e.currentTarget.value)} /><button type="submit" className="dbtn small" id="addBlocked" disabled={p.busy || adding.trim() === ""}>Block</button></form>
      </div>
    </Group>}
  </>;
}

/// Where dictation is written: a dropdown of the server and the languages this phone can write itself.
function PhoneDictationSetting(p: { dictation: PhoneDictation; saving: PhoneDictationSaving; pick(language: SpeechLanguage | null): void }) {
  const label = dictationLabel(p.dictation, p.saving);
  const search = (query: string) => {
    const options = dictationOptions(p.dictation, query);
    return { options, note: options.length ? null : <div className="dcombo-note">No language matches.</div> };
  };
  const group = (option: DictationOption) => option.kind === "server" ? null : option.installed ? "On this phone" : "Downloads to this phone";

  return <div className="dtoggle"><span><b>Dictation</b><small role="status">{dictationNote(p.dictation, p.saving)}</small></span>
    <Combo toolbar={null} disabled={null} id="phoneDictation" label={`Dictation: ${label}`} field={<span>{label}</span>} listLabel="Dictation" searchLabel="Search languages" placeholder="Search languages"
      locked={false} multiple={false} size="dcombo-narrow" search={search} optionKey={option => languageOf(option) ?? "server"}
      selected={option => languageOf(option) === p.dictation.language} row={option => <span className="dcombo-name"><b>{option.kind === "server" ? "Your server" : option.name}</b></span>}
      heading={(options, index) => {
        const option = options[index], before = options[index - 1];
        const title = option === undefined ? null : group(option);
        return before !== undefined && group(before) === title ? null : title;
      }}
      pick={option => { p.pick(languageOf(option)); return "close"; }} />
  </div>;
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
    <Combo toolbar={null} disabled={null} id="speakingLanguage" label={`Speaking language: ${label}`} field={<span>{label}</span>} listLabel="Speaking language" searchLabel="Search languages" placeholder="Search languages"
      locked={p.busy} multiple size="dcombo-narrow" search={search} optionKey={option => option.kind === "automatic" ? "auto" : option.choice.code}
      selected={option => isPicked(picked, option)} row={option => <span className="dcombo-name"><b>{option.kind === "automatic" ? "Automatic" : option.choice.name}</b></span>}
      heading={() => null} pick={pick} />
  </div>;
}
