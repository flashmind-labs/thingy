
/// The tool a turn spawns an agent with; its step opens to the agent's calls.
export const SPAWN_AGENT = "spawn_agent";

/// Tools that get no step: what they do is already on screen, or is bookkeeping.
export const QUIET_TOOLS = new Set(["suggest_replies", "show_products", "show_cards", "show_chart", "show", "notify_user", "task_progress"]);

/// What a tool is doing, in words, the same as the phone's toolLabel.
/// Unknown tools fall back to their name: "GMAIL_SEND_EMAIL" becomes "Gmail: send email".
export const TOOL_LABELS: Record<string, string> = {
  web_search: "Searching the web",
  x_search: "Searching X",
  decision: "Weighing the options",
  get_location: "Checking your location",
  get_time: "Checking the time",
  open_app: "Opening an app",
  set_alarm: "Setting an alarm",
  open_browser: "Opening a page",
  browser: "Browsing",
  mcp_search: "Finding the right app tool",
  mcp: "Using a connected app",
  open_maps: "Looking up a place",
  query_contacts: "Looking up contacts",
  suggest_replies: "Suggesting replies",
  send_file: "Sending a file",
  connect_app: "Connecting an app",
  attach: "Looking at a file",
  show_products: "Showing products",
  show_cards: "Showing recommendations",
  show: "Showing",
  show_chart: "Drawing a chart",
  show_stock_chart: "Looking up stocks",
  stock_quote: "Looking up stocks",
  task_progress: "Updating progress",
  memory_store: "Remembering",
  memory_recall: "Recalling memories",
  memory_update: "Updating a memory",
  memory_forget: "Forgetting a memory",
  cron_create: "Setting a reminder",
  schedule_once: "Setting a reminder",
  cron_edit: "Changing a reminder",
  cron_list: "Checking reminders",
  cron_delete: "Deleting a reminder",
  cron_history: "Checking past reminders",
  habit_create: "Creating a habit",
  habit_log: "Logging a habit",
  habit_status: "Checking habits",
  habit_delete: "Deleting a habit",
  // One tool per family with an action argument. While it runs the server's
  // own description names the action; a saved step carries a label read from
  // its result, and these cover the rest.
  memory: "Checking memories",
  skill: "Loading a skill",
  habit: "Checking habits",
  background: "Checking background work",
  reminder: "Setting a reminder",
  node: "Using your machines",
  // Commands stay out of the chat: every one reads the same.
  exec: "Running code",
  process: "Running code",
  desktop: "Using the Mac",
  get_route: "Planning a route",
  show_route: "Drawing the trip",
  send_image: "Sending pictures",
  attach_file: "Sending a file",
  chat_search: "Searching this chat",
  chat_read: "Reading this chat",
  place_save: "Saving a place",
  place_list: "Checking your places",
  place_delete: "Forgetting a place",
  place_routine: "Setting up a place routine",
  event_routine: "Setting up an event routine",
  routine_check: "Setting what a routine checks first",
  routine_context: "Setting what a routine remembers",
  wake_me: "Waiting for work to end",
  event_topics: "Checking which updates you get",
  secret_list: "Checking saved secrets",
  mcp_list: "Checking MCP servers",
  mcp_add: "Adding an MCP server",
  mcp_deploy: "Deploying an MCP server",
  mcp_logs: "Reading an MCP server's log",
  mcp_remove: "Removing an MCP server",
  mcp_set_icon: "Setting an MCP server's icon",
  mcp_set_computer: "Moving an MCP server",
  mcp_restart: "Restarting an MCP server",
  mcp_set_proxy: "Changing an MCP proxy",
  webhook_list: "Checking webhooks",
  webhook_create: "Creating a webhook",
  webhook_update: "Updating a webhook",
  webhook_delete: "Deleting a webhook",
  webhook_set_public_url: "Setting the public URL",
  webhook_verify_public_url: "Checking the public URL",
  listener_list: "Checking listeners",
  listener_preview: "Listening to a stream",
  listener_create: "Creating a listener",
  listener_update: "Updating a listener",
  listener_delete: "Deleting a listener",
  trigger_list: "Checking app triggers",
  trigger_create: "Creating an app trigger",
  trigger_delete: "Deleting an app trigger",
  bot_list: "Checking bots",
  bot_create: "Creating a bot",
  bot_update: "Updating a bot",
  bot_delete: "Deleting a bot",
  bot_call: "Asking a bot",
  dashboard_save: "Saving a dashboard",
  dashboard_list: "Checking dashboards",
  dashboard_delete: "Deleting a dashboard",
  document_index: "Saving a document",
  document_search: "Searching documents",
  document_read: "Reading a document",
  document_forget: "Forgetting a document",
  event_hold: "Holding updates for later",
  event_recent: "Checking recent updates",
  // Names from before the families, still in older chats.
  hold_events: "Holding updates for later",
  recent_events: "Checking recent updates",
  projects: "Checking your projects",
  execute_code: "Running code",
  download_file: "Downloading a file",
  web_scrape: "Reading a page",
  web_extract: "Reading a page",
  web_map: "Mapping a site",
  web_crawl: "Reading a site",
  web_search_read: "Reading search results",
  start_research: "Starting research",
  research_more: "Asking the research for more",
  stop_research: "Stopping the research",
  end_routine: "Ending this routine",
  request_grant: "Asking to allow a routine",
  install_skill: "Installing a skill",
  browser_open: "Opening a page in the browser",
  browser_read: "Reading the page in the browser",
  browser_click: "Clicking in the browser",
  browser_type: "Typing in the browser",
  browser_select: "Choosing an option in the browser",
  browser_key: "Pressing a key in the browser",
  browser_scroll: "Scrolling in the browser",
  browser_sign_in: "Asking you to sign in",
  run_command: "Running a command",
  command_session: "Using a command session",
  read_file: "Reading a file",
  // Tools from before devices, still in older chats.
  mac_brew_search: "Searching Homebrew",
  mac_brew_install: "Installing with Homebrew",
  mac_run_command: "Running a command on the Mac",
  server_run_command: "Running a command on the server",
  mac_save_file: "Saving a file on the Mac",
  server_save_file: "Saving a file on the server",
  spawn_agent: "Running an agent",
  // Names from before the fold, still in older chats.
  memory_history: "Checking how a memory changed",
  message_agent: "Messaging an agent",
  run_in_background: "Moving work to the background",
  jobs: "Checking background work",
  wait_job: "Waiting for background work",
  cancel_job: "Stopping background work",
  image_gen: "Making an image",
  image_edit: "Editing an image",
  video_gen: "Making a video",
  audio_gen: "Making audio",
  voices: "Looking up voices",
  media_models: "Looking up models",
  generate_3d: "Making a 3D model",
  rig_3d: "Rigging a 3D model",
  animate_3d: "Animating a 3D model",
  retexture_3d: "Painting a 3D model",
  remesh_3d: "Simplifying a 3D model",
  convert_3d: "Converting a 3D model",
  resize_3d: "Resizing a 3D model",
  uv_unwrap_3d: "Unwrapping a 3D model",
  print_multicolor_3d: "Preparing a color print",
  analyze_printability_3d: "Checking a 3D model",
  repair_printability_3d: "Repairing a 3D model",
  split_3d: "Splitting a 3D model",
  relief_3d: "Making a relief",
  creative_lab_3d: "Making a product",
  meshy_text_to_image: "Making a picture",
  meshy_image_to_image: "Changing a picture",
  animation_library_3d: "Looking up motions",
  meshy_account: "Checking the Meshy account",
  fetch_3d: "Getting a 3D model",
  // The server no longer has it; older chats do.
  "3d_gen": "Making a 3D model",
};
// Tools whose own description says more than their name, such as "Reading
// lease.pdf" or which action of a folded tool runs.
export const DESCRIBED = new Set([
  "memory", "skill", "habit", "background", "reminder", "node",
  "desktop", "send_file", "exec", "attach", "connect_app",
  "install_skill", "mac_brew_search", "mac_brew_install",
  "mac_run_command", "server_run_command", "attach_file",
  "mac_save_file", "server_save_file", "run_command", "command_session", "read_file",
  "browser_open", "browser_sign_in",
]);
/// A finished step's label in the past tense, as on the phone: "Recalling
/// memories" becomes "Recalled memories". Unknown verbs stay as they are.
export const PAST: Record<string, string> = {
  searching: "Searched", reading: "Read", checking: "Checked", looking: "Looked", fetching: "Fetched",
  opening: "Opened", saving: "Saved", finding: "Found", getting: "Got", creating: "Created",
  updating: "Updated", deleting: "Deleted", sending: "Sent", setting: "Set", using: "Used",
  remembering: "Remembered", loading: "Loaded", browsing: "Browsed", scheduling: "Scheduled",
  running: "Ran", weighing: "Weighed", recalling: "Recalled", forgetting: "Forgot", changing: "Changed",
  logging: "Logged", suggesting: "Suggested", showing: "Showed", starting: "Started", messaging: "Messaged",
  moving: "Moved", waiting: "Waited", stopping: "Stopped", holding: "Held", planning: "Planned",
  drawing: "Drew", downloading: "Downloaded", mapping: "Mapped", asking: "Asked", ending: "Ended",
  following: "Followed", unfollowing: "Unfollowed", taking: "Took", answering: "Answered",
  clicking: "Clicked", typing: "Typed", pressing: "Pressed", scrolling: "Scrolled", writing: "Wrote",
  linking: "Linked", copying: "Copied", typesetting: "Typeset", making: "Made", editing: "Edited",
  choosing: "Chose", connecting: "Connected", adding: "Added", installing: "Installed", removing: "Removed",
};
export function doneLabel(label: string) {
  const text = label.replace(/[.\u2026\s]+$/, "");
  const head = text.split(" ", 1)[0];
  const verb = head.toLowerCase(), past = Object.hasOwn(PAST, verb) ? PAST[verb] : null;
  return past ? past + text.slice(head.length) : text;
}
export const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
/// What a step of tool `name` says, from the server's `description` of the
/// call: its own words for the tools it describes; for an app tool, its name
/// with the count of items a batch acts on ("Outlook: batch move messages,
/// 20 items"). Live and saved steps read the same.
export function stepLabel(name: string, description: string | null): string {
  if (name === SPAWN_AGENT && description) return `Agent: ${description}`;
  if (description && DESCRIBED.has(name)) return description;
  const label = toolLabel(name);
  const items = description?.match(/^(\d+) items$/);
  if (label && items) return `${label}, ${items[1]} items`;
  return label || description || "Using a tool";
}
export function toolLabel(name: string) {
  if (Object.hasOwn(TOOL_LABELS, name)) return TOOL_LABELS[name];
  const server = /^MCP_([^_]+)_(.+)$/.exec(name);
  if (server) {
    const action = server[2].toLowerCase().split(/[_.-]+/).join(" ").trim();
    return cap(server[1].toLowerCase()) + (action ? ": " + action : "");
  }

  const words = name.split(/[_.-]/).filter(w => w.trim()).map(w => w.toLowerCase());
  if (!words.length) return "";
  // Connected app tools are named APP_ACTION.
  if (name === name.toUpperCase() && words.length > 1) return cap(words[0]) + ": " + words.slice(1).join(" ");
  return cap(words.join(" "));
}


/// The most of a call's query or address its row shows.
const TARGET_MAX = 60;
/// The arguments that say what a call was about, in the order they are looked for.
const TARGET_KEYS = ["command", "query", "q", "search", "url", "urls", "text", "subject", "name", "path", "file_name", "title"];
/// What a `memory` call does, by its `action`.
const MEMORY_VERBS: Record<string, string> = { recall: "Recalling", store: "Remembering", update: "Updating", forget: "Forgetting" };

/// What a call of tool `name` with `args` (JSON) was about, as its row's
/// label: "Searching “green tea”", "Reading example.com/menu". `null` when
/// its arguments say nothing worth showing, and the row keeps its label.
export function stepDetail(name: string, args: string | null): string | null {
  const fields = argumentObject(args);
  if (!fields || name === SPAWN_AGENT) return null;
  const target = callTarget(fields);
  if (!target) return null;

  if (name === "memory") {
    const action = typeof fields.action === "string" ? MEMORY_VERBS[fields.action] : undefined;
    return action ? `${action} ${target}` : null;
  }

  const label = toolLabel(name);
  const head = label.split(" ", 1)[0];
  // "Searching the web" becomes "Searching “tea”"; an app tool keeps its name.
  if (head.endsWith("ing") && PAST[head.toLowerCase()]) return `${head} ${target}`;
  return label ? `${label} ${target}` : null;
}

/// `args` as an object, or `null` when it is not one, such as arguments cut short.
export function argumentObject(args: string | null): Record<string, unknown> | null {
  if (!args) return null;

  try {
    const value: unknown = JSON.parse(args);
    return value && typeof value === "object" && !Array.isArray(value) ? value as Record<string, unknown> : null;
  } catch {
    return null;
  }
}

/// What a call was about: the page it read, without its scheme, or what it
/// searched, quoted. Long ones are cut.
function callTarget(fields: Record<string, unknown>): string | null {
  for (const key of TARGET_KEYS) {
    const raw = fields[key];
    const value = Array.isArray(raw) ? raw.find(item => typeof item === "string") : raw;
    if (typeof value !== "string" || !value.trim()) continue;
    const text = value.trim().replace(/\s+/g, " ");
    if (key === "command") return cut(text, TARGET_MAX);
    const page = pageName(text);
    return page ?? `“${cut(text, TARGET_MAX)}”`;
  }

  return null;
}

/// An http(s) address as "host/path", or `null` for any other text.
function pageName(text: string): string | null {
  if (!/^https?:\/\//i.test(text)) return null;

  try {
    const url = new URL(text);
    const path = url.pathname === "/" ? "" : url.pathname.replace(/\/$/, "");
    return cut(url.host.replace(/^www\./, "") + path, TARGET_MAX);
  } catch {
    return null;
  }
}

/// `text` cut to `max` characters, with an ellipsis when it was longer.
export function cut(text: string, max: number): string {
  const chars = Array.from(text);
  return chars.length > max ? `${chars.slice(0, max - 1).join("")}…` : text;
}
