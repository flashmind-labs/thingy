import { useEffect, useState, type ChangeEvent } from "react";
import { invoke } from "../ui/tauri.ts";
import {
  backendLabel,
  backendSettingsSchema,
  copySources,
  formatImportReport,
  importReportSchema,
  orderImportChunks,
  parseImportFile,
  savedMemoryExportSchema,
  type MemoryBackendKind,
  type MemoryBackendSettings,
} from "./memory-backend-state.ts";

const BACKEND_ABOUT: Record<MemoryBackendKind, string> = {
  native: "Built-in stores scoped memories on your server with version history, entity graph and improvement runs.",
  honcho: "Using Honcho in an isolated per-account workspace. Version history, graph and improvement runs are off.",
  hindsight: "Using Hindsight on your server. It learns from chats and can reflect on memories. Graph and improvement runs are off.",
};

interface Props {
  settings: MemoryBackendSettings;
  today: string;
  onSaved(next: MemoryBackendSettings | null): void;
}

export function MemoryBackendSetting({ settings, today, onSaved }: Props) {
  const [picked, setPicked] = useState<MemoryBackendKind>(settings.backend);
  const [baseUrl, setBaseUrl] = useState(settings.honcho_base_url);
  const [prefix, setPrefix] = useState(settings.honcho_workspace_prefix);
  const [saveMessages, setSaveMessages] = useState(settings.honcho_save_messages);
  const [apiKey, setApiKey] = useState("");
  const [clearKey, setClearKey] = useState(false);
  const [copyOnSwitch, setCopyOnSwitch] = useState(false);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState("");
  const [problem, setProblem] = useState("");

  useEffect(() => {
    setPicked(settings.backend);
    setBaseUrl(settings.honcho_base_url);
    setPrefix(settings.honcho_workspace_prefix);
    setSaveMessages(settings.honcho_save_messages);
    setApiKey("");
    setClearKey(false);
    setCopyOnSwitch(false);
  }, [
    settings.backend,
    settings.honcho_base_url,
    settings.honcho_workspace_prefix,
    settings.honcho_save_messages,
    settings.honcho_has_key,
  ]);

  const switching = picked !== settings.backend;
  const sourceIfCopied = settings.backend;
  const sources = copySources(settings);
  const dirtyHoncho = picked === "honcho" && (
    apiKey.trim().length > 0
    || baseUrl.trim() !== settings.honcho_base_url
    || prefix.trim() !== settings.honcho_workspace_prefix
    || saveMessages !== settings.honcho_save_messages
  );
  const showApply = switching || dirtyHoncho || (picked === "native" && clearKey);

  async function applyBackend() {
    setBusy(true);
    setProblem("");
    setNotice("");
    const previousBackend = settings.backend;
    const deferClearKey = switching && copyOnSwitch && picked === "native" && clearKey;

    try {
      const trimmedKey = apiKey.trim();
      const rawUpdated = await invoke("set_memory_backend", {
        backend: picked,
        honcho_base_url: picked === "honcho" ? baseUrl.trim() : null,
        honcho_workspace_prefix: picked === "honcho" ? prefix.trim() : null,
        honcho_save_messages: picked === "honcho" ? saveMessages : null,
        honcho_timeout_ms: null,
        honcho_max_cosine_distance: null,
        api_key: picked === "honcho" && trimmedKey.length > 0 ? trimmedKey : null,
        clear_api_key: picked === "native" && clearKey && !deferClearKey,
      });
      let updated = backendSettingsSchema.parse(rawUpdated);
      setApiKey("");

      if (switching && copyOnSwitch) {
        try {
          const rawReport = await invoke("copy_memories_from_backend", { source: previousBackend });
          const report = importReportSchema.parse(rawReport);

          if (deferClearKey) {
            const rawCleared = await invoke("set_memory_backend", {
              backend: "native",
              honcho_base_url: null,
              honcho_workspace_prefix: null,
              honcho_save_messages: null,
              honcho_timeout_ms: null,
              honcho_max_cosine_distance: null,
              api_key: null,
              clear_api_key: true,
            });
            updated = backendSettingsSchema.parse(rawCleared);
          }

          setClearKey(false);
          onSaved(updated);
          setNotice(
            `Switched to ${backendLabel(updated.backend)}. ${formatImportReport(report, `Copied from ${backendLabel(previousBackend)}:`)}`,
          );
        } catch (copyErr) {
          onSaved(updated);
          const keptNote = deferClearKey ? " Saved Honcho key was kept so you can retry." : "";
          setProblem(
            `Switched to ${backendLabel(updated.backend)}, but copying memories from ${backendLabel(previousBackend)} failed: ${String(copyErr)}.${keptNote}`,
          );
        }
        return;
      }

      setClearKey(false);
      onSaved(updated);
      setNotice(
        switching
          ? `Switched active memory backend to ${backendLabel(updated.backend)}.`
          : `Saved ${backendLabel(updated.backend)} settings.`,
      );
    } catch (err) {
      setProblem(String(err));
    } finally {
      setBusy(false);
    }
  }

  async function handleExport() {
    setBusy(true);
    setProblem("");
    setNotice("");

    try {
      const rawSaved = await invoke("save_memory_export", { today });
      const saved = savedMemoryExportSchema.parse(rawSaved);
      setNotice(
        `Exported ${saved.count} ${saved.count === 1 ? "memory" : "memories"} from ${backendLabel(saved.backend)} to ${saved.path}.`,
      );
    } catch (err) {
      setProblem(String(err));
    } finally {
      setBusy(false);
    }
  }

  async function handleImportFile(event: ChangeEvent<HTMLInputElement>) {
    const file = event.currentTarget.files?.[0] ?? null;
    event.currentTarget.value = "";
    if (file === null) return;

    setBusy(true);
    setProblem("");
    setNotice("");

    try {
      const text = await file.text();
      const parsed = parseImportFile(text);
      if (!parsed.ok) {
        setProblem(parsed.error);
        return;
      }
      const report = { imported: 0, skipped_duplicates: 0, omitted_metadata: 0 };
      for (const slice of orderImportChunks(parsed.memories, 500)) {
        const rawReport = await invoke("import_memories", { memories: slice });
        const part = importReportSchema.parse(rawReport);
        report.imported += part.imported;
        report.skipped_duplicates += part.skipped_duplicates;
        report.omitted_metadata += part.omitted_metadata;
      }
      onSaved(null);
      setNotice(formatImportReport(report, `Imported into ${backendLabel(settings.backend)}:`));
    } catch (err) {
      setProblem(String(err));
    } finally {
      setBusy(false);
    }
  }

  async function handleCopyFrom(source: MemoryBackendKind) {
    setBusy(true);
    setProblem("");
    setNotice("");

    try {
      const rawReport = await invoke("copy_memories_from_backend", { source });
      const report = importReportSchema.parse(rawReport);
      onSaved(null);
      setNotice(formatImportReport(report, `Copied from ${backendLabel(source)} into ${backendLabel(settings.backend)}:`));
    } catch (err) {
      setProblem(String(err));
    } finally {
      setBusy(false);
    }
  }

  return <>
    <div className="dtoggle">
      <span>
        <b>Memory backend</b>
        <small>
          {BACKEND_ABOUT[settings.backend]}
        </small>
      </span>
    </div>
    <div className="dchips dgap" role="radiogroup" aria-label="Choose memory backend">
      <button
        type="button"
        className="dchip"
        role="radio"
        aria-checked={picked === "native"}
        aria-pressed={picked === "native"}
        disabled={busy}
        onClick={() => setPicked("native")}
      >
        Built-in
      </button>
      <button
        type="button"
        className="dchip"
        role="radio"
        aria-checked={picked === "honcho"}
        aria-pressed={picked === "honcho"}
        disabled={busy}
        onClick={() => setPicked("honcho")}
      >
        Honcho
      </button>
      {(settings.hindsight_available || settings.backend === "hindsight") && <button
        type="button"
        className="dchip"
        role="radio"
        aria-checked={picked === "hindsight"}
        aria-pressed={picked === "hindsight"}
        disabled={busy}
        onClick={() => setPicked("hindsight")}
      >
        Hindsight
      </button>}
    </div>

    {(picked === "honcho" || (picked === "native" && settings.honcho_has_key) || switching || showApply) && <div className="dset-nest">
      <div className="mi-setup">
        {picked === "honcho" && <>
          <label className="dfield">
            <span>Honcho API key{settings.honcho_has_key && settings.honcho_key_last4 !== null ? ` (saved ••••${settings.honcho_key_last4})` : ""}</span>
            <input
              type="password"
              aria-label="Honcho API key"
              autoComplete="off"
              spellCheck={false}
              placeholder={settings.honcho_has_key ? "Leave empty to keep saved key" : "Enter Honcho API key"}
              value={apiKey}
              disabled={busy}
              onChange={event => setApiKey(event.currentTarget.value)}
            />
          </label>
          <label className="dfield">
            <span>Honcho base URL</span>
            <input
              type="url"
              aria-label="Honcho base URL"
              autoComplete="off"
              spellCheck={false}
              value={baseUrl}
              disabled={busy}
              onChange={event => setBaseUrl(event.currentTarget.value)}
            />
          </label>
          <label className="dfield">
            <span>Workspace prefix</span>
            <input
              type="text"
              aria-label="Workspace prefix"
              autoComplete="off"
              spellCheck={false}
              value={prefix}
              disabled={busy}
              onChange={event => setPrefix(event.currentTarget.value)}
            />
          </label>
          <label>
            <input
              type="checkbox"
              checked={saveMessages}
              disabled={busy}
              onChange={event => setSaveMessages(event.currentTarget.checked)}
            />
            Sync redacted chat turns to Honcho sessions
          </label>
        </>}

        {picked === "native" && settings.honcho_has_key && <label>
          <input
            type="checkbox"
            checked={clearKey}
            disabled={busy}
            onChange={event => setClearKey(event.currentTarget.checked)}
          />
          Remove saved Honcho API key{settings.honcho_key_last4 !== null ? ` (••••${settings.honcho_key_last4})` : ""}
        </label>}

        {switching && <label>
          <input
            type="checkbox"
            checked={copyOnSwitch}
            disabled={busy}
            onChange={event => setCopyOnSwitch(event.currentTarget.checked)}
          />
          Copy memories from {backendLabel(sourceIfCopied)} into {backendLabel(picked)} after switching
        </label>}

        {showApply && <div className="dline">
          <button
            type="button"
            className="dbtn pri"
            disabled={busy || (picked === "honcho" && !settings.honcho_has_key && apiKey.trim().length === 0)}
            onClick={() => void applyBackend()}
          >
            {switching ? `Switch to ${backendLabel(picked)}` : picked === "honcho" ? "Save Honcho settings" : "Remove saved Honcho key"}
          </button>
        </div>}
      </div>
    </div>}

    <div className="dtoggle">
      <span>
        <b>Import and export memories</b>
        <small>
          Export active memories from {backendLabel(settings.backend)} as JSON, import a JSON backup, or copy memories from another backend. Duplicate memories in the same scope are skipped.
        </small>
      </span>
    </div>
    <div className="dline dgap">
      <button type="button" className="dbtn" disabled={busy} onClick={() => void handleExport()}>
        Export JSON
      </button>
      <label className="dbtn">
        Import JSON
        <input
          hidden
          type="file"
          aria-label="Import memories JSON file"
          accept=".json,application/json"
          disabled={busy}
          onChange={event => void handleImportFile(event)}
        />
      </label>
      {sources.map(source => <button
        key={source}
        type="button"
        className="dbtn"
        disabled={busy}
        onClick={() => void handleCopyFrom(source)}
      >
        Copy from {backendLabel(source)}
      </button>)}
    </div>

    {problem && <div role="alert" className="derr dpad">{problem}</div>}
    {notice && <div role="status" className="dmuted dpad">{notice}</div>}
  </>;
}
