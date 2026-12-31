import { Fragment, useState } from "react";
import { MOBILE } from "../ui/platform.ts";
import { Logo } from "./model-badge.tsx";
import { KeyRow } from "./key-row.tsx";
import { canConnect, DIRECT_CHAT_SERVICES, serverKeyLine, type DirectChatService, type ModelProviderAuth, type ProviderAuthStatus, type ServerServiceKeyStatus } from "./models-state.ts";

/// The server's key for a direct chat service, which its other uses share.
export interface DirectKey {
  service: DirectChatService;
  entry: ServerServiceKeyStatus;
  /// It is being saved or removed.
  busy: boolean;
  /// A server key is, so no other change starts.
  locked: boolean;
  error: string | null;
  save(apiKey: string | null): Promise<boolean>;
}

export function ProviderAccounts(p: {
  openUsage(url: string): void;
  status: ProviderAuthStatus;
  busy: ModelProviderAuth | DirectChatService | null;
  error: string | null;
  connect(provider: ModelProviderAuth): void;
  disconnect(provider: ModelProviderAuth): void;
  /// Lets chat models run on OpenRouter, or keeps them off it.
  allowChat(allowed: boolean): void;
  /// The same for a direct service.
  allowDirectChat(service: DirectChatService, allowed: boolean): void;
  /// Empty unless the user may change the server's keys.
  direct: readonly DirectKey[];
}) {
  const s = p.status;
  const [expanded, setExpanded] = useState<ModelProviderAuth | null>(null);
  const chatgptLabel = [s.chatgpt_email, s.chatgpt_plan ? `${s.chatgpt_plan} plan` : null].filter(Boolean).join(" · ");

  // Without ChatGPT nothing could answer with OpenRouter off.
  const needsChatGpt = !s.chatgpt_connected && s.openrouter_chat === true;
  const openRouterSwitch = s.can_change && s.openrouter_connected && s.openrouter_chat !== null
    ? <ChatSwitch provider="OpenRouter" id="openrouter-chat" allowed={s.openrouter_chat} hint={needsChatGpt ? "Connect ChatGPT to turn this off" : null}
      disabled={p.busy !== null || needsChatGpt} toggle={() => p.allowChat(!s.openrouter_chat)} />
    : null;

  /// Under the sign-ins, on the desktop and the phone.
  const rest = <>
    {DIRECT_CHAT_SERVICES.map(({ service, name, about }) => {
      const key = p.direct.find(direct => direct.service === service);
      if (!key) return null;
      const allowed = s.direct_chat_off && !s.direct_chat_off.includes(service);
      return <Fragment key={service}>
        <KeyRow id={`provider-${service}`} name={name} logo={service} label={`${name} API key`} about={about}
          line={serverKeyLine(key.entry)} placeholder={`${name} API key`} guide={null} configured={key.entry.configured} canChange
          busy={key.busy} locked={key.locked} save={key.save}
          footer={key.entry.configured && allowed !== null
            ? <ChatSwitch provider={name} id={`${service}-chat`} allowed={allowed} hint={null} disabled={p.busy !== null} toggle={() => p.allowDirectChat(service, !allowed)} />
            : null} />
        {key.error && <div className="derr djob-note" role="alert">{key.error}</div>}
      </Fragment>;
    })}
    {!s.embeddings_enabled && (s.chatgpt_connected || s.openrouter_connected) && (
      <div className="dmuted djob-note">Memory search uses keywords and recency until OpenRouter, a Google AI key or an OpenAI key is connected.</div>
    )}
    {p.error && <div className="derr djob-note" role="alert">{p.error}</div>}
  </>;

  if (MOBILE) {
    const toggle = (id: ModelProviderAuth) => setExpanded(cur => cur === id ? null : id);
    return <>
      <h3 className="dsec-title">Model providers</h3>
      <div className="dproviders">
        <div className="dprovider-m" role="group" aria-label="ChatGPT plan">
          <button type="button" className="dprovider-mhead" aria-expanded={expanded === "chat_gpt"} onClick={() => toggle("chat_gpt")}>
            <Logo logo="openai" />
            <span className="dprovider-mname">ChatGPT</span>
            <span className={`dprovider-mpill${s.chatgpt_connected ? " on" : ""}`}>
              <span className="dprovider-mdot" />
              {s.chatgpt_connected ? (s.chatgpt_email ?? "Connected") : "Not connected"}
            </span>
            <svg className={`dprovider-mchev${expanded === "chat_gpt" ? " open" : ""}`} width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round"><path d="M9 6l6 6-6 6" /></svg>
          </button>
          {expanded === "chat_gpt" && <div className="dprovider-mbody">
            <div className="djob-about">Use models included in your ChatGPT subscription</div>
            {s.chatgpt_connected && <div className="djob-h">
              Using ChatGPT plan{chatgptLabel ? ` (${chatgptLabel})` : ""} · <button type="button" className="dlink" onClick={() => p.openUsage(s.chatgpt_usage_url)}>Manage usage</button>
            </div>}
            {canConnect(s, "chat_gpt") && <div className="dprovider-macts">
              {s.chatgpt_connected
                ? <button type="button" className="dbtn quiet small" id="chatgpt-disconnect" disabled={p.busy !== null} onClick={() => p.disconnect("chat_gpt")}>{p.busy === "chat_gpt" ? "Disconnecting…" : "Disconnect"}</button>
                : <button type="button" className="dbtn pri small" id="chatgpt-connect" disabled={p.busy !== null} onClick={() => p.connect("chat_gpt")}>{p.busy === "chat_gpt" ? "Waiting for browser…" : "Continue with ChatGPT"}</button>}
            </div>}
          </div>}
        </div>

        <div className="dprovider-m" role="group" aria-label="OpenRouter">
          <button type="button" className="dprovider-mhead" aria-expanded={expanded === "open_router"} onClick={() => toggle("open_router")}>
            <Logo logo="openrouter" />
            <span className="dprovider-mname">OpenRouter</span>
            <span className={`dprovider-mpill${s.openrouter_connected ? " on" : ""}`}>
              <span className="dprovider-mdot" />
              {s.openrouter_connected ? "Connected" : "Not connected"}
            </span>
            <svg className={`dprovider-mchev${expanded === "open_router" ? " open" : ""}`} width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round"><path d="M9 6l6 6-6 6" /></svg>
          </button>
          {expanded === "open_router" && <div className="dprovider-mbody">
            <div className="djob-about">Access OpenRouter models, decision routing, and vector memory search</div>
            {s.openrouter_connected && <div className="djob-h">
              {s.openrouter_source === "config" ? "Connected via server config" : "Connected via OAuth"}
            </div>}
            {canConnect(s, "open_router") && <div className="dprovider-macts">
              {s.openrouter_connected
                ? <button type="button" className="dbtn quiet small" id="openrouter-disconnect" disabled={p.busy !== null} onClick={() => p.disconnect("open_router")}>{p.busy === "open_router" ? "Disconnecting…" : "Disconnect"}</button>
                : <button type="button" className="dbtn pri small" id="openrouter-connect" disabled={p.busy !== null} onClick={() => p.connect("open_router")}>{p.busy === "open_router" ? "Waiting for browser…" : "Connect with OpenRouter"}</button>}
            </div>}
          </div>}
          {openRouterSwitch}
        </div>

        {rest}
      </div>
    </>;
  }

  return <>
    <h3 className="dsec-title">Model providers</h3>
    <div className="dproviders">
      <div className="dprovider" role="group" aria-label="ChatGPT plan">
        <Logo logo="openai" />
        <div className="djob-text">
          <div className="djob-k">ChatGPT</div>
          <div className="djob-about">Use models included in your ChatGPT subscription</div>
          <div className="djob-h">
            {s.chatgpt_connected
              ? <>Using ChatGPT plan{chatgptLabel ? ` (${chatgptLabel})` : ""} · <button type="button" className="dlink" onClick={() => p.openUsage(s.chatgpt_usage_url)}>Manage usage</button></>
              : "Not connected"}
          </div>
        </div>
        {canConnect(s, "chat_gpt") && <div className="dprovider-actions">
          {s.chatgpt_connected
            ? <button type="button" className="dbtn quiet small" id="chatgpt-disconnect" disabled={p.busy !== null} onClick={() => p.disconnect("chat_gpt")}>{p.busy === "chat_gpt" ? "Disconnecting…" : "Disconnect"}</button>
            : <button type="button" className="dbtn small" id="chatgpt-connect" disabled={p.busy !== null} onClick={() => p.connect("chat_gpt")}>{p.busy === "chat_gpt" ? "Waiting for browser…" : "Continue with ChatGPT"}</button>}
        </div>}
      </div>

      <div className="dprovider" role="group" aria-label="OpenRouter">
        <Logo logo="openrouter" />
        <div className="djob-text">
          <div className="djob-k">OpenRouter</div>
          <div className="djob-about">Access OpenRouter models, decision routing, and vector memory search</div>
          <div className="djob-h">
            {s.openrouter_connected
              ? (s.openrouter_source === "config" ? "Connected via server config" : "Connected via OAuth")
              : "Not connected"}
          </div>
        </div>
        {canConnect(s, "open_router") && <div className="dprovider-actions">
          {s.openrouter_connected
            ? <button type="button" className="dbtn quiet small" id="openrouter-disconnect" disabled={p.busy !== null} onClick={() => p.disconnect("open_router")}>{p.busy === "open_router" ? "Disconnecting…" : "Disconnect"}</button>
            : <button type="button" className="dbtn small" id="openrouter-connect" disabled={p.busy !== null} onClick={() => p.connect("open_router")}>{p.busy === "open_router" ? "Waiting for browser…" : "Connect with OpenRouter"}</button>}
        </div>}
        {openRouterSwitch}
      </div>

      {rest}
    </div>
  </>;
}

/// Under a provider: whether chats may run on it.
function ChatSwitch(p: { provider: string; id: string; allowed: boolean; hint: string | null; disabled: boolean; toggle(): void }) {
  return <div className="dtoggle dprovider-chat">
    <span><b>Allow for chat</b>{p.hint && <small>{p.hint}</small>}</span>
    <button type="button" className="dswitch" role="switch" id={p.id} aria-label={`Allow ${p.provider} for chat`} aria-checked={p.allowed} disabled={p.disabled} onClick={p.toggle} />
  </div>;
}
