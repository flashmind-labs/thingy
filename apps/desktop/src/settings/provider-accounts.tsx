import type { ModelProviderAuth, ProviderAuthStatus } from "./models-state.ts";

export function ProviderAccounts(p: {
  openUsage(url: string): void;
  status: ProviderAuthStatus;
  busy: ModelProviderAuth | null;
  error: string | null;
  connect(provider: ModelProviderAuth): void;
  disconnect(provider: ModelProviderAuth): void;
  /// Lets chat models run on OpenRouter, or keeps them off it.
  allowChat(allowed: boolean): void;
}) {
  const s = p.status;
  const chatgptLabel = [s.chatgpt_email, s.chatgpt_plan ? `${s.chatgpt_plan} plan` : null].filter(Boolean).join(" · ");

  return <>
    <h3 className="dsec-title">Model providers</h3>
    <div className="dproviders">
      <div className="dprovider" role="group" aria-label="ChatGPT plan">
        <div className="djob-text">
          <div className="djob-k">ChatGPT</div>
          <div className="djob-about">Use models included in your ChatGPT subscription</div>
          <div className="djob-h">
            {s.chatgpt_connected
              ? <>Using ChatGPT plan{chatgptLabel ? ` (${chatgptLabel})` : ""} · <button type="button" className="dlink" onClick={() => p.openUsage(s.chatgpt_usage_url)}>Manage usage</button></>
              : "Not connected"}
          </div>
        </div>
        {s.can_change && <div className="dprovider-actions">
          {s.chatgpt_connected
            ? <button type="button" className="dbtn quiet small" id="chatgpt-disconnect" disabled={p.busy !== null} onClick={() => p.disconnect("chat_gpt")}>{p.busy === "chat_gpt" ? "Disconnecting…" : "Disconnect"}</button>
            : <button type="button" className="dbtn small" id="chatgpt-connect" disabled={p.busy !== null} onClick={() => p.connect("chat_gpt")}>{p.busy === "chat_gpt" ? "Waiting for browser…" : "Continue with ChatGPT"}</button>}
        </div>}
      </div>

      <div className="dprovider" role="group" aria-label="OpenRouter">
        <div className="djob-text">
          <div className="djob-k">OpenRouter</div>
          <div className="djob-about">Access OpenRouter models, decision routing, and vector memory search</div>
          <div className="djob-h">
            {s.openrouter_connected
              ? (s.openrouter_source === "config" ? "Connected via server config" : "Connected via OAuth")
              : "Not connected"}
          </div>
        </div>
        {s.can_change && <div className="dprovider-actions">
          {s.openrouter_connected
            ? <button type="button" className="dbtn quiet small" id="openrouter-disconnect" disabled={p.busy !== null} onClick={() => p.disconnect("open_router")}>{p.busy === "open_router" ? "Disconnecting…" : "Disconnect"}</button>
            : <button type="button" className="dbtn small" id="openrouter-connect" disabled={p.busy !== null} onClick={() => p.connect("open_router")}>{p.busy === "open_router" ? "Waiting for browser…" : "Connect with OpenRouter"}</button>}
        </div>}
      </div>

      {s.can_change && s.openrouter_connected && s.openrouter_chat !== null && <div className="dtoggle">
        <span><b>Use OpenRouter for chat</b><small>{s.chatgpt_connected || !s.openrouter_chat
          ? "Off: chat runs only on your ChatGPT plan"
          : "Connect ChatGPT to turn this off"}</small></span>
        <button type="button" className="dswitch" role="switch" id="openrouter-chat" aria-label="Use OpenRouter for chat" aria-checked={s.openrouter_chat}
          disabled={p.busy !== null || (s.openrouter_chat && !s.chatgpt_connected)} onClick={() => p.allowChat(!s.openrouter_chat)} />
      </div>}

      {!s.embeddings_enabled && (s.chatgpt_connected || s.openrouter_connected) && (
        <div className="dmuted djob-note">Memory search uses keywords and recency until OpenRouter, a Google AI key or an OpenAI key is connected.</div>
      )}
      {p.error && <div className="derr djob-note" role="alert">{p.error}</div>}
    </div>
  </>;
}
