// The languages the user speaks to Thingy (GetSpeakingLanguages): automatic,
// from what Thingy remembers about them, or the ones they picked, which the
// server's transcription listens for alone and its replies follow.

/// An ISO 639-3 code, such as "eng".
export type LanguageCode = string;

/// A language, as Settings names it (LanguageChoice).
export interface LanguageChoice {
  code: LanguageCode;
  /// Its English name, such as "English".
  name: string;
}

/// The languages setting (SpeakingLanguages).
export interface SpeakingLanguages {
  /// The picked languages, first one first; empty for automatic.
  languages: LanguageCode[];
  /// What automatic hears now, from the user's memories.
  automatic: LanguageChoice[];
  /// What may be picked, in the order to show.
  choices: LanguageChoice[];
}

/// The picked languages after a tap on `code`: added at the end, or taken out.
export function toggled(picked: readonly LanguageCode[], code: LanguageCode): LanguageCode[] {
  return picked.includes(code) ? picked.filter(c => c !== code) : [...picked, code];
}

/// A row in the language dropdown: Automatic, or one language.
export type LanguageOption = { kind: "automatic" } | { kind: "language"; choice: LanguageChoice };

/// The dropdown's rows for `query`: Automatic first, then the languages whose name has it.
export function languageOptions(s: SpeakingLanguages, query: string): LanguageOption[] {
  const q = query.trim().toLowerCase();
  const automatic: LanguageOption[] = "automatic".includes(q) ? [{ kind: "automatic" }] : [];
  return [...automatic, ...s.choices.filter(c => c.name.toLowerCase().includes(q)).map((choice): LanguageOption => ({ kind: "language", choice }))];
}

/// The option is checked: Automatic when none is picked, else a picked language.
export function isPicked(picked: readonly LanguageCode[], option: LanguageOption): boolean {
  return option.kind === "automatic" ? picked.length === 0 : picked.includes(option.choice.code);
}

/// The picked languages after picking `option`: Automatic clears them, a language
/// is added or taken out, and taking out the last one leaves Automatic.
export function afterPick(picked: readonly LanguageCode[], option: LanguageOption): LanguageCode[] {
  return option.kind === "automatic" ? [] : toggled(picked, option.choice.code);
}

/// What the dropdown shows: "Automatic", or the picked names, such as "English, Spanish".
export function speakingLabel(s: SpeakingLanguages): string {
  if (s.languages.length === 0) return "Automatic";
  return s.languages.map(code => s.choices.find(c => c.code === code)?.name ?? code).join(", ");
}

/// The line under the setting: what Thingy listens for now.
export function speakingNote(s: SpeakingLanguages): string {
  const picked = s.languages.map(code => s.choices.find(c => c.code === code)?.name ?? code);
  if (picked.length === 1) return `Thingy hears only ${listed(picked)} and replies in it`;
  if (picked.length > 1) return `Thingy listens only for ${listed(picked)}, and replies in them`;
  if (s.automatic.length > 0) return `Automatic: ${listed(s.automatic.map(l => l.name))}, from what Thingy knows about you`;
  return "Automatic, from what Thingy knows about you";
}

/// `names` as a list, such as "Spanish, English and Dutch".
function listed(names: readonly string[]): string {
  const rest = names.slice(0, -1), last = names.at(-1);
  if (last === undefined) return "";
  return rest.length ? `${rest.join(", ")} and ${last}` : last;
}
