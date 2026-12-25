import { useEffect, useState } from "react";
import { Combo, type ComboAfterPick } from "../settings/combo-view.tsx";
import { formatAgo } from "../ui/format.ts";
import { Icon } from "../ui/icons.tsx";

import {
  ENTITY_KINDS,
  PROFILE_SECTIONS,
  entriesBySection,
  entityKindColor,
  filterPeople,
  findPersonTarget,
  formatActivityTime,
  formatClockInTimezone,
  formatZoneOffset,
  isPreviewOnlyProfile,
  parseCsvList,
  personAvatarTone,
  personInitials,
  timezoneOptions,
  type PersonDraft,
  type ProfileTab,
  type DesktopUserProfile,
  type EntityKind,
  type PersonProfile,
  type PersonRelation,
  type ProfileActivityEvent,
  type ProfileEntry,
  type ProfileSection,
  type SectionMeta,
  type TimezoneOption,
} from "./profile-state.ts";

const SECTION_COLLAPSE_LIMIT = 8;

export interface ProfileViewProps {
  data: DesktopUserProfile | null;
  loaded: boolean;
  busy: boolean;
  error: string;
  tab: ProfileTab;
  peopleQuery: string;
  selectedPersonId: string | null;
  onTab(tab: ProfileTab): void;
  onPeopleQuery(query: string): void;
  onSelectPerson(id: string): void;
  onSetTimezone(timezone: string | null): void;
  onShareLocation(on: boolean): void;
  onCurate(): void;
  onChatProfile(): void;
  onChatPerson(person: PersonProfile): void;
  onSaveEntry(id: string | null, section: ProfileSection, text: string, detail: string | null): Promise<boolean>;
  onDeleteEntry(id: string): void;
  onSavePerson(draft: PersonDraft): Promise<PersonProfile | null>;
  onSavePersonNotes(person: PersonProfile, facts: string[]): Promise<boolean>;
  onDeletePerson(id: string): void;
}

export function ProfileView(p: ProfileViewProps) {
  const [now, setNow] = useState(() => new Date());
  const [activityPref, setActivityPref] = useState<boolean | null>(null);

  useEffect(() => {
    const id = setInterval(() => setNow(new Date()), 30_000);
    return () => clearInterval(id);
  }, []);

  const peopleCount = p.data?.people.length ?? 0;
  const curating = p.data?.curating ?? false;
  const activity = p.data?.activity ?? [];
  const lastSummary = p.data?.last_summary ?? null;
  const hasActivity = curating || activity.length > 0 || lastSummary !== null;
  const showActivity = hasActivity && (activityPref ?? curating);

  useEffect(() => {
    if (curating) setActivityPref(true);
  }, [curating]);

  const updatedLabel = !curating && p.data?.last_curated_at
    ? `Updated ${formatAgo(Date.parse(p.data.last_curated_at), "since")}`
    : "";

  return (
    <div className="pf-page">
      <div className="dhead pf-head">
        <div className="mg-tabs" role="tablist" aria-label="Profile sections">
          <button type="button" role="tab" aria-selected={p.tab === "you"} aria-pressed={p.tab === "you"} onClick={() => p.onTab("you")}>
            You
          </button>
          <button type="button" role="tab" aria-selected={p.tab === "people"} aria-pressed={p.tab === "people"} onClick={() => p.onTab("people")}>
            People{peopleCount > 0 && <span className="pf-count">{peopleCount}</span>}
          </button>
        </div>
        <div className="pf-head-right">
          {hasActivity ? (
            <button
              type="button"
              className={`pf-status-btn${showActivity ? " on" : ""}`}
              aria-expanded={showActivity}
              onClick={() => setActivityPref(!showActivity)}
            >
              <span>{updatedLabel || "Activity"}</span>
            </button>
          ) : updatedLabel ? (
            <small className="pf-status">{updatedLabel}</small>
          ) : null}
          <button
            type="button"
            className="dbtn quiet small pf-org-btn"
            title="Start a chat to update or collapse profile memories"
            disabled={p.busy || !p.loaded || p.data === null}
            onClick={p.onChatProfile}
          >
            <Icon name="chat" size={12} />
            <span>Chat</span>
          </button>
          <button
            type="button"
            className="dbtn small pf-org-btn"
            title="Index memory relations, merge duplicates, and organize your profile and people"
            disabled={p.busy || curating || !p.loaded}
            onClick={p.onCurate}
          >
            {curating ? <span className="dspin" /> : <Icon name="sync" size={12} />}
            <span>{curating ? "Organizing" : "Organize"}</span>
          </button>
        </div>
      </div>

      {showActivity && (
        <ActivityPanel
          curating={curating}
          events={activity}
          summary={lastSummary}
          onClose={() => setActivityPref(false)}
        />
      )}

      {p.error && <div className="derr dpadx">{p.error}</div>}

      {!p.loaded && !p.data ? (
        <div className="dpad dmuted">Loading profile…</div>
      ) : p.data === null ? (
        <div className="dempty">
          <b className="dbig">Profile unavailable</b>
          <span className="dmuted dblock">Connect to your Thingy server to view your profile.</span>
        </div>
      ) : p.tab === "you" ? (
        <UserProfileTab
          data={p.data}
          now={now}
          busy={p.busy}
          curating={curating}
          onCurate={p.onCurate}
          onSetTimezone={p.onSetTimezone}
          onShareLocation={p.onShareLocation}
          onSaveEntry={p.onSaveEntry}
          onDeleteEntry={p.onDeleteEntry}
        />
      ) : (
        <PeopleTab
          people={p.data.people}
          query={p.peopleQuery}
          selectedId={p.selectedPersonId}
          busy={p.busy}
          curating={curating}
          onCurate={p.onCurate}
          onChatPerson={p.onChatPerson}
          onQuery={p.onPeopleQuery}
          onSelect={p.onSelectPerson}
          onSave={p.onSavePerson}
          onSaveNotes={p.onSavePersonNotes}
          onDelete={p.onDeletePerson}
        />
      )}
    </div>
  );
}

function ActivityPanel(p: {
  curating: boolean;
  events: readonly ProfileActivityEvent[];
  summary: string | null;
  onClose(): void;
}) {
  return (
    <div className="pf-activity" role="region" aria-label="Organizer activity">
      <div className="pf-activity-inner">
        <div className="pf-activity-head">
          <span className="pf-activity-title">
            {p.curating && <span className="dspin" />}
            <b>{p.curating ? "Organizer live log" : "Last organizer run"}</b>
            {p.events.length > 0 && <span className="pf-sec-count">{p.events.length}</span>}
          </span>
          <button type="button" className="pf-sec-add" onClick={p.onClose}>Hide</button>
        </div>
        {!p.curating && p.summary && (
          <p className="pf-activity-summary">{p.summary}</p>
        )}
        {p.events.length === 0 ? (
          <div className="pf-empty dmuted">{p.curating ? "Starting organizer…" : "No recorded steps yet."}</div>
        ) : (
          <ol className="pf-activity-list">
            {p.events.map((ev, idx) => (
              <li key={`${ev.at}-${idx}`} className={`pf-act-row kind-${ev.kind}`}>
                <time>{formatActivityTime(ev.at)}</time>
                <span className="pf-act-dot" />
                <span className="pf-act-msg">{ev.message}</span>
              </li>
            ))}
          </ol>
        )}
      </div>
    </div>
  );
}

function UserProfileTab(p: {
  data: DesktopUserProfile;
  now: Date;
  busy: boolean;
  curating: boolean;
  onCurate(): void;
  onSetTimezone(timezone: string | null): void;
  onShareLocation(on: boolean): void;
  onSaveEntry(id: string | null, section: ProfileSection, text: string, detail: string | null): Promise<boolean>;
  onDeleteEntry(id: string): void;
}) {
  const { data, now } = p;
  const [filter, setFilter] = useState<ProfileSection | "all">("all");
  const [openAddSection, setOpenAddSection] = useState<ProfileSection | null>(null);

  const grouped = entriesBySection(data.entries);
  const clock = formatClockInTimezone(data.timezone, now);
  const previewOnly = isPreviewOnlyProfile(data);
  const tzMode = data.timezone_manual
    ? "Manual"
    : data.system_timezone
      ? "Auto"
      : data.timezone_set
        ? "Synced"
        : "Default";

  const nonEmptySections = PROFILE_SECTIONS.filter(
    meta => grouped[meta.key].length > 0 || openAddSection === meta.key,
  );
  const emptySections = PROFILE_SECTIONS.filter(
    meta => grouped[meta.key].length === 0 && openAddSection !== meta.key,
  );
  const visibleSections = filter === "all"
    ? nonEmptySections
    : PROFILE_SECTIONS.filter(meta => meta.key === filter);

  const searchTimezone = (query: string) => {
    const options = timezoneOptions(query, data.system_timezone);
    return {
      options,
      note: options.length ? null : <div className="dcombo-note">No timezone matches.</div>,
    };
  };

  const pickTimezone = (option: TimezoneOption): ComboAfterPick => {
    if (option.kind === "auto") {
      p.onSetTimezone(null);
    } else {
      p.onSetTimezone(option.timezone);
    }
    return "close";
  };

  return (
    <div className="pf-scroll">
      <div className="pf-canvas">
        <section className="pf-context" aria-label="Time and location">
          <div className="pf-context-main">
            <div className="pf-clock-block">
              <div className="pf-clock-top">
                <span className="pf-clock-val">{clock}</span>
                <span className="pf-mode-pill">{tzMode}</span>
              </div>
              <span className="pf-clock-sub">
                Routines run in this timezone
                {data.timezone_manual && data.system_timezone && (
                  <>
                    {" · "}
                    <button
                      type="button"
                      className="pf-text-link"
                      disabled={p.busy}
                      onClick={() => p.onSetTimezone(null)}
                    >
                      Reset to {data.system_timezone}
                    </button>
                  </>
                )}
              </span>
            </div>
            <div className="pf-tz-pick">
              <Combo<TimezoneOption> toolbar={null} disabled={null}
                id="profileTimezone"
                label={`Timezone: ${data.timezone}`}
                field={<span>{data.timezone}</span>}
                listLabel="Timezones"
                searchLabel="Search timezones"
                placeholder="Search city or region…"
                locked={p.busy}
                multiple={false}
                size="dcombo-narrow"
                search={searchTimezone}
                optionKey={opt => opt.kind === "auto" ? "__auto__" : opt.timezone}
                selected={opt => opt.kind === "auto" ? !data.timezone_manual : (data.timezone_manual && opt.timezone === data.timezone)}
                row={opt => opt.kind === "auto" ? (
                  <span className="dcombo-name">
                    <b>Automatic (system)</b>
                    {opt.systemTimezone && <small>{opt.systemTimezone}</small>}
                  </span>
                ) : (
                  <span className="dcombo-name">
                    <b>{opt.timezone}</b>
                    <small>{formatZoneOffset(opt.timezone, now)}</small>
                  </span>
                )}
                heading={() => null}
                pick={pickTimezone}
              />
            </div>
          </div>

          {data.location_sharing !== null && (
            <div className="dtoggle">
              <span><b>Share location</b><small>{data.location_sharing ? "Thingy gets this phone's location while the app is open" : "Thingy does not get this phone's location"}</small></span>
              <button type="button" className="dswitch" role="switch" id="shareLocation" aria-label="Share location" aria-checked={data.location_sharing} disabled={p.busy} onClick={() => p.onShareLocation(!data.location_sharing)} />
            </div>
          )}

          {(data.location || data.places.length > 0) && (
            <div className="pf-context-loc">
              {data.location && (
                <div className="pf-loc-chip">
                  <Icon name="place" size={13} />
                  <b>{data.location.place ?? `${data.location.latitude.toFixed(3)}, ${data.location.longitude.toFixed(3)}`}</b>
                  <span className="dmuted">{formatAgo(Date.parse(data.location.updated_at), "since")}</span>
                </div>
              )}
              {data.places.map(place => (
                <span key={place.id} className={`pf-place-pill${place.here ? " here" : ""}`} title={place.address ?? place.name}>
                  {place.here && <span className="pf-live-dot" />}
                  <span>{place.name}</span>
                </span>
              ))}
            </div>
          )}
        </section>

        {previewOnly && (
          <div className="pf-banner">
            <div className="pf-banner-copy">
              <b>Preview from raw memories</b>
              <span className="dmuted">Organize your profile to distill key facts, likes, and people automatically.</span>
            </div>
            <button type="button" className="dbtn pri small" disabled={p.busy || p.curating} onClick={p.onCurate}>
              {p.curating ? "Organizing…" : "Organize now"}
            </button>
          </div>
        )}

        {nonEmptySections.length > 1 && (
          <div className="pf-filter-bar" role="tablist" aria-label="Filter sections">
            <button
              type="button"
              className="dchip"
              aria-pressed={filter === "all"}
              onClick={() => setFilter("all")}
            >
              All <span className="dmut">{data.entries.length}</span>
            </button>
            {nonEmptySections.map(meta => (
              <button
                key={meta.key}
                type="button"
                className="dchip"
                aria-pressed={filter === meta.key}
                onClick={() => setFilter(meta.key)}
              >
                {meta.title} <span className="dmut">{grouped[meta.key].length}</span>
              </button>
            ))}
          </div>
        )}

        {visibleSections.length === 0 ? (
          <div className="pf-empty-state">
            <b>Nothing in your profile yet</b>
            <p className="dmuted">Click Organize to build a profile from your memories, or add facts below.</p>
          </div>
        ) : (
          <div className="pf-sections">
            {visibleSections.map(meta => (
              <ProfileSectionBlock
                key={meta.key}
                meta={meta}
                entries={grouped[meta.key]}
                busy={p.busy}
                forceAdding={openAddSection === meta.key}
                onCloseForceAdd={() => setOpenAddSection(cur => cur === meta.key ? null : cur)}
                onSave={p.onSaveEntry}
                onDelete={p.onDeleteEntry}
              />
            ))}
          </div>
        )}

        {filter === "all" && emptySections.length > 0 && (
          <div className="pf-add-sections">
            <span className="pf-add-label">Add to</span>
            {emptySections.map(meta => (
              <button
                key={meta.key}
                type="button"
                className="pf-ghost-pill"
                disabled={p.busy}
                onClick={() => setOpenAddSection(meta.key)}
              >
                <Icon name="add" size={11} />
                {meta.title}
              </button>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

function ProfileSectionBlock(p: {
  meta: SectionMeta;
  entries: readonly ProfileEntry[];
  busy: boolean;
  forceAdding: boolean;
  onCloseForceAdd(): void;
  onSave(id: string | null, section: ProfileSection, text: string, detail: string | null): Promise<boolean>;
  onDelete(id: string): void;
}) {
  const [adding, setAdding] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const [newText, setNewText] = useState("");
  const [newDetail, setNewDetail] = useState("");
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editText, setEditText] = useState("");
  const [editDetail, setEditDetail] = useState("");

  const isAdding = adding || p.forceAdding;
  const visible = expanded || p.entries.length <= SECTION_COLLAPSE_LIMIT
    ? p.entries
    : p.entries.slice(0, SECTION_COLLAPSE_LIMIT);
  const hiddenCount = p.entries.length - visible.length;

  const closeAdd = () => {
    setAdding(false);
    p.onCloseForceAdd();
  };

  const startEdit = (entry: ProfileEntry) => {
    closeAdd();
    setEditingId(entry.id);
    setEditText(entry.text);
    setEditDetail(entry.detail ?? "");
  };

  const submitAdd = async () => {
    const trimmed = newText.trim();
    if (!trimmed) return;
    const ok = await p.onSave(null, p.meta.key, trimmed, newDetail.trim() || null);
    if (ok) {
      setNewText("");
      setNewDetail("");
      closeAdd();
    }
  };

  const submitEdit = async () => {
    if (!editingId) return;
    const trimmed = editText.trim();
    if (!trimmed) return;
    const ok = await p.onSave(editingId, p.meta.key, trimmed, editDetail.trim() || null);
    if (ok) setEditingId(null);
  };

  const toneClass = p.meta.key === "likes"
    ? " tone-like"
    : p.meta.key === "dislikes"
      ? " tone-dislike"
      : p.meta.key === "places_visited"
        ? " tone-place"
        : "";

  return (
    <section className="pf-sec" aria-label={p.meta.title}>
      <div className="pf-sec-head">
        <h3>
          <span>{p.meta.title}</span>
          {p.entries.length > 0 && <span className="pf-sec-count">{p.entries.length}</span>}
        </h3>
        <button
          type="button"
          className="pf-sec-add"
          disabled={p.busy}
          onClick={() => {
            setEditingId(null);
            if (isAdding) closeAdd();
            else setAdding(true);
          }}
        >
          <Icon name="add" size={11} />
          Add
        </button>
      </div>

      {isAdding && (
        <form
          className="pf-inline-form"
          onSubmit={event => {
            event.preventDefault();
            void submitAdd();
          }}
        >
          <div className="pf-inline-inputs">
            <input
              autoFocus
              placeholder={p.meta.placeholder}
              value={newText}
              maxLength={400}
              disabled={p.busy}
              onChange={e => setNewText(e.currentTarget.value)}
              onKeyDown={e => { if (e.key === "Escape") closeAdd(); }}
            />
            {p.meta.detailPlaceholder && (
              <input
                className="pf-detail-input"
                placeholder={p.meta.detailPlaceholder}
                value={newDetail}
                maxLength={120}
                disabled={p.busy}
                onChange={e => setNewDetail(e.currentTarget.value)}
                onKeyDown={e => { if (e.key === "Escape") closeAdd(); }}
              />
            )}
          </div>
          <div className="pf-inline-acts">
            <button type="submit" className="dbtn pri small" disabled={p.busy || !newText.trim()}>Save</button>
            <button type="button" className="dbtn quiet small" disabled={p.busy} onClick={closeAdd}>Cancel</button>
          </div>
        </form>
      )}

      {p.meta.layout === "chips" ? (
        <div className="pf-tag-cloud">
          {visible.map(entry => (
            editingId === entry.id ? (
              <form
                key={entry.id}
                className="pf-inline-form pf-tag-edit-form"
                onSubmit={event => {
                  event.preventDefault();
                  void submitEdit();
                }}
              >
                <div className="pf-inline-inputs">
                  <input
                    autoFocus
                    value={editText}
                    maxLength={400}
                    disabled={p.busy}
                    onChange={e => setEditText(e.currentTarget.value)}
                    onKeyDown={e => { if (e.key === "Escape") setEditingId(null); }}
                  />
                  {p.meta.detailPlaceholder && (
                    <input
                      className="pf-detail-input"
                      placeholder={p.meta.detailPlaceholder}
                      value={editDetail}
                      maxLength={120}
                      disabled={p.busy}
                      onChange={e => setEditDetail(e.currentTarget.value)}
                      onKeyDown={e => { if (e.key === "Escape") setEditingId(null); }}
                    />
                  )}
                </div>
                <div className="pf-inline-acts">
                  <button type="submit" className="dbtn pri small" disabled={p.busy || !editText.trim()}>Save</button>
                  <button type="button" className="dbtn quiet small" disabled={p.busy} onClick={() => setEditingId(null)}>Cancel</button>
                </div>
              </form>
            ) : (
              <div key={entry.id} className={`pf-tag${toneClass}`}>
                <span className="pf-tag-dot" />
                <span className="pf-tag-text">{entry.text}</span>
                {entry.detail && <span className="pf-tag-detail">{entry.detail}</span>}
                {entry.source === "user" && <span className="pf-pinned" title="Edited by you">Pinned</span>}
                <span className="pf-row-acts">
                  <button type="button" className="pf-icon-btn" title="Edit" aria-label="Edit" disabled={p.busy} onClick={() => startEdit(entry)}>
                    <Icon name="edit" size={11} />
                  </button>
                  <button type="button" className="pf-icon-btn danger" title="Remove" aria-label="Remove" disabled={p.busy} onClick={() => p.onDelete(entry.id)}>
                    <Icon name="remove" size={11} />
                  </button>
                </span>
              </div>
            )
          ))}
        </div>
      ) : (
        <ul className="pf-list">
          {visible.map(entry => (
            <li key={entry.id} className="pf-row">
              {editingId === entry.id ? (
                <form
                  className="pf-inline-form"
                  onSubmit={event => {
                    event.preventDefault();
                    void submitEdit();
                  }}
                >
                  <div className="pf-inline-inputs">
                    <input
                      autoFocus
                      value={editText}
                      maxLength={400}
                      disabled={p.busy}
                      onChange={e => setEditText(e.currentTarget.value)}
                      onKeyDown={e => { if (e.key === "Escape") setEditingId(null); }}
                    />
                    {p.meta.detailPlaceholder && (
                      <input
                        className="pf-detail-input"
                        placeholder={p.meta.detailPlaceholder}
                        value={editDetail}
                        maxLength={120}
                        disabled={p.busy}
                        onChange={e => setEditDetail(e.currentTarget.value)}
                        onKeyDown={e => { if (e.key === "Escape") setEditingId(null); }}
                      />
                    )}
                  </div>
                  <div className="pf-inline-acts">
                    <button type="submit" className="dbtn pri small" disabled={p.busy || !editText.trim()}>Save</button>
                    <button type="button" className="dbtn quiet small" disabled={p.busy} onClick={() => setEditingId(null)}>Cancel</button>
                  </div>
                </form>
              ) : (
                <>
                  <div className="pf-row-main">
                    <span className="pf-row-text">{entry.text}</span>
                    {entry.detail && <span className="pf-detail-pill">{entry.detail}</span>}
                    {entry.source === "user" && <span className="pf-pinned" title="Edited by you">Pinned</span>}
                  </div>
                  <div className="pf-row-acts">
                    <button type="button" className="pf-icon-btn" title="Edit" aria-label="Edit" disabled={p.busy} onClick={() => startEdit(entry)}>
                      <Icon name="edit" size={12} />
                    </button>
                    <button type="button" className="pf-icon-btn danger" title="Remove" aria-label="Remove" disabled={p.busy} onClick={() => p.onDelete(entry.id)}>
                      <Icon name="remove" size={12} />
                    </button>
                  </div>
                </>
              )}
            </li>
          ))}
        </ul>
      )}

      {hiddenCount > 0 && (
        <button type="button" className="pf-more-btn" onClick={() => setExpanded(true)}>
          Show {hiddenCount} more
        </button>
      )}
      {expanded && p.entries.length > SECTION_COLLAPSE_LIMIT && (
        <button type="button" className="pf-more-btn" onClick={() => setExpanded(false)}>
          Show less
        </button>
      )}
    </section>
  );
}

function PeopleTab(p: {
  people: readonly PersonProfile[];
  query: string;
  selectedId: string | null;
  busy: boolean;
  curating: boolean;
  onCurate(): void;
  onChatPerson(person: PersonProfile): void;
  onQuery(query: string): void;
  onSelect(id: string): void;
  onSave(draft: PersonDraft): Promise<PersonProfile | null>;
  onSaveNotes(person: PersonProfile, facts: string[]): Promise<boolean>;
  onDelete(id: string): void;
}) {
  const [editing, setEditing] = useState<PersonDraft | null>(null);
  const filtered = filterPeople(p.people, p.query);
  const curatedPeople = filtered.filter(person => person.source !== "memory");
  const graphPeople = filtered.filter(person => person.source === "memory");
  const selected = filtered.find(person => person.id === p.selectedId)
    ?? p.people.find(person => person.id === p.selectedId)
    ?? filtered[0]
    ?? null;

  const startNew = () => {
    setEditing({
      id: null,
      entity_id: null,
      name: "",
      relation: "",
      summary: "",
      aliases: [],
      facts: [],
      relations: [],
    });
  };

  const startEdit = (person: PersonProfile) => {
    setEditing({
      id: person.id,
      entity_id: person.entity_id,
      name: person.name,
      relation: person.relation,
      summary: person.summary,
      aliases: [...person.aliases],
      facts: [...person.facts],
      relations: person.relations.map(r => ({ ...r })),
    });
  };

  const renderPersonRow = (person: PersonProfile) => {
    const active = selected?.id === person.id;
    const tone = personAvatarTone(person.name);
    const sub = person.summary || person.facts[0]
      || (person.relations.length > 0 ? `${person.relations.length} connection${person.relations.length === 1 ? "" : "s"}` : "");
    return (
      <button
        key={person.id}
        type="button"
        role="option"
        aria-selected={active}
        className={`pf-person-row${active ? " active" : ""}`}
        onClick={() => p.onSelect(person.id)}
      >
        <span className="pf-avatar sm" style={{ "--tone": tone } as React.CSSProperties}>
          {personInitials(person.name)}
        </span>
        <span className="pf-person-copy">
          <span className="pf-person-row-top">
            <b>{person.name}</b>
            {person.relation && <span className="pf-rel-badge">{person.relation}</span>}
          </span>
          {sub && <small className="dmuted">{sub}</small>}
        </span>
      </button>
    );
  };

  return (
    <div className="pf-people-wrap">
      <div className="pf-people-bar">
        <input
          type="search"
          placeholder="Search people, relationships, companies, places…"
          value={p.query}
          onChange={e => p.onQuery(e.currentTarget.value)}
        />
        <button type="button" className="dbtn small" disabled={p.busy} onClick={startNew}>
          <Icon name="add" size={12} />
          Add person
        </button>
      </div>

      {editing ? (
        <div className="pf-scroll">
          <div className="pf-canvas">
            <PersonEditor
              draft={editing}
              busy={p.busy}
              onCancel={() => setEditing(null)}
              onSave={async next => {
                const saved = await p.onSave(next);
                if (saved) setEditing(null);
              }}
            />
          </div>
        </div>
      ) : p.people.length === 0 ? (
        <div className="dempty">
          <b className="dbig">No people profiled yet</b>
          <span className="dmuted dblock">Click Organize to build profiles from your memories, or add someone yourself.</span>
          <div className="dline">
            <button type="button" className="dbtn pri" disabled={p.busy || p.curating} onClick={p.onCurate}>Organize</button>
            <button type="button" className="dbtn" disabled={p.busy} onClick={startNew}>Add person</button>
          </div>
        </div>
      ) : (
        <div className="pf-people-split">
          <div className="pf-people-list" role="listbox" aria-label="People">
            {filtered.length === 0 ? (
              <div className="dpad dmuted">No matching people.</div>
            ) : (
              <>
                {curatedPeople.map(renderPersonRow)}
                {graphPeople.length > 0 && (
                  <>
                    {curatedPeople.length > 0 && <div className="pf-list-sep">Mentioned in memories</div>}
                    {graphPeople.map(renderPersonRow)}
                  </>
                )}
              </>
            )}
          </div>

          <div className="pf-person-detail">
            {selected ? (
              <PersonDetailView
                person={selected}
                allPeople={p.people}
                busy={p.busy}
                onSelectPerson={p.onSelect}
                onChat={() => p.onChatPerson(selected)}
                onSaveNotes={facts => p.onSaveNotes(selected, facts)}
                onEdit={() => startEdit(selected)}
                onDelete={() => p.onDelete(selected.id)}
              />
            ) : (
              <div className="dpad dmuted">Pick a person to inspect their profile.</div>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

function PersonDetailView(p: {
  person: PersonProfile;
  allPeople: readonly PersonProfile[];
  busy: boolean;
  onSelectPerson(id: string): void;
  onChat(): void;
  onSaveNotes(facts: string[]): Promise<boolean>;
  onEdit(): void;
  onDelete(): void;
}) {
  const { person } = p;
  const canDelete = !person.id.startsWith("entity:");
  const tone = personAvatarTone(person.name);
  const [addingNote, setAddingNote] = useState(false);
  const [newNote, setNewNote] = useState("");
  const [editIdx, setEditIdx] = useState<number | null>(null);
  const [editNote, setEditNote] = useState("");

  useEffect(() => {
    setAddingNote(false);
    setNewNote("");
    setEditIdx(null);
    setEditNote("");
  }, [person.id]);

  const submitAddNote = async () => {
    const trimmed = newNote.trim();
    if (!trimmed) return;
    const ok = await p.onSaveNotes([...person.facts, trimmed]);
    if (ok) {
      setNewNote("");
      setAddingNote(false);
    }
  };

  const submitEditNote = async () => {
    if (editIdx === null) return;
    const trimmed = editNote.trim();
    if (!trimmed) return;
    const next = person.facts.map((fact, idx) => idx === editIdx ? trimmed : fact);
    const ok = await p.onSaveNotes(next);
    if (ok) setEditIdx(null);
  };

  const removeNote = (index: number) => {
    const next = person.facts.filter((_, idx) => idx !== index);
    void p.onSaveNotes(next);
  };

  return (
    <div className="pf-detail-doc">
      <div className="pf-detail-head">
        <div className="pf-detail-id">
          <span className="pf-avatar lg" style={{ "--tone": tone } as React.CSSProperties}>
            {personInitials(person.name)}
          </span>
          <div>
            <div className="pf-detail-title">
              <h2>{person.name}</h2>
              {person.relation && <span className="pf-rel-badge lg">{person.relation}</span>}
              {person.source === "user" && <span className="pf-pinned">Pinned</span>}
            </div>
            {person.aliases.length > 0 && (
              <small className="dmuted">Also known as {person.aliases.join(", ")}</small>
            )}
          </div>
        </div>
        <div className="pf-detail-acts">
          <button
            type="button"
            className="dbtn small"
            title={`Discuss ${person.name} in chat to update or collapse memories`}
            disabled={p.busy}
            onClick={p.onChat}
          >
            <Icon name="chat" size={12} />
            Chat
          </button>
          <button type="button" className="dbtn small" disabled={p.busy} onClick={p.onEdit}>
            <Icon name="edit" size={12} />
            Edit
          </button>
          {canDelete && (
            <button type="button" className="dbtn quiet small warn" disabled={p.busy} onClick={p.onDelete}>
              Delete
            </button>
          )}
        </div>
      </div>

      {person.summary && <p className="pf-summary">{person.summary}</p>}

      {person.relations.length > 0 && (
        <section className="pf-detail-sec">
          <h4>Connections</h4>
          <div className="pf-rel-grid">
            {person.relations.map((rel, idx) => {
              const linkedPerson = findPersonTarget(p.allPeople, rel);
              const color = entityKindColor(rel.target_kind);
              const targetChip = linkedPerson ? (
                <button
                  type="button"
                  className="pf-entity-link"
                  onClick={() => p.onSelectPerson(linkedPerson.id)}
                >
                  <span className="pf-kind-dot" style={{ background: color }} />
                  {rel.target_name}
                </button>
              ) : (
                <span className="pf-entity-tag">
                  <span className="pf-kind-dot" style={{ background: color }} />
                  <span>{rel.target_name}</span>
                  <small>{rel.target_kind}</small>
                </span>
              );

              return (
                <div key={`${rel.predicate}-${rel.target_name}-${idx}`} className="pf-rel-item">
                  {rel.incoming ? (
                    <>
                      {targetChip}
                      <span className="pf-pred">{rel.predicate}</span>
                      <span className="pf-self-ref">{person.name}</span>
                    </>
                  ) : (
                    <>
                      <span className="pf-pred">{rel.predicate}</span>
                      {targetChip}
                    </>
                  )}
                </div>
              );
            })}
          </div>
        </section>
      )}

      <section className="pf-detail-sec">
        <div className="pf-sec-head">
          <h3>
            <span>Notes</span>
            {person.facts.length > 0 && <span className="pf-sec-count">{person.facts.length}</span>}
          </h3>
          <button
            type="button"
            className="pf-sec-add"
            disabled={p.busy}
            onClick={() => {
              setEditIdx(null);
              setAddingNote(open => !open);
            }}
          >
            <Icon name="add" size={11} />
            Add note
          </button>
        </div>

        {addingNote && (
          <form
            className="pf-inline-form"
            onSubmit={event => {
              event.preventDefault();
              void submitAddNote();
            }}
          >
            <div className="pf-inline-inputs">
              <input
                autoFocus
                placeholder={`Add a note about ${person.name}…`}
                value={newNote}
                maxLength={240}
                disabled={p.busy}
                onChange={e => setNewNote(e.currentTarget.value)}
                onKeyDown={e => { if (e.key === "Escape") setAddingNote(false); }}
              />
            </div>
            <div className="pf-inline-acts">
              <button type="submit" className="dbtn pri small" disabled={p.busy || !newNote.trim()}>Save</button>
              <button type="button" className="dbtn quiet small" disabled={p.busy} onClick={() => setAddingNote(false)}>Cancel</button>
            </div>
          </form>
        )}

        {person.facts.length === 0 && !addingNote ? (
          <div className="dmuted pf-empty">No notes yet. Add a note or start a chat to update memories.</div>
        ) : (
          <ul className="pf-list">
            {person.facts.map((fact, idx) => (
              <li key={idx} className="pf-row">
                {editIdx === idx ? (
                  <form
                    className="pf-inline-form"
                    onSubmit={event => {
                      event.preventDefault();
                      void submitEditNote();
                    }}
                  >
                    <div className="pf-inline-inputs">
                      <input
                        autoFocus
                        value={editNote}
                        maxLength={240}
                        disabled={p.busy}
                        onChange={e => setEditNote(e.currentTarget.value)}
                        onKeyDown={e => { if (e.key === "Escape") setEditIdx(null); }}
                      />
                    </div>
                    <div className="pf-inline-acts">
                      <button type="submit" className="dbtn pri small" disabled={p.busy || !editNote.trim()}>Save</button>
                      <button type="button" className="dbtn quiet small" disabled={p.busy} onClick={() => setEditIdx(null)}>Cancel</button>
                    </div>
                  </form>
                ) : (
                  <>
                    <span className="pf-row-text">{fact}</span>
                    <div className="pf-row-acts">
                      <button
                        type="button"
                        className="pf-icon-btn"
                        title="Edit note"
                        aria-label="Edit note"
                        disabled={p.busy}
                        onClick={() => {
                          setAddingNote(false);
                          setEditIdx(idx);
                          setEditNote(fact);
                        }}
                      >
                        <Icon name="edit" size={12} />
                      </button>
                      <button
                        type="button"
                        className="pf-icon-btn danger"
                        title="Remove note"
                        aria-label="Remove note"
                        disabled={p.busy}
                        onClick={() => removeNote(idx)}
                      >
                        <Icon name="remove" size={12} />
                      </button>
                    </div>
                  </>
                )}
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}

function PersonEditor(p: {
  draft: PersonDraft;
  busy: boolean;
  onCancel(): void;
  onSave(draft: PersonDraft): Promise<void>;
}) {
  const [name, setName] = useState(p.draft.name);
  const [relation, setRelation] = useState(p.draft.relation);
  const [summary, setSummary] = useState(p.draft.summary);
  const [aliasesText, setAliasesText] = useState(p.draft.aliases.join(", "));
  const [factsText, setFactsText] = useState(p.draft.facts.join("\n"));
  const [relations, setRelations] = useState<PersonRelation[]>(p.draft.relations);
  const [relPred, setRelPred] = useState("");
  const [relTarget, setRelTarget] = useState("");
  const [relKind, setRelKind] = useState<EntityKind>("place");
  const [relIncoming, setRelIncoming] = useState(false);

  const addRelation = () => {
    const predicate = relPred.trim();
    const targetName = relTarget.trim();
    if (!predicate || !targetName) return;
    setRelations(prev => [
      ...prev,
      {
        predicate,
        target_name: targetName,
        target_kind: relKind,
        target_entity_id: null,
        memory_id: null,
        incoming: relIncoming,
      },
    ]);
    setRelPred("");
    setRelTarget("");
    setRelIncoming(false);
  };

  const submit = async () => {
    const trimmedName = name.trim();
    if (!trimmedName) return;
    const facts = factsText
      .split("\n")
      .map(line => line.trim())
      .filter(line => line.length > 0);
    await p.onSave({
      id: p.draft.id,
      entity_id: p.draft.entity_id,
      name: trimmedName,
      relation: relation.trim(),
      summary: summary.trim(),
      aliases: parseCsvList(aliasesText),
      facts,
      relations,
    });
  };

  return (
    <form
      className="pf-editor"
      onSubmit={event => {
        event.preventDefault();
        void submit();
      }}
    >
      <div className="pf-sec-head">
        <h3>{p.draft.id ? `Edit ${p.draft.name}` : "Add person"}</h3>
      </div>

      <div className="pf-editor-grid">
        <label className="dfield">
          <span>Name</span>
          <input autoFocus value={name} maxLength={120} placeholder="e.g. Ana" disabled={p.busy} onChange={e => setName(e.currentTarget.value)} />
        </label>
        <label className="dfield">
          <span>Relationship to you</span>
          <input value={relation} maxLength={120} placeholder="e.g. Wife, Brother, Colleague" disabled={p.busy} onChange={e => setRelation(e.currentTarget.value)} />
        </label>
      </div>

      <label className="dfield">
        <span>Summary</span>
        <textarea rows={2} value={summary} maxLength={400} placeholder="Short summary of who they are…" disabled={p.busy} onChange={e => setSummary(e.currentTarget.value)} />
      </label>

      <label className="dfield">
        <span>Aliases (comma separated)</span>
        <input value={aliasesText} placeholder="Nicknames or alternate names" disabled={p.busy} onChange={e => setAliasesText(e.currentTarget.value)} />
      </label>

      <label className="dfield">
        <span>Notes (one per line)</span>
        <textarea rows={4} value={factsText} placeholder="Likes espresso&#10;Birthday is May 14&#10;Works on design systems" disabled={p.busy} onChange={e => setFactsText(e.currentTarget.value)} />
      </label>

      <div className="dfield">
        <span>Connections</span>
        {relations.length > 0 && (
          <ul className="pf-edit-rels">
            {relations.map((rel, idx) => (
              <li key={idx}>
                <span>
                  {rel.incoming ? `${rel.target_name} (${rel.target_kind}) ${rel.predicate} ${name || "person"}` : `${rel.predicate}: ${rel.target_name} (${rel.target_kind})`}
                </span>
                <button type="button" className="dbtn quiet small warn" onClick={() => setRelations(prev => prev.filter((_, i) => i !== idx))}>
                  Remove
                </button>
              </li>
            ))}
          </ul>
        )}
        <div className="pf-add-rel">
          <input placeholder="Relation (e.g. works at, lives in)" value={relPred} maxLength={120} disabled={p.busy} onChange={e => setRelPred(e.currentTarget.value)} />
          <input placeholder="Target (e.g. Acme, Madrid)" value={relTarget} maxLength={120} disabled={p.busy} onChange={e => setRelTarget(e.currentTarget.value)} />
          <select value={relKind} disabled={p.busy} onChange={e => setRelKind(e.currentTarget.value as EntityKind)}>
            {ENTITY_KINDS.map(item => <option key={item.kind} value={item.kind}>{item.label}</option>)}
          </select>
          <button type="button" className="dbtn small" disabled={p.busy || !relPred.trim() || !relTarget.trim()} onClick={addRelation}>
            Add link
          </button>
        </div>
      </div>

      <div className="dline">
        <button type="submit" className="dbtn pri" disabled={p.busy || !name.trim()}>Save</button>
        <button type="button" className="dbtn quiet" disabled={p.busy} onClick={p.onCancel}>Cancel</button>
      </div>
    </form>
  );
}
