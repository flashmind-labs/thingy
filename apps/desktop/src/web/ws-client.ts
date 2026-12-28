// Multiplexed msgpack-over-WebSocket client for thingy-server (/v1/ws).
import { decode, encode } from "@msgpack/msgpack";
import { decompress } from "fzstd";
import { getIdentity, signSessionStart } from "./identity.ts";
import { MOBILE } from "../ui/platform.ts";

export interface ServerInfo {
  id: string;
  login: boolean;
}

export interface SessionToken {
  token: string;
  expires_in: number;
}

export type AppEventListener = (event: unknown) => void;
export type ConnectionListener = (reconnecting: boolean) => void;

interface PendingCall {
  kind: "call";
  resolve: (value: unknown) => void;
  reject: (err: Error) => void;
}

interface PendingStream {
  kind: "stream";
  onFrame: (frame: unknown) => void;
  resolve: () => void;
  reject: (err: Error) => void;
}

type Pending = PendingCall | PendingStream;

type ServerFrame =
  | { type: "authed"; server: string; key: string; guest: boolean }
  | { type: "auth_error"; status: number; refused: string | null; error: unknown }
  | { type: "reply"; id: number; body: Uint8Array }
  | { type: "frame"; id: number; body: Uint8Array }
  | { type: "done"; id: number }
  | { type: "error"; id: number; status: number; refused: string | null; error: unknown }
  | { type: "event"; body: Uint8Array }
  | { type: "pong" };

/// A message as the socket carries it: a long one may come compressed.
type SocketMessage = ServerFrame | { type: "zstd"; body: Uint8Array };

function readFrame(data: ArrayBuffer): ServerFrame {
  const message = decode(new Uint8Array(data)) as SocketMessage;
  return message.type === "zstd" ? decode(decompress(message.body)) as ServerFrame : message;
}

const ADDRESS_KEY = "thingy.web.serverUrl.v1";

function decodeApiErrorMessage(err: unknown): string {
  if (Array.isArray(err)) {
    // wire_enum! ApiError: 0 BadRequest { message }, 1 Unauthorized, 2 NotFound, 3 Conflict { message }, 4 Internal
    const tag = err[0];
    if (tag === 0 || tag === 3) return typeof err[1] === "string" ? err[1] : "Request failed";
    if (tag === 1) return "Unauthorized";
    if (tag === 2) return "Not found";
    if (tag === 4) return "Server error";
  }
  return typeof err === "string" ? err : "Request failed";
}

export class ThingyWsClient {
  private baseUrl: string;
  private socket: WebSocket | null = null;
  private connecting: Promise<void> | null = null;
  private nextId = 1;
  private pending = new Map<number, Pending>();
  private eventListeners = new Set<AppEventListener>();
  private connectionListeners = new Set<ConnectionListener>();
  private token: string | null = null;
  private tokenExpiresAt = 0;
  private serverId: string | null = null;
  private isGuest = false;
  private refused: string | null = null;
  private lastNoticeId: number | null = null;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private pingTimer: ReturnType<typeof setInterval> | null = null;
  private closed = false;

  constructor() {
    this.baseUrl = (readSavedServerUrl() ?? defaultOrigin()).replace(/\/+$/, "");
  }

  getServerUrl(): string {
    return this.baseUrl;
  }

  getServerId(): string | null {
    return this.serverId;
  }

  setServerUrl(url: string): void {
    const clean = url.trim().replace(/\/+$/, "");
    this.baseUrl = clean || defaultOrigin();
    saveServerUrl(this.baseUrl);
    this.disconnect();
    this.token = null;
    this.tokenExpiresAt = 0;
    this.serverId = null;
    this.refused = null;
  }

  getRefusal(): string | null {
    return this.refused;
  }

  isGuestSession(): boolean {
    return this.isGuest;
  }

  onEvent(listener: AppEventListener): () => void {
    this.eventListeners.add(listener);
    return () => this.eventListeners.delete(listener);
  }

  onConnectionChange(listener: ConnectionListener): () => void {
    this.connectionListeners.add(listener);
    return () => this.connectionListeners.delete(listener);
  }

  private notifyConnection(reconnecting: boolean): void {
    for (const fn of this.connectionListeners) fn(reconnecting);
  }

  disconnect(): void {
    this.closed = true;
    if (this.reconnectTimer !== null) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    if (this.pingTimer !== null) {
      clearInterval(this.pingTimer);
      this.pingTimer = null;
    }
    if (this.socket) {
      this.socket.close();
      this.socket = null;
    }
    this.connecting = null;
    this.failAllPending(new Error("Connection closed"));
  }

  async ensureConnected(): Promise<void> {
    this.closed = false;
    if (this.socket && this.socket.readyState === WebSocket.OPEN && this.token && Date.now() < this.tokenExpiresAt - 60_000) {
      return;
    }
    if (this.connecting) return this.connecting;

    this.connecting = this.connectOnce().finally(() => {
      this.connecting = null;
    });
    return this.connecting;
  }

  private async fetchServerInfo(): Promise<ServerInfo> {
    const res = await fetch(`${this.baseUrl}/v1/server`, { method: "GET" });
    if (!res.ok) throw new Error(`Server info failed (${res.status})`);
    const bytes = new Uint8Array(await res.arrayBuffer());
    return decode(bytes) as ServerInfo;
  }

  private async mintSessionToken(): Promise<string> {
    if (this.token && Date.now() < this.tokenExpiresAt - 60_000) {
      return this.token;
    }
    const info = this.serverId ? { id: this.serverId, login: false } : await this.fetchServerInfo();
    this.serverId = info.id;

    const identity = await getIdentity();
    const at = Math.floor(Date.now() / 1000);
    const start = await signSessionStart(identity, info.id, at);

    const res = await fetch(`${this.baseUrl}/v1/session`, {
      method: "POST",
      headers: { "Content-Type": "application/msgpack" },
      body: encode(start),
    });
    if (!res.ok) {
      throw new Error(`Session start failed (${res.status})`);
    }
    const reply = decode(new Uint8Array(await res.arrayBuffer())) as SessionToken;
    this.token = reply.token;
    this.tokenExpiresAt = Date.now() + Math.max(60, reply.expires_in) * 1000;
    return this.token;
  }

  private async connectOnce(): Promise<void> {
    const token = await this.mintSessionToken();
    const wsUrl = toWsUrl(this.baseUrl) + "/v1/ws";

    await new Promise<void>((resolve, reject) => {
      const ws = new WebSocket(wsUrl);
      ws.binaryType = "arraybuffer";
      let settled = false;

      const fail = (err: Error) => {
        if (!settled) {
          settled = true;
          reject(err);
        }
      };

      ws.onopen = () => {
        const authFrame = encode({
          type: "auth",
          token,
          platform: MOBILE ? "ios" : "macos",
          after: this.lastNoticeId,
          zstd: true,
        });
        ws.send(authFrame);
      };

      ws.onmessage = ev => {
        if (!(ev.data instanceof ArrayBuffer)) return;
        const msg = readFrame(ev.data);

        if (!settled) {
          if (msg.type === "authed") {
            settled = true;
            this.socket = ws;
            this.isGuest = msg.guest;
            this.refused = null;
            this.notifyConnection(false);
            this.startPing();
            resolve();
            return;
          }
          if (msg.type === "auth_error") {
            this.refused = msg.refused;
            ws.close();
            fail(new Error(decodeApiErrorMessage(msg.error)));
            return;
          }
        }

        this.handleFrame(msg);
      };

      ws.onerror = () => {
        fail(new Error("WebSocket connection error"));
      };

      ws.onclose = () => {
        if (this.socket === ws) {
          this.socket = null;
          if (this.pingTimer !== null) {
            clearInterval(this.pingTimer);
            this.pingTimer = null;
          }
          this.failAllPending(new Error("Connection lost"));
          if (!this.closed) {
            this.notifyConnection(true);
            this.scheduleReconnect();
          }
        }
        fail(new Error("WebSocket closed before auth"));
      };
    });
  }

  private startPing(): void {
    if (this.pingTimer !== null) clearInterval(this.pingTimer);
    this.pingTimer = setInterval(() => {
      if (this.socket && this.socket.readyState === WebSocket.OPEN) {
        this.socket.send(encode({ type: "ping" }));
      }
    }, 25_000);
  }

  private scheduleReconnect(): void {
    if (this.reconnectTimer !== null || this.closed) return;
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      if (this.closed) return;
      void this.ensureConnected().catch(() => {
        if (!this.closed) this.scheduleReconnect();
      });
    }, 3_000);
  }

  private failAllPending(err: Error): void {
    for (const [, entry] of this.pending) {
      entry.reject(err);
    }
    this.pending.clear();
  }

  private handleFrame(msg: ServerFrame): void {
    switch (msg.type) {
      case "pong":
        return;
      case "event": {
        const event = decode(msg.body);
        if (Array.isArray(event)) {
          // AppEvent::Notice = [0, id, notice], AppEvent::Resume = [3, after]
          if (event[0] === 0 && typeof event[1] === "number") {
            this.lastNoticeId = event[1];
          } else if (event[0] === 3 && typeof event[1] === "number") {
            this.lastNoticeId = event[1];
          }
        }
        for (const fn of this.eventListeners) fn(event);
        return;
      }
      case "reply": {
        const entry = this.pending.get(msg.id);
        if (!entry || entry.kind !== "call") return;
        this.pending.delete(msg.id);
        entry.resolve(decode(msg.body));
        return;
      }
      case "frame": {
        const entry = this.pending.get(msg.id);
        if (!entry || entry.kind !== "stream") return;
        entry.onFrame(decode(msg.body));
        return;
      }
      case "done": {
        const entry = this.pending.get(msg.id);
        if (!entry || entry.kind !== "stream") return;
        this.pending.delete(msg.id);
        entry.resolve();
        return;
      }
      case "error": {
        const entry = this.pending.get(msg.id);
        if (!entry) return;
        this.pending.delete(msg.id);
        if (msg.refused) this.refused = msg.refused;
        entry.reject(new Error(decodeApiErrorMessage(msg.error)));
        return;
      }
      case "authed": {
        this.isGuest = msg.guest;
        this.refused = null;
        return;
      }
      case "auth_error": {
        this.refused = msg.refused;
        return;
      }
    }
  }

  async call<T = unknown>(op: string, payload: Record<string, unknown> = {}): Promise<T> {
    await this.ensureConnected();
    const ws = this.socket;
    if (!ws || ws.readyState !== WebSocket.OPEN) {
      throw new Error("Not connected to server");
    }

    const id = this.nextId++;
    const body = encode(payload);

    return new Promise<T>((resolve, reject) => {
      this.pending.set(id, {
        kind: "call",
        resolve: value => resolve(value as T),
        reject,
      });
      ws.send(encode({ type: "request", id, op, body }));
    });
  }

  async stream<T = unknown>(
    op: string,
    payload: Record<string, unknown>,
    onFrame: (frame: T) => void,
  ): Promise<{ cancel: () => void; send: (up: unknown) => void; done: Promise<void> }> {
    await this.ensureConnected();
    const ws = this.socket;
    if (!ws || ws.readyState !== WebSocket.OPEN) {
      throw new Error("Not connected to server");
    }

    const id = this.nextId++;
    const body = encode(payload);

    const done = new Promise<void>((resolve, reject) => {
      this.pending.set(id, {
        kind: "stream",
        onFrame: frame => onFrame(frame as T),
        resolve,
        reject,
      });
      ws.send(encode({ type: "request", id, op, body }));
    });

    const cancel = () => {
      if (this.pending.delete(id) && this.socket?.readyState === WebSocket.OPEN) {
        this.socket.send(encode({ type: "cancel", id }));
      }
    };

    /// What follows a request that keeps sending (`Duplex`).
    const send = (up: unknown) => {
      if (this.pending.has(id) && this.socket?.readyState === WebSocket.OPEN) {
        this.socket.send(encode({ type: "chunk", id, body: encode(up), end: false }));
      }
    };

    return { cancel, send, done };
  }

  async reauth(): Promise<void> {
    this.token = null;
    this.tokenExpiresAt = 0;
    if (this.socket && this.socket.readyState === WebSocket.OPEN) {
      const token = await this.mintSessionToken();
      this.socket.send(
        encode({
          type: "auth",
          token,
          platform: MOBILE ? "ios" : "macos",
          after: this.lastNoticeId,
          zstd: true,
        }),
      );
      return;
    }
    await this.ensureConnected();
  }
}

function defaultOrigin(): string {
  if (typeof window !== "undefined" && window.location?.origin && window.location.origin !== "null") {
    return window.location.origin;
  }
  return "http://127.0.0.1:47122";
}

function toWsUrl(httpUrl: string): string {
  if (httpUrl.startsWith("https://")) return "wss://" + httpUrl.slice("https://".length);
  if (httpUrl.startsWith("http://")) return "ws://" + httpUrl.slice("http://".length);
  return httpUrl;
}

function readSavedServerUrl(): string | null {
  try {
    return localStorage.getItem(ADDRESS_KEY);
  } catch {
    return null;
  }
}

function saveServerUrl(url: string): void {
  try {
    localStorage.setItem(ADDRESS_KEY, url);
  } catch {
    // Ignore storage errors.
  }
}
