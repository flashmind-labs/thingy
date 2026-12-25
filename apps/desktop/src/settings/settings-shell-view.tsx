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

export function SettingsBreadcrumb({ path, page, sub, openPage }: { path: SettingsPath; page: string; sub: string | null; openPage(page: SettingsPage): void }) {
  if (sub === null) return <b>{page}</b>;
  return <><button className="dset-back" data-goto={path.page} aria-label={`Back to ${page}`} onClick={() => openPage(path.page)}><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.6" strokeLinecap="round" strokeLinejoin="round"><path d="M15 6l-6 6 6 6" /></svg></button><button className="dset-crumb" data-goto={path.page} onClick={() => openPage(path.page)}>{page}</button><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.6" strokeLinecap="round" strokeLinejoin="round"><path d="M9 6l6 6-6 6" /></svg><b>{sub}</b></>;
}

// The shell renders each page's content as its children; the sheet and bar share one owner each.
export function SettingsShell({ navigation, breadcrumb, children, close }: {
  navigation: ReactNode; breadcrumb: ReactNode; children: ReactNode; close(): void;
}) {
  return <>
    <nav className="dset-nav" aria-label="Settings pages">{navigation}</nav>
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
