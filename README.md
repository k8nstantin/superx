# SuperX

**The agentic OS.** Rust, on SurrealDB. Apache-2.0. [k8nstantin.github.io/superx](https://k8nstantin.github.io/superx/)

Your coding agents already run all day. SuperX captures every line they write, live and historical: full conversations, tool calls and token usage. Then it shows you what they did, what they are doing now, and what came of it.

Every fact is an insert. Nothing is overwritten, so the history is evidence rather than a story.

![The Status page: warnings, the agents that run now, and what each of them does](superx-mod-website/img/status.jpg)

*The dashboard, with made-up projects and figures.*

**[Version 2.0](https://github.com/k8nstantin/superx/releases/tag/v2.0.0)** is rebuilt from the kernel up. [Watch the film](https://github.com/k8nstantin/superx/releases/download/v2.0.0/superx-2.0.mp4) (10 minutes), or go to [a new instance](#a-new-instance).

---

## What it does

### 1. Captures every agent, with no agent-side setup

Per-agent adapters read the transcript files the agents already write. Nothing is installed into their settings, no hooks, no wrapper binary. An adapter is a program of its own: `superx-claude-code` captures Claude Code, `superx-antigravity` captures Antigravity.

- **Backfill then tail.** Full history on first contact, then live from per-file byte-offset positions, so a restart resumes exactly where it stopped.
- **Whole and once.** Every line is kept with its raw JSON, and a line and the position after it are written in one write. An agent changing its format degrades what is parsed, never what is captured.
- **Sessions are `agent/uuid`**, with token usage read from the transcript rather than estimated.

### 2. Every program stands alone

There is no central daemon. Each program links the kernel, `superx-jeffe`, as a library of database verbs, and has its own process, log, lock and parameters. Stopping or breaking one leaves the others running.

| program | what it does |
|---|---|
| `superx-claude-code` | captures Claude Code: every transcript line and every file beside it |
| `superx-antigravity` | captures Antigravity's transcripts |
| `superx-dashboard` | the dashboard, on port 6001: Status, the conversations live, Sessions and exports. It reads what was captured and changes none of it |

Each takes the same commands:

```bash
superx-claude-code start | stop | status | run      # run: in the foreground
superx-claude-code param get attr_claude_code_poll_secs
superx-claude-code param set attr_claude_code_poll_secs 5
```

`param set` refuses a value of the wrong shape and writes nothing. Without a name that exists it lists the names there are.

---

## The substrate

SurrealDB, insert-only, and the shape is the point:

- **A node is an immutable UUIDv7 anchor** plus an SCD-2 chain of state rows. "Current" is the newest row in the chain, computed at read time — never a mutated column, so an anchor stays a stable target for edges forever.
- **Edges are a native `TYPE RELATION … ENFORCED` table** written by `RELATE`. Unlinking appends a retraction row on the same edge chain instead of deleting one, so the link history survives.
- **The service account issues only `SELECT` and `CREATE`.** No verb in the codebase can `UPDATE` or `DELETE` — append-only is structural, not a convention someone has to remember.
- **UUIDv7 everywhere**, so ids are time-ordered and the substrate is its own historical log.
- **Nine kernel tables:** `type_definition`, `cursor_type`, `entity`, `relation`, `state_ledger`, `cursor`, `telemetry_stream`, `message`, `module`. The kernel schema is locked and CI-gated; modules bring their own.

## The code

| crate | lines | what it is |
|---|---:|---|
| `superx-jeffe` | 4.1k | the kernel: a library of database verbs, nothing that runs by itself |
| `superx-claude-code` | 7.3k | the Claude Code adapter |
| `superx-antigravity` | 5.5k | the Antigravity adapter |
| `superx-dashboard` | 32k + 10k | the dashboard's program and its page |

The tests run on an in-memory engine and on made-up homes; none touches a real instance.

## Contributing

The most useful thing to add is **an agent adapter**: a program of its own that follows one agent's transcripts and writes every line through the kernel's public verbs, as [`specs/adapters/contract.xml`](specs/adapters/contract.xml) says. Cursor, Codex, Copilot and Windsurf are unclaimed, and each one widens what SuperX can see; `crates/superx-antigravity` is the reference.

After that, **a module**: a program of its own that reads what was captured. If you have wanted a capability on top of captured agent history, such as search, cost analysis or a different dashboard, it is a crate of its own, not a fork. [`docs/MODULES.md`](docs/MODULES.md) says how.

Workflow: an issue defines the work, one short-lived branch per issue, a PR whose body opens with `Closes #N`, and three green gates. Questions that are not bug reports belong in [Discussions](../../discussions).

## Instance layout

```
<home>/                       # --home flag / SUPERX_HOME env, default "."
  params/superx.json          # where the database is
  db/superx-v2.db/            # the datastore (rocksdb)
  db/superx-credentials       # the service password, 0600
  logs/surreal.log            # the database's own log
  modules/<name>/             # one folder for each program:
    logs/                     #   its log
    <program>.pid, .lock      #   its process
```

## A new instance

It needs `surreal`, `envsubst` (from gettext), Rust and Node.

```bash
export SUPERX_HOME=~/.superx
mkdir -p "$SUPERX_HOME"/{params,db,logs}

# 1. Where the database is.
cat > "$SUPERX_HOME/params/superx.json" <<'JSON'
{
  "endpoint": "ws://127.0.0.1:8000",
  "namespace": "superx",
  "database": "kernel",
  "data_dir": "db/superx-v2.db"
}
JSON

# 2. Two passwords: root is used once, below; the programs sign in with the other.
export SUPERX_ROOT_PASSWORD='<root password>'
export SUPERX_KERNEL_PASSWORD='<service password>'
(umask 077; printf '%s\n' "$SUPERX_KERNEL_PASSWORD" > "$SUPERX_HOME/db/superx-credentials")

# 3. The database, on a fresh path, and the kernel's schema, applied once.
surreal start --bind 127.0.0.1:8000 --user root --pass "$SUPERX_ROOT_PASSWORD" \
  "rocksdb:$SUPERX_HOME/db/superx-v2.db" >> "$SUPERX_HOME/logs/surreal.log" 2>&1 &
./scripts/deploy-schema.sh

# 4. The programs. The page is built first: the dashboard holds it.
(cd crates/superx-dashboard/ui && npm ci && npm run build)
cargo build --release
mkdir -p ~/.local/bin
cp target/release/superx-{claude-code,antigravity,dashboard} ~/.local/bin/

# 5. Start.
tools/superx.sh start
```

Then open <http://127.0.0.1:6001>. The schema is locked from its first apply, and every program signs in as the service account `superx_kernel`, never as root.

## Starting and stopping

`tools/superx.sh` starts and stops the programs of an instance, each by
its name or all of them in the order they need each other, the database
first. After a restart of the machine it is the one command to run:

```bash
tools/superx.sh start              # database, claude-code, antigravity, dashboard
tools/superx.sh stop               # all, in the opposite order
tools/superx.sh restart dashboard  # one of them, after a new build of it
tools/superx.sh status
```

## Development gates (binding)

```bash
cargo test --workspace
cargo clippy --workspace --all-targets --all-features -- -D warnings
python3 tools/skill_audit.py
```

Contributors using LLM-assisted development operate under
[`.claude/skills/zero-trust-execution/SKILL.md`](.claude/skills/zero-trust-execution/SKILL.md).

## License

[Apache License 2.0](LICENSE). See [`NOTICE`](NOTICE) for attribution.
