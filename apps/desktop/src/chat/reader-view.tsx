import { Fragment, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { Icon } from "../ui/icons.tsx";
import { invoke } from "../ui/tauri.ts";
import { linkified } from "../ui/format.ts";
import { useDialogRef } from "../ui/parts.ts";
import { fileSize } from "./media.ts";
import {
  FRAME_SANDBOX, frameDocument, offersImages, openableLink, readerDate, readFailure, shownHtml,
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

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    event.stopPropagation();
    if (event.key !== "Escape") return;
    event.preventDefault();
    onClose();
  };
  const subject = state.kind === "ready" ? state.email.subject || "(no subject)" : title;

  return <div ref={dialog} className="dover dreader" role="dialog" aria-modal="true" aria-label={subject} onKeyDown={onKeyDown}>
    <div className="vt">
      <span className="tt"><b>{subject}</b>{state.kind === "ready" && <small>{readerDate(state.email.date)}</small>}</span>
      {offersImages(state) && <button type="button" className="dbtn" onClick={() => setState(s => s.kind === "ready" ? { ...s, images: true } : s)}><Icon name="image" size={14} />Show images</button>}
      <button ref={close} type="button" className="dbtn" aria-label="Close" onClick={onClose}><Icon name="x" /></button>
    </div>
    {state.kind === "loading" && <div className="dmuted dcenter dfill" role="status">Reading the email...</div>}
    {state.kind === "failed" && <div className="dmuted dcenter dfill" role="alert">{state.message}</div>}
    {state.kind === "ready" && <ReadEmail email={state.email} images={state.images} onClose={onClose} />}
  </div>;
}

function ReadEmail({ email, images, onClose }: { email: EmailView; images: boolean; onClose(): void }) {
  const people: [string, string][] = [["From", email.from], ["To", email.to], ["Cc", email.cc]];
  const html = shownHtml(email.body, images);
  return <div className="rbody">
    <div className="kv">{people.filter(([, value]) => value).map(([label, value]) => <Fragment key={label}><span>{label}</span><span>{value}</span></Fragment>)}</div>
    {email.attachments.length > 0 && <ul className="rfiles" aria-label="Attachments">{email.attachments.map((file, index) => <li key={index} title={file.mime ?? undefined}><Icon name="save" size={12} />{file.name}{file.size ? <small>{fileSize(file.size)}</small> : null}</li>)}</ul>}
    {html === null
      ? <div className="rtext" dangerouslySetInnerHTML={{ __html: linkified(email.body.kind === "text" ? email.body.text : "") }} />
      : <EmailFrame html={html} images={images} onClose={onClose} />}
  </div>;
}

/// An HTML email in a sandboxed frame. Its links open in the browser; a
/// click anywhere else in it does nothing. Escape in it closes the reader.
function EmailFrame({ html, images, onClose }: { html: string; images: boolean; onClose(): void }) {
  const frame = useRef<HTMLIFrameElement>(null);

  useEffect(() => {
    const el = frame.current;
    if (!el) return;
    const onClick = (event: MouseEvent) => {
      const target = event.target instanceof Element ? event.target : null;
      const link = target?.closest("a[href]") ?? null;
      if (!link) return;
      event.preventDefault();
      const url = openableLink(link.getAttribute("href"));
      if (url) void invoke("open_url", { url }).catch(() => {});
    };
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      onClose();
    };
    const attach = () => {
      const doc = el.contentDocument;
      if (!doc) return;
      doc.addEventListener("click", onClick);
      doc.addEventListener("auxclick", onClick);
      doc.addEventListener("keydown", onKey);
    };
    el.addEventListener("load", attach);
    attach();
    return () => {
      el.removeEventListener("load", attach);
      el.contentDocument?.removeEventListener("click", onClick);
      el.contentDocument?.removeEventListener("auxclick", onClick);
      el.contentDocument?.removeEventListener("keydown", onKey);
    };
  }, [onClose]);

  return <iframe ref={frame} className="rframe" title="Email" sandbox={FRAME_SANDBOX} referrerPolicy="no-referrer" srcDoc={frameDocument(html, images)} />;
}
