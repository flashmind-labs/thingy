import { useEffect, useState } from "react";
import { useStore } from "zustand";
import { S } from "../bar/core.ts";
import { invoke } from "../ui/tauri.ts";
import { AvatarFace } from "../ui/avatar.tsx";
import { normalizeBotColor, type Bot } from "../lists/bots-state.ts";
import { chatModels, ensureChatModelsLoaded, refreshChatModels, syncProviderAuth } from "./model.ts";
import type { ModelProviderAuth, ProviderAuthStatus } from "../settings/models-state.ts";

type Starter = { title: string; prompt: string };
type Suggestions = { personal: boolean; suggestions: Starter[] };

const STARTERS: readonly Starter[] = [
  "What can you help me with?",
  "What is on my calendar today?",
  "Do I have any important email?",
  "Remind me to call home tomorrow at 10",
].map(prompt => ({ title: prompt, prompt }));

/// A new chat's greeting: Thingy's (or a bot's) robot face and starter prompts,
/// or a quick provider setup prompt when the server has neither ChatGPT nor OpenRouter yet.
export function Welcome({ bot = null, send }: { bot?: Bot | null; send(text: string): void }) {
  const connected = S.server && !S.signedOut;
  const providerAuth = useStore(chatModels, state => state.providerAuth);
  const [starters, setStarters] = useState(STARTERS);
  const [connecting, setConnecting] = useState<ModelProviderAuth | null>(null);
  const [connectError, setConnectError] = useState<string | null>(null);

  useEffect(() => {
    if (connected) ensureChatModelsLoaded();
  }, [connected]);

  const connect = async (provider: ModelProviderAuth) => {
    if (connecting !== null) return;
    setConnecting(provider);
    setConnectError(null);
    try {
      const status = await invoke<ProviderAuthStatus>("connect_provider_auth", { provider }, 310_000);
      syncProviderAuth(status);
      refreshChatModels();
    } catch (error) {
      setConnectError(String(error));
    } finally {
      setConnecting(null);
    }
  };

  useEffect(() => {
    if (!connected || bot) {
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
  }, [connected, bot]);

  if (bot) {
    if (connected && providerAuth?.needs_setup) {
    return <div className="dwelcome" id="welcome">
      <AvatarFace mood="idle" />
      <h1>Connect a model provider</h1>
      <p>{providerAuth.can_change
        ? "Sign in with your ChatGPT plan or connect OpenRouter to start chatting."
        : "Ask the server owner to connect ChatGPT or OpenRouter in Settings > Models."}</p>
      {providerAuth.can_change && <div className="dstarters">
        <button type="button" className="dbtn" disabled={connecting !== null} onClick={() => void connect("chat_gpt")}>
          {connecting === "chat_gpt" ? "Waiting for browser…" : "Continue with ChatGPT"}
        </button>
        <button type="button" className="dbtn" disabled={connecting !== null} onClick={() => void connect("open_router")}>
          {connecting === "open_router" ? "Waiting for browser…" : "Connect with OpenRouter"}
        </button>
      </div>}
      {connectError && <p className="derr" role="alert">{connectError}</p>}
    </div>;
  }

  return <div className="dwelcome" id="welcome">
      <AvatarFace mood="idle" color={normalizeBotColor(bot.avatar_color)} />
      <h1>{bot.name}</h1>
      <p>{bot.description || "Ask me anything to get started."}</p>
    </div>;
  }

  if (connected && providerAuth?.needs_setup) {
    return <div className="dwelcome" id="welcome">
      <AvatarFace mood="idle" />
      <h1>Connect a model provider</h1>
      <p>{providerAuth.can_change
        ? "Sign in with your ChatGPT plan or connect OpenRouter to start chatting."
        : "Ask the server owner to connect ChatGPT or OpenRouter in Settings > Models."}</p>
      {providerAuth.can_change && <div className="dstarters">
        <button type="button" className="dbtn" disabled={connecting !== null} onClick={() => void connect("chat_gpt")}>
          {connecting === "chat_gpt" ? "Waiting for browser…" : "Continue with ChatGPT"}
        </button>
        <button type="button" className="dbtn" disabled={connecting !== null} onClick={() => void connect("open_router")}>
          {connecting === "open_router" ? "Waiting for browser…" : "Connect with OpenRouter"}
        </button>
      </div>}
      {connectError && <p className="derr" role="alert">{connectError}</p>}
    </div>;
  }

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
