import { useEffect, useState, type ReactNode } from "react";
import { AvatarFace } from "../ui/avatar.tsx";
import { normalizeBotColor, type Bot } from "../lists/bots-state.ts";

export type Starter = { title: string; prompt: string };
export type Suggestions = { personal: boolean; suggestions: Starter[] };

const STARTERS: readonly Starter[] = [
  "What can you help me with?",
  "What is on my calendar today?",
  "Do I have any important email?",
  "Remind me to call home tomorrow at 10",
].map(prompt => ({ title: prompt, prompt }));

/// A new chat's greeting: Thingy's (or a bot's) robot face and starter prompts.
/// `starter` draws each prompt's button in place of the plain one.
export function Welcome({ bot = null, send, suggest, starter = null }: { suggest: (() => Promise<Suggestions>) | null; bot?: Bot | null; send(text: string): void; starter?: ((starter: Starter) => ReactNode) | null }) {
  const [starters, setStarters] = useState(STARTERS);

  useEffect(() => {
    if (!suggest || bot) {
      setStarters(STARTERS);
      return;
    }

    let active = true;
    const load = async () => {
      const result = await suggest().catch(() => null);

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
  }, [suggest, bot]);

  if (bot) {
    return <div className="dwelcome" id="welcome">
      <AvatarFace mood="idle" color={normalizeBotColor(bot.avatar_color)} />
      <h1>{bot.name}</h1>
      <p>{bot.description || "Ask me anything to get started."}</p>
    </div>;
  }

  return <div className="dwelcome" id="welcome">
    <AvatarFace mood="idle" />
    <h1>Hi, I am Thingy</h1>
    <p>Ask me anything, or pick one of these to start.</p>
    <div className="dstarters">
      {(suggest ? starters : STARTERS).map(item => starter ? starter(item) :
        <button type="button" className="dbtn" key={item.prompt} title={item.prompt} onClick={() => send(item.prompt)}>{item.title}</button>
      )}
    </div>
  </div>;
}
