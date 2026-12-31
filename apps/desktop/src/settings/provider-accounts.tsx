import { Fragment, useState } from "react";
import { MOBILE } from "../ui/platform.ts";
import { Logo } from "./model-badge.tsx";
import { KeyRow } from "./key-row.tsx";
import {
  canConnect,
  isDirectChatService,
  MODEL_PROVIDER_SERVICES,
  serverKeyLine,
  type DirectChatService,
  type ModelProviderAuth,
  type ModelProviderServiceMeta,
  type ProviderAuthStatus,
  type ServerServiceKey,
  type ServerServiceKeyStatus,
} from "./models-state.ts";

/// The server's key for a direct chat or media service, which its other uses share.
export interface DirectKey {
  service: ServerServiceKey;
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
  busy: ModelProviderAuth | ServerServiceKey | null;
  error: string | null;
  connect(provider: ModelProviderAuth): void;
  disconnect(provider: ModelProviderAuth): void;
  /// Lets chat models run on OpenRouter, or keeps them off it.
  allowChat(allowed: boolean): void;
  /// The same for a direct service.
  allowDirectChat(service: DirectChatService, allowed: boolean): void;
  /// Lets image or video generation run on OpenRouter (`service` is null) or a service key.
  allowMedia(service: ServerServiceKey | null, kind: "image" | "video", allowed: boolean): void;
  /// Empty unless the user may change the server's keys.
  direct: readonly DirectKey[];
}) {
  const s = p.status;
  const [expanded, setExpanded] = useState<ModelProviderAuth | null>(null);
  const chatgptLabel = [s.chatgpt_email, s.chatgpt_plan ? `${s.chatgpt_plan} plan` : null].filter(Boolean).join(" · ");

  // A server from before Grok says nothing of it.
  const hasGrok = typeof s.grok_connected === "boolean";
  // Without a plan of one's own nothing could answer with OpenRouter off.
  const needsChatGpt = !s.chatgpt_connected && !s.grok_connected && s.openrouter_chat === true;
  const openRouterSwitches = s.can_change && s.openrouter_connected ? <>
    {s.openrouter_chat !== null && (
      <ModalitySwitch provider="OpenRouter" modality="chat" label="Allow for chat" id="openrouter-chat" allowed={s.openrouter_chat}
        hint={needsChatGpt ? "Connect ChatGPT to turn this off" : null}
        disabled={p.busy !== null || needsChatGpt} toggle={() => p.allowChat(!s.openrouter_chat)} />
    )}
    {typeof s.openrouter_images === "boolean" && (
      <ModalitySwitch provider="OpenRouter" modality="images" label="Allow for images" id="openrouter-images" allowed={s.openrouter_images}
        hint={null} disabled={p.busy !== null} toggle={() => p.allowMedia(null, "image", !s.openrouter_images)} />
    )}
    {typeof s.openrouter_video === "boolean" && (
      <ModalitySwitch provider="OpenRouter" modality="video" label="Allow for video" id="openrouter-video" allowed={s.openrouter_video}
        hint={null} disabled={p.busy !== null} toggle={() => p.allowMedia(null, "video", !s.openrouter_video)} />
    )}
  </> : null;

  /// Under the sign-ins, on the desktop and the phone.
  const rest = <>
    {MODEL_PROVIDER_SERVICES.map(meta => {
      const key = p.direct.find(direct => direct.service === meta.service);
      if (!key) return null;
      return <Fragment key={meta.service}>
        <KeyRow id={`provider-${meta.service}`} name={meta.name} logo={meta.logo} label={`${meta.name} API key`} about={meta.about}
          line={serverKeyLine(key.entry)} placeholder={meta.placeholder} guide={meta.guide} configured={key.entry.configured} canChange
          busy={key.busy} locked={key.locked} save={key.save}
          footer={key.entry.configured
            ? <ServiceModalitySwitches meta={meta} status={s} idPrefix="" disabled={p.busy !== null}
                allowDirectChat={p.allowDirectChat} allowMedia={p.allowMedia} />
            : null} />
        {key.error && <div className="derr djob-note" role="alert">{key.error}</div>}
      </Fragment>;
    })}
    {!s.embeddings_enabled && (s.chatgpt_connected || s.openrouter_connected) && (
      <div className="dmuted djob-note">Memory search uses keywords and recency until OpenRouter, a Google AI key or an OpenAI key is connected.</div>
    )}
    {p.error && <div className="derr djob-note" role="alert">{p.error}</div>}
  </>;

  const grokLine = s.grok_connected ? `Using Grok subscription${s.grok_email ? ` (${s.grok_email})` : ""}` : "Not connected";
  const grokAbout = "Use models included in your Grok subscription";
  const grokButton = (quiet: string) => s.grok_connected
    ? <button type="button" className="dbtn quiet small" id="grok-disconnect" disabled={p.busy !== null} onClick={() => p.disconnect("grok")}>{p.busy === "grok" ? "Disconnecting…" : "Disconnect"}</button>
    : <button type="button" className={`dbtn small ${quiet}`} id="grok-connect" disabled={p.busy !== null} onClick={() => p.connect("grok")}>{p.busy === "grok" ? "Waiting for browser…" : "Continue with Grok"}</button>;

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

        {hasGrok && <div className="dprovider-m" role="group" aria-label="Grok subscription">
          <button type="button" className="dprovider-mhead" aria-expanded={expanded === "grok"} onClick={() => toggle("grok")}>
            <Logo logo="xai" />
            <span className="dprovider-mname">Grok</span>
            <span className={`dprovider-mpill${s.grok_connected ? " on" : ""}`}>
              <span className="dprovider-mdot" />
              {s.grok_connected ? (s.grok_email ?? "Connected") : "Not connected"}
            </span>
            <svg className={`dprovider-mchev${expanded === "grok" ? " open" : ""}`} width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round"><path d="M9 6l6 6-6 6" /></svg>
          </button>
          {expanded === "grok" && <div className="dprovider-mbody">
            <div className="djob-about">{grokAbout}</div>
            {s.grok_connected && <div className="djob-h">{grokLine}</div>}
            {canConnect(s, "grok") && <div className="dprovider-macts">{grokButton("pri")}</div>}
          </div>}
        </div>}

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
          {openRouterSwitches}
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

      {hasGrok && <div className="dprovider" role="group" aria-label="Grok subscription">
        <Logo logo="xai" />
        <div className="djob-text">
          <div className="djob-k">Grok</div>
          <div className="djob-about">{grokAbout}</div>
          <div className="djob-h">{grokLine}</div>
        </div>
        {canConnect(s, "grok") && <div className="dprovider-actions">{grokButton("")}</div>}
      </div>}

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
        {openRouterSwitches}
      </div>

      {rest}
    </div>
  </>;
}

export function ServiceModalitySwitches(p: {
  meta: ModelProviderServiceMeta;
  status: ProviderAuthStatus;
  idPrefix: string;
  disabled: boolean;
  allowDirectChat(service: DirectChatService, allowed: boolean): void;
  allowMedia(service: ServerServiceKey | null, kind: "image" | "video", allowed: boolean): void;
}) {
  const { meta, status } = p;
  const direct = isDirectChatService(meta.service) ? meta.service : null;
  const chatAllowed = meta.chat && direct !== null && Array.isArray(status.direct_chat_off)
    ? !status.direct_chat_off.includes(direct)
    : null;
  const imagesAllowed = meta.images && Array.isArray(status.images_off)
    ? !status.images_off.includes(meta.service)
    : null;
  const videoAllowed = meta.video && Array.isArray(status.video_off)
    ? !status.video_off.includes(meta.service)
    : null;

  if (chatAllowed === null && imagesAllowed === null && videoAllowed === null) return null;

  return <>
    {chatAllowed !== null && direct !== null && (
      <ModalitySwitch provider={meta.name} modality="chat" label="Allow for chat" id={`${p.idPrefix}${meta.service}-chat`}
        allowed={chatAllowed} hint={null} disabled={p.disabled} toggle={() => p.allowDirectChat(direct, !chatAllowed)} />
    )}
    {imagesAllowed !== null && (
      <ModalitySwitch provider={meta.name} modality="images" label="Allow for images" id={`${p.idPrefix}${meta.service}-images`}
        allowed={imagesAllowed} hint={null} disabled={p.disabled} toggle={() => p.allowMedia(meta.service, "image", !imagesAllowed)} />
    )}
    {videoAllowed !== null && (
      <ModalitySwitch provider={meta.name} modality="video" label="Allow for video" id={`${p.idPrefix}${meta.service}-video`}
        allowed={videoAllowed} hint={null} disabled={p.disabled} toggle={() => p.allowMedia(meta.service, "video", !videoAllowed)} />
    )}
  </>;
}

/// Under a provider: whether chat, images or video may run on it.
function ModalitySwitch(p: {
  provider: string;
  modality: "chat" | "images" | "video";
  label: string;
  id: string;
  allowed: boolean;
  hint: string | null;
  disabled: boolean;
  toggle(): void;
}) {
  return <div className="dtoggle dprovider-chat">
    <span><b>{p.label}</b>{p.hint && <small>{p.hint}</small>}</span>
    <button type="button" className="dswitch" role="switch" id={p.id} aria-label={`Allow ${p.provider} for ${p.modality}`} aria-checked={p.allowed} disabled={p.disabled} onClick={p.toggle} />
  </div>;
}
