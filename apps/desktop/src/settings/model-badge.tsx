import { memo, useEffect, useState } from "react";
import { Icon } from "../ui/icons.tsx";
import { MAKER_LOGO_SVG } from "../ui/maker-logos.ts";
import { invoke } from "../ui/tauri.ts";
import { makerLogo, vendorOf, type MakerLogo } from "./models-state.ts";

/// A bundled logo.
export function Logo({ logo }: { logo: MakerLogo }) {
  return <span className="dvendor" data-logo={logo} aria-hidden="true" dangerouslySetInnerHTML={{ __html: MAKER_LOGO_SVG[logo] }} />;
}

/// The maker's logo: the bundled one, else the one the server gets from OpenRouter, else a
/// plain model mark.
export const Badge = memo(function Badge(p: { id: string }) {
  const logo = makerLogo(p.id);
  if (logo) return <Logo logo={logo} />;
  return <Fetched vendor={vendorOf(p.id).toLowerCase()} />;
});

/// The answers so far, so each maker is asked for once while the app runs.
const asked = new Map<string, Promise<string | null>>();
const resolved = new Map<string, string | null>();

function makerIcon(vendor: string): Promise<string | null> {
  let icon = asked.get(vendor);

  if (!icon) {
    icon = invoke<string | null>("maker_icon", { vendor })
      .then(svg => { resolved.set(vendor, svg); return svg; })
      .catch(() => { asked.delete(vendor); return null; });
    asked.set(vendor, icon);
  }

  return icon;
}

/// The logo is remote markup, so it only goes into an image, where it cannot run anything.
function Fetched({ vendor }: { vendor: string }) {
  const cached = vendor && resolved.has(vendor) ? resolved.get(vendor) ?? null : undefined;
  const [found, setFound] = useState<{ vendor: string; svg: string | null } | null>(
    cached === undefined ? null : { vendor, svg: cached },
  );

  useEffect(() => {
    if (!vendor || resolved.has(vendor)) return;
    let active = true;
    void makerIcon(vendor).then(svg => { if (active) setFound({ vendor, svg }); });
    return () => { active = false; };
  }, [vendor]);

  const svg = cached !== undefined ? cached : found?.vendor === vendor ? found.svg : null;
  if (!svg) return <span className="dvendor" aria-hidden="true"><Icon name="paneModel" /></span>;

  const url = `data:image/svg+xml,${encodeURIComponent(svg)}`;
  // A one-colour logo takes the text colour, as an image would draw it black.
  return <span className="dvendor" data-logo={vendor} aria-hidden="true">
    {svg.includes('fill="currentColor"') ? <i style={{ maskImage: `url("${url}")`, WebkitMaskImage: `url("${url}")` }} /> : <img src={url} alt="" />}
  </span>;
}
