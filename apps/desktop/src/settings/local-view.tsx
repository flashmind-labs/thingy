import { useSyncExternalStore } from "react";
import { Icon } from "../ui/icons.tsx";
import { MODES, PALETTES, detailed, setDetailed, setSkin, skinId, subscribeAppearance } from "../ui/skin.ts";

export function AppearanceView() {
  const selected = useSyncExternalStore(subscribeAppearance, skinId);
  const full = useSyncExternalStore(subscribeAppearance, detailed);

  return <div className="dappearance">
    <div role="group" aria-label="Theme">
      <h3>Theme</h3>
      <p>System follows your device’s light or dark mode.</p>
      <div className="dthemes">
        {MODES.map(({ id, name }) => <button key={id} data-skin-pick={id} aria-pressed={id === selected} onClick={() => setSkin(id)}>
          <span className="dpreview" aria-hidden="true">
            {id !== "classic" && <Preview dark={false} />}
            {id !== "classic-light" && <Preview dark />}
          </span>
          <span>{name}{selected === id && <Icon name="check" />}</span>
        </button>)}
      </div>
    </div>
    <div role="group" aria-label="More themes">
      <h3>More themes</h3>
      <div className="dpalettes">
        {PALETTES.map(({ id, name }) => <button key={id} data-skin-pick={id} aria-pressed={id === selected} onClick={() => setSkin(id)}>
          <i className="dpalette" data-skin={id} />{name}
          {selected === id && <Icon name="check" />}
        </button>)}
      </div>
    </div>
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
