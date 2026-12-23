// Draws the phone's screens with made-up data, to look at: node tests/gallery.ts <folder> [name...]
import { chromium, type Page } from "playwright";

const [folder, ...only] = process.argv.slice(2);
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
    name: "chats",
    steps: async (page) => tap(page, "Chats"),
  },
];

const browser = await chromium.launch();
for (const theme of ["dark", "light"])
  for (const width of [411, 884])
    await Promise.all(
      shots
        .filter((s) => !only.length || only.includes(s.name))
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
                            avatar_color: "sky",
                            enabled: true,
                          },
                        ];
                      case "models":
                        return { models: [], decision_models: [] };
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
await browser.close();
