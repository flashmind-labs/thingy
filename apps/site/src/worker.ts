// The website where people create their assistant. Cloudflare Access stands
// in front of it and proves each visitor's email with a one-time code; this
// Worker checks what Access says and checks the email's domain again. The
// host's runner comes through Access too, with a service token.
import { caller } from "./access.ts";
import { answer, type Registration } from "./site.ts";

export interface Env {
  DB: D1Database;
  TEAM_DOMAIN: string;
  ACCESS_AUD: string;
  ALLOWED_DOMAINS: string;
  ALLOWED_EMAILS?: string;
  REGISTRATION?: string;
  RUNNER_CLIENT: string;
  MAX_ASSISTANTS: string;
  APP_SCHEME: string;
}

const DEFAULT_LIMIT = 20;

export default {
  fetch(request: Request, env: Env): Promise<Response> {
    const limit = Number.parseInt(env.MAX_ASSISTANTS, 10);
    const registration: Registration = env.REGISTRATION?.trim().toLowerCase() === "closed" ? "closed" : "open";

    return answer(
      request,
      env.DB,
      {
        allowedDomains: env.ALLOWED_DOMAINS,
        allowedEmails: env.ALLOWED_EMAILS ?? "",
        registration,
        runnerClient: env.RUNNER_CLIENT,
        limit: Number.isFinite(limit) ? limit : DEFAULT_LIMIT,
        appScheme: env.APP_SCHEME,
      },
      asking => caller(asking.headers.get("cf-access-jwt-assertion"), { teamDomain: env.TEAM_DOMAIN, audience: env.ACCESS_AUD }, Date.now() / 1000),
    );
  },
} satisfies ExportedHandler<Env>;
