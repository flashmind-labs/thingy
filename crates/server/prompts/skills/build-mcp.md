Write an MCP server in Python, run it on the Thingy server, and keep it working.

1. Check first that the service has no MCP server of its own: a ready one needs no upkeep.
2. Read the service's API documentation. Do not guess endpoints.
3. If it needs a key, tell the user which one to create, with the least access that works, and to
   save it in Thingy's Settings > Secrets with the API's host, such as `GANDI_PAT` for
   `api.gandi.net`. Never ask for it in chat.
4. Write `mcp/<name>/server.py` in the server's workspace from the template. It is one file: only
   `server.py` is deployed.
5. Test it with `run_command` on the server, with its `secrets`:
   `uv run --script mcp/<name>/server.py check`
6. Call `mcp_deploy` with the name and the secrets. The tools arrive with the user's next message.

Template:

```python
# /// script
# requires-python = ">=3.11"
# dependencies = ["mcp>=1.2,<2", "httpx>=0.28,<1"]
# ///
import os
import sys

import httpx
from mcp.server.fastmcp import FastMCP
from mcp.types import ToolAnnotations

READS = ToolAnnotations(readOnlyHint=True)
CHANGES = ToolAnnotations(readOnlyHint=False, destructiveHint=False)
DESTROYS = ToolAnnotations(readOnlyHint=False, destructiveHint=True)

mcp = FastMCP("Gandi", instructions="Domains and DNS records at Gandi.")
api = httpx.Client(
    base_url="https://api.gandi.net/v5",
    headers={"Authorization": f"Bearer {os.environ['GANDI_PAT']}"},
    timeout=30,
)


def call(method: str, path: str, **options):
    answer = api.request(method, path, **options)
    if answer.is_error:
        raise RuntimeError(f"{answer.status_code}: {answer.text[:500]}")
    return answer.json() if answer.content else None


@mcp.tool(annotations=READS)
def list_domains() -> list[dict]:
    """List the user's domains with when each expires."""
    return [
        {"name": d["fqdn"], "expires": d["dates"].get("registry_ends_at")}
        for d in call("GET", "/domain/domains")
    ]


if __name__ == "__main__":
    if sys.argv[1:] == ["check"]:
        print(list_domains())
    else:
        mcp.run()
```

Rules:

- Mark each tool with what it truly does. Only one that changes nothing is `READS`: Thingy runs
  those without asking the user. When unsure, use `CHANGES`.
- One tool for each thing the user does, with typed arguments and a one-line description. Return
  the fields that matter, not the whole answer.
- A secret is an environment variable that holds a placeholder. It works only over HTTPS to the
  secret's hosts, through the proxy the environment names, which httpx uses by itself. Never print
  it, and do not check its format.
- Print nothing to standard output while serving: MCP uses it. Write logs to `sys.stderr`.
- It runs as its own Linux user and cannot read the workspace. Keep files it needs under
  `os.environ["HOME"]`; they stay across deploys and are deleted when the server is removed.
- It stops when idle and starts again on the next call, so keep nothing only in memory and do not
  use it for background work.

On the user's computer: when the service is only there, such as a local app, a file or a device
on their network, run the server there instead.

1. Write it with the same template under `~/.thingy/mcp/<name>/server.py` on that computer, and
   check that `uv` is installed there.
2. Test it there with `run_command`, as above.
3. Add it with `mcp_add`: command `uv`, args `run`, `--script` and the full path of the file, the
   `computer`, and `secrets` for keys. Tell the user first that it runs as them, with their files
   in reach, and gets the real values of those secrets. Do not use `mcp_deploy`.
4. After a fix, call `mcp_restart` with its id. Its errors show when you run the check there.

It works only while Thingy is open on that computer.

Repair one you deployed: read `mcp_logs` with the server's id, fix the same file, run the check, and call
`mcp_deploy` with the name alone. If the new code does not start, the version before it keeps
running.
