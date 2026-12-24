import { useEffect, useState } from "react";
import { Button, Tooltip, TooltipTrigger } from "react-aria-components";
import { useStore } from "zustand";
import { S } from "../bar/core.ts";
import { invoke } from "../ui/tauri.ts";
import { AvatarFace } from "../ui/avatar.tsx";
import { type Bot } from "../lists/bots-state.ts";
import { chatModels, ensureChatModelsLoaded, refreshChatModels, syncProviderAuth } from "./model.ts";
import type { ModelProviderAuth, ProviderAuthStatus } from "../settings/models-state.ts";

import { Welcome as WelcomeContent, type Starter, type Suggestions } from "./welcome-content.tsx";
export type { Suggestions } from "./welcome-content.tsx";

/// A new chat's greeting: Thingy's (or a bot's) robot face and starter prompts,
/// or a quick provider setup prompt when the server has neither ChatGPT nor OpenRouter yet.
export function Welcome({ bot = null, send, suggest }: { suggest: (() => Promise<Suggestions>) | null; bot?: Bot | null; send(text: string): void }) {
  const connected = S.server && !S.signedOut;
  const providerAuth = useStore(chatModels, state => state.providerAuth);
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
      window.dispatchEvent(new CustomEvent("thingy:credits-refresh"));
    } catch (error) {
      setConnectError(String(error));
    } finally {
      setConnecting(null);
    }
  };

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

  return <WelcomeContent bot={bot} send={send} suggest={suggest} starter={starter => <StarterButton key={starter.prompt} starter={starter} send={send} />} />;
}

/// A suggestion on the start screen: a click sends its prompt. Pointing at it,
/// focusing it or right clicking it shows the whole prompt first.
function StarterButton({ starter: { title, prompt }, send }: { starter: Starter; send(text: string): void }) {
  const [shown, show] = useState(false);

  return <TooltipTrigger delay={300} isOpen={shown} onOpenChange={show}>
    <Button className="dbtn" onPress={() => send(prompt)} onContextMenu={event => { event.preventDefault(); show(true); }}>{title}</Button>
    <Tooltip className="dprompttip" placement="top" offset={8} containerPadding={12}>
      <span className="hint">Sends</span>
      <p>{prompt}</p>
    </Tooltip>
  </TooltipTrigger>;
}
