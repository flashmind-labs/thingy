import { invoke as call } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";

export async function invoke(cmd: string, args: Record<string, unknown>) {
  if (cmd === "query_dashboard_tool") return call<string>(cmd, args);
  if (
    cmd === "open_url" &&
    typeof args.url === "string" &&
    /^https?:\/\//i.test(args.url)
  )
    return openUrl(args.url);
  throw Error("Unsupported card action");
}
