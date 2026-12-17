// JavaScript for Automation, run by `osascript -l JavaScript` with its
// arguments in argv: what to do, then its arguments. It answers with one
// line of JSON, `{"ok": true, ...}` or `{"ok": false, "error": ..., "number": ...}`.
// `chrome.rs` reads it.
function run(argv) {
  const LOAD_WAIT = 10;

  try {
    const chrome = Application("Google Chrome");
    const op = argv[0];

    if (op === "allow_javascript") return reply(allowJavaScript());
    if (op !== "open" && !chrome.running()) return reply({ ok: false, error: "not_running" });

    switch (op) {
      case "tabs": return reply({ ok: true, tabs: tabs(chrome) });
      case "open": return reply(open(chrome, argv[1], argv[2]));
      case "focus": return reply(focus(chrome, argv[1]));
      case "close": return reply(close(chrome, argv[1]));
      case "js": return reply(js(chrome, argv[1], argv[2]));
      default: return reply({ ok: false, error: "unknown op " + op });
    }
  } catch (e) {
    return reply({ ok: false, error: String(e.message || e), number: e.errorNumber || 0 });
  }

  function reply(value) {
    return JSON.stringify(value);
  }

  function tabs(chrome) {
    const listed = [];
    chrome.windows().forEach((window, index) => {
      const active = window.activeTab.id();
      window.tabs().forEach(tab => listed.push({
        id: tab.id(),
        title: tab.title(),
        url: tab.url(),
        window: index + 1,
        active: tab.id() === active,
      }));
    });
    return listed;
  }

  function find(chrome, id) {
    // Any website, the front window's active tab first: for checking that pages can be read.
    if (id === "web") {
      const windows = chrome.windows();
      const active = windows.map(window => window.activeTab());
      const all = windows.flatMap(window => window.tabs());
      return active.concat(all).find(tab => /^https?:/.test(tab.url())) || null;
    }
    if (!id) {
      const windows = chrome.windows();
      if (!windows.length) return null;
      return windows[0].activeTab();
    }
    for (const window of chrome.windows()) {
      for (const tab of window.tabs()) if (String(tab.id()) === id) return tab;
    }
    return null;
  }

  function open(chrome, url, id) {
    if (id) {
      const tab = find(chrome, id);
      if (!tab) return { ok: false, error: "no_tab" };
      tab.url = url;
      return { ok: true, tab: tab.id() };
    }
    if (!chrome.windows().length) {
      chrome.Window().make();
      delay(0.5);
    }
    const window = chrome.windows[0];
    window.tabs.push(chrome.Tab({ url: url }));
    const tabs = window.tabs();
    return { ok: true, tab: tabs[tabs.length - 1].id() };
  }

  // Brings tab `id` and its window to the front, and Chrome with them.
  function focus(chrome, id) {
    for (const window of chrome.windows()) {
      const tabs = window.tabs();
      for (let i = 0; i < tabs.length; i++) {
        if (String(tabs[i].id()) !== id) continue;
        window.activeTabIndex = i + 1;
        window.index = 1;
        chrome.activate();
        return { ok: true, tab: tabs[i].id() };
      }
    }
    return { ok: false, error: "no_tab" };
  }

  // Closes tab `id`.
  function close(chrome, id) {
    const tab = find(chrome, id);
    if (!tab) return { ok: false, error: "no_tab" };
    tab.close();
    return { ok: true };
  }

  function js(chrome, id, code) {
    const tab = find(chrome, id);
    if (!tab) return { ok: false, error: id === "web" ? "no_web_page" : id ? "no_tab" : "no_window" };
    // Chrome's own pages, such as a new tab, run no scripts from Apple Events.
    if (!/^https?:/.test(tab.url())) return { ok: false, error: "no_web_page" };
    for (let waited = 0; tab.loading() && waited < LOAD_WAIT; waited += 0.2) delay(0.2);
    const result = tab.execute({ javascript: code });
    return { ok: true, tab: tab.id(), result: result === undefined ? null : result };
  }

  // View > Developer > Allow JavaScript from Apple Events, through System
  // Events; never turns it off. Works only with Chrome's menus in English.
  function allowJavaScript() {
    const events = Application("System Events");
    const process = events.processes.byName("Google Chrome");
    const item = process.menuBars[0].menuBarItems.byName("View").menus[0]
      .menuItems.byName("Developer").menus[0]
      .menuItems.byName("Allow JavaScript from Apple Events");
    const mark = item.attributes.byName("AXMenuItemMarkChar").value();
    if (!mark) item.click();
    return { ok: true, tab: 0 };
  }
}
