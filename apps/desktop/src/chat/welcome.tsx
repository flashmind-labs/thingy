import { lazy, Suspense, useEffect, useState, type ReactNode } from "react";
import { useStore } from "zustand";
import { S } from "../bar/core.ts";
import { invoke } from "../ui/tauri.ts";
import { AvatarFace } from "../ui/avatar.tsx";
import { type Bot } from "../lists/bots-state.ts";
import { chatModels, connectProvider, ensureChatModelsLoaded } from "./model.ts";
import { firstChat, type FirstChat } from "../intro/intro-state.ts";
import { canConnect, type ModelProviderAuth } from "../settings/models-state.ts";

import { Welcome as WelcomeContent, type Starter, type Suggestions } from "./welcome-content.tsx";
export type { Suggestions } from "./welcome-content.tsx";

const StarterButton = lazy(() => import("./starter-view.tsx").then(({ StarterButton }) => ({ default: StarterButton })));

/// A new chat's greeting: Thingy's (or a bot's) robot face and starter prompts,
/// or a quick provider setup prompt when the server has neither ChatGPT nor OpenRouter yet.
export function Welcome({ bot = null, send, edit, suggest }: { suggest: (() => Promise<Suggestions>) | null; bot?: Bot | null; send(text: string): void; edit(text: string): void }) {
  const connected = S.server && !S.signedOut;
  const providerAuth = useStore(chatModels, state => state.providerAuth);
  const offer = useStore(firstChat, state => state.offer);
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
      await connectProvider(provider);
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
        ? "Sign in with your ChatGPT plan, connect OpenRouter, or link your laptop to start chatting."
        : providerAuth.can_connect_chatgpt ? "Sign in with your ChatGPT plan to start chatting."
        : "Ask the server owner to connect ChatGPT or OpenRouter in Settings > Models."}</p>
      {canConnect(providerAuth, "chat_gpt") && <div className="dstarters">
        <button type="button" className="dbtn" disabled={connecting !== null} onClick={() => void connect("chat_gpt")}>
          {connecting === "chat_gpt" ? "Waiting for browser…" : "Continue with ChatGPT"}
        </button>
        {providerAuth.can_change && <button type="button" className="dbtn" disabled={connecting !== null} onClick={() => void connect("open_router")}>
          {connecting === "open_router" ? "Waiting for browser…" : "Connect with OpenRouter"}
        </button>}
        <button type="button" className="dbtn" disabled={connecting !== null} onClick={() => void invoke("center_open", { target: "invite" }).catch(() => {})}>
          Link your laptop
        </button>
      </div>}
      {connectError && <p className="derr" role="alert">{connectError}</p>}
    </div>;
  }

  const starterButton = (starter: Starter) =>
    <Suspense key={starter.prompt} fallback={<button type="button" className="dbtn" onClick={() => send(starter.prompt)}>{starter.title}</button>}>
      <StarterButton starter={starter} send={send} edit={edit} />
    </Suspense>;

  if (offer && !bot) return <FirstWelcome offer={offer} starter={starterButton} />;

  return <WelcomeContent bot={bot} send={send} suggest={suggest} starter={starterButton} />;
}

/// The greeting of the first chat after the introduction: Thingy asks what to remember. Later
/// chats greet as usual.
function FirstWelcome({ offer, starter }: { offer: FirstChat; starter: (starter: Starter) => ReactNode }) {
  return <div className="dwelcome" id="welcome">
    <AvatarFace mood="idle" />
    <h1>All set</h1>
    <p>{offer.apps.length ? `I can use ${new Intl.ListFormat("en").format(offer.apps)} now. ` : ""}Tell me something worth remembering: what you do, who matters to you, how you like answers. Or start with one of these.</p>
    <div className="dstarters">{offer.prompts.map(prompt => starter({ title: prompt, prompt }))}</div>
  </div>;
}
