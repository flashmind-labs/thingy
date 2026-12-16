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
