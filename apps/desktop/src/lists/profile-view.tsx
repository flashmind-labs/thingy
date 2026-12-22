import { useEffect, useState } from "react";
import { Combo, type ComboAfterPick } from "../settings/combo-view.tsx";
import { formatAgo } from "../ui/format.ts";
import { Icon } from "../ui/icons.tsx";
import type { PersonDraft, ProfileTab } from "./profile.ts";
import {
  ENTITY_KINDS,
  PROFILE_SECTIONS,
  entriesBySection,
  entityKindColor,
  filterPeople,
  findPersonTarget,
  formatClockInTimezone,
  formatZoneOffset,
  parseCsvList,
  sourceLabel,
  timezoneOptions,
  type DesktopUserProfile,
  type EntityKind,
  type PersonProfile,
  type PersonRelation,
  type ProfileEntry,
  type ProfileSection,
  type SectionMeta,
  type TimezoneOption,
} from "./profile-state.ts";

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
  onCurate(): void;
  onSaveEntry(id: string | null, section: ProfileSection, text: string, detail: string | null): Promise<boolean>;
  onDeleteEntry(id: string): void;
  onSavePerson(draft: PersonDraft): Promise<PersonProfile | null>;
  onDeletePerson(id: string): void;
}

export function ProfileView(p: ProfileViewProps) {
  const [now, setNow] = useState(() => new Date());

  useEffect(() => {
    const id = setInterval(() => setNow(new Date()), 30_000);
    return () => clearInterval(id);
  }, []);

  const peopleCount = p.data?.people.length ?? 0;
  const curating = p.data?.curating ?? false;
  const lastCurated = p.data?.last_curated_at
    ? `Curated ${formatAgo(Date.parse(p.data.last_curated_at), "since")}`
    : "Not curated yet";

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
          <small className="dmuted">{curating ? "Analyzing memories & profile…" : lastCurated}</small>
          <button
            type="button"
            className="dbtn small"
            title="Index memory relations, merge duplicates, and update your profile and people"
            disabled={p.busy || curating || !p.loaded}
            onClick={p.onCurate}
          >
            <Icon name="sync" size={13} />
            {curating ? "Analyzing…" : "Analyze & organize"}
          </button>
        </div>
      </div>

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
          onSetTimezone={p.onSetTimezone}
          onSaveEntry={p.onSaveEntry}
          onDeleteEntry={p.onDeleteEntry}
        />
      ) : (
        <PeopleTab
          people={p.data.people}
          query={p.peopleQuery}
          selectedId={p.selectedPersonId}
          busy={p.busy}
          onQuery={p.onPeopleQuery}
          onSelect={p.onSelectPerson}
          onSave={p.onSavePerson}
          onDelete={p.onDeletePerson}
        />
      )}
    </div>
  );
}

function UserProfileTab(p: {
  data: DesktopUserProfile;
  now: Date;
  busy: boolean;
  onSetTimezone(timezone: string | null): void;
  onSaveEntry(id: string | null, section: ProfileSection, text: string, detail: string | null): Promise<boolean>;
  onDeleteEntry(id: string): void;
}) {
  const { data, now } = p;
  const grouped = entriesBySection(data.entries);
  const clock = formatClockInTimezone(data.timezone, now);
  const tzModeLabel = data.timezone_manual
    ? "Manual override"
    : data.system_timezone
      ? `Automatic (${data.system_timezone})`
      : data.timezone_set
        ? "Synced from device"
        : "Default (UTC)";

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
      <section className="dcard pf-meta-card" aria-label="Time and location">
        <div className="pf-meta-row">
          <div className="pf-meta-copy">
            <b>Timezone</b>
            <small className="dmuted">{clock} · {tzModeLabel}</small>
          </div>
          <div className="pf-meta-controls">
            <Combo<TimezoneOption>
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
            {data.timezone_manual && data.system_timezone && (
              <button type="button" className="dbtn quiet small" disabled={p.busy} onClick={() => p.onSetTimezone(null)}>
                Use system
              </button>
            )}
          </div>
        </div>

        {(data.location || data.places.length > 0) && (
          <div className="pf-meta-divider">
            {data.location && (
              <div className="pf-loc-line">
                <Icon name="place" size={14} />
                <span>
                  <b>{data.location.place ?? `${data.location.latitude.toFixed(3)}, ${data.location.longitude.toFixed(3)}`}</b>
                  <small className="dmuted"> · updated {formatAgo(Date.parse(data.location.updated_at), "since")}</small>
                </span>
              </div>
            )}
            {data.places.length > 0 && (
              <div className="pf-places">
                {data.places.map(place => (
                  <span key={place.id} className={`pf-place-pill${place.here ? " here" : ""}`} title={place.address ?? place.name}>
                    <span>{place.name}</span>
                    {place.here && <span className="pf-here-dot">Here</span>}
                  </span>
                ))}
              </div>
            )}
          </div>
        )}
      </section>

      <div className="pf-grid">
        {PROFILE_SECTIONS.map(meta => (
          <ProfileSectionCard
            key={meta.key}
            meta={meta}
            entries={grouped[meta.key]}
            busy={p.busy}
            onSave={p.onSaveEntry}
            onDelete={p.onDeleteEntry}
          />
        ))}
      </div>
    </div>
  );
}

function ProfileSectionCard(p: {
  meta: SectionMeta;
  entries: readonly ProfileEntry[];
  busy: boolean;
  onSave(id: string | null, section: ProfileSection, text: string, detail: string | null): Promise<boolean>;
  onDelete(id: string): void;
}) {
  const [adding, setAdding] = useState(false);
  const [newText, setNewText] = useState("");
  const [newDetail, setNewDetail] = useState("");
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editText, setEditText] = useState("");
  const [editDetail, setEditDetail] = useState("");

  const startEdit = (entry: ProfileEntry) => {
    setAdding(false);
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
      setAdding(false);
    }
  };

  const submitEdit = async () => {
    if (!editingId) return;
    const trimmed = editText.trim();
    if (!trimmed) return;
    const ok = await p.onSave(editingId, p.meta.key, trimmed, editDetail.trim() || null);
    if (ok) setEditingId(null);
  };

  return (
    <section className="dcard pf-section" aria-label={p.meta.title}>
      <div className="pf-sec-head">
        <h3>
          <span>{p.meta.title}</span>
          {p.entries.length > 0 && <span className="dmut">{p.entries.length}</span>}
        </h3>
        <button
          type="button"
          className="dbtn quiet small"
          disabled={p.busy}
          onClick={() => {
            setEditingId(null);
            setAdding(open => !open);
          }}
        >
          <Icon name="add" size={11} />
          Add
        </button>
      </div>

      {adding && (
        <form
          className="pf-inline-form"
          onSubmit={event => {
            event.preventDefault();
            void submitAdd();
          }}
        >
          <input
            autoFocus
            placeholder={p.meta.placeholder}
            value={newText}
            maxLength={400}
            disabled={p.busy}
            onChange={e => setNewText(e.currentTarget.value)}
            onKeyDown={e => { if (e.key === "Escape") setAdding(false); }}
          />
          {p.meta.detailPlaceholder && (
            <input
              placeholder={p.meta.detailPlaceholder}
              value={newDetail}
              maxLength={120}
              disabled={p.busy}
              onChange={e => setNewDetail(e.currentTarget.value)}
              onKeyDown={e => { if (e.key === "Escape") setAdding(false); }}
            />
          )}
          <div className="pf-inline-acts">
            <button type="submit" className="dbtn pri small" disabled={p.busy || !newText.trim()}>Save</button>
            <button type="button" className="dbtn quiet small" disabled={p.busy} onClick={() => setAdding(false)}>Cancel</button>
          </div>
        </form>
      )}

      {p.entries.length === 0 && !adding ? (
        <div className="pf-empty dmuted">Nothing yet</div>
      ) : (
        <ul className="pf-entries">
          {p.entries.map(entry => (
            <li key={entry.id} className="pf-entry">
              {editingId === entry.id ? (
                <form
                  className="pf-inline-form"
                  onSubmit={event => {
                    event.preventDefault();
                    void submitEdit();
                  }}
                >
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
                      placeholder={p.meta.detailPlaceholder}
                      value={editDetail}
                      maxLength={120}
                      disabled={p.busy}
                      onChange={e => setEditDetail(e.currentTarget.value)}
                      onKeyDown={e => { if (e.key === "Escape") setEditingId(null); }}
                    />
                  )}
                  <div className="pf-inline-acts">
                    <button type="submit" className="dbtn pri small" disabled={p.busy || !editText.trim()}>Save</button>
                    <button type="button" className="dbtn quiet small" disabled={p.busy} onClick={() => setEditingId(null)}>Cancel</button>
                  </div>
                </form>
              ) : (
                <>
                  <div className="pf-entry-body">
                    <span className="pf-entry-text">{entry.text}</span>
                    <div className="pf-entry-meta">
                      {entry.detail && <span className="pf-detail-pill">{entry.detail}</span>}
                      <span className="pf-src" title={sourceLabel(entry.source)}>{sourceLabel(entry.source)}</span>
                    </div>
                  </div>
                  <div className="pf-entry-acts">
                    <button type="button" className="dbtn quiet small" title="Edit" aria-label="Edit" disabled={p.busy} onClick={() => startEdit(entry)}>
                      <Icon name="edit" size={12} />
                    </button>
                    <button type="button" className="dbtn quiet small warn" title="Delete" aria-label="Delete" disabled={p.busy} onClick={() => p.onDelete(entry.id)}>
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
  );
}

function PeopleTab(p: {
  people: readonly PersonProfile[];
  query: string;
  selectedId: string | null;
  busy: boolean;
  onQuery(query: string): void;
  onSelect(id: string): void;
  onSave(draft: PersonDraft): Promise<PersonProfile | null>;
  onDelete(id: string): void;
}) {
  const [editing, setEditing] = useState<PersonDraft | null>(null);
  const filtered = filterPeople(p.people, p.query);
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

  return (
    <div className="pf-people-wrap">
      <div className="pf-people-bar">
        <input
          type="search"
          placeholder="Search people, relationships, places, projects…"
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
      ) : p.people.length === 0 ? (
        <div className="dempty">
          <b className="dbig">No people profiled yet.</b>
          <span className="dmuted dblock">Click Curate to build profiles from your memories, or add someone yourself.</span>
          <button type="button" className="dbtn pri" disabled={p.busy} onClick={startNew}>Add person</button>
        </div>
      ) : (
        <div className="pf-people-split">
          <div className="pf-people-list" role="listbox" aria-label="People">
            {filtered.length === 0 ? (
              <div className="dpad dmuted">No matching people.</div>
            ) : filtered.map(person => {
              const active = selected?.id === person.id;
              return (
                <button
                  key={person.id}
                  type="button"
                  role="option"
                  aria-selected={active}
                  className={`pf-person-row${active ? " active" : ""}`}
                  onClick={() => p.onSelect(person.id)}
                >
                  <div className="pf-person-row-top">
                    <b>{person.name}</b>
                    {person.relation && <span className="pf-rel-badge">{person.relation}</span>}
                  </div>
                  <small className="dmuted">
                    {[
                      person.summary || person.facts[0] || "",
                      person.relations.length > 0 ? `${person.relations.length} link${person.relations.length === 1 ? "" : "s"}` : "",
                    ].filter(Boolean).join(" · ") || "No notes yet"}
                  </small>
                </button>
              );
            })}
          </div>

          <div className="pf-person-detail">
            {selected ? (
              <PersonDetailCard
                person={selected}
                allPeople={p.people}
                busy={p.busy}
                onSelectPerson={p.onSelect}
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

function PersonDetailCard(p: {
  person: PersonProfile;
  allPeople: readonly PersonProfile[];
  busy: boolean;
  onSelectPerson(id: string): void;
  onEdit(): void;
  onDelete(): void;
}) {
  const { person } = p;
  const canDelete = !person.id.startsWith("entity:");

  return (
    <div className="dcard pf-detail-card">
      <div className="pf-detail-head">
        <div>
          <div className="pf-detail-title">
            <h2>{person.name}</h2>
            {person.relation && <span className="pf-rel-badge lg">{person.relation}</span>}
          </div>
          {person.aliases.length > 0 && (
            <small className="dmuted">Also known as: {person.aliases.join(", ")}</small>
          )}
        </div>
        <div className="pf-detail-acts">
          <span className="pf-src">{sourceLabel(person.source)}</span>
          <button type="button" className="dbtn small" disabled={p.busy} onClick={p.onEdit}>
            <Icon name="edit" size={12} />
            Edit
          </button>
          {canDelete && (
            <button type="button" className="dbtn quiet small warn" disabled={p.busy} onClick={p.onDelete}>
              <Icon name="remove" size={12} />
              Delete
            </button>
          )}
        </div>
      </div>

      {person.summary && <p className="pf-summary">{person.summary}</p>}

      <div className="pf-detail-block">
        <h4>Relations & Connections</h4>
        {person.relations.length === 0 ? (
          <div className="dmuted pf-empty">No linked entities yet.</div>
        ) : (
          <div className="pf-rel-list">
            {person.relations.map((rel, idx) => {
              const linkedPerson = findPersonTarget(p.allPeople, rel);
              const color = entityKindColor(rel.target_kind);
              const targetChip = linkedPerson ? (
                <button
                  type="button"
                  className="pf-entity-link"
                  style={{ borderColor: color }}
                  onClick={() => p.onSelectPerson(linkedPerson.id)}
                >
                  <span className="pf-kind-dot" style={{ background: color }} />
                  {rel.target_name}
                </button>
              ) : (
                <span className="pf-entity-tag" style={{ borderColor: color }}>
                  <span className="pf-kind-dot" style={{ background: color }} />
                  {rel.target_name}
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
        )}
      </div>

      <div className="pf-detail-block">
        <h4>Facts & Notes</h4>
        {person.facts.length === 0 ? (
          <div className="dmuted pf-empty">No notes recorded yet.</div>
        ) : (
          <ul className="pf-facts">
            {person.facts.map((fact, idx) => <li key={idx}>{fact}</li>)}
          </ul>
        )}
      </div>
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
      className="dcard pf-editor"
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
        <span>Facts & notes (one per line)</span>
        <textarea rows={4} value={factsText} placeholder="Likes espresso&#10;Birthday is May 14&#10;Works on design systems" disabled={p.busy} onChange={e => setFactsText(e.currentTarget.value)} />
      </label>

      <div className="dfield">
        <span>Relations to other people, places, or things</span>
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
