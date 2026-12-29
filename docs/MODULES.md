# Contributing a SuperX Module

> ## ⛔ THE KERNEL IS OFF LIMITS
>
> **A module writes code in its own crate and NOWHERE ELSE.** The
> kernel, `crates/superx-jeffe/`, and `schema/` have **exactly one
> author: the operator.** Not "ask first": module builders never write
> kernel code, kernel diffs, or kernel reverts, period. If your module
> seems to need a kernel change, **file an issue describing the need
> and STOP**: the operator authors any kernel change personally. CI
> fails any PR that touches `crates/superx-jeffe/` without an
> operator-written approval marker.

A module is **a program of its own**: one crate, one executable, one
process. It links the kernel, `superx-jeffe`, as a library of database
verbs. Nothing is linked into another program, no module depends on
another, and stopping or breaking one leaves every other running.

An adapter is a module that captures one agent. What it writes is fixed
by [`specs/adapters/contract.xml`](../specs/adapters/contract.xml).

Copy one of these:

| crate | copy it for |
|---|---|
| [`superx-antigravity`](../crates/superx-antigravity) | an adapter for another agent; the smallest one |
| [`superx-dashboard`](../crates/superx-dashboard) | a program that reads what was captured and serves a page |

## The contract, step by step

1. **Crate**: `crates/superx-<name>/`, added to the workspace `members`,
   depending on `superx-jeffe` and on no other crate of the workspace.
   Use the types it gives (`superx_jeffe::value`): there is no
   dependency on `surrealdb` outside the tests. Every file you create or
   edit lives in this crate.
2. **Commands**: `superx-<name> start | stop | status [--json] | run |
   param get NAME | param set NAME VALUE`, with `--home` naming the
   instance. `run` is the foreground; `start` puts it in the background.
   With these, `tools/superx.sh` can start it: add its name to `ALL`.
3. **The instance**: read `<home>/params/superx.json` and the service
   password, and never write there. What is the module's own (its pid
   file, its lock, its logs) lives in `<home>/modules/<name>/`.
4. **One at a time**: a second `run` on the same instance is refused
   while the first holds the lock.
5. **Registering**: at its start the module registers its descriptor and
   marks what it is doing: starting, active, failed, stopped.
6. **Parameters, never hardcoded values**: a tunable is a parameter on
   the module's own entity, `attr_<name>_…`, read while it runs. Each has
   one fallback, written in one place. A value of the wrong shape is
   refused by its name.
7. **Data**: rows are only ever added; nothing is changed or deleted.
   The kernel's schema is locked. A module that needs tables of its own
   has its own database, and its schema is approved by the operator
   first.
8. **Rules for the code**: [`specs/rules/code.xml`](../specs/rules/code.xml)
   and [`code_skill.xml`](../specs/rules/code_skill.xml).
9. **Tests and gates**: tests run on an engine in memory and on made-up
   homes, never on a real instance. `cargo test --workspace`,
   `cargo clippy --workspace --all-targets --all-features -- -D warnings`
   and `python3 tools/skill_audit.py` are all green before any PR.
10. **Process**: GitHub issue → branch → PR with `Closes #<issue>`. One
    PR touches one module's crate. PRs touching a schema or
    `crates/superx-jeffe/` fail CI without an `Operator-approved:`
    marker, and a module builder should never be authoring that PR:
    **kernel changes are operator-authored, always.**

## The boundary, one more time

Build the module. **Stay in the module.** The kernel is not yours: not
to improve, not to fix, not to revert. Need something from it? File an
issue and stop.
