// Controller for the top-level Profile view: loads live profile data, polls while
// background curation runs, and handles timezone, entry, and people edits.

import { flushSync } from "react-dom";
import { type BarPageSlot, openBarPage } from "../bar/bar-app.tsx";
import { S } from "../bar/core.ts";
import { newChat } from "../chat/chat.ts";
import { setAsk } from "../chat/queue.ts";
import { invoke } from "../ui/tauri.ts";
import {
  buildPersonChatPrompt,
  buildProfileChatPrompt,
  type DesktopUserProfile,
  type PersonProfile,
  type PersonDraft,
  type ProfileTab,
  type ProfileEntry,
  type ProfileSection,
} from "./profile-state.ts";

interface ProfileStore {
  data: DesktopUserProfile | null;
  loaded: boolean;
  busy: boolean;
  error: string;
  tab: ProfileTab;
  peopleQuery: string;
  selectedPersonId: string | null;
}

const P: ProfileStore = {
  data: null,
  loaded: false,
  busy: false,
  error: "",
  tab: "you",
  peopleQuery: "",
  selectedPersonId: null,
};

let slot: BarPageSlot | null = null;
let pollTimer: ReturnType<typeof setInterval> | null = null;

function stopPolling() {
  if (pollTimer !== null) {
    clearInterval(pollTimer);
    pollTimer = null;
  }
}

function syncPolling() {
  if (S.view === "profile" && P.data?.curating) {
    if (pollTimer === null) {
      pollTimer = setInterval(() => {
        if (S.view !== "profile") {
          stopPolling();
          return;
        }
        void refreshProfile(false);
      }, 2500);
    }
  } else {
    stopPolling();
  }
}

const profilePage = () => slot ??= openBarPage(() => {
  slot = null;
  stopPolling();
});

export function renderProfile() {
  S.view = "profile";
  P.error = "";
  drawProfile();
  void refreshProfile(true);
}

async function refreshProfile(showError: boolean) {
  try {
    const data = await invoke<DesktopUserProfile>("get_user_profile");
    P.data = data;
    P.loaded = true;
    P.error = "";
    ensureSelectedPerson();
    syncPolling();
  } catch (e) {
    if (showError) P.error = String(e);
    P.loaded = true;
  }

  if (S.view === "profile") drawProfile();
}

function ensureSelectedPerson() {
  const people = P.data?.people ?? [];
  if (!people.length) {
    P.selectedPersonId = null;
    return;
  }
  if (!P.selectedPersonId || !people.some(p => p.id === P.selectedPersonId)) {
    P.selectedPersonId = people[0].id;
  }
}

async function setTimezone(timezone: string | null) {
  await change("set_user_timezone", { timezone });
}

async function shareLocation(on: boolean) {
  if (P.busy) return;
  // The phone stops at once, with or without a connection to delete the last position.
  if (!on && P.data) P.data = { ...P.data, location_sharing: false };
  await change("set_location_sharing", { on });
}

/// Runs a command that answers with the profile as it is after it.
async function change(command: "set_user_timezone" | "set_location_sharing", args: Record<string, unknown>) {
  if (P.busy) return;
  P.busy = true;
  P.error = "";
  drawProfile();

  try {
    P.data = await invoke<DesktopUserProfile>(command, args);
    ensureSelectedPerson();
  } catch (e) {
    P.error = String(e);
  } finally {
    P.busy = false;
    if (S.view === "profile") drawProfile();
  }
}

async function curateNow() {
  if (P.busy || P.data?.curating) return;
  P.busy = true;
  P.error = "";
  drawProfile();

  try {
    P.data = await invoke<DesktopUserProfile>("curate_user_profile");
    ensureSelectedPerson();
    syncPolling();
  } catch (e) {
    P.error = String(e);
  } finally {
    P.busy = false;
    if (S.view === "profile") drawProfile();
  }
}

async function saveEntry(
  id: string | null,
  section: ProfileSection,
  text: string,
  detail: string | null,
): Promise<boolean> {
  if (P.busy) return false;
  P.busy = true;
  P.error = "";
  drawProfile();

  try {
    await invoke<ProfileEntry>("upsert_profile_entry", { id, section, text, detail });
    await refreshProfile(true);
    return true;
  } catch (e) {
    P.error = String(e);
    return false;
  } finally {
    P.busy = false;
    if (S.view === "profile") drawProfile();
  }
}

async function deleteEntry(id: string) {
  if (P.busy) return;
  P.busy = true;
  P.error = "";
  drawProfile();

  try {
    await invoke("delete_profile_entry", { id });
    await refreshProfile(true);
  } catch (e) {
    P.error = String(e);
  } finally {
    P.busy = false;
    if (S.view === "profile") drawProfile();
  }
}

async function savePerson(draft: PersonDraft): Promise<PersonProfile | null> {
  if (P.busy) return null;
  P.busy = true;
  P.error = "";
  drawProfile();

  try {
    const saved = await invoke<PersonProfile>("upsert_person_profile", {
      id: draft.id,
      entityId: draft.entity_id,
      name: draft.name,
      relation: draft.relation,
      summary: draft.summary,
      aliases: draft.aliases,
      facts: draft.facts,
      relations: draft.relations,
    });
    P.selectedPersonId = saved.id;
    await refreshProfile(true);
    return saved;
  } catch (e) {
    P.error = String(e);
    return null;
  } finally {
    P.busy = false;
    if (S.view === "profile") drawProfile();
  }
}

async function deletePerson(id: string) {
  if (P.busy) return;
  P.busy = true;
  P.error = "";
  drawProfile();

  try {
    await invoke("delete_person_profile", { id });
    if (P.selectedPersonId === id) P.selectedPersonId = null;
    await refreshProfile(true);
  } catch (e) {
    P.error = String(e);
  } finally {
    P.busy = false;
    if (S.view === "profile") drawProfile();
  }
}

async function openChatDraft(prompt: string) {
  stopPolling();
  await newChat();
  setAsk(prompt);
}

async function savePersonNotes(person: PersonProfile, facts: string[]): Promise<boolean> {
  const saved = await savePerson({
    id: person.id,
    entity_id: person.entity_id,
    name: person.name,
    relation: person.relation,
    summary: person.summary,
    aliases: [...person.aliases],
    facts,
    relations: person.relations.map(r => ({ ...r })),
  });
  return saved !== null;
}

export function drawProfile() {
  const root = profilePage();
  flushSync(() => {
    root.show({
      view: "profile",
      props: {
        data: P.data,
        loaded: P.loaded,
        busy: P.busy,
        error: P.error,
        tab: P.tab,
        peopleQuery: P.peopleQuery,
        selectedPersonId: P.selectedPersonId,
        onTab(tab: ProfileTab) {
          P.tab = tab;
          drawProfile();
        },
        onPeopleQuery(query: string) {
          P.peopleQuery = query;
          drawProfile();
        },
        onSelectPerson(id: string) {
          P.tab = "people";
          P.selectedPersonId = id;
          drawProfile();
        },
        onSetTimezone(timezone: string | null) {
          void setTimezone(timezone);
        },
        onShareLocation(on: boolean) {
          void shareLocation(on);
        },
        onCurate() {
          void curateNow();
        },
        onChatProfile() {
          void openChatDraft(buildProfileChatPrompt());
        },
        onChatPerson(person: PersonProfile) {
          void openChatDraft(buildPersonChatPrompt(person));
        },
        onSaveEntry: saveEntry,
        onDeleteEntry(id: string) {
          void deleteEntry(id);
        },
        onSavePerson: savePerson,
        onSavePersonNotes: savePersonNotes,
        onDeletePerson(id: string) {
          void deletePerson(id);
        },
      },
    });
  });
}
