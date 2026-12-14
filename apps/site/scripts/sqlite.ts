// The website's database on SQLite, for the tests and for `npm run dev`.
import { readFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import type { Db, Statement } from "../src/store.ts";

export function open(path = ":memory:"): Db {
  const database = new DatabaseSync(path);
  const made = database.prepare("SELECT name FROM sqlite_master WHERE name = 'assistants'").get();
  if (!made) database.exec(readFileSync(new URL("../migrations/0001_assistants.sql", import.meta.url), "utf8"));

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
