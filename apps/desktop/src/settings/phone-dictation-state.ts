// Where dictation is written on a phone: by the server, or by the phone's own
// speech recognition in one language, with the sound staying on the phone.

/// A language as Android names it, such as "en-US".
export type SpeechLanguage = string;

export interface PhoneLanguage {
  language: SpeechLanguage;
  /// On the phone; the others download when picked.
  installed: boolean;
}

/// The setting (`PhoneDictation` in Rust), on phones that can write speech themselves.
export interface PhoneDictation {
  /// The language the phone writes; null while the server writes.
  language: SpeechLanguage | null;
  languages: PhoneLanguage[];
}

/// A pick being saved, or why the last one changed nothing.
export type PhoneDictationSaving =
  | { state: "idle"; problem: string | null }
  | { state: "downloading"; language: SpeechLanguage };

/// A row in the dropdown.
export type DictationOption =
  | { kind: "server" }
  | { kind: "phone"; language: SpeechLanguage; name: string; installed: boolean };

const NAMES = new Intl.DisplayNames(["en"], { type: "language", languageDisplay: "standard" });

export function speechName(language: SpeechLanguage): string {
  try { return NAMES.of(language) ?? language; } catch { return language; }
}

/// The rows for `query`: the server, then the languages on the phone, then those to download, each by name.
export function dictationOptions(dictation: PhoneDictation, query: string): DictationOption[] {
  const wanted = query.trim().toLowerCase();
  const phone = dictation.languages
    .map(({ language, installed }): DictationOption & { kind: "phone" } => ({ kind: "phone", language, name: speechName(language), installed }))
    .filter(option => option.name.toLowerCase().includes(wanted))
    .sort((a, b) => Number(b.installed) - Number(a.installed) || a.name.localeCompare(b.name));

  return "your server".includes(wanted) ? [{ kind: "server" }, ...phone] : phone;
}

export function languageOf(option: DictationOption): SpeechLanguage | null {
  return option.kind === "server" ? null : option.language;
}

/// What the field shows.
export function dictationLabel(dictation: PhoneDictation, saving: PhoneDictationSaving): string {
  if (saving.state === "downloading") return speechName(saving.language);
  return dictation.language === null ? "Your server" : speechName(dictation.language);
}

export function dictationNote(dictation: PhoneDictation, saving: PhoneDictationSaving): string {
  if (saving.state === "downloading") return `Getting ${speechName(saving.language)} ready on this phone…`;
  if (saving.problem !== null) return saving.problem;
  return dictation.language === null
    ? "Your server writes what you dictate. This phone can do it too, without sending the sound."
    : "This phone writes what you dictate. The sound stays on it.";
}

/// Said when the phone puts a download off.
export function downloadsLater(language: SpeechLanguage): string {
  return `This phone will download ${speechName(language)} when it can. Pick it again after that.`;
}
