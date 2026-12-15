// The models the assistant runs on (GetOwnerModels): what each kind of turn
// runs on, the choices Settings offers and checking an id typed in.

/// The turns a model runs (ModelUse).
export type ModelUse = "chat" | "voice";

/// The model one kind of turn runs on (ModelSetting).
export interface ModelSetting {
  /// The OpenRouter id it runs on now.
  model: string;
  /// The server's own pick, used when the owner picked none.
  default: string;
  picked: boolean;
}

/// The assistant's models, and whether this account owns it (OwnerModels).
export interface OwnerModels {
  can_change: boolean;
  chat: ModelSetting;
  voice: ModelSetting;
  /// OpenRouter ids worth trying, fastest first.
  suggested: string[];
}

export const MODEL_USES: readonly { use: ModelUse; title: string; about: string }[] = [
  { use: "chat", title: "Chat model", about: "Typed messages, routines and events" },
  { use: "voice", title: "Live and voice model", about: "Live mode and voice drive, where speed matters most" },
];

/// A row of a model picker: the server's own pick, or an OpenRouter model.
export type ModelChoice =
  | { kind: "default"; model: string }
  | { kind: "model"; model: string };

/// What the picker's select sends for the server's own pick.
export const DEFAULT_CHOICE = "";

/// The rows of `use`'s picker: the server's own first, then the suggested
/// models and a model picked by hand that is not among them.
export function modelChoices(models: OwnerModels, use: ModelUse): ModelChoice[] {
  const setting = models[use];
  const ids = [...models.suggested];
  if (setting.picked && !ids.includes(setting.model)) ids.push(setting.model);
  return [{ kind: "default", model: setting.default }, ...ids.map(model => ({ kind: "model" as const, model }))];
}

/// The select's value for `use`: the picked model, or the server's own.
export function chosen(models: OwnerModels, use: ModelUse): string {
  const setting = models[use];
  return setting.picked ? setting.model : DEFAULT_CHOICE;
}

export function choiceValue(choice: ModelChoice): string {
  return choice.kind === "default" ? DEFAULT_CHOICE : choice.model;
}

export function choiceLabel(choice: ModelChoice): string {
  return choice.kind === "default" ? `Server default (${choice.model})` : choice.model;
}

/// A model id typed in: a `vendor/model` OpenRouter id, or why it is not one.
export type TypedModel = { ok: true; id: string } | { ok: false; error: string };

export function typedModel(text: string): TypedModel {
  const id = text.trim().replace(/^openrouter:/, "");
  if (!id) return { ok: false, error: "Type an OpenRouter model id." };
  if (/\s/.test(id) || !/^[^/]+\/[^/].*$/.test(id)) return { ok: false, error: `"${id}" is not an OpenRouter id, such as vendor/model.` };
  return { ok: true, id };
}
