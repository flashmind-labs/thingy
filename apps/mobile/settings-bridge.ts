import { invoke as call } from "@tauri-apps/api/core";

const commands = {
  provider_routing: "providers",
  set_provider_routing: "set_providers",
  model_endpoints: "endpoints",
  add_secret: "add_secret",
  update_secret: "save_secret",
  delete_secret: "remove_secret",
  forget_secret_allow: "forget_secret_allow",
};
export function invoke<T>(
  command: keyof typeof commands,
  request: Record<string, unknown>,
) {
  return call<T>(commands[command], { request });
}
