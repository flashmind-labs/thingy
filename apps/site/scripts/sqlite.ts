// The website's database on SQLite, for the tests and for `npm run dev`.
import { readdirSync, readFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import type { Db, Statement } from "../src/store.ts";

export function open(path = ":memory:"): Db {
  const database = new DatabaseSync(path);
  database.exec("CREATE TABLE IF NOT EXISTS migrations (name TEXT PRIMARY KEY)");
  const folder = new URL("../migrations/", import.meta.url);

  for (const name of readdirSync(folder).filter(file => file.endsWith(".sql")).sort()) {
    if (database.prepare("SELECT name FROM migrations WHERE name = ?").get(name)) continue;

    database.exec(readFileSync(new URL(name, folder), "utf8"));
    database.prepare("INSERT INTO migrations (name) VALUES (?)").run(name);
  }

  const statement = (sql: string, values: (string | number | null)[]): Statement => ({
    bind: (...bound) => statement(sql, bound),
    first: async () => {
      const row = database.prepare(sql).get(...values);
      return row ? { ...row } : null;
    },
    all: async () => ({ results: database.prepare(sql).all(...values).map(row => ({ ...row })) }),
    run: async () => database.prepare(sql).run(...values),
  });

  return { prepare: sql => statement(sql, []) };
}
