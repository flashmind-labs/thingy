import { useEffect, useRef, useState } from "react";
import { invoke } from "../ui/tauri.ts";
import { Combo, type ComboAfterPick } from "./combo-view.tsx";
import { blockedReason, inputNote, isPicked, languagesLabel, releasedLabel, searchVoices, speechVoices, voiceHeading, voiceName, voiceOptions, voiceSorts, type VoiceJob, type VoiceModelChoice, type VoiceModels, type VoiceOption, type VoiceSort } from "./voice-models-state.ts";
import { Badge } from "./model-badge.tsx";

/// What the server is saving, or why it refused, for one voice job.
export type VoiceSaving = { state: "idle" } | { state: "saving"; job: VoiceJob } | { state: "refused"; job: VoiceJob; error: string };

interface VoiceModelRowsProps {
  models: VoiceModels;
  saving: VoiceSaving;
  /// Picks `model` for `job`, with one of its voices for speech; null goes back to the server's own.
  pick(job: VoiceJob, model: string | null, voice: string | null): void;
}

/// Settings > Voice: what turns speech into words, and what reads aloud.
export function VoiceModelRows(p: VoiceModelRowsProps) {
  const { models } = p;
  const locked = p.saving.state === "saving" || !models.can_change;
  const voices = speechVoices(models);
  const note = inputNote(models);

  return <>
    <div className="djob" role="group" aria-label="Voice input">
      <div className="djob-text">
        <div className="djob-k">Voice input</div>
        {note && <div className="djob-about">{note}</div>}
      </div>
      <VoicePicker job="input" title="Voice input" models={models} locked={locked} pick={model => p.pick("input", model, null)} />
      <SavingNote job="input" saving={p.saving} />
    </div>
    <div className="djob" role="group" aria-label="Spoken voice">
      <div className="djob-text">
        <div className="djob-k">Spoken voice</div>
      </div>
      <VoicePicker job="speech" title="Spoken voice" models={models} locked={locked} pick={model => p.pick("speech", model, null)} />
      {models.speech.picked && voices.length > 0 && <SpeakerPicker voices={voices} current={models.speech.voice} locked={locked} pick={voice => p.pick("speech", models.speech.model, voice)} />}
      <PlaySample key={`${models.speech.model}|${models.speech.voice}`} disabled={p.saving.state === "saving"} />
      <SavingNote job="speech" saving={p.saving} />
    </div>
  </>;
}

function SavingNote({ job, saving }: { job: VoiceJob; saving: VoiceSaving }) {
  if (saving.state === "idle" || saving.job !== job) return null;
  if (saving.state === "saving") return <div className="dmuted djob-note" role="status">Saving…</div>;
  return <div className="derr djob-note" role="alert">{saving.error}</div>;
}

type Sample = { state: "idle" } | { state: "loading" } | { state: "failed"; error: string };

/// Plays a line in the voice picked now. The row makes a new one when the voice changes.
function PlaySample({ disabled }: { disabled: boolean }) {
  const [sample, setSample] = useState<Sample>({ state: "idle" });
  const playing = useRef<HTMLAudioElement | null>(null);
  const alive = useRef(true);

  useEffect(() => {
    alive.current = true;
    return () => { alive.current = false; playing.current?.pause(); };
  }, []);

  const play = async () => {
    playing.current?.pause();
    setSample({ state: "loading" });
    try {
      const mp3 = await invoke<number[]>("voice_sample", {});
      if (!alive.current) return;
      const url = URL.createObjectURL(new Blob([new Uint8Array(mp3)], { type: "audio/mpeg" }));
      const audio = new Audio(url);
      audio.addEventListener("ended", () => URL.revokeObjectURL(url), { once: true });
      playing.current = audio;
      await audio.play();
      if (alive.current) setSample({ state: "idle" });
    } catch (error) {
      if (alive.current) setSample({ state: "failed", error: String(error) });
    }
  };

  return <>
    <button type="button" className="dbtn quiet small" id="speech-play" disabled={disabled || sample.state === "loading"} onClick={() => void play()}>{sample.state === "loading" ? "Loading…" : "Play"}</button>
    {sample.state === "failed" && <div className="derr djob-note" role="alert">{sample.error}</div>}
  </>;
}

/// The searchable list of voice models, with buttons that order it.
function VoicePicker(p: { job: VoiceJob; title: string; models: VoiceModels; locked: boolean; pick(model: string | null): void }) {
  const [sort, setSort] = useState<VoiceSort>("recommended");
  const setting = p.models[p.job];
  const choices = p.job === "input" ? p.models.input_choices : p.models.speech_choices;
  const name = setting.name || "Not set up";

  const search = (query: string) => {
    const options = voiceOptions(setting, choices, query, sort);
    return { options, note: options.length ? null : <div className="dcombo-note">No voice model matches.</div> };
  };
  const pick = (option: VoiceOption): ComboAfterPick => {
    if (!isPicked(setting, option)) p.pick(option.kind === "default" ? null : option.model.id);
    return "close";
  };
  const toolbar = <div className="dcombo-sort dchips" role="radiogroup" aria-label="Sort by">
    {voiceSorts(choices).map(choice => <button key={choice.sort} type="button" className="dchip" role="radio" aria-checked={sort === choice.sort} aria-pressed={sort === choice.sort}
      onPointerDown={event => event.preventDefault()} onClick={() => setSort(choice.sort)}>{choice.label}</button>)}
  </div>;

  return <Combo id={`voice-model-${p.job}`} label={`${p.title}: ${setting.picked ? name : `Server default (${name})`}`} field={<><Badge id={makerId(setting.model)} /><span>{name}</span></>}
    listLabel={p.title} searchLabel={`Search models for ${p.title}`} placeholder={`Search ${choices.length} models`} toolbar={toolbar}
    locked={p.locked} multiple={false} size={null} search={search} optionKey={option => option.kind === "default" ? "default" : option.model.id}
    selected={option => isPicked(setting, option)} disabled={option => option.kind === "listed" && option.model.blocked !== null}
    row={option => option.kind === "default" ? <DefaultRow id={setting.picked ? "" : setting.model} name={option.name} /> : <ModelRow model={option.model} />}
    heading={(options, index) => voiceHeading(options, index, sort)} pick={pick} />;
}

/// The voices of the speech model in use, in the shared searchable dropdown.
function SpeakerPicker(p: { voices: readonly string[]; current: string | null; locked: boolean; pick(voice: string): void }) {
  const name = p.current === null ? "Pick a voice" : voiceName(p.current);

  const search = (query: string) => {
    const options = searchVoices(p.voices, query);
    return { options, note: options.length ? null : <div className="dcombo-note">No voice matches.</div> };
  };
  const pick = (voice: string): ComboAfterPick => {
    if (voice !== p.current) p.pick(voice);
    return "close";
  };

  return <Combo id="speech-voice" label={`Voice: ${name}`} field={<span>{name}</span>} listLabel="Voice" searchLabel="Search voices" placeholder="Search voices"
    toolbar={null} disabled={null} locked={p.locked} multiple={false} size="dvoice-pick" search={search} optionKey={voice => voice}
    selected={voice => voice === p.current} row={voice => <span className="dcombo-name"><b>{voiceName(voice)}</b></span>} heading={() => null} pick={pick} />;
}

/// The id whose maker's logo to show: a live model's maker is after "live:".
function makerId(id: string): string {
  return id.startsWith("live:") ? `${id.slice("live:".length).replace("mistral", "mistralai")}/live` : id;
}

function DefaultRow({ id, name }: { id: string; name: string }) {
  return <><Badge id={makerId(id)} /><span className="dcombo-name"><b>Server default</b><small>{name}</small></span></>;
}

function ModelRow({ model }: { model: VoiceModelChoice }) {
  const voices = model.voices.length ? `${model.voices.length} ${model.voices.length === 1 ? "voice" : "voices"}` : "";

  return <>
    <Badge id={makerId(model.id)} />
    <span className="dcombo-name"><b>{model.name}{model.live && <span className="dtag ok">Live</span>}</b><small>{blockedReason(model) ?? model.id}</small></span>
    <span className="dcombo-meta"><span>{languagesLabel(model) || voices}</span><small>{releasedLabel(model)}</small></span>
  </>;
}
