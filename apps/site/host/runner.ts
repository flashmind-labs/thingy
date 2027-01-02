// The host's runner: asks the website which assistants to start or erase,
// does it with Docker, and reports back. Each assistant is a Compose project
// of its own, a thingy-server and a Postgres; the first app that connects
// with its address owns it. The runner only calls out, so the host needs no
// open port.
//
//   THINGY_SITE=https://thingy.example.com THINGY_RUNNER_HOME=/srv/thingy \
//   THINGY_SERVER_IMAGE=thingy-server:1 node host/runner.ts
//
// THINGY_RUNNER_HOME holds server.toml, the one config every assistant
// reads (the model and the keys), and gets a folder per assistant. After
// editing server.toml, `node host/runner.ts restart` with the same
// environment restarts every assistant on it.
import { execFile } from "node:child_process";
import { randomBytes } from "node:crypto";
import { chmod, copyFile, mkdir, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

const run = promisify(execFile);

const ID = /^[0-9a-f]{16}$/;
const POLL_MS = 5_000;
/// How long a started server has to stay up before it counts as running.
const SETTLE_MS = 10_000;
/// How long a restart waits for an assistant's runs to end before it stops
/// the server anyway, which then lets them finish for up to its drain_secs.
const IDLE_WAIT_MS = 10 * 60_000;
/// Keys each assistant gets from its compose file: a shared config that has them would fight it.
const OWN_KEYS = /^\s*(secret_key|database_url)\s*=|^\s*\[(instance|login)\]/m;

export interface Start {
  id: string;
}

/// What the website hands out, checked before any of it reaches a path or a command.
export function work(body: unknown): { start: Start[]; remove: string[] } {
  const list = (value: unknown): unknown[] => (Array.isArray(value) ? value : []);
  const record = typeof body === "object" && body !== null ? Object.fromEntries(Object.entries(body)) : {};
  const start: Start[] = [], remove: string[] = [];

  for (const item of list(record.start)) {
    if (typeof item === "object" && item !== null && "id" in item && typeof item.id === "string" && ID.test(item.id)) start.push({ id: item.id });
  }

  for (const item of list(record.remove)) {
    if (typeof item === "object" && item !== null && "id" in item && typeof item.id === "string" && ID.test(item.id)) remove.push(item.id);
  }

  return { start, remove };
}

/// Refuses a shared config that sets what each assistant sets for itself:
/// its key file, its database and its single owner.
export function check(shared: string): void {
  if (OWN_KEYS.test(shared)) throw new Error("server.toml must not set secret_key, database_url, [instance] or [login]");
}

/// How many runs are going on, from what psql prints for the count; null
/// when it printed no number.
export function running(printed: string): number | null {
  const count = /^\s*(\d+)\s*$/.exec(printed)?.[1];

  return count === undefined ? null : Number(count);
}

/// The server's endpoint id, from what `thingy-server link` prints.
export function endpoint(printed: string): string | null {
  return /Server: ([0-9a-f]{64})\b/.exec(printed)?.[1] ?? null;
}

interface Host {
  site: string;
  home: string;
  image: string;
  headers: Record<string, string>;
}

function compose(host: Host, id: string, ...args: string[]) {
  const folder = join(host.home, "assistants", id);

  return run("docker", ["compose", "-p", `thingy-${id}`, "--project-directory", folder, "-f", join(folder, "compose.yaml"), ...args], {
    env: { ...process.env, THINGY_SERVER_IMAGE: host.image, THINGY_CONFIG: join(host.home, "server.toml") },
    maxBuffer: 4 * 1024 * 1024,
  });
}

/// Checks server.toml and lets the servers read it.
async function share(host: Host): Promise<void> {
  const path = join(host.home, "server.toml");
  check(await readFile(path, "utf8"));
  // The server inside runs as another user and has to read the config; the
  // folder around it is this user's alone.
  await chmod(host.home, 0o700);
  await chmod(path, 0o644);
}

async function place(folder: string): Promise<void> {
  await copyFile(fileURLToPath(new URL("compose.yaml", import.meta.url)), join(folder, "compose.yaml"));
}

/// Starts `wanted` and returns its address. Safe to run again for the same id.
async function start(host: Host, wanted: Start): Promise<string> {
  const folder = join(host.home, "assistants", wanted.id);
  await mkdir(folder, { recursive: true, mode: 0o700 });

  await share(host);
  await place(folder);
  await writeFile(join(folder, ".env"), `POSTGRES_PASSWORD=${randomBytes(24).toString("hex")}\n`, { mode: 0o600, flag: "wx" }).catch((e: NodeJS.ErrnoException) => {
    if (e.code !== "EEXIST") throw e;
  });

  // Makes the server's key in its volume and says whose it is.
  const linked = await compose(host, wanted.id, "run", "--rm", "--no-deps", "-T", "server", "link", "/data/config.toml");
  const id = endpoint(linked.stdout);
  if (!id) throw new Error("the server did not say its address");

  await compose(host, wanted.id, "up", "-d", "--wait", "--wait-timeout", "120");
  await sleep(SETTLE_MS);

  const { stdout } = await run("docker", ["inspect", "-f", "{{.State.Status}} {{.RestartCount}}", `thingy-${wanted.id}-server-1`]);
  if (stdout.trim() !== "running 0") throw new Error("the server did not stay up");

  return `iroh:${id}`;
}

/// Waits up to IDLE_WAIT_MS for assistant `id` to have no run going on, so a
/// restart cuts nothing off and the server is down only while it starts.
/// The old server has to stop before the new one starts, as both use the
/// same key, so anything still running then delays the restart by its drain.
async function idle(host: Host, id: string): Promise<void> {
  const until = Date.now() + IDLE_WAIT_MS;

  while (Date.now() < until) {
    const counted = await compose(host, id, "exec", "-T", "postgres", "psql", "-U", "thingy", "-d", "thingy", "-tAc", "SELECT count(*) FROM runs WHERE status = 'running'").then(
      ({ stdout }) => running(stdout),
      () => null,
    );
    if (counted === null || counted === 0) return;

    console.log(`${id} has ${counted} runs going on; waiting for them before restarting`);
    await sleep(POLL_MS);
  }
}

/// Recreates every assistant's server, so each reads server.toml again. A
/// plain restart could keep a file the editor replaced; the key stays in the
/// volume, so the addresses do not change. Each waits for its runs to end
/// first; one that starts meanwhile gets the stopping server's drain.
async function restart(host: Host): Promise<void> {
  await share(host);
  const folder = join(host.home, "assistants");
  const ids = (await readdir(folder).catch(() => [])).filter(id => ID.test(id));

  for (const id of ids) {
    await place(join(folder, id));
    await idle(host, id);
    await compose(host, id, "up", "-d", "--no-deps", "--force-recreate", "--wait", "--wait-timeout", "120", "server");
    // Then whatever else the project lacks or has changed, such as a profile turned on since it started.
    await compose(host, id, "up", "-d", "--wait", "--wait-timeout", "120");
    console.log(`restarted ${id}`);
  }
}

async function erase(host: Host, id: string): Promise<void> {
  const folder = join(host.home, "assistants", id);
  // A folder that is gone was erased before the report got through.
  const there = await readFile(join(folder, "compose.yaml")).then(() => true, () => false);
  if (there) await compose(host, id, "down", "--volumes", "--remove-orphans");

  await rm(folder, { recursive: true, force: true });
}

async function report(host: Host, body: object): Promise<void> {
  const response = await fetch(`${host.site}/runner/report`, { method: "POST", headers: { ...host.headers, "content-type": "application/json" }, body: JSON.stringify(body) });
  if (!response.ok) throw new Error(`the website refused a report: ${response.status}`);
}

async function round(host: Host): Promise<void> {
  const response = await fetch(`${host.site}/runner/work`, { headers: host.headers, redirect: "manual" });
  if (!response.ok) throw new Error(`the website refused the runner: ${response.status}`);

  const todo = work(await response.json());

  for (const id of todo.remove) {
    await erase(host, id);
    await report(host, { id, result: "removed" });
    console.log(`erased ${id}`);
  }

  for (const wanted of todo.start) {
    try {
      const address = await start(host, wanted);
      await report(host, { id: wanted.id, result: "ready", address });
      console.log(`started ${wanted.id}`);
    } catch (e) {
      // The whole error stays in this log; the page gets a line with nothing private in it.
      console.error(`could not start ${wanted.id}:`, e);
      await report(host, { id: wanted.id, result: "failed", error: "The host could not start the server." });
    }
  }
}

function need(name: string): string {
  const value = process.env[name];
  if (!value) throw new Error(`set ${name}`);

  return value;
}

async function main(mode: string | undefined): Promise<void> {
  const client = process.env.CF_ACCESS_CLIENT_ID, secret = process.env.CF_ACCESS_CLIENT_SECRET;
  const host: Host = {
    site: need("THINGY_SITE").replace(/\/+$/, ""),
    home: need("THINGY_RUNNER_HOME"),
    image: need("THINGY_SERVER_IMAGE"),
    headers: client && secret ? { "CF-Access-Client-Id": client, "CF-Access-Client-Secret": secret } : {},
  };

  if (mode === "restart") return restart(host);
  if (mode !== undefined) throw new Error(`unknown mode ${mode}: run with no argument, or restart`);

  let stopping = false;
  const stop = new AbortController();
  for (const signal of ["SIGINT", "SIGTERM"] as const) {
    process.on(signal, () => {
      stopping = true;
      stop.abort();
    });
  }

  console.log(`the runner asks ${host.site} for work`);

  while (!stopping) {
    await round(host).catch(e => console.error("a round failed:", e));
    await sleep(POLL_MS, null, { signal: stop.signal }).catch(() => null);
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) await main(process.argv[2]);
