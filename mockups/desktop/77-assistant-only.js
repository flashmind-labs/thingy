// The window as the assistant alone: the chat is its home and the sidebar has only the
// assistant's pages. No Home, projects, agents, machines, terminals, review or research.
(() => {
  const si = (ic, label, on, go, keys = "") => `<button class="cc-si"${on ? ' aria-current="true"' : ""}${go ? ` data-dgo="${go}"` : ` data-toast="${label}"`}>${ic}<span class="tt">${label}</span>${keys ? `<kbd>${keys}</kbd>` : ""}</button>`;
  const DOC = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/></svg>';
  // The shared composer without what starts a coding agent: ⌘N starts a chat here.
  const composer = () => ccComp("Ask Beep…").replace(/<button class="dbtn quiet" data-dgo="dAgentNew"[\s\S]*?<\/button>/, "").replace("new agent", "new chat");
  const side = signedIn => `<aside class="cc-side">
      <div class="cc-lights"><i></i><i></i><i></i></div>
      <div class="cc-brand"><b>Beep</b></div>
      <div class="cc-grp">
        ${si(CC_IC.search, "Search", false, "dWinPalette", "⌘K")}
        ${si(CC_IC.chat, signedIn ? "New chat" : "Sign in", signedIn, "dAssistant")}
      </div>
      ${signedIn ? `<div class="cc-grp chats"><h3><span style="cursor:pointer" data-dgo="dWinChats" title="All chats">Chats</span><button aria-label="New chat" data-toast="New chat">${CC_IC.plus}</button></h3>
        ${CC_CHATS.slice(0, 4).map(([title]) => si(CC_IC.chat, title, false, "dWinChat")).join("")}
      </div>` : ""}
      <div class="cc-grp"><h3>Beep</h3>
        ${signedIn ? si(CC_IC.mem, "Memories", false, "dWinMemories") + si(CC_IC.loop, "Routines", false, "dWinRoutines") + si(DOC, "Skills", false, "dWinSkills") + si(CC_IC.plus, "Apps", false, "dApps") : ""}
        ${si(CC_IC.gear, "Settings", false, "dWinSettings", "⌘,")}
      </div>
      <div class="cc-foot">${signedIn ? '<span><span class="ddot"></span> Signed in</span>'
        : '<span><span class="ddot off"></span> Not signed in</span><button class="dbtn quiet" style="margin-left:auto;padding:2px 6px" data-dgo="dAssistant">Sign in</button>'}</div>
    </aside>`;

  D.dAssistant = () => {
    const signedIn = (S.d.assistant || "chat") === "chat";
    return ccWin(side(signedIn), signedIn
      ? `<div class="cc-top"><h2>New chat</h2><span class="cc-tag">General</span></div><div class="cc-chat"><div class="in"></div></div>${composer()}`
      : `<div class="cc-top"><h2>Beep</h2></div><div class="cc-pane"><div class="dwin" style="text-align:center;padding:24px">
          <h4>Link to your phone</h4><p>Scan with Beep on your phone: Settings, Linked devices.</p>
          <div class="dor"><span>or</span></div>
          <button class="dbtn pri" data-toast="Signed in">Use Beep on this computer</button>
          <p class="dfine">Starts an account on this computer. You can link your phone to it later.</p>
        </div></div>`);
  };
  VARIANTS.dAssistant = [["Signed in: new chat", "chat"], ["Not signed in", "signin"]]
    .map(([label, key]) => [label, () => { S.d.assistant = key; render(); }, () => (S.d.assistant || "chat") === key]);
  DESK_SCREENS.push({ group: 'Assistant only', items: [['dAssistant', 'Assistant window', 'CommandCenterWindow with the chat as home and no coding pages']] });
})();
