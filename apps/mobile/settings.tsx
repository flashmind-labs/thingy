import type { Bot } from "../desktop/src/lists/bots-state.ts";
import type { ListedModel } from "../desktop/src/settings/models-state.ts";
import { Bots } from "./bots";
import { Memories } from "./memories";
import type { ListScreen } from "./read";
import { Routines } from "./routines";
import { Services } from "./services";
import { Skills } from "./skills";
import { Webhooks } from "./webhooks";
import type { ListPage } from "./workspace";

/// One of the lists the assistant works from.
export function Settings(
  p: ListScreen & {
    page: ListPage;
    /** Opens on this routine, or on a new bot. */
    routine: string | null;
    creating: boolean;
    models: ListedModel[];
    changeBots: (bots: Bot[]) => void;
    refresh: () => Promise<void>;
    start: (bot: Bot) => Promise<void>;
  },
) {
  switch (p.page) {
    case "Bots":
      return <Bots {...p} change={p.changeBots} />;
    case "Memories":
      return <Memories {...p} />;
    case "Routines":
      return <Routines {...p} />;
    case "Skills":
      return <Skills {...p} />;
    case "Apps":
      return <Services {...p} />;
    case "Webhooks":
      return <Webhooks {...p} />;
  }
}
