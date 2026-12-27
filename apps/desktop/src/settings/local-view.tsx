import { useSyncExternalStore } from "react";
import { Icon } from "../ui/icons.tsx";
import { DARK_SKINS, LIGHT_SKINS, type Mode } from "../ui/appearance-state.ts";
import { detailed, setDetailed, setMode, setSkin, subscribeAppearance, themes } from "../ui/skin.ts";

const MODES: readonly { id: Mode; name: string }[] = [{ id: "system", name: "System" }, { id: "light", name: "Light" }, { id: "dark", name: "Dark" }];
const SIDES = [
  { id: "light", title: "Light theme", skins: LIGHT_SKINS },
  { id: "dark", title: "Dark theme", skins: DARK_SKINS },
] as const;

export function AppearanceView() {
  const picked = useSyncExternalStore(subscribeAppearance, themes);
  const full = useSyncExternalStore(subscribeAppearance, detailed);

  return <div className="dappearance">
    <div role="group" aria-label="Theme">
      <h3>Theme</h3>
      <p>System switches between your light and dark themes with your device.</p>
      <div className="dthemes">
        {MODES.map(({ id, name }) => <button key={id} data-mode-pick={id} aria-pressed={id === picked.mode} onClick={() => setMode(id)}>
          <span className="dpreview" aria-hidden="true">
            {id !== "dark" && <Preview dark={false} />}
            {id !== "light" && <Preview dark />}
          </span>
          <span>{name}{picked.mode === id && <Icon name="check" />}</span>
        </button>)}
      </div>
    </div>
    {SIDES.map(({ id: side, title, skins }) => <div key={side} role="group" aria-label={title}>
      <h3>{title}</h3>
      <div className="dpalettes">
        {skins.map(({ id, name }) => {
          const on = id === picked[side] && (picked.mode === "system" || picked.mode === side);

          return <button key={id} data-skin-pick={id} aria-pressed={on} onClick={() => setSkin(id)}>
            <i className="dpalette" data-skin={id} />{name}
            {on && <Icon name="check" />}
          </button>;
        })}
      </div>
    </div>)}
    <div className="ddetail">
      <div><h3>How much to show</h3><p>Everything shows shortcuts and how long replies took.</p></div>
      <div role="group" aria-label="How much to show">
        {[false, true].map(on => <button key={String(on)} data-detail-pick={on ? "full" : "simple"} aria-pressed={on === full} onClick={() => setDetailed(on)}>
          {on ? "Everything" : "Simple"}
        </button>)}
      </div>
    </div>
  </div>;
}

function Preview({ dark }: { dark: boolean }) {
  return <span className={dark ? "dark" : "light"}>
    <svg viewBox="0 0 160 76" fill="currentColor">
      <rect x="10" y="12" width="140" height="80" rx="7" fill={dark ? "#1f1f1f" : "#fff"} />
      <path d="M50 12v64" stroke="currentColor" opacity=".14" />
      {[20, 26, 32].map(x => <circle key={x} cx={x} cy="21" r="1.7" opacity=".44" />)}
      <rect x="17" y="31" width="26" height="7" rx="2" fill={dark ? "#3b9b7a" : "#167556"} />
      <path d="M19 46h20M19 54h14M63 44h43M63 51h31" stroke="currentColor" strokeWidth="3" strokeLinecap="round" opacity=".22" />
      <rect x="61" y="26" width="44" height="6" rx="3" opacity=".85" />
      <rect x="111" y="58" width="27" height="10" rx="4" fill={dark ? "#3b9b7a" : "#167556"} />
    </svg>
  </span>;
}
