// Draws the phone's screens with made-up data, to look at:
// node tests/gallery.ts <folder> [name,name] [dark-411|light-411|dark-884]
import { chromium, type Page } from "playwright";

const [folder, only = "", look = "dark-411"] = process.argv.slice(2);
if (!folder) throw Error("Give a folder for the pictures.");

type Shot = {
  name: string;
  chat?: "approval" | "once" | "choice" | "secret" | "tools";
  steps?: (page: Page) => Promise<void>;
};
const tap = (page: Page, name: string | RegExp) =>
  page.getByRole("button", { name }).first().click();
const shots: Shot[] = [
  { name: "approval", chat: "approval" },
  { name: "approval-once", chat: "once" },
  { name: "choice", chat: "choice" },
  { name: "secret", chat: "secret" },
  { name: "tools", chat: "tools" },
  { name: "home" },
  {
    name: "picker",
    steps: async (page) => {
      await page.locator(".dmodel-pill").click();
      await page.locator(".dmodel-pick").waitFor();
    },
  },
  { name: "chats", steps: chats },
  {
    name: "chat-menu",
    steps: async (page) => {
      await chats(page);
      await page.locator(".chat-row .dchat").first().click({ button: "right" });
    },
  },
  { name: "settings", steps: settings },
  ...[
    "Bots",
    "Memories",
    "Memory connections",
    "Routines",
    "Skills",
    "Apps",
    "Webhooks",
    "Secrets",
    "Grants",
    "Models",
    "Providers",
    "Usage",
    "Devices",
    "Diagnostics",
  ].map((name) => ({ name, steps: (page: Page) => settings(page, name) })),
  ...(
    [
      ["bot", "Bots", "Planner"],
      ["memory", "Memories", /window seats/],
      ["routine", "Routines", /Morning briefing/],
      ["skill", "Skills", /Weekly report/],
      ["app", "Apps", /Calendar/],
      ["webhook", "Webhooks", /Deploys/],
      ["app-add", "Apps", "Add app"],
      ["routine-new", "Routines", "New routine"],
    ] as const
  ).map(([name, list, row]) => ({
    name,
    steps: async (page: Page) => {
      await settings(page, list);
      await tap(page, row);
    },
  })),
  {
    name: "Profile",
    steps: async (page) => {
      await chats(page);
      await tap(page, "Profile");
    },
  },
  {
    name: "Dashboards",
    steps: async (page) => {
      await chats(page);
      await tap(page, "Dashboards");
    },
  },
];
async function chats(page: Page) {
  const button = page.getByRole("button", { name: "Chats", exact: true });
  if (await button.isVisible()) await button.click();
}
async function settings(page: Page, name = "") {
  await chats(page);
  await tap(page, "Settings");
  if (name)
    await page.getByRole("button", { name, exact: true }).first().click();
}

const browser = await chromium.launch();
const [theme, size] = look.split("-");
const width = Number(size);
const names = only.split(",").filter(Boolean);
{
  {
    await Promise.all(
      shots
        .filter((s) => !names.length || names.includes(s.name))
        .map(async (shot) => {
          const page = await browser.newPage({
            viewport: { width, height: 900 },
            hasTouch: true,
          });
          page.setDefaultTimeout(8000);
          await page.route("https://mobile.test/**", (r) =>
            r.fulfill({
              path:
                "dist/" +
                (new URL(r.request().url()).pathname.slice(1) || "index.html"),
            }),
          );
          await page.addInitScript(
            ({ theme, kind }) => {
              localStorage.setItem("appearance", theme);
              const now = Date.now();
              const step = (
                name: string,
                call_id: string,
                output = "Done",
              ) => ({
                name,
                call_id,
                output,
                success: true,
              });
              const field = (label: string, value: string) => ({
                label,
                value,
                item: null,
                email: null,
              });
              const approval = {
                app: "Storage",
                action: kind === "once" ? "install with Homebrew" : "copy",
                fields: [
                  field(
                    "Warning",
                    "Thingy does not know this tool, so it may change or delete things",
                  ),
                  field(
                    "Path",
                    "/Home/Documents/Projects/Garden/Plans and drawings 2026",
                  ),
                  field("To directory", "/Home/Documents/Archive/Garden"),
                ],
                arguments: '{"path":"/Home/Documents","replace":false}',
              };
              const asked = {
                choice: {
                  kind: "choice",
                  text: {
                    run_id: "run",
                    query_id: "q",
                    ask: {
                      question: "Which day suits the visit?",
                      options: [
                        { label: "Monday", description: "Morning only" },
                        { label: "Wednesday", description: "" },
                        { label: "Friday", description: "After 15:00" },
                      ],
                      multi_select: false,
                    },
                  },
                },
                secret: {
                  kind: "secret",
                  text: {
                    run_id: "run",
                    query_id: "q",
                    ask: {
                      prompt: "Password for the backup disk",
                      session: "server-1",
                      cwd: "/srv/project",
                      command: "restic backup /srv/project",
                    },
                  },
                },
              };
              const live = kind === "choice" || kind === "secret";
              Object.assign(window, {
                __TAURI_INTERNALS__: {
                  transformCallback: () => 1,
                  invoke: async (
                    cmd: string,
                    args: { delta: { onmessage: (u: unknown) => void } },
                  ) => {
                    switch (cmd) {
                      case "is_linked":
                        return true;
                      case "new_id":
                        return "fresh";
                      case "active_run":
                        return null;
                      case "suggestions":
                        return {
                          personal: true,
                          suggestions: [
                            { title: "Check the disk space", prompt: "Check." },
                            { title: "Plan the week", prompt: "Plan." },
                            { title: "Review the budget", prompt: "Review." },
                            { title: "Find a flight", prompt: "Find." },
                          ],
                        };
                      case "bots":
                        return [
                          {
                            id: "planner",
                            name: "Planner",
                            description: "Plans trips",
                            instructions: "Plan trips by train where you can.",
                            model: null,
                            apps: ["notion"],
                            mcp_servers: [],
                            builtin_tools: ["memory"],
                            avatar_color: "sky",
                            enabled: true,
                          },
                        ];
                      case "models":
                        return {
                          models: [
                            {
                              id: "example/fast",
                              name: "Example Fast",
                              reasoning: true,
                              suggested: true,
                            },
                          ],
                          decision_models: [],
                        };
                      case "chats":
                        return [
                          "Organizing the garden documents",
                          "Trip to Lisbon",
                          "Weekly budget",
                          "Backup check",
                          "Recipe ideas",
                          "Reading list",
                        ].map((title, i) => ({
                          id: "c" + i,
                          title,
                          updated_at: now - i * 40_000_000,
                          pinned: i === 1,
                          bot_id: null,
                          unread: i === 3,
                        }));
                      case "history":
                        return {
                          messages: [
                            [
                              true,
                              "Put the garden plans in the archive",
                              now,
                              [],
                            ],
                            [
                              false,
                              "I found the plans in `Documents/Projects`. I kept the originals untouched.\n\nThe copy waits for your answer.",
                              now,
                              [],
                            ],
                            [true, "You can use the storage tool", now, []],
                            [
                              false,
                              kind === "tools" ? "All copied." : "",
                              now,
                              [
                                step("shell", "1"),
                                step("read_file", "2"),
                                step("mcp_storage_list", "3"),
                                step("mcp_storage_copy", "4"),
                                step("save_memory", "5"),
                              ],
                            ],
                          ],
                          scheduled: [],
                          pending:
                            kind === "approval" || kind === "once"
                              ? { query_id: "q", approval }
                              : null,
                        };
                      case "send":
                        args.delta.onmessage({ kind: "started", text: "run" });
                        args.delta.onmessage(
                          kind === "secret" ? asked.secret : asked.choice,
                        );
                        return new Promise(() => {});
                      case "memories":
                        return [
                          "Prefers window seats on long trains",
                          "Works from home on Fridays",
                          "Ana is a colleague who runs the garden project",
                        ].map((content, i) => ({
                          id: "m" + i,
                          category: ["preference", "work", "people"][i],
                          content,
                        }));
                      case "graph":
                        return [
                          ["Ana", "works_on", "Garden project"],
                          ["Garden project", "is_in", "Lisbon"],
                        ].map(([a, predicate, b], i) => ({
                          id: "g" + i,
                          subject: { name: a },
                          predicate,
                          object: { name: b },
                        }));
                      case "improvements":
                        return [{ id: "i", status: "running", relations: 4 }];
                      case "routines":
                        return [
                          ["Morning briefing", "0 9 * * *", true],
                          ["Weekly budget", "30 18 * * 5", true],
                          ["Water the plants", "arrive:home:daily", false],
                        ].map(([label, schedule, enabled], i) => ({
                          id: "r" + i,
                          label,
                          schedule,
                          enabled,
                          prompt:
                            "Summarise my calendar, the weather and any message that needs an answer.",
                          bot_id: i ? null : "planner",
                          chat_id: null,
                        }));
                      case "skills":
                        return [
                          ["Weekly report", "How to write the Friday report"],
                          ["Trip notes", "What to collect before a trip"],
                        ].map(([name, description], i) => ({
                          id: "s" + i,
                          name,
                          description,
                          enabled: !i,
                          body: "Collect the numbers first.\nThen write one page.",
                        }));
                      case "apps":
                        return [
                          ["Calendar", "googlecalendar", true],
                          ["Fastmail", "fastmail", false],
                          ["Notion", "notion", true],
                        ].map(([name, slug, connected], i) => ({
                          name,
                          slug,
                          connected,
                          configured: true,
                          kind: [i === 1 ? 1 : 0],
                          logo_url: null,
                        }));
                      case "mcps":
                        return [
                          {
                            name: "Team notes",
                            id: "notes",
                            icon_url: null,
                            connected: true,
                            transport: { kind: "http", proxy: null },
                          },
                        ];
                      case "permissions":
                        return {
                          level: [0],
                          tools: [
                            ["Create an event", 1],
                            ["Delete an event", 2],
                            ["List events", 0],
                          ].map(([label, kind]) => ({
                            tool: label,
                            label,
                            kind: [kind],
                            allowed: kind === 1,
                          })),
                        };
                      case "webhooks":
                        return {
                          webhooks: [
                            {
                              id: "h",
                              name: "Deploys",
                              enabled: true,
                              prompt: "Say what changed.",
                              bot_id: null,
                              chat_id: "c1",
                              url: "https://thingy.example/hooks/deploys",
                              has_secret: true,
                            },
                          ],
                        };
                      case "secrets_list":
                        return [
                          {
                            name: "EXAMPLE_KEY",
                            hosts: ["api.example.org"],
                            unreadable: false,
                            updated_at: now,
                          },
                        ];
                      case "grants":
                        return [
                          {
                            id: "g",
                            routine: "Weekly budget",
                            app: "Mail",
                            action: "send an email for a routine",
                            fields: [{ label: "To", value: "ana@example.org" }],
                          },
                        ];
                      case "owner_models":
                        return {
                          chat: { model: "example/fast", thinking: "low" },
                          can_change: true,
                          jobs: ["chat", "routines", "decisions"].map(
                            (job) => ({
                              job,
                              setting: {
                                model: "example/fast",
                                picked: job === "chat",
                                thinking: null,
                              },
                            }),
                          ),
                        };
                      case "provider_auth":
                        return {
                          can_change: true,
                          needs_setup: false,
                          chatgpt_connected: true,
                        };
                      case "model_privacy":
                        return { zdr: true, deny_data_collection: true };
                      case "routed_models":
                        return { uses: [], served: [] };
                      case "credits":
                        return { remaining: 12.3, used: 4 };
                      case "usage":
                        return {
                          account: { today: 1, week: 2, month: 3, total: 40 },
                        };
                      case "devices":
                        return [
                          ["Phone", true, false],
                          ["Laptop", false, true],
                          ["Old phone", false, false],
                        ].map(([name, this_device, primary], i) => ({
                          id: "d" + i,
                          name,
                          this_device,
                          primary,
                        }));
                      case "dashboards":
                        return [
                          {
                            id: "d1",
                            title: "Budget",
                            description: "This month by category",
                            source: 'root = Heading("Budget")',
                            chat_id: null,
                          },
                        ];
                      case "profile":
                        return {
                          timezone: "UTC",
                          timezone_set: true,
                          places: [],
                          people: [],
                          entries: [
                            ["about", "Lives near the river", ""],
                            ["work", "Designs gardens", "Since 2019"],
                            ["likes", "Long train trips", ""],
                          ].map(([section, text, detail], i) => ({
                            id: "e" + i,
                            section,
                            text,
                            detail,
                            sources: [],
                            updated_at: now,
                          })),
                          curating: false,
                          last_curated_at: null,
                          location: null,
                          activity: [],
                        };
                      default:
                        return [];
                    }
                  },
                },
                live,
              });
            },
            { theme, kind: shot.chat ?? "" },
          );
          try {
            await page.goto("https://mobile.test");
            await page.getByRole("textbox", { name: "Message" }).waitFor();
            if (shot.chat) {
              if (width < 700) await tap(page, "Chats");
              await page.locator(".chat-row .dchat").nth(2).click();
              await page.getByText("You can use the storage tool").waitFor();
              if (shot.chat === "choice" || shot.chat === "secret") {
                await page
                  .getByRole("textbox", { name: "Message" })
                  .fill("Go on");
                await tap(page, "Send");
              }
              if (shot.chat !== "tools")
                await page.locator(".decision").waitFor();
            }
            await shot.steps?.(page);
          } catch (e) {
            console.error(shot.name, String(e).split("\n")[0]);
          }
          await page.waitForTimeout(500);
          await page.screenshot({
            path: `${folder}/${theme}-${width}-${shot.name}.png`,
          });
          await page.close();
        }),
    );
  }
}
await browser.close();
