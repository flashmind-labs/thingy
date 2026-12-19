import { Fragment, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { Icon } from "../ui/icons.tsx";
import { invoke } from "../ui/tauri.ts";
import { linkified } from "../ui/format.ts";
import { useDialogRef } from "../ui/parts.ts";
import { pushLayer } from "../ui/escape.ts";
import { fileSize } from "./media.ts";
import {
  EMAIL_STYLE, emailContent, offersImages, openableLink, readerDate, readFailure, shownHtml,
  type EmailRef, type EmailView, type ReaderState,
} from "./reader-state.ts";

/// An email an approval card names, read whole over the chat: its header,
/// its body, and the files it carries by name. `title` shows while it reads.
export function Reader({ email, title, onClose }: { email: EmailRef; title: string; onClose(): void }) {
  const [state, setState] = useState<ReaderState>({ kind: "loading" });
  const close = useRef<HTMLButtonElement>(null), dialog = useDialogRef();

  useEffect(() => {
    let active = true;
    invoke<EmailView>("read_email", { email })
      .then(read => { if (active) setState({ kind: "ready", email: read, images: false }); })
      .catch(error => { if (active) setState({ kind: "failed", message: readFailure(error) }); });
    return () => { active = false; };
  }, [email.app, email.id, email.account]);
  useLayoutEffect(() => { close.current?.focus(); }, []);
  // Escape closes it wherever focus is, even after a click in the email.
  useEffect(() => pushLayer(() => onClose()), [onClose]);

  // Its other keys stay out of the chat behind it.
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => event.stopPropagation();
  const subject = state.kind === "ready" ? state.email.subject || "(no subject)" : title;

  return <div ref={dialog} className="dover dreader" role="dialog" aria-modal="true" aria-label={subject} onKeyDown={onKeyDown}>
    <div className="vt">
      <span className="tt"><b>{subject}</b>{state.kind === "ready" && <small>{readerDate(state.email.date)}</small>}</span>
      {offersImages(state) && <button type="button" className="dbtn" onClick={() => setState(s => s.kind === "ready" ? { ...s, images: true } : s)}><Icon name="image" size={14} />Show images</button>}
      <button ref={close} type="button" className="dbtn" aria-label="Close" onClick={onClose}><Icon name="x" /></button>
    </div>
    {state.kind === "loading" && <div className="dmuted dcenter dfill" role="status">Reading the email...</div>}
    {state.kind === "failed" && <div className="dmuted dcenter dfill" role="alert">{state.message}</div>}
    {state.kind === "ready" && <ReadEmail email={state.email} images={state.images} />}
  </div>;
}

function ReadEmail({ email, images }: { email: EmailView; images: boolean }) {
  const people: [string, string][] = [["From", email.from], ["To", email.to], ["Cc", email.cc]];
  const html = shownHtml(email.body, images);
  return <div className="rbody">
    <div className="kv">{people.filter(([, value]) => value).map(([label, value]) => <Fragment key={label}><span>{label}</span><span>{value}</span></Fragment>)}</div>
    {email.attachments.length > 0 && <ul className="rfiles" aria-label="Attachments">{email.attachments.map((file, index) => <li key={index} title={file.mime ?? undefined}><Icon name="save" size={12} />{file.name}{file.size ? <small>{fileSize(file.size)}</small> : null}</li>)}</ul>}
    {html === null
      ? <div className="rtext" dangerouslySetInnerHTML={{ __html: linkified(email.body.kind === "text" ? email.body.text : "") }} />
      : <EmailHtml html={html} />}
  </div>;
}

/// An HTML email in a shadow root of the reader, so its CSS and the app's
/// stay apart. Its links open in the browser; a click anywhere else in it
/// does nothing.
///
/// A frame showed blank in the Mac app, so the email lives in the page:
/// the core already cleaned it, `emailContent` parses it where nothing
/// runs, and its CSS goes in through the CSSOM, which the page's policy
/// allows where it refuses inline `style`.
function EmailHtml({ html }: { html: string }) {
  const host = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    const el = host.current;
    if (!el) return;
    const root = el.shadowRoot ?? el.attachShadow({ mode: "open" });
    const content = emailContent(html);
    const mail = document.createElement("div");
    mail.className = "mail";
    mail.append(...content.nodes);
    root.replaceChildren(mail);
    // Shared sheets came to WebKit with macOS 13.3; before it the email
    // shows with its own inline styles only, as the policy refuses `<style>`.
    if (SHARED_SHEETS) root.adoptedStyleSheets = [sheet(EMAIL_STYLE), sheet(content.css)];
    for (const { element, css } of content.inline) element.style.cssText = css;
  }, [html]);

  useEffect(() => {
    const root = host.current?.shadowRoot;
    if (!root) return;
    const onClick = (event: Event) => {
      const target = event.target instanceof Element ? event.target : null;
      const link = target?.closest("a[href]") ?? null;
      if (!link) return;
      event.preventDefault();
      const url = openableLink(link.getAttribute("href"));
      if (url) void invoke("open_url", { url }).catch(() => {});
    };
    root.addEventListener("click", onClick);
    root.addEventListener("auxclick", onClick);
    return () => {
      root.removeEventListener("click", onClick);
      root.removeEventListener("auxclick", onClick);
    };
  }, []);

  return <div ref={host} className="rframe" role="document" aria-label="Email" />;
}

/// Whether this web view can share style sheets with a shadow root.
const SHARED_SHEETS = typeof CSSStyleSheet === "function" && "replaceSync" in CSSStyleSheet.prototype
  && typeof ShadowRoot === "function" && "adoptedStyleSheets" in ShadowRoot.prototype;

/// A style sheet built from `css`; `@import` rules in it are ignored.
function sheet(css: string): CSSStyleSheet {
  const built = new CSSStyleSheet();
  built.replaceSync(css);
  return built;
}
