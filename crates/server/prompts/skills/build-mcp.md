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
7. Commit it, as below, and suggest a backup if there is none.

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
5. Keep its history the same way, in a repository at `~/.thingy/mcp` on that computer.

It works only while Thingy is open on that computer.

Repair one you deployed: read `mcp_logs` with the server's id, fix the same file, run the check, and call
`mcp_deploy` with the name alone. If the new code does not start, the version before it keeps
running. Commit the fix once it is deployed.

History: `mcp/` in the workspace is one git repository for all the servers. Commit without being
asked, after every deploy that works, so any version can come back. Before you edit a server,
commit its file if it has changes or was never committed.

```sh
cd mcp && git init -q -b main
git config user.name Thingy && git config user.email thingy@localhost
git add <name>/server.py
git commit -m "<name>: what changed and why" -- <name>/server.py
```

- Commit only `server.py` files, and a script that generates one, by path: never `git add .`,
  data, logs or a key.
- To roll back, find the version with `git log --oneline -- <name>/server.py`, bring it back with
  `git restore --source=<commit> -- <name>/server.py`, run the check, deploy and commit. Never
  rewrite the history.

Keep it clean, without being asked:

- `mcp/<name>/` holds `server.py` and, if a script generates it, that script. Nothing else stays.
- Never save a copy such as `before.py` or `server.old.py`: git has every version.
- Put downloads, API specs, test scripts and output in a temporary folder outside `mcp/`, and
  delete it when done.
- In `server.py`, remove what a change leaves unused: code, imports, dependencies and tools that a
  new one replaces. Keep no commented-out code.
- Before each commit, run `git status --short` and `git ls-files`. Delete leftovers you made, with
  `git rm` when they are committed. Ask before you delete a file you did not make.

Backup: when `git remote` shows none, suggest once, after a deploy, to keep a copy in a private
GitHub repository. It is optional: push nothing until the user says yes, and if they say no, do
not suggest it again. When they want it:

1. Ask them to create an empty private repository, and a fine-grained token for that repository
   alone with Contents set to read and write. They save it in Settings > Secrets, such as
   `MCP_BACKUP_TOKEN`, with the hosts `github.com` and `api.github.com`.
2. Check that no key is written in any committed version: `git log -p`. If one is, stop and tell
   the user, who should replace that key.
3. With `run_command` and that secret, check that the repository is private, and do not push if
   `private` is not `true`:
   `curl -sS -H "Authorization: Bearer $MCP_BACKUP_TOKEN" https://api.github.com/repos/<owner>/<repo>`
4. Add the remote, without the token in its URL:
   `git remote add origin https://github.com/<owner>/<repo>.git`
5. Push with the secret, now and after each later commit, which needs no new yes:
   `git -c credential.helper='!f() { echo username=x-access-token; echo "password=$MCP_BACKUP_TOKEN"; }; f' push -u origin main`

If a push fails, tell the user and keep the commits. Never force a push.
