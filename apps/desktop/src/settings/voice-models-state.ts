// The models that hear and speak for the assistant (GetVoiceModels), and how
// their pickers search, sort and label them.

/// What a voice model does (VoiceJob).
export type VoiceJob = "input" | "speech";

/// Why a voice model cannot be picked now (VoiceModelBlock).
export type VoiceModelBlock = "privacy" | "key" | "unknown";

/// The model one voice job runs on (VoiceModelSetting).
export interface VoiceModelSetting {
  /// Empty when the server has none.
  model: string;
  name: string;
  /// The name of the server's own model, used with no pick.
  default_name: string;
  picked: boolean;
  /// The voice it speaks with; null for voice input.
  voice: string | null;
}

/// One voice model, as the picker lists it (VoiceModelChoice).
export interface VoiceModelChoice {
  id: string;
  name: string;
  /// Shows words as they are said, rather than after each pause.
  live: boolean;
  suggested: boolean;
  /// How many languages it knows; null when its maker does not say.
  languages: number | null;
  /// There may be more than `languages`.
  more_languages: boolean;
  /// The day it came out, as Unix seconds; null when unknown.
  released: number | null;
  voices: string[];
  blocked: VoiceModelBlock | null;
}

/// The voice models in use and those the owner may pick (VoiceModels).
export interface VoiceModels {
  can_change: boolean;
  input: VoiceModelSetting;
  speech: VoiceModelSetting;
  input_choices: VoiceModelChoice[];
  speech_choices: VoiceModelChoice[];
}

/// How a picker orders its models.
export type VoiceSort = "recommended" | "newest" | "languages" | "name";

const SORT_NAMES: Record<VoiceSort, string> = { recommended: "Recommended", newest: "Newest", languages: "Most languages", name: "Name" };

/// The orders worth offering for `choices`: by languages only when some tell theirs.
export function voiceSorts(choices: readonly VoiceModelChoice[]): { sort: VoiceSort; label: string }[] {
  const sorts: VoiceSort[] = ["recommended", "newest", "languages", "name"];
  return sorts
    .filter(sort => sort !== "languages" || choices.some(model => model.languages !== null))
    .map(sort => ({ sort, label: SORT_NAMES[sort] }));
}

/// An option of a voice picker: the server's own model, or a listed one.
export type VoiceOption =
  | { kind: "default"; name: string }
  | { kind: "listed"; model: VoiceModelChoice };

/// The options for `query` in the order `sort`: the server's own first, and
/// those that cannot be picked last. The server lists the recommended first.
export function voiceOptions(setting: VoiceModelSetting, choices: readonly VoiceModelChoice[], query: string, sort: VoiceSort): VoiceOption[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const matches = (text: string) => words.every(word => text.toLowerCase().includes(word));
  const found = choices.filter(model => matches(`${model.id} ${model.name}`));
  const options: VoiceOption[] = found.sort((a, b) => Number(a.blocked !== null) - Number(b.blocked !== null) || compare(sort, a, b)).map(model => ({ kind: "listed", model }));

  if (setting.default_name && matches(`Server default ${setting.default_name}`)) options.unshift({ kind: "default", name: setting.default_name });
  return options;
}

/// Negative when `a` goes before `b`; a model that does not tell goes last.
function compare(sort: VoiceSort, a: VoiceModelChoice, b: VoiceModelChoice): number {
  switch (sort) {
    case "recommended": return 0;
    case "newest": return (b.released ?? -Infinity) - (a.released ?? -Infinity) || 0;
    case "languages": return (b.languages ?? -1) - (a.languages ?? -1) || Number(b.more_languages) - Number(a.more_languages);
    case "name": return a.name.localeCompare(b.name);
  }
}

/// Whether `option` is what runs now.
export function isPicked(setting: VoiceModelSetting, option: VoiceOption): boolean {
  return option.kind === "default" ? !setting.picked : setting.picked && setting.model === option.model.id;
}

/// "90+ languages"; empty when its maker does not say.
export function languagesLabel(model: VoiceModelChoice): string {
  if (model.languages === null) return "";
  return `${model.languages}${model.more_languages ? "+" : ""} ${model.languages === 1 ? "language" : "languages"}`;
}

/// "Nov 2026", in UTC as the server counts days; empty when unknown.
export function releasedLabel(model: VoiceModelChoice): string {
  if (model.released === null) return "";
  return new Date(model.released * 1000).toLocaleDateString("en", { month: "short", year: "numeric", timeZone: "UTC" });
}

/// Why `model` cannot be picked; null when it can.
export function blockedReason(model: VoiceModelChoice): string | null {
  switch (model.blocked) {
    case null: return null;
    case "key": return model.live ? model.id === "live:elevenlabs" ? "Connect OpenRouter or add an ElevenLabs key to use it" : "Add a Mistral key in Models to use it" : "Connect OpenRouter to use it";
    case "privacy": return "Blocked by your OpenRouter privacy settings";
    case "unknown": return "Not available now";
  }
}

/// The heading over `options[index]`: where the models that cannot be picked
/// start, and in the recommended order also the recommended ones and the rest.
export function voiceHeading(options: readonly VoiceOption[], index: number, sort: VoiceSort): string | null {
  const groupOf = (option: VoiceOption | undefined): string | null => {
    if (option?.kind !== "listed") return null;
    if (option.model.blocked !== null) return "Not available";
    if (sort !== "recommended") return "Models";
    return option.model.suggested ? "Recommended" : "All models";
  };
  const group = groupOf(options[index]);
  return group === groupOf(options[index - 1]) ? null : group;
}

/// What voice input still needs before it works; null once a model hears the user.
export function inputNote(models: VoiceModels): string | null {
  return models.input.model ? null : "Connect OpenRouter, or add an ElevenLabs or Mistral key";
}

/// The voices the current speech model may use; the one in use alone when it is not listed.
export function speechVoices(models: VoiceModels): string[] {
  const listed = models.speech_choices.find(model => model.id === models.speech.model)?.voices ?? [];
  const current = models.speech.voice;
  return current === null || listed.includes(current) ? listed : [current, ...listed];
}

/// The voices whose name holds `query`.
export function searchVoices(voices: readonly string[], query: string): string[] {
  const wanted = query.trim().toLowerCase();
  return voices.filter(voice => voiceName(voice).toLowerCase().includes(wanted));
}

/// A voice id as a name: "en_paul_neutral" is "En paul neutral", and the
/// model's own name after a colon goes.
export function voiceName(voice: string): string {
  const name = voice.replace(/:.*$/, "").replaceAll(/[_]+/g, " ").trim();
  return name ? name.charAt(0).toUpperCase() + name.slice(1) : voice;
}
