import { Icon } from "../ui/icons.tsx";
import { MAKER_LOGO_SVG } from "../ui/maker-logos.ts";
import { makerLogo } from "./models-state.ts";

/// The maker's logo, or a plain model mark for a maker without one.
export function Badge(p: { id: string }) {
  const logo = makerLogo(p.id);
  if (!logo) return <span className="dvendor" aria-hidden="true"><Icon name="paneModel" /></span>;
  return <span className="dvendor" data-logo={logo} aria-hidden="true" dangerouslySetInnerHTML={{ __html: MAKER_LOGO_SVG[logo] }} />;
}
