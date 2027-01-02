import { useEffect, useState } from "react";
import { Channel, invoke } from "../ui/tauri.ts";
import { useReconnecting } from "../ui/server-connection.tsx";

interface RunningCommands { commands: string[] }

/// Says that commands of chat `session` still run after their tool call,
/// until the last of them ends. The server sends each change.
export function RunningCommandsLine({ session }: { session: string }) {
  const [commands, setCommands] = useState<readonly string[]>([]);
  // The stream ends with the connection, so it opens again once that is back.
  const reconnecting = useReconnecting();
  useEffect(() => {
    if (reconnecting) return;
    let shown = true;
    const channel = new Channel<RunningCommands>();
    channel.onmessage = running => { if (shown) setCommands(running.commands); };
    invoke("watch_commands", { id: session, onEvent: channel }).catch((error: unknown) => console.warn("watch_commands", error));
    return () => {
      shown = false;
      invoke("stop_watching_commands").catch((error: unknown) => console.warn("stop_watching_commands", error));
    };
  }, [session, reconnecting]);

  if (!commands.length) return null;

  const count = commands.length === 1 ? "1 command" : `${commands.length} commands`;
  return <div className="drunning" id="runningCommands" role="status" title={commands.join("\n")}><span className="dspin" /><span>{count} still running</span><code>{commands[commands.length - 1]}</code></div>;
}
