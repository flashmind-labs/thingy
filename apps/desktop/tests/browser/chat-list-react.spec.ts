import { expect, test } from "@playwright/test";
import { captureRun, openDesktop, pageErrors } from "./harness.ts";

const session = (id: string, updated: number, extra: Record<string, unknown> = {}) => ({
  id,
  title: `Chat ${id}`,
  pinned: false,
  updated_at: updated,
  ...extra,
});

test("chat rename keeps a draft during refresh and sends it", async ({ page }) => {
  await openDesktop(page, { status: { link: 'linked', signed_out: false, server: true, live: false, session: null }, list_sessions: [session('one', 1)] });
  await page.evaluate(() => window.__navigation.open('chats'));
  const search = page.getByPlaceholder('Search chats');
  await expect(page.getByRole('option', { name: /Chat one/ })).toBeVisible();
  await search.press('Tab');
  await page.getByRole('button', { name: /Rename/ }).click();
  const rename = page.locator('#rename');
  await rename.fill('Updated title');
  await page.evaluate(() => window.__navigation.emit('sessions-changed', null));
  await expect(rename).toHaveValue('Updated title');
  await expect(rename).toBeFocused();
  await rename.press('Enter');
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === 'rename_session' && call.args.title === 'Updated title'))).toBe(true);
});

test("pinned chats keep their order across activity and reorder by drag @webkit", async ({ page }) => {
  const errors = pageErrors(page);
  const initial = [
    session("alpha", 100, { title: "Alpha", pinned: true, pin_order: 1 }),
    session("beta", 500, { title: "Beta", pinned: true, pin_order: 2 }),
    session("gamma", 50, { title: "Gamma", pinned: true, pin_order: 3 }),
    session("recent", 900, { title: "Recent note", pinned: false }),
  ];

  await openDesktop(page, {
    list_sessions: initial,
    open_session: [],
    session_agents: [],
    session_files: [],
    session_sources: [],
    reorder_pinned_sessions: null,
  });

  const rows = page.locator("#side .cc-grp.chats .cc-chat .open .tt");
  await expect(rows).toHaveText(["Alpha", "Beta", "Gamma", "Recent note"]);

  // Sending a new prompt in Gamma must not bump Gamma ahead of Alpha or Beta.
  await captureRun(page);
  await page.locator("#side .cc-grp.chats .cc-chat .open", { hasText: "Gamma" }).click();
  await page.locator("#ask").fill("Follow up");
  await page.locator("#ask").press("Enter");
  await expect(rows).toHaveText(["Alpha", "Beta", "Gamma", "Recent note"]);

  // Keep the mocked backend in step when `reloadChats` refetches after reorder or pin.
  await page.evaluate(() => {
    let current = [
      { id: "alpha", title: "Alpha", pinned: true, pin_order: 1, updated_at: 100 },
      { id: "beta", title: "Beta", pinned: true, pin_order: 2, updated_at: 500 },
      { id: "gamma", title: "Gamma", pinned: true, pin_order: 3, updated_at: 1_000 },
      { id: "recent", title: "Recent note", pinned: false, updated_at: 900 },
    ];
    const orig = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async <T>(cmd: string, args?: Record<string, unknown>) => {
      const result = await orig<T>(cmd, args);
      if (cmd === "reorder_pinned_sessions" && Array.isArray(args?.ids)) {
        const order = args.ids as string[];
        const byId = new Map(current.map(row => [row.id, row]));
        current = [
          ...order.map((id, index) => ({ ...byId.get(id)!, pinned: true, pin_order: index + 1 })),
          ...current.filter(row => !order.includes(row.id)),
        ];
        window.__navigation.respond("list_sessions", current);
      } else if (cmd === "pin_session" && typeof args?.id === "string") {
        const maxOrder = Math.max(0, ...current.filter(r => r.pinned).map(r => r.pin_order ?? 0));
        current = current.map(row =>
          row.id === args.id
            ? { ...row, pinned: Boolean(args.pinned), pin_order: args.pinned ? maxOrder + 1 : undefined }
            : row,
        );
        window.__navigation.respond("list_sessions", current);
      }
      return result;
    };
  });

  const buttonFor = (title: string) => page.locator("#side .cc-grp.chats .cc-chat .open", { hasText: title });
  const rowFor = (title: string) => page.locator("#side .cc-grp.chats .cc-chat", { hasText: title });

  await buttonFor("Alpha").dragTo(rowFor("Gamma"));
  await expect(rows).toHaveText(["Beta", "Gamma", "Alpha", "Recent note"]);

  await buttonFor("Alpha").focus();
  await page.keyboard.press("Alt+ArrowUp");
  await expect(rows).toHaveText(["Beta", "Alpha", "Gamma", "Recent note"]);

  // Pinning a new chat appends it after existing pinned chats instead of bumping them.
  await rowFor("Recent note").hover();
  await rowFor("Recent note").getByRole("button", { name: "Pin to top" }).click();
  await expect(page.locator("#side .cc-grp.chats .cc-chat.pinned .open .tt")).toHaveText([
    "Beta",
    "Alpha",
    "Gamma",
    "Recent note",
  ]);

  await expect.poll(() =>
    page.evaluate(() =>
      window.__navigation
        .calls()
        .filter(call => call.command === "reorder_pinned_sessions")
        .map(call => call.args.ids),
    ),
  ).toEqual([
    ["beta", "gamma", "alpha"],
    ["beta", "alpha", "gamma"],
  ]);

  expect(errors).toEqual([]);
});

test("the sidebar groups chats by the day they were last active", async ({ page }) => {
  const now = new Date(2027, 0, 20, 15, 0), hoursAgo = (hours: number) => now.getTime() - hours * 3_600_000;
  await page.clock.setFixedTime(now);
  await openDesktop(page, {
    list_sessions: [
      session("kept", hoursAgo(400), { title: "Kept", pinned: true, pin_order: 1 }),
      session("morning", hoursAgo(3), { title: "Morning" }),
      session("lunch", hoursAgo(5), { title: "Lunch" }),
      session("late", hoursAgo(20), { title: "Late" }),
      session("midweek", hoursAgo(72), { title: "Midweek" }),
      session("old", hoursAgo(480), { title: "Old" }),
    ],
  });

  const chats = page.locator("#side .cc-grp.chats");
  await expect(chats.locator(".cc-day, .cc-chat .tt")).toHaveText(["Pinned", "Kept", "Today", "Morning", "Lunch", "Yesterday", "Late", "Previous 7 days", "Midweek", "Older", "Old"]);
  await expect(chats.locator(".cc-chat", { hasText: "Morning" })).toHaveText(/^Morning3h ago$/);
  await expect(chats.locator(".cc-pin-mark:visible")).toHaveCount(0);

  // The collapsed rail has no room for names, so it keeps the pinned chats alone.
  await page.getByRole("button", { name: "Collapse sidebar" }).click();
  await expect(chats.locator(".cc-day:visible")).toHaveCount(0);
  await expect(chats.locator(".cc-chat:visible")).toHaveCount(1);
  await expect(chats.locator(".cc-chat.pinned .cc-pin-mark svg")).toBeVisible();
});
