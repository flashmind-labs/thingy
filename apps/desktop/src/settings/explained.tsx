// A name in Settings that says what it stands for when pointed at or focused.
// Loaded on its own, as react-aria needs a DOM.

import type { ReactElement } from "react";
import { Focusable, Tooltip, TooltipTrigger } from "react-aria-components";

export default function Explained({ about, children }: { about: string; children: ReactElement<React.HTMLAttributes<HTMLElement>, string> }) {
  return <TooltipTrigger delay={350} closeDelay={80}>
    <Focusable>{children}</Focusable>
    <Tooltip className="dprompt-tip" placement="top start" offset={6} containerPadding={12}>{about}</Tooltip>
  </TooltipTrigger>;
}
