import { Icon, type IconName } from "../ui/icons.tsx";
import { HintView, type HintViewModel } from "../bar/hints-view.tsx";
import { type ReactNode, type Ref } from "react";
import { type SettingsPage, type SettingsPath } from "./settings-nav.ts";
import { MOBILE } from "../ui/platform.ts";

/// This app's name beside its version.
const APP = MOBILE ? "Thingy" : "Thingy desktop";

interface NavigationProps {
  pages: SettingsPage[]; path: SettingsPath; version: string;
  pageName(page: SettingsPage): string; count(page: SettingsPage): number;
  openPage(page: SettingsPage): void;
}
const pageIcons: Record<SettingsPage, IconName> = {
  general: "gear", computer: "laptop", voice: "microphone", appearance: "contrast",
  models: "paneModel", instructions: "edit", apps: "app", secrets: "key", webhooks: "webhook", usage: "usage", devices: "tabMachines",
};

function revealCurrent(button: HTMLButtonElement | null) {
  button?.scrollIntoView({ block: "nearest", inline: "nearest" });
}

export function SettingsNavigation(p: NavigationProps) {
  return <>
    <b>Settings</b>
    <div className="dset-pages">
      {p.pages.map(page => {
        const current = p.path.page === page;
        const count = p.count(page);

        return <button key={page} data-goto={page} ref={current ? revealCurrent : null} aria-current={current || undefined} onClick={() => p.openPage(page)}>
          <Icon name={pageIcons[page]} size={18} />
          <span>{p.pageName(page)}</span>
          {count > 0 && <small>{count}</small>}
        </button>;
      })}
    </div>
    <small className="dset-ver"><Icon name="thingy" />{APP} {p.version}</small>
  </>;
}

export function SettingsBreadcrumb({ path, page, sub, icon, openPage, onMobileBack }: {
  path: SettingsPath; page: string; sub: string | null; icon: ReactNode; openPage(page: SettingsPage): void; onMobileBack?: (() => void) | null;
}) {
  if (sub === null) {
    return <>
      {onMobileBack && <button className="dset-back dset-mback" aria-label="Back to Settings" onClick={onMobileBack}>
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round"><path d="M15 6l-6 6 6 6" /></svg>
      </button>}
      <b>{page}</b>
    </>;
  }
  return <><button className="dset-back" data-goto={path.page} aria-label={`Back to ${page}`} onClick={() => openPage(path.page)}><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.6" strokeLinecap="round" strokeLinejoin="round"><path d="M15 6l-6 6 6 6" /></svg></button><button className="dset-crumb" data-goto={path.page} onClick={() => openPage(path.page)}>{page}</button><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.6" strokeLinecap="round" strokeLinejoin="round"><path d="M9 6l6 6-6 6" /></svg>{icon ? <span role="img" aria-label={sub} title={sub}>{icon}</span> : <b>{sub}</b>}</>;
}

const ASSISTANT_PAGES: SettingsPage[] = ["models", "instructions", "apps", "voice"];
const APP_PAGES: SettingsPage[] = ["appearance", "secrets", "webhooks", "usage", "computer"];

function ChevronRight() {
  return <svg className="dset-mchev" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round"><path d="M9 6l6 6-6 6" /></svg>;
}

export function MobileSettingsRoot(p: {
  pages: SettingsPage[];
  version: string;
  connected: boolean;
  pageName(page: SettingsPage): string;
  subtitle(page: SettingsPage): string;
  count(page: SettingsPage): number;
  openPage(page: SettingsPage): void;
  onReport(): void;
  close(): void;
}) {
  const has = (page: SettingsPage) => p.pages.includes(page);
  const assistant = ASSISTANT_PAGES.filter(has);
  const app = APP_PAGES.filter(has);

  const renderRow = (page: SettingsPage) => {
    const count = p.count(page);
    const sub = p.subtitle(page);
    return <button key={page} type="button" className="dset-mrow" data-goto={page} onClick={() => p.openPage(page)}>
      <span className="dset-mico"><Icon name={pageIcons[page]} size={18} /></span>
      <span className="dset-mtxt">
        <b>{p.pageName(page)}</b>
        {sub && <small>{sub}</small>}
      </span>
      {count > 0 && <span className="dset-mbadge">{count}</span>}
      <ChevronRight />
    </button>;
  };

  return <div className="dset-mroot">
    <div className="dset-top">
      <span className="dset-crumbs"><b>Settings</b></span>
      <button className="dset-close" aria-label="Close settings" title="Close settings (Esc)" onClick={p.close}>
        <Icon name="close" size={18} />
      </button>
    </div>
    <div className="dset-mscroll">
      {has("devices") && <button type="button" className={`dset-mstatus${p.connected ? " on" : ""}`} data-goto="devices" onClick={() => p.openPage("devices")}>
        <span className="dset-mico acc"><Icon name={pageIcons.devices} size={18} /></span>
        <span className="dset-mtxt">
          <b>{p.pageName("devices")}</b>
          <small><span className={`dset-mdot${p.connected ? " on" : ""}`} />{p.subtitle("devices")}</small>
        </span>
        <ChevronRight />
      </button>}

      {assistant.length > 0 && <div className="dset-msec">
        <div className="dset-mlabel">Assistant</div>
        <div className="dset-mcard">{assistant.map(renderRow)}</div>
      </div>}

      {app.length > 0 && <div className="dset-msec">
        <div className="dset-mlabel">App</div>
        <div className="dset-mcard">{app.map(renderRow)}</div>
      </div>}

      <div className="dset-msec">
        <div className="dset-mlabel">Help</div>
        <div className="dset-mcard">
          <button type="button" className="dset-mrow" id="openReport" onClick={p.onReport}>
            <span className="dset-mico"><Icon name="gear" size={18} /></span>
            <span className="dset-mtxt">
              <b>Report a problem</b>
              <small>Collect logs and send them to us</small>
            </span>
            <ChevronRight />
          </button>
        </div>
      </div>

      <small className="dset-mver">{APP} {p.version}</small>
    </div>
  </div>;
}

// The shell renders each page's content as its children; the sheet and bar share one owner each.
export function SettingsShell({ navigation, breadcrumb, children, close, mobileRoot, hideNav }: {
  navigation: ReactNode; breadcrumb: ReactNode; children: ReactNode; close(): void;
  mobileRoot?: ReactNode | null; hideNav?: boolean;
}) {
  if (mobileRoot) return <>{mobileRoot}</>;
  return <>
    {!hideNav && <nav className="dset-nav" aria-label="Settings pages">{navigation}</nav>}
    <div className="dset-body">
      <div className="dset-top">
        <span className="dset-crumbs">{breadcrumb}</span>
        <button className="dset-close" aria-label="Close settings" title="Close settings (Esc)" onClick={close}>
          <Icon name="close" size={18} />
        </button>
      </div>
      <div className="dset-page dform">{children}</div>
    </div>
  </>;
}

export function SettingsBarShell({ version, sections, hints }: { version: string; sections: ReactNode; hints: HintViewModel }) {
  return <><div className="dhead"><span className="tt"><b>Settings</b><small>{APP} {version}</small></span></div><div className="dform dformcol">{sections}</div><HintView value={hints} /></>;
}

export function SettingsSection({ page, title, children }: { page: SettingsPage; title: string; children: ReactNode }) {
  return <section id={`set-${page}-sec`} data-sec={page}><div className="dsec flat top">{title}</div><div id={`set-${page}`} style={page === "general" ? { display: "contents" } : {}}>{children}</div></section>;
}

/// A page drawn by its own code: Apps renders here as children.
export function SettingsHost({ page, loading, hostRef, children }: { page: SettingsPage; loading: boolean; hostRef: Ref<HTMLDivElement>; children: ReactNode }) {
  return <section id={`set-${page}-sec`} data-sec={page}><div className="dset-host" id={`set-${page}-host`} ref={hostRef}>{loading && <div className="dskel-rows">{[78, 56, 68].map(width => <div key={width} className="dskel" style={{ width: `${width}%` }} />)}</div>}{children}</div></section>;
}


export function SettingsFailure({ error }: { error: string }) {
  return <div className="dwin"><h4>Settings</h4><p className="derr">{error}</p></div>;
}


export function SettingsLoading() {
  return <><nav className="dset-nav"><b>Settings</b></nav><div className="dset-body"><div className="dset-top"><span className="tt"><b>Settings</b></span></div>{[80, 60, 72, 50].map(width => <div className="cc-skel" key={width} style={{ width: `${width}%` }} />)}</div></>;
}
