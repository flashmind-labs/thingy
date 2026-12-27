import { invoke as call } from "@tauri-apps/api/core";

const commands = {
  provider_routing: "providers",
  set_provider_routing: "set_providers",
  model_endpoints: "endpoints",
  model_privacy: "model_privacy",
  set_model_privacy: "set_model_privacy",
  add_secret: "add_secret",
  update_secret: "save_secret",
  delete_secret: "remove_secret",
  forget_secret_allow: "forget_secret_allow",
  // The phone app has no such command yet, so a maker without a bundled logo keeps the plain mark.
  maker_icon: "maker_icon",
};
export function invoke<T>(
  command: keyof typeof commands,
  request: Record<string, unknown>,
) {
  return call<T>(commands[command], { request });
}
