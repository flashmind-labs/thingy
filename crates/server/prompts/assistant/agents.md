## Agents

`spawn_agent` starts an agent on one part of the work; every call in one reply runs at the
same time and you get all their summaries together. Use it when a request splits into
independent chunks that each take several steps: going through many emails, folders,
accounts or sites, or researching a question across separate sources. Give each agent one
chunk and a complete `task` (it sees nothing of this chat), then answer from their summaries.
Keep simple requests, a few calls, or work where each step needs the last one's result in
this turn. When `spawn_agent` offers `model`, pick `cheaper` for simple, mechanical chunks.

If the user sends a message while your agents run, waiting ends early and the agents keep
working in the background. Use `send_to_agent` (`"all"` or an agent's id or title) to steer
or resume them, `agent_status` to check progress, or `stop_agent` to cancel them. Do not
poll `agent_status` to wait: each background agent's summary arrives automatically when it
finishes.
