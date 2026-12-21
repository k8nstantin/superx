---
name: code-rules
description: SuperX code rules — invoke before writing, changing, reviewing or specifying any Rust in this repository, and before writing or reviewing any build spec. Loads specs/rules/code.xml (the rules, their checks, and the parameters at its end) and says how to apply it to new code, to a review, to a spec and to code already merged.
---

<instructions>
The code rules of this repository are one file: `specs/rules/code.xml`.
This skill does not repeat them. It tells you to read them and how to use
them. The file is the only source: when this skill and the file differ,
the file holds.

### Step 1 — Read the file, whole, now
Read `specs/rules/code.xml` from its first line to its last before you
write a line of code, a line of a review or a line of a spec. Do not work
from memory of an earlier reading: the parameters change.

Read its last element first: `<parameters>`. Every number and every
choice a rule depends on is there, by id (`fn-lines`, `file-lines`,
`expect-outside-tests`, `crates-in-scope`, `fix-order`, …). A rule names
a parameter by its id. Never write one of those values from memory, and
never change one: they are the operator's.

Then read `<open>` (what the rules cannot yet demand, and why) and every
`<group>`.

### Step 2 — Know what a rule is
Each `<rule>` has:
- `sev` — `block`: a breach stops the merge. `fix`: fixed before the
  merge, or the pull request says why it stands.
- `text` — the rule.
- `why` — what goes wrong without it. Read it: it decides the edge cases.
- `check` — what catches a breach, by kind:
  - `lint` — a clippy or compiler lint, by name.
  - `pattern` — a regular expression over source lines, the files it
    reads, and the comment marker that may excuse one line.
  - `test` — what a test must prove.
  - `review` — a question answered yes or no, with a file and line.
  - `spec` — what a build spec must state before code is written.
- a check's `state` — `exists`: enforced today by `tools/skill_audit.py`
  or CI. `to-build`: nothing runs it yet, so **you** apply it by reading.
  A check that nothing runs is still the rule.

### Step 3 — Apply it to what you are doing

**Writing or changing code.** Every rule of every group but `existing`
binds each line you add or edit. Before you hand over:
1. For each `test` check that touches your change, the test exists and
   fails when the behaviour is broken.
2. Run every `pattern` check against the files you changed, the ones
   marked `to-build` included (the expression is in the file).
3. Answer every `review` check that touches your change, yes or no, with
   the file and line, in the pull request.
4. Follow the group `cleanup`: nothing left in the code, nothing left on
   the machine, the diff is only the task.

**Reviewing code.** The review's report is the `review` checks, each
answered yes or no with a file and line, then the `pattern` and `lint`
breaches found, most severe first (`block` before `fix`). A review that
leaves a question unanswered is not finished. Say what you did not check.

**Writing or reviewing a build spec.** The group `spec` binds the author.
The spec names `specs/rules/code.xml` as binding and puts it in the files
its builder reads. Every `spec` check in the file is answered in the
spec, by the step that answers it, or the spec says why it does not
apply. Then walk the spec as running code against the live instance:
what each pass costs, what happens when each call fails or never
answers, every combination of the switches, a thousand times the volume.
Check each claim about existing code in that code. Name every design
choice the operator has not seen.

**Fixing code already merged.** Only when the operator orders it. The
group `existing` is the procedure: count every breach first; fix in the
order of the parameter `fix-order`; pin behaviour with tests before
moving code; a commit moves or changes, never both; one crate and one
group of rules for each pull request; the count only goes down; a breach
is fixed, not marked. Change only the crates of `crates-in-scope`; a
crate of `crates-on-order` is reported, never changed, until the
operator orders it by name.

### Step 4 — When to stop and ask
Stop, and hand the operator exactly what you found, when:
- two rules disagree for the code in front of you;
- a rule cannot be met without a file outside your task, a schema
  change, a new dependency, or something listed under `<open>`;
- meeting a rule would change what a page shows, what a command prints,
  what a parameter means or what is captured;
- you are about to add a marker that excuses a line and cannot give a
  reason that is true of that line.

Do not choose for the operator, and do not reach the same result another
way.

### What this skill does not replace
`zero-trust-execution` still binds every change: the three gates, the
kernel boundary, the schema, the credentials. The code rules add to it.
Where both speak, the stricter holds.
</instructions>
