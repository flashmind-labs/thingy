import { Fragment, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { Icon } from "../ui/icons.tsx";
import { invoke } from "../ui/tauri.ts";
import { linkified } from "../ui/format.ts";
import { useDialogRef } from "../ui/parts.ts";
import { pushLayer } from "../ui/escape.ts";
import { fileSize } from "./media.ts";
import {
  EMAIL_STYLE, emailContent, offersImages, openableLink, readerDate, readFailure, saveFailure, saveRefusal, shownHtml,
  type EmailAttachment, type EmailRef, type EmailView, type FileSave, type ReaderState,
} from "./reader-state.ts";

/// An email an approval card names, read whole over the chat: its header,
/// its body, and the files it carries by name. `title` shows while it reads.
export function Reader({ email, title, onClose }: { email: EmailRef; title: string; onClose(): void }) {
  const [state, showImages] = useEmail(email);
  const close = useRef<HTMLButtonElement>(null), dialog = useDialogRef();
  useLayoutEffect(() => { close.current?.focus(); }, []);
  // Escape closes it wherever focus is, even after a click in the email.
  useEffect(() => pushLayer(() => onClose()), [onClose]);

  // Its other keys stay out of the chat behind it.
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => event.stopPropagation();
  const subject = state.kind === "ready" ? state.email.subject || "(no subject)" : title;

  return <div ref={dialog} className="dover dreader" role="dialog" aria-modal="true" aria-label={subject} onKeyDown={onKeyDown}>
    <div className="vt">
      <span className="tt"><b>{subject}</b>{state.kind === "ready" && <small>{readerDate(state.email.date)}</small>}</span>
      {offersImages(state) && <button type="button" className="dbtn" onClick={showImages}><Icon name="image" size={14} />Show images</button>}
      <button ref={close} type="button" className="dbtn" aria-label="Close" onClick={onClose}><Icon name="x" /></button>
    </div>
    <EmailPage state={state} email={email} />
  </div>;
}

/// Reads `email` whole; the second value shows its remote pictures.
export function useEmail(email: EmailRef): [ReaderState, () => void] {
  const [state, setState] = useState<ReaderState>({ kind: "loading" });

  useEffect(() => {
    let active = true;
    invoke<EmailView>("read_email", { email })
      .then(read => { if (active) setState({ kind: "ready", email: read, images: false }); })
      .catch(error => { if (active) setState({ kind: "failed", message: readFailure(error) }); });
    return () => { active = false; };
  }, [email.app, email.id, email.account]);

  return [state, () => setState(current => current.kind === "ready" ? { ...current, images: true } : current)];
}

/// What shows under the title: the email, or how reading it goes.
export function EmailPage({ state, email }: { state: ReaderState; email: EmailRef }) {
  switch (state.kind) {
    case "loading": return <div className="dmuted dcenter dfill" role="status">Reading the email...</div>;
    case "failed": return <div className="dmuted dcenter dfill" role="alert">{state.message}</div>;
    case "ready": return <ReadEmail email={state.email} source={email} images={state.images} />;
  }
}

function ReadEmail({ email, source, images }: { email: EmailView; source: EmailRef; images: boolean }) {
  const people: [string, string][] = [["From", email.from], ["To", email.to], ["Cc", email.cc]];
  const html = shownHtml(email.body, images);
  return <div className="rbody">
    <div className="kv">{people.filter(([, value]) => value).map(([label, value]) => <Fragment key={label}><span>{label}</span><span>{value}</span></Fragment>)}</div>
    {email.attachments.length > 0 && <Attachments email={source} files={email.attachments} />}
    {html === null
      ? <div className="rtext" dangerouslySetInnerHTML={{ __html: linkified(email.body.kind === "text" ? email.body.text : "") }} />
      : <EmailHtml html={html} />}
  </div>;
}

/// The files an email carries, each a button that saves it to Downloads,
/// and what the last one did: saved, with Show in Finder, or why it failed.
function Attachments({ email, files }: { email: EmailRef; files: EmailAttachment[] }) {
  const [saves, setSaves] = useState<ReadonlyMap<number, FileSave>>(new Map());
  const [last, setLast] = useState<number | null>(null);

  const mark = (index: number, save: FileSave) => {
    setSaves(current => new Map(current).set(index, save));
    setLast(index);
  };
  const saveFile = (index: number, file: EmailAttachment) => {
    if (saves.get(index)?.kind === "saving") return;
    const refused = saveRefusal(file);
    if (refused !== null) return mark(index, { kind: "failed", message: refused });
    mark(index, { kind: "saving" });
    invoke<string>("save_email_attachment", { email, file })
      .then(path => mark(index, { kind: "saved", path }))
      .catch(error => mark(index, { kind: "failed", message: saveFailure(error) }));
  };
  const shown = last === null ? null : saves.get(last) ?? null;

  return <>
    <ul className="rfiles" aria-label="Attachments">{files.map((file, index) => {
      const save = saves.get(index) ?? { kind: "idle" };
      return <li key={index}>
        <button type="button" className={`rfile ${save.kind}`} title={file.mime ?? undefined} aria-label={`Save ${file.name} to Downloads`} aria-busy={save.kind === "saving"} onClick={() => saveFile(index, file)}>
          <Icon name={save.kind === "saved" ? "check" : "save"} size={12} />{file.name}{save.kind === "saving" ? <small>Saving...</small> : file.size ? <small>{fileSize(file.size)}</small> : null}
        </button>
      </li>;
    })}</ul>
    {shown?.kind === "saved" && <div className="rsaved" role="status"><span>Saved to Downloads</span><button type="button" className="dbtn" onClick={() => void invoke("reveal_file", { path: shown.path }).catch(() => {})}>Show in Finder</button></div>}
    {shown?.kind === "failed" && <div className="rsaved bad" role="alert">{shown.message}</div>}
  </>;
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
