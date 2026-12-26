import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  scan,
  requestPermissions,
  Format,
  cancel,
} from "@tauri-apps/plugin-barcode-scanner";
import { ScanLine } from "lucide-react";
import { AvatarFace } from "../desktop/src/ui/avatar.tsx";

import { decodeImage, type SignIn } from "../desktop/src/connect/qr.ts";
import { useBackHandler } from "./back";

export function Setup({
  busy,
  error,
  run,
  connected,
}: {
  busy: boolean;
  error: string;
  run: (action: () => Promise<void>) => void;
  connected: () => Promise<void>;
}) {
  const [address, setAddress] = useState("");
  const [code, setCode] = useState("");
  const [scanning, setScanning] = useState(false);
  useBackHandler(scanning, () => {
    void cancel().finally(() => setScanning(false));
  });
  async function connect(address: string, code: string) {
    await invoke("connect", { address, code });
    await connected();
  }

  async function read(value: string) {
    const fields = await invoke<SignIn>("scan_assistant", { value });
    if (!fields.address)
      throw new Error(
        "This QR code has no assistant address. Update Thingy on the other device and generate a new code.",
      );
    await connect(fields.address, fields.code ?? "");
  }

  async function camera() {
    if ((await requestPermissions()) !== "granted")
      throw new Error(
        "Allow camera access in Settings or enter the address below.",
      );
    setScanning(true);
    try {
      const result = await scan({ formats: [Format.QRCode], windowed: true });
      setScanning(false);
      await read(result.content);
    } catch (error) {
      if (error !== "cancelled") throw error;
    } finally {
      setScanning(false);
    }
  }
  if (scanning)
    return (
      <div className="scanner">
        <button
          className="dbtn"
          onClick={() => void cancel().finally(() => setScanning(false))}
        >
          Cancel scan
        </button>
      </div>
    );
  return (
    <div className="dconnect">
      <div className="dconnect-in">
        <AvatarFace mood="idle" />
        <h1>Set up your assistant</h1>
        <p>
          Scan a code from your server or a trusted device to connect
          immediately.
        </p>
        <button
          disabled={busy}
          className="dbtn pri"
          onClick={() => run(camera)}
        >
          <ScanLine size={19} /> {busy ? "Connecting…" : "Scan QR code"}
        </button>
        <label className="dbtn quiet">
          Open QR image
          <input
            type="file"
            accept="image/*"
            hidden
            disabled={busy}
            onChange={(event) => {
              const file = event.target.files?.[0];
              event.target.value = "";
              if (file) run(async () => read(await decodeImage(file)));
            }}
          />
        </label>
        {error && (
          <div className="derr" role="alert">
            {error}
          </div>
        )}
        <details style={{ width: "100%" }}>
          <summary style={{ color: "var(--muted)", fontSize: 14 }}>
            Enter manually
          </summary>
          <form
            className="dconnect-paste"
            onSubmit={(event) => {
              event.preventDefault();
              run(() => connect(address, code));
            }}
          >
            <label className="dfield">
              Assistant address
              <input
                required
                name="address"
                spellCheck={false}
                autoComplete="off"
                autoCapitalize="none"
                placeholder="iroh:…"
                value={address}
                disabled={busy}
                onChange={(event) => setAddress(event.target.value)}
              />
            </label>
            <label className="dfield">
              Invitation code
              <input
                placeholder="Optional for a new assistant"
                autoComplete="off"
                value={code}
                disabled={busy}
                onChange={(event) => setCode(event.target.value)}
              />
            </label>
            <button className="dbtn" disabled={busy || !address.trim()}>
              Connect
            </button>
          </form>
        </details>
      </div>
    </div>
  );
}

export type Invitation = { image: string; code: string; expires: number };
export async function invite(): Promise<Invitation> {
  const { toDataURL } = await import("qrcode");
  const [uri, code, seconds] = await invoke<[string, string, number]>("invite");
  const expires = Date.now() + seconds * 1000;
  return { image: await toDataURL(uri, { width: 640 }), code, expires };
}

export function LinkDevice({
  invitation,
  again,
  connected,
}: {
  invitation: Invitation;
  again: () => void;
  connected?: () => Promise<void>;
}) {
  const [now, tick] = useState(Date.now);
  const [scanning, setScanning] = useState(false);
  const [scanError, setScanError] = useState("");
  const [joining, setJoining] = useState(false);

  useBackHandler(scanning, () => {
    void cancel().finally(() => setScanning(false));
  });

  useEffect(() => {
    const id = setInterval(() => tick(Date.now()), 1000);
    return () => clearInterval(id);
  }, []);

  async function readScan(value: string) {
    setScanError("");
    setJoining(true);
    try {
      const fields = await invoke<SignIn>("scan_assistant", { value });
      if (!fields.address) {
        throw new Error(
          "This QR code has no assistant address. Update Thingy on the other device and generate a new code.",
        );
      }
      await invoke("connect", {
        address: fields.address,
        code: fields.code ?? "",
      });
      await connected?.();
    } catch (err) {
      setScanError(String(err));
    } finally {
      setJoining(false);
    }
  }

  async function scanQr() {
    setScanError("");
    try {
      if ((await requestPermissions()) !== "granted") {
        setScanError("Allow camera access in Settings or choose a QR image.");
        return;
      }
      setScanning(true);
      const result = await scan({ formats: [Format.QRCode], windowed: true });
      setScanning(false);
      await readScan(result.content);
    } catch (err) {
      if (err !== "cancelled") setScanError(String(err));
    } finally {
      setScanning(false);
    }
  }

  if (scanning) {
    return (
      <div className="scanner">
        <button
          className="dbtn"
          onClick={() => void cancel().finally(() => setScanning(false))}
        >
          Cancel scan
        </button>
      </div>
    );
  }

  const left = Math.ceil((invitation.expires - now) / 1000);
  return (
    <section className="pair">
      <h1>Link a device</h1>
      {left > 0 ? (
        <>
          <p>
            Choose Scan QR code on the new device. Only share this code with a
            device you trust.
          </p>
          <img src={invitation.image} alt="Device invitation" />
          <code>{invitation.code}</code>
          <p>
            Expires in {Math.floor(left / 60)}:
            {String(left % 60).padStart(2, "0")}
          </p>
        </>
      ) : (
        <button className="dbtn pri" onClick={again}>
          Get a new code
        </button>
      )}
      <button
        className="dbtn"
        disabled={joining}
        onClick={() => void scanQr()}
      >
        <ScanLine size={18} /> {joining ? "Connecting…" : "Scan QR code"}
      </button>
      <label className="dbtn quiet">
        Open QR image
        <input
          type="file"
          accept="image/*"
          hidden
          disabled={joining}
          onChange={(event) => {
            const file = event.target.files?.[0];
            event.target.value = "";
            if (file) {
              void decodeImage(file)
                .then(readScan)
                .catch((err) => setScanError(String(err)));
            }
          }}
        />
      </label>
      {scanError && (
        <div className="derr" role="alert">
          {scanError}
        </div>
      )}
    </section>
  );
}
