// The website on this machine, without Cloudflare: every visitor is
// DEV_EMAIL and every request under /runner/ is the runner. For trying the
// pages and the host's runner together; never deployed.
import { createServer } from "node:http";
import { answer, registration } from "../src/site.ts";
import { open } from "./sqlite.ts";

const port = Number.parseInt(process.env.PORT ?? "8788", 10);
const email = process.env.DEV_EMAIL ?? "ana@example.com";
const db = open(process.env.DEV_DATABASE ?? ":memory:");

const server = createServer(async (incoming, outgoing) => {
  const chunks: Buffer[] = [];
  for await (const chunk of incoming) chunks.push(Buffer.from(chunk));

  const headers = new Headers();
  for (const [name, value] of Object.entries(incoming.headers)) {
    if (typeof value === "string") headers.set(name, value);
  }

  const method = incoming.method ?? "GET";
  const request = new Request(`http://${incoming.headers.host ?? `localhost:${port}`}${incoming.url ?? "/"}`, {
    method,
    headers,
    body: method === "GET" || method === "HEAD" ? null : Buffer.concat(chunks),
  });

  const response = await answer(
    request,
    db,
    { allowedDomains: "", allowedEmails: email, registration: registration(process.env.REGISTRATION ?? "open"), runnerClient: "dev", limit: 1, appScheme: "thingy" },
    async asking => (new URL(asking.url).pathname.startsWith("/runner/") ? { kind: "runner", client: "dev" } : { kind: "person", email }),
  );

  outgoing.writeHead(response.status, Object.fromEntries(response.headers));
  outgoing.end(Buffer.from(await response.arrayBuffer()));
});

server.listen(port, "127.0.0.1", () => console.log(`the website is at http://localhost:${port} as ${email}`));
