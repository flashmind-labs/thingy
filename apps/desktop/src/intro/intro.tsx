// The introduction over the window: it opens once the app a new user set up is connected, and
// leaves for the first chat.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { createStore, useStore } from "zustand";
import { changeListeners } from "../bar/core.ts";
import type { PhoneInvite } from "../bar/link.ts";
import { allowPermission } from "../center/mac-access.tsx";
import { NONE, permissionName, readGranted, type Granted, type Permission } from "../center/mac-access-state.ts";
import { appLogo } from "../chat/approvals.ts";
import { chatModels, connectProvider, syncProviderAuth } from "../chat/model.ts";
import { A, cancelTelegramLogin, changeTelegramLogin, connectAppBySlug, loadApps, stopAppSignIn, submitTelegramLogin, watchApps, type App } from "../settings/apps.ts";
import { TelegramLoginForm } from "../settings/apps-list-view.tsx";
import { withGroup, type MacAccess, type MacGroup } from "../settings/mac-settings-state.ts";
import { canConnect, type ModelProviderAuth, type ProviderAuthStatus } from "../settings/models-state.ts";
import type { MacSettings } from "../settings/settings.ts";
import { AvatarFace } from "../ui/avatar.tsx";
import { createDocumentView } from "../ui/document-root.tsx";
import { ICONS } from "../ui/icons.tsx";
import { useDialogRef, useLayer } from "../ui/parts.ts";
import { MOBILE, OWN_TITLE_BAR, WINDOWS } from "../ui/platform.ts";
import { invoke } from "../ui/tauri.ts";
import { EXAMPLES, firstChat, firstChatFor, firstStep, keepProgress, permissionsFor, readProgress, stepsFor, type ExampleApp, type IntroStep } from "./intro-state.ts";

type Intro =
  | { kind: "closed" }
  /// Connected, reading what this app and its server still need.
  | { kind: "loading" }
  | { kind: "open"; steps: IntroStep[]; step: IntroStep; access: MacAccess | null };

const intro = createStore<{ now: Intro }>(() => ({ now: { kind: "closed" } }));
const show = (now: Intro) => intro.setState({ now });
let host: HTMLElement | null = null;
let whenDone: () => void = () => {};

// The first chat has begun: the next new chat greets as usual.
changeListeners.push(now => { if (now.session !== null) firstChat.setState({ offer: null }); });

/// Tells the window when the introduction is over.
export function onIntroduced(done: () => void) {
  whenDone = done;
}

/// This app has no assistant yet, so its user is introduced once it has one.
export function introduceOnceConnected() {
  if (!MOBILE && readProgress().kind === "none") keepProgress({ kind: "waiting" });
}

/// Starts the introduction, or goes on where it stopped, when one is due.
export async function continueIntro() {
  const progress = readProgress();
  if (progress.kind === "none" || intro.getState().now.kind !== "closed") return;
  mount();
  holdWindow(true);
  show({ kind: "loading" });

  const [auth, apps, settings] = await Promise.all([
    invoke<ProviderAuthStatus | null>("provider_auth").catch(() => null),
    invoke<App[] | null>("list_apps").catch(() => null),
    invoke<MacSettings | null>("settings").catch(() => null),
  ]);
  if (auth) syncProviderAuth(auth);
  if (apps) A.apps = apps;

  const steps = stepsFor({
    model: auth !== null && auth.needs_setup && canConnect(auth, "chat_gpt"),
    apps: offered(apps).length > 0,
    mac: settings?.mac === true,
    shortcut: WINDOWS || !OWN_TITLE_BAR,
  });
  const step = firstStep(steps, progress);
  if (step === null) return finish();
  show({ kind: "open", steps, step, access: settings?.mac_access ?? null });
}

function mount() {
  if (host) return;
  host = document.createElement("div");
  document.body.append(host);
  window.addEventListener("keydown", keepKeys, true);
  createDocumentView(host).render(<IntroWindow />);
}

/// Whether the window behind stays out of reach of the pointer and focus.
function holdWindow(held: boolean) {
  for (const other of document.body.children) if (other !== host && other instanceof HTMLElement) other.inert = held;
}

/// Keeps the window's shortcuts from acting behind the introduction, which reads Option and Escape.
function keepKeys(event: KeyboardEvent) {
  if (intro.getState().now.kind === "closed" || event.key === "Alt" || event.key === "Escape") return;
  if (!(event.target instanceof Node && host?.contains(event.target)) || event.metaKey || event.ctrlKey) event.stopImmediatePropagation();
}

/// Moves `by` steps; past the last one the first chat opens.
function move(by: 1 | -1) {
  const { now } = intro.getState();
  if (now.kind !== "open") return;
  const step = now.steps[now.steps.indexOf(now.step) + by];

  if (step) {
    keepProgress({ kind: "at", step });
    show({ ...now, step });
  } else if (by === 1) finish();
}

function finish() {
  const { now } = intro.getState();
  const connected = offered(A.apps).filter(({ app }) => app.connected).map(({ example }) => example);
  const commands = now.kind === "open" && now.steps.includes("mac") && now.access?.commands === true;
  firstChat.setState({ offer: firstChatFor(connected, commands) });
  keepProgress({ kind: "none" });
  show({ kind: "closed" });
  holdWindow(false);
  whenDone();
}

/// The apps the introduction offers, of those the server can connect.
function offered(apps: App[] | null): { app: App; example: ExampleApp }[] {
  return EXAMPLES.flatMap(example => {
    const app = apps?.find(each => each.slug === example.slug);
    return app && (app.configured || app.connected) ? [{ app, example }] : [];
  });
}

// ---------- The window ----------

function IntroWindow() {
  const now = useStore(intro, state => state.now);

  switch (now.kind) {
    case "closed": return null;
    case "loading": return <div className="dintro loading" role="status" aria-label="Getting ready"><AvatarFace mood="thinking" /></div>;
    case "open": switch (now.step) {
      case "model": return <ModelStep key="model" />;
      case "apps": return <AppsStep key="apps" />;
      case "mac": return <MacStep key="mac" access={now.access ?? { commands: false, screen: false }} />;
      case "shortcut": return <ShortcutStep key="shortcut" />;
    }
  }
}

interface StepProps {
  title: string; text: string; children: ReactNode; preview: ReactNode;
  /// Leaves the step undone; null once something in it is done.
  skip: string | null;
  next: string;
  /// Escape's own use in the step; false when it had none, so it goes back.
  escape: (() => boolean) | null;
}

/// A step: what the user chooses, beside what it lets Thingy do.
function Step({ title, text, children, preview, skip, next, escape }: StepProps) {
  const now = useStore(intro, state => state.now);
  const heading = useRef<HTMLHeadingElement>(null);
  const dialog = useDialogRef<HTMLDivElement>();
  useLayer(true, () => { if (!escape?.()) move(-1); });
  useEffect(() => heading.current?.focus({ preventScroll: true }), []);
  if (now.kind !== "open") return null;
  const at = now.steps.indexOf(now.step);

  return <div className="dintro" role="dialog" aria-modal="true" aria-label={title} ref={dialog}>
    <section className="din-left" data-tauri-drag-region="">
      <div className="din-track" role="img" aria-label={`Step ${at + 1} of ${now.steps.length}`}>{now.steps.map((step, index) => <i key={step} className={index <= at ? "on" : ""} />)}</div>
      <div className="din-body"><h1 ref={heading} tabIndex={-1}>{title}</h1><p>{text}</p>{children}</div>
      <div className="din-foot">
        {at > 0 && <button type="button" className="dbtn quiet" onClick={() => move(-1)}>Back</button>}
        <span className="din-gap" />
        {skip !== null && <button type="button" className="dbtn quiet" onClick={() => move(1)}>{skip}</button>}
        <button type="button" className="dbtn pri" disabled={skip !== null} onClick={() => move(1)}>{next}</button>
      </div>
    </section>
    <aside className="din-right" aria-label="Example" aria-live="polite">{preview}</aside>
  </div>;
}

function Row({ name, what, icon = null, children }: { name: string; what: string; icon?: ReactNode; children: ReactNode }) {
  return <div className="din-row">{icon}<span className="din-text"><b>{name}</b><small>{what}</small></span>{children}</div>;
}

const Done = ({ children }: { children: string }) => <span className="din-done">{ICONS.check}{children}</span>;
const Asked = ({ children }: { children: string }) => <div className="ask">{children}</div>;

function Said({ children, thinking = false, unable = false }: { children: ReactNode; thinking?: boolean; unable?: boolean }) {
  return <div className={unable ? "din-said unable" : "din-said"}><AvatarFace mood={thinking ? "thinking" : "idle"} still /><div>{children}</div></div>;
}

// ---------- Model ----------

/// How often an open step looks again for what is finished somewhere else.
const POLL_MS = 1500;

function ModelStep() {
  const auth = useStore(chatModels, state => state.providerAuth);
  const [busy, setBusy] = useState<ModelProviderAuth | "invite" | null>(null);
  const [error, setError] = useState("");
  const [invite, setInvite] = useState<PhoneInvite | null>(null);
  const chatGpt = auth?.chatgpt_connected ?? false, openRouter = auth?.openrouter_connected ?? false;
  const ready = auth !== null && !auth.needs_setup;

  // The other computer signs in on its own, so look for it while its code shows.
  useEffect(() => {
    if (!invite || ready) return;
    const timer = window.setInterval(() => void invoke<ProviderAuthStatus | null>("provider_auth").then(status => { if (status) syncProviderAuth(status); }).catch(() => {}), POLL_MS);
    return () => window.clearInterval(timer);
  }, [invite, ready]);

  const run = async (what: ModelProviderAuth | "invite", action: () => Promise<void>) => {
    setBusy(what);
    setError("");
    try { await action(); } catch (reason) { setError(String(reason)); } finally { setBusy(null); }
  };
  const provider = (name: string, what: string, id: ModelProviderAuth, label: string, connected: boolean) => <Row name={name} what={what}>
    {connected ? <Done>Connected</Done> : <button type="button" className="dbtn" aria-label={`${label} ${name}`} disabled={busy !== null} onClick={() => void run(id, () => connectProvider(id))}>{busy === id ? "Waiting for browser…" : label}</button>}
  </Row>;

  return <Step title="Give Thingy a brain" text="Thingy thinks with a model you choose. The sign-in stays on your server, and you can change it later in Settings."
    skip={ready ? null : "Set up later"} next="Continue" escape={null}
    preview={invite && !ready
      ? <div className="din-invite"><p>In Thingy on the other computer, scan this code or type it, then connect a model there.</p><div className="qr" dangerouslySetInnerHTML={{ __html: invite.qr_svg }} /><code>{invite.code}</code></div>
      : <><Asked>Can you hear me?</Asked>{ready ? <Said>Loud and clear.</Said> : <Said unable thinking={busy !== null}>{busy !== null ? "Waiting for you to sign in…" : "Not yet. I need a model first."}</Said>}</>}>
    <div className="din-rows">
      {provider("ChatGPT", "Use the plan you already pay for", "chat_gpt", "Sign in", chatGpt)}
      {auth !== null && canConnect(auth, "open_router") && provider("OpenRouter", "Many models, pay for what you use", "open_router", "Connect", openRouter)}
      {!ready && <Row name="Another computer" what="Link it, then sign in to a model there"><button type="button" className="dbtn" disabled={busy !== null} onClick={() => void run("invite", async () => setInvite(await invoke<PhoneInvite>("invite_phone")))}>{invite ? "New code" : "Link"}</button></Row>}
    </div>
    {error && <p className="derr" role="alert">{error}</p>}
  </Step>;
}

// ---------- Apps ----------

function AppsStep() {
  const [, redraw] = useState(0);
  const [picked, pick] = useState<string | null>(null);
  const [answer, setAnswer] = useState<"allow" | "deny" | null>(null);
  useEffect(() => {
    const unwatch = watchApps(() => redraw(count => count + 1));
    void loadApps();
    return () => { stopAppSignIn(); unwatch(); };
  }, []);

  const rows = offered(A.apps), connected = rows.filter(({ app }) => app.connected);
  const example = (rows.find(({ app }) => app.slug === picked) ?? connected[0] ?? rows[0])?.example ?? EXAMPLES[0];
  const connect = (slug: string) => { pick(slug); setAnswer(null); connectAppBySlug(slug); };

  return <Step title="Connect what you use" text="Thingy reads freely and asks before it sends, changes or deletes anything. Try the example."
    skip={connected.length ? null : "Connect later"} next="Continue"
    escape={() => { if (!A.telegramLogin) return false; cancelTelegramLogin(); return true; }}
    preview={example && <ApprovalExample example={example} answer={answer} setAnswer={setAnswer} />}>
    <div className="din-rows">{rows.map(({ app, example: { what } }) => <Row key={app.slug} name={app.name} what={what} icon={<Logo app={app} />}>
      {app.connected ? <Done>Connected</Done>
        : A.connecting === app.slug ? <button type="button" className="dbtn quiet" onClick={stopAppSignIn}>Cancel</button>
        : <button type="button" className="dbtn" aria-label={`Connect ${app.name}`} disabled={A.connecting !== null} onClick={() => connect(app.slug)}>Connect</button>}
    </Row>)}</div>
    {A.telegramLogin && <TelegramLoginForm login={A.telegramLogin} change={changeTelegramLogin} submit={() => void submitTelegramLogin(null)} cancel={cancelTelegramLogin} />}
    {(A.connectError || A.error) && <p className="derr" role="alert">{A.connectError?.message ?? A.error}</p>}
    <p className="din-note">More apps are in Settings, under Apps.</p>
  </Step>;
}

function Logo({ app }: { app: App }) {
  const [failed, setFailed] = useState(false), url = appLogo(app);
  return url && !failed ? <span className="dapp logo"><img src={url} alt="" onError={() => setFailed(true)} /></span> : <span className="dapp" aria-hidden="true">{app.name.replace("Google ", "").slice(0, 1)}</span>;
}

function ApprovalExample({ example, answer, setAnswer }: { example: ExampleApp; answer: "allow" | "deny" | null; setAnswer(answer: "allow" | "deny"): void }) {
  return <><Asked>{example.ask}</Asked><Said>
    <span>{example.found}</span>
    <div className="din-card"><b>{example.title}</b>
      <dl>{example.fields.map(([name, value]) => <div key={name}><dt>{name}</dt><dd>{value}</dd></div>)}</dl>
      <div className="din-acts">{answer === "allow" ? <Done>Allowed once</Done>
        : answer === "deny" ? <span className="dmuted">Denied. Nothing was changed.</span>
        : <><button type="button" className="dbtn pri" onClick={() => setAnswer("allow")}>Allow</button><button type="button" className="dbtn" onClick={() => setAnswer("deny")}>Deny</button></>}</div>
    </div>
    {answer === "allow" && <span>{example.done}</span>}
  </Said></>;
}

// ---------- This Mac ----------

const PURPOSE: Record<Permission, string> = { Accessibility: "Use the mouse and keyboard", ScreenRecording: "See what is on the screen", FullDiskAccess: "Reach files in protected folders", Microphone: "Hear you in live mode" };

function MacStep({ access }: { access: MacAccess }) {
  const [granted, setGranted] = useState<Granted>(NONE);
  const [asked, setAsked] = useState<Permission[]>([]);
  useEffect(() => {
    const check = () => void invoke<unknown>("desktop_permissions").then(payload => { const read = readGranted(payload); if (read) setGranted(read); }).catch(() => {});
    const timer = window.setInterval(check, POLL_MS);
    window.addEventListener("focus", check);
    check();
    return () => { window.clearInterval(timer); window.removeEventListener("focus", check); };
  }, []);

  const change = (group: MacGroup) => {
    const { now } = intro.getState();
    if (now.kind !== "open") return;
    const next = withGroup(access, group, !access[group]);
    show({ ...now, access: next });
    void invoke("set_mac_access", { access: next }).catch(error => { console.warn(error); show({ ...now, access }); });
  };
  const allow = (permission: Permission) => {
    setAsked(before => [...before, permission]);
    void allowPermission(permission).catch(error => console.warn(error));
  };
  const group = (id: MacGroup, name: string, what: string) => <>
    <Row name={name} what={what}><button type="button" className="dswitch" role="switch" aria-label={name} aria-checked={access[id]} onClick={() => change(id)} /></Row>
    {permissionsFor(access, id).map(permission => <div className="din-row sub" key={permission}><span className="din-text"><span>{permissionName(permission)}</span><small>{PURPOSE[permission]}</small></span>
      {granted[permission] ? <Done>On</Done> : <button type="button" className="dbtn" aria-label={`Allow ${permissionName(permission)}`} onClick={() => allow(permission)}>{asked.includes(permission) ? "Open again" : "Allow"}</button>}</div>)}
  </>;

  const missing = [...permissionsFor(access, "commands"), ...permissionsFor(access, "screen")].filter(permission => !granted[permission]);
  const reopen = missing.some(permission => permission !== "Accessibility" && asked.includes(permission));
  const blind = permissionsFor(access, "screen").filter(permission => !granted[permission]).map(permissionName);

  return <Step title="Let Thingy help on this Mac" text="Choose what Thingy may do here. It does so only when you ask, and shows a Stop button while it controls the screen."
    skip={null} next="Continue" escape={null}
    preview={<>
      <Asked>Find the boiler invoice in Downloads</Asked>
      {access.commands ? <Said>It is <code>boiler-invoice.pdf</code>, from 18 March.</Said> : <Said unable>I cannot look at files on this Mac.</Said>}
      <Asked>Turn on dark mode for me</Asked>
      {!access.screen ? <Said unable>I cannot use the screen on this Mac.</Said> : blind.length ? <Said unable>{`I still need ${blind.join(" and ")} for that.`}</Said> : <Said>Done. I changed it in System Settings, under Appearance.</Said>}
    </>}>
    <div className="din-rows">
      {group("commands", "Run commands and use files", "Find, read and save files for you")}
      {group("screen", "See and control the screen", "Use apps with the mouse and keyboard")}
    </div>
    {missing.length > 0 && <p className="din-note">Allow opens System Settings. Turn on Thingy in the list there.{reopen && <> If a switch is on and still shows Open again, <button type="button" className="din-link" onClick={() => void invoke("desktop_relaunch").catch(error => console.warn(error))}>reopen Thingy</button>. You continue here.</>}</p>}
  </Step>;
}

// ---------- Shortcut ----------

/// How soon a second Option tap follows the first.
const DOUBLE_TAP_MS = 500;

function ShortcutStep() {
  const [tried, setTried] = useState(false);
  const [down, setDown] = useState(false);
  useEffect(() => {
    if (WINDOWS) return;
    let last = 0;
    const press = (event: KeyboardEvent) => {
      if (event.key !== "Alt" || event.repeat) return;
      setDown(true);
      if (event.timeStamp - last < DOUBLE_TAP_MS) setTried(true);
      last = event.timeStamp;
    };
    const lift = (event: KeyboardEvent) => { if (event.key === "Alt") setDown(false); };
    window.addEventListener("keydown", press, true);
    window.addEventListener("keyup", lift, true);
    return () => { window.removeEventListener("keydown", press, true); window.removeEventListener("keyup", lift, true); };
  }, []);

  const keys: [string, string][] = WINDOWS ? [["Ctrl", ""], ["Alt", ""], ["Space", ""]] : [["option", "⌥"], ["option", "⌥"]];
  return <Step title="Call Thingy from anywhere" text={WINDOWS ? "Press Ctrl+Alt+Space, in any app." : "Press Option twice, in any app. Try it now."}
    skip={null} next="Start chatting" escape={null}
    preview={<div className="din-desk" aria-hidden="true"><div className="din-doc">{[60, 92, 84, 96, 40, 88, 72].map(width => <i key={width} style={{ width: `${width}%` }} />)}</div><div className={tried ? "din-bar up" : "din-bar"}><AvatarFace mood="idle" still /><span>Ask Thingy</span></div></div>}>
    <div className="din-keys" aria-hidden="true">{keys.map(([name, sign], index) => <span className={down ? "din-key down" : "din-key"} key={index}>{name}<b>{sign}</b></span>)}</div>
    <div className="din-try" role="status">{tried ? <Done>That is all there is to it</Done> : <button type="button" className="dbtn" onClick={() => setTried(true)}>Show me</button>}</div>
  </Step>;
}
