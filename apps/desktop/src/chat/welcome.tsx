import { useEffect, useState } from "react";
import { S } from "../bar/core.ts";
import { invoke } from "../ui/tauri.ts";
import { AvatarFace } from "../ui/avatar.tsx";

type Starter = { title: string; prompt: string };
type Suggestions = { personal: boolean; suggestions: Starter[] };

const STARTERS: readonly Starter[] = [
  "What can you help me with?",
  "What is on my calendar today?",
  "Do I have any important email?",
  "Remind me to call home tomorrow at 10",
].map(prompt => ({ title: prompt, prompt }));

/// A new chat's greeting: Thingy's face and a few things to ask.
export function Welcome({ send }: { send(text: string): void }) {
  const connected = S.server && !S.signedOut;
  const [starters, setStarters] = useState(STARTERS);

  useEffect(() => {
    if (!connected) {
      setStarters(STARTERS);
      return;
    }

    let active = true;
    const load = async () => {
      const result = await invoke<Suggestions>("suggest_prompts", {}, 35000).catch(() => null);

      if (!active) return;

      const personal = result?.personal ? result.suggestions : [];
      setStarters([...personal, ...STARTERS].slice(0, STARTERS.length));
    };

    void load();
    const timer = window.setInterval(load, 30 * 60 * 1000);

    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, [connected]);

  return <div className="dwelcome" id="welcome">
    <AvatarFace mood="idle" />
    <h1>Hi, I am Thingy</h1>
    <p>Ask me anything, or pick one of these to start.</p>
    <div className="dstarters">
      {(connected ? starters : STARTERS).map(({ title, prompt }) =>
        <button type="button" className="dbtn" key={prompt} title={prompt} onClick={() => send(prompt)}>{title}</button>
      )}
    </div>
  </div>;
}
