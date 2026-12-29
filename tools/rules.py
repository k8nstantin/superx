#!/usr/bin/env python3
"""Enforces specs/rules/code.xml. Every rule, pattern, folder and marker is read from that file; none is written here.

  tools/rules.py check              check the whole repository; fails on a breach of a block rule
  tools/rules.py show [when ...]    print the rules that apply (always is included); no argument lists the whens
  tools/rules.py spec name [when ..]  start specs/name.md, or say what it still lacks
  tools/rules.py review name        start or refresh reviews/name.md, and say what is unanswered
  tools/rules.py hook               called by Claude Code (.claude/settings*.json), reads the event on stdin

The hook works on the checkout the event is about (a worktree has its own rules), and does nothing in a
checkout that has no rules file. Each moment of the hook is on or off by its state in the rules file.
"""
import hashlib
import json
import os
import re
import shlex
import signal
import subprocess
import sys
import tempfile
import time
import xml.etree.ElementTree as ET
from collections import Counter
from pathlib import Path

WHERE = Path("specs") / "rules" / "code.xml"
ROOT = Path(__file__).resolve().parent.parent
RULES = ROOT / WHERE


def stand_in(folder):
    """Work on the checkout that holds this folder. False when it is in no checkout, or in one whose rules name no
    hook: a branch older than these rules is left alone, not judged by a file this program cannot read."""
    global ROOT, RULES
    for at in (folder, *folder.parents):
        if (at / ".git").exists():
            ROOT, RULES = at, at / WHERE
            return RULES.is_file() and b"<hook " in RULES.read_bytes()
    return False


def glob_to_re(glob):
    """`*` is one name or a part of one, `**/` any folders or none, and a `**` that ends the glob everything below."""
    parts = re.split(r"(\*\*/|\*\*|\*)", glob)
    return "".join({"**/": "(?:.*/)?", "**": ".*", "*": "[^/]*"}.get(p, re.escape(p)) for p in parts)


def files_re(globs):
    return re.compile("|".join(f"(?:{glob_to_re(g)})" for g in globs))


class Check:
    def __init__(self, rule, node, params):
        self.id, self.sev = rule.get("id"), rule.get("sev")
        self.text = " ".join((rule.findtext("text") or "").split())
        self.globs = params[node.get("files")].split()
        self.files = files_re(self.globs)
        self.left_out = files_re(params[node.get("except")].split()) if node.get("except") else None
        self.code_only = node.get("files") == "source-files"
        self.on = node.get("on") or "line"
        self.marker = node.get("marker")
        self.comments = node.get("comments") == "read"
        try:
            self.re = re.compile(node.get("re"))
        except re.error as error:
            raise SystemExit(f"rules: the pattern of {self.id} does not compile: {error}")

    def reads(self, path):
        return bool(self.files.fullmatch(path)) and not (self.left_out and self.left_out.fullmatch(path))

    def hits(self, path, lines, tests):
        """The line numbers (from 0) that breach this check."""
        if self.on == "file name":
            return [0] if self.re.search(Path(path).name) else []
        if self.on == "file text":
            text = "\n".join(lines)
            found = {text.count("\n", 0, m.start()) for m in self.re.finditer(text)}
        else:
            found = {n for n, line in enumerate(lines) if self.re.search(line)}
        return sorted(n for n in found if not self.excused(n, lines, tests))

    def excused(self, n, lines, tests):
        if self.code_only and n in tests:
            return True
        if not self.comments and lines[n].lstrip().startswith("//"):
            return True
        if not self.marker:
            return False
        reason = re.compile(re.escape(self.marker) + r"\s*\S")
        above = lines[n - 1] if n and lines[n - 1].lstrip().startswith("//") else ""
        return bool(reason.search(lines[n]) or reason.search(above))


def load():
    root = ET.parse(RULES).getroot()
    params = {p.get("id"): p.get("value") for p in root.iter("param")}
    checks = []
    for rule in root.iter("rule"):
        for node in rule.findall("check"):
            only = re.match(r"when ([a-z-]+) is ([a-z-]+)", node.get("note") or "")
            if node.get("kind") == "pattern" and not (only and params[only[1]] != only[2]):
                checks.append(Check(rule, node, params))
    if not checks:
        raise SystemExit(f"rules: no pattern found in {RULES}")
    return root, checks


def test_lines(lines):
    """The lines of `#[cfg(test)] mod x { ... }`, whose end is the closing brace at the same indent (cargo fmt)."""
    inside, n = set(), 0
    while n < len(lines):
        if lines[n].strip() == "#[cfg(test)]" and n + 1 < len(lines) and re.match(r"\s*(pub )?mod \w+ \{", lines[n + 1]):
            indent = re.match(r"\s*", lines[n + 1])[0]
            end = next((k for k in range(n + 2, len(lines)) if lines[k] == indent + "}"), n + 1)
            inside.update(range(n, end + 1))
            n = end
        n += 1
    return inside


def breaches(path, text, checks):
    """[(check, line number from 1, the line)] of one file; path is relative to the repository."""
    lines = text.split("\n")
    tests = test_lines(lines)
    return [
        (c, n + 1, lines[n].strip())
        for c in checks
        if c.reads(path)
        for n in c.hits(path, lines, tests)
    ]


def repository(checks):
    """Every breach of the checkout. A file is checked again only when it or the rules changed: the hook asks before
    and after every shell command, and what a file held last time is kept beside the other notes."""
    kept = note("seen", digest(str(ROOT).encode() + RULES.read_bytes()))
    try:
        seen = json.loads(kept.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        seen = {}
    found, now = [], {}
    for path in sorted({p for c in checks for g in c.globs for p in ROOT.glob(g) if p.is_file()}):
        name, data = path.relative_to(ROOT).as_posix(), path.read_bytes()
        was = seen.get(name)
        if was and was[0] == digest(data):
            hits = [(checks[i], n, code) for i, n, code in was[1]]
        else:
            hits = breaches(name, data.decode("utf-8"), checks)
        now[name] = [digest(data), [(checks.index(c), n, code) for c, n, code in hits]]
        found += [(name, *b) for b in hits]
    if json.loads(json.dumps(now)) != seen:
        fresh = kept.with_suffix(f".{os.getpid()}")
        fresh.write_text(json.dumps(now), encoding="utf-8")
        fresh.replace(kept)
    return found


def said(name, check, line, code):
    return f"{name}:{line} [{check.sev}] {check.id}: {code[:140]}\n    {check.text}" + (
        f"\n    If the line truly is the exception: {check.marker} and the reason, on it or above it." if check.marker else ""
    )


def key(b):
    """A breach is the same one when its file, rule and line of code are the same."""
    return (b[0], b[1].id, b[3])


def new_only(after, before):
    """The breaches of after whose keys are not in before."""
    left, fresh = Counter(before), []
    for b in after:
        if left[key(b)]:
            left[key(b)] -= 1
        else:
            fresh.append(b)
    return fresh


def command_check():
    _, checks = load()
    for c in checks:
        if not any(p.is_file() for g in c.globs for p in ROOT.glob(g)):
            print(f"rules: {c.id} finds no file to read in: {' '.join(c.globs)}")
            return 1
    found = repository(checks)
    for b in found:
        print(said(*b))
    block = sum(b[1].sev == "block" for b in found)
    print(f"rules: {len(checks)} patterns, {block} block and {len(found) - block} fix breaches")
    return 1 if block else 0


def command_show(whens):
    root, _ = load()
    known = {w.get("id"): " ".join((w.text or "").split()) for w in root.iter("when")}
    if unknown := set(whens) - set(known):
        print(f"rules: no such when: {', '.join(sorted(unknown))}. There are: {', '.join(known)}")
        return 1
    if not whens:
        for name, text in known.items():
            print(f"{name}: {text}")
        return 0
    params = {p.get("id"): p.get("value") for p in root.iter("param")}
    wanted = {"always", *whens}
    for group in root.iter("group"):
        for rule in group.findall("rule"):
            if wanted & set((rule.get("when") or group.get("when")).split()):
                text = " ".join(rule.findtext("text").split())
                print(f"\n[{rule.get('sev')}] {rule.get('id')}: {text}")
                used = [f"{k}={v}" for k, v in params.items() if re.search(rf"(?<![\w-]){re.escape(k)}(?![\w-])", text)]
                if used:
                    print("  values: " + "; ".join(used))
                if (example := rule.find("example")) is not None:
                    print(f"  bad:\n{example.findtext('bad')}\n  good:\n{example.findtext('good')}")
                for check in rule.findall("check"):
                    if check.get("kind") == "review":
                        print("  answer: " + " ".join(check.text.split()))
    return 0


class Law:
    """What the hook needs from code.xml besides the patterns."""

    def __init__(self):
        self.root, self.checks = load()
        self.params = {p.get("id"): p.get("value") for p in self.root.iter("param")}
        self.whens = [w.get("id") for w in self.root.iter("when")]
        self.free = files_re(self.params["files-before-a-spec"].split())
        self.guard = files_re(self.params["guard-files"].split())
        self.approvals = ROOT / self.params["approvals-file"]
        self.watched = self.params["watched-paths"].split()

    def on(self, moment):
        """Whether the operator has this moment of the hook switched on."""
        return any(m.get("id") == moment and m.get("state") == "on" for m in self.root.iter("moment"))

    def questions(self, whens, kind):
        """[(rule, the question)] of every check of this kind that applies."""
        wanted = {"always", *whens}
        return [
            (rule, " ".join(check.text.split()))
            for group in self.root.iter("group")
            for rule in group.findall("rule")
            if wanted & set((rule.get("when") or group.get("when")).split())
            for check in rule.findall("check")
            if check.get("kind") == kind
        ]

    def spec_path(self, name):
        return ROOT / self.params["specs-folder"] / f"{name}.md"

    def review_path(self, name):
        return ROOT / self.params["reviews-folder"] / f"{name}.md"

    def approved(self):
        """The specs the operator approved whose text is still the approved one."""
        if not self.approvals.is_file():
            return []
        specs = [(Spec(self, name), sha) for name, sha in json.loads(self.approvals.read_text(encoding="utf-8")).items()]
        return [spec for spec, sha in specs if spec.sha == sha]

    def covering(self, name):
        return [spec for spec in self.approved() if spec.files.fullmatch(name)]


class Spec:
    def __init__(self, law, name):
        self.name, path = name, law.spec_path(name)
        self.text = path.read_text(encoding="utf-8") if path.is_file() else ""
        self.sha = digest(self.text.encode()) if self.text else None
        self.globs, self.whens = self.listed("files"), self.listed("when")
        self.files = files_re(self.globs) if self.globs else re.compile(r"(?!)")
        self.lacks = []
        if not self.text:
            self.lacks.append(f"{path.relative_to(ROOT)} does not exist")
            return
        if not self.globs:
            self.lacks.append("a line `files:` with the files it may touch")
        self.lacks += [f"`when: {w}` is not a when of code.xml" for w in self.whens if w not in law.whens]
        for rule, asked in law.questions(self.whens, "spec"):
            answer = re.search(rf"^- {re.escape(rule.get('id'))}:[ \t]*(\S.*)$", self.text, re.M)
            if not answer or answer[1].startswith("?"):
                self.lacks.append(f"an answer to `{rule.get('id')}`: {asked}")

    def listed(self, key):
        return [item.strip("`,") for line in re.findall(rf"^{key}:(.*)$", self.text, re.M) for item in line.split()]


def digest(data):
    return hashlib.sha256(data).hexdigest()


def listing(law):
    """{path: digest} of every file under the watched paths that git does not ignore."""
    out = subprocess.run(["git", "ls-files", "-coz", "--exclude-standard", "--", *law.watched], cwd=ROOT, capture_output=True, check=True).stdout
    names = sorted({os.fsdecode(n) for n in out.split(b"\0") if n})
    return {n: digest((ROOT / n).read_bytes()) for n in names if (ROOT / n).is_file()}


def differing(now, before):
    return sorted(n for n in now.keys() | before.keys() if now.get(n) != before.get(n))


def command_spec(name, whens):
    law = Law()
    path = law.spec_path(name)
    if not re.fullmatch(NAME, name):
        print("rules: a spec's name is lower-case letters, digits and hyphens")
        return 1
    if not path.exists():
        asked = "".join(f"- {rule.get('id')}: ? {text}\n" for rule, text in law.questions(whens, "spec"))
        path.parent.mkdir(exist_ok=True)
        path.write_text(f"# {name}\n\nfiles: \nwhen: {' '.join(whens)}\n\n## Wanted\n\n## Left out on purpose\n\n## Answers\n\n{asked}", encoding="utf-8")
        print(f"rules: {path.relative_to(ROOT)} started. Replace every ? with the answer, or with why it does not apply.")
        return 0
    if name in [spec.name for spec in law.approved()]:
        print(f"rules: {name} is approved, as it reads now")
        return 0
    return say_lacks(Spec(law, name).lacks, f"{name} is ready: the operator approves it by typing `{law.params['approval-words']} {name}`")


def say_lacks(lacks, ready):
    print("rules: " + (ready if not lacks else "missing:\n" + "\n".join(f"- {x}" for x in lacks)))
    return 1 if lacks else 0


ANSWER = re.compile(r"^- \[(ok|breach|not here|)\s*\] ([a-z-]+):\s*(.*)$", re.M)
NAME = r"[a-z0-9][a-z0-9-]*"


class Review:
    """reviews/name.md: a line `file: path digest` for each file it was made on, then one line for each question."""

    def __init__(self, law, spec):
        self.path = law.review_path(spec.name)
        text = self.path.read_text(encoding="utf-8") if self.path.is_file() else ""
        self.seen = dict(re.findall(r"^file: (.+) ([0-9a-f]{64})$", text, re.M))
        self.now = {n: h for n, h in listing(law).items() if not law.free.fullmatch(n) and spec.files.fullmatch(n)}
        self.changed = differing(self.now, self.seen)
        given = {}
        for verdict, rule, words in ANSWER.findall(text):
            given.setdefault(rule, []).append((verdict, words.strip()))
        self.lines, self.lacks, self.stands = [], [], []
        for rule, asked in law.questions(spec.whens, "review"):
            verdict, words = given[rule.get("id")].pop(0) if given.get(rule.get("id")) else ("", "")
            wrong = self.wrong(verdict, words)
            if wrong:
                self.lines.append(f"- [ ] {rule.get('id')}: {asked}")
                self.lacks.append(f"{rule.get('id')}: {wrong}. {asked}")
                continue
            self.lines.append(f"- [{verdict}] {rule.get('id')}: {words}")
            if verdict == "breach":
                (self.lacks if rule.get("sev") == "block" else self.stands).append(f"{rule.get('id')}: breach, {words}")

    def wrong(self, verdict, words):
        """What is wrong with an answer, or None."""
        if not verdict or not words:
            return "not answered"
        if verdict == "not here":
            return "the code changed since" if self.changed else None
        place = re.match(r"`?([^\s:`]+):(\d+)`?\s+\S", words)
        if not place:
            return "names no file:line with a sentence after it"
        file = ROOT / place[1]
        if place[1] in self.changed:
            return f"{place[1]} changed since"
        if not file.is_file() or not 0 < int(place[2]) <= len(file.read_text(encoding="utf-8").splitlines()):
            return f"{place[1]}:{place[2]} does not exist"
        return None


def command_review(name):
    law = Law()
    spec = Spec(law, name)
    if spec.lacks:
        return say_lacks(spec.lacks, "")
    review = Review(law, spec)
    review.path.parent.mkdir(exist_ok=True)
    files = "".join(f"file: {n} {h}\n" for n, h in review.now.items())
    review.path.write_text(f"# Review of {name}\n\n{files}\n" + "\n".join(review.lines) + "\n", encoding="utf-8")
    print(f"rules: {review.path.relative_to(ROOT)}. Answer each open line as")
    print("  - [ok] rule: src/file.rs:12 one sentence\n  - [breach] rule: src/file.rs:12 one sentence\n  - [not here] rule: why the code has nothing of the kind")
    return say_lacks(review.lacks, "every question is answered")


def answer(event, **fields):
    print(json.dumps({"hookSpecificOutput": {"hookEventName": event, **fields}}))


def report(found):
    return "\n".join(said(*b) for b in found[:12]) + (f"\n... and {len(found) - 12} more" if len(found) > 12 else "")


def inside(file_path, cwd):
    """The path relative to the repository, or None. The file system does not tell upper from lower case, so neither does this."""
    path, root = str((Path(cwd) / file_path).resolve()), str(ROOT) + "/"
    return path[len(root):] if path.casefold().startswith(root.casefold()) else None


def no_spec(law, names):
    words, folder = law.params["approval-words"], law.params["specs-folder"]
    have = "; ".join(f"{s.name} ({' '.join(s.globs)})" for s in law.approved()) or "none"
    return (
        f"No approved spec names {', '.join(names[:12])}{' and more' if len(names) > 12 else ''} (no-code-before-an-approved-spec). Approved now: {have}.\n"
        f"Start one with `tools/rules.py spec name when...`, fill {folder}/name.md in, show it to the operator and stop. "
        f"Only the operator approves it, by typing `{words} name`."
    )


def before_edit(event):
    given = event["tool_input"]
    name = inside(given.get("file_path") or given.get("notebook_path") or "", event.get("cwd", "."))
    if not name:
        return
    law = Law()
    refuse = lambda why: answer("PreToolUse", permissionDecision="deny", permissionDecisionReason=why)
    if name.casefold() == law.params["approvals-file"].casefold():
        return refuse("Only the operator approves a spec, by a message. This file is written by the hook.")
    if law.on("the-guard-is-guarded") and law.guard.fullmatch(name):
        return answer("PreToolUse", permissionDecision="ask", permissionDecisionReason=f"{name} is part of what enforces the rules. Allow this change?")
    if law.on("spec-first") and not law.free.fullmatch(name) and not law.covering(name):
        return refuse(no_spec(law, [name]))
    if not law.on("on-an-edit") or not name.endswith(".rs"):
        return
    path = ROOT / name
    old = path.read_text(encoding="utf-8") if path.is_file() else ""
    if event["tool_name"] == "Write":
        new = given["content"]
    else:
        new = old.replace(given["old_string"], given["new_string"], -1 if given.get("replace_all") else 1)
    fresh = new_only([(name, *b) for b in breaches(name, new, law.checks)], [key((name, *b)) for b in breaches(name, old, law.checks)])
    if any(b[1].sev == "block" for b in fresh):
        refuse(f"Refused by {WHERE}. Change the code, not the rule:\n" + report([b for b in fresh if b[1].sev == "block"]))
    elif fresh:
        answer("PreToolUse", additionalContext=f"{WHERE}, to fix before the merge:\n" + report(fresh))


def note(kind, ident):
    return Path(tempfile.gettempdir()) / f"code-rules-{kind}-{re.sub(r'[^A-Za-z0-9_-]', '', ident)}.json"


SHELL_MOMENTS = ("after-a-command", "spec-first", "the-approval", "the-guard-is-guarded")


def before_shell(event):
    law = Law()
    if not any(law.on(m) for m in SHELL_MOMENTS):
        return
    kept = law.approvals.read_text(encoding="utf-8") if law.approvals.is_file() else None
    seen = {"breaches": [key(b) for b in repository(law.checks)] if law.on("after-a-command") else [], "files": listing(law), "approvals": kept}
    note("shell", event["tool_use_id"]).write_text(json.dumps(seen), encoding="utf-8")


def after_shell(event):
    """The command has already run, so what it did is reported, not refused. Only an approval it wrote is undone."""
    kept = note("shell", event["tool_use_id"])
    if not kept.is_file():
        return
    seen = json.loads(kept.read_text(encoding="utf-8"))
    kept.unlink()
    law, told, shown = Law(), [], []
    now = law.approvals.read_text(encoding="utf-8") if law.approvals.is_file() else None
    if now != seen["approvals"]:
        if seen["approvals"] is None:
            law.approvals.unlink()
        else:
            law.approvals.write_text(seen["approvals"], encoding="utf-8")
        told.append("The command changed what the operator approved. That was undone: only the operator approves, by a message.")
        shown.append("A command of the agent tried to change your approved specs. It was undone.")
    changed = [n for n in differing(listing(law), seen["files"]) if n != law.params["approvals-file"]]
    if guarded := [n for n in changed if law.on("the-guard-is-guarded") and law.guard.fullmatch(n)]:
        shown.append(f"A command of the agent changed what enforces the rules: {', '.join(guarded)}")
        told.append(f"The command changed {', '.join(guarded)}, which enforce the rules. Tell the operator what changed and why.")
    if bare := [n for n in changed if law.on("spec-first") and not law.free.fullmatch(n) and not law.covering(n)]:
        told.append("The command changed files it may not. Undo that, unless git brought them in for the operator. " + no_spec(law, bare))
    if law.on("after-a-command") and (fresh := new_only(repository(law.checks), [tuple(k) for k in seen["breaches"]])):
        told.append(f"This command added code that breaks {WHERE}. Fix it now:\n" + report(fresh))
    out = ({"decision": "block", "reason": "\n\n".join(told)} if told else {}) | ({"systemMessage": "\n".join(shown)} if shown else {})
    if out:
        print(json.dumps(out))


def program(law):
    return {n: h for n, h in listing(law).items() if not law.free.fullmatch(n)}


def remember(event, law):
    """The code as it was when the session began: what the end of a turn is compared with."""
    kept = note("session", event["session_id"])
    if not kept.is_file():
        kept.write_text(json.dumps({"code": program(law), "sent_back": None}), encoding="utf-8")
    return kept


def at_start(event):
    law = Law()
    if not law.on("at-the-start"):
        return
    remember(event, law)
    whens = "\n".join(f"- {w.get('id')}: {' '.join((w.text or '').split())}" for w in law.root.iter("when"))
    answer(
        "SessionStart",
        additionalContext=(
            f"The code of this repository is bound by {WHERE}, and a hook enforces it. In this order:\n"
            f"- Load the rules before any Rust or spec is written, changed or reviewed: python3 {ROOT}/tools/rules.py show always, "
            "with every other name below that is true of the change. Follow what it prints.\n"
            f"{whens}\n"
            + (
                "- No code before a spec: tools/rules.py spec name when... starts one. Fill it in, show it, stop. "
                f"Only the operator approves it, by typing `{law.params['approval-words']} name`.\n"
                if law.on("spec-first")
                else ""
            )
            + f"- {len(law.checks)} patterns are checked on every edit of a .rs file, and a new breach of a block rule is refused.\n"
            + (
                "- Before you end the turn: tools/rules.py review name, and answer every question from the code. The gates and the answers are then checked."
                if law.on("the-review")
                else "- Before the pull request: every review question that tools/rules.py show printed is answered in it, with the file and line."
            )
        ),
    )


def at_message(event):
    law = Law()
    if not law.on("the-approval"):
        return
    remember(event, law)
    said_it = re.fullmatch(rf"\s*{re.escape(law.params['approval-words'])}\s+({NAME})[\s.]*", event.get("prompt", ""), re.I)
    if not said_it:
        return
    spec = Spec(law, said_it[1].lower())
    if spec.lacks:
        why = f"NOT approved: {spec.name}. It lacks:\n" + "\n".join(f"- {x}" for x in spec.lacks)
    else:
        kept = json.loads(law.approvals.read_text(encoding="utf-8")) if law.approvals.is_file() else {}
        law.approvals.parent.mkdir(exist_ok=True)
        law.approvals.write_text(json.dumps(kept | {spec.name: spec.sha}, indent=2) + "\n", encoding="utf-8")
        why = f"Approved: {spec.name}, as it reads now. It may touch: {' '.join(spec.globs)}"
    print(json.dumps({"systemMessage": why, "hookSpecificOutput": {"hookEventName": "UserPromptSubmit", "additionalContext": why}}))


def failed_gate(law):
    """What the first failing gate says, or None."""
    end = time.monotonic() + int(law.params["gates-timeout-secs"])
    for gate in law.root.iter("gate"):
        run = gate.get("run")
        try:
            ran = subprocess.Popen(shlex.split(run), cwd=ROOT, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, start_new_session=True)
        except OSError as error:
            return f"The gate {gate.get('id')} could not run (`{run}`): {error}"
        try:
            out, _ = ran.communicate(timeout=max(1, end - time.monotonic()))
        except subprocess.TimeoutExpired:
            os.killpg(ran.pid, signal.SIGKILL)
            ran.communicate()
            return f"The gate {gate.get('id')} did not end in time and was stopped (`{run}`)."
        if ran.returncode:
            return f"The gate {gate.get('id')} failed with exit {ran.returncode} (`{run}`):\n{out[-3000:]}"
    return None


def unproved(law, changed):
    """(what is missing before this is done, or None; the breaches of fix rules that stand)."""
    if why := failed_gate(law):
        return why, []
    if law.on("spec-first") and (bare := [n for n in changed if not law.covering(n)]):
        return no_spec(law, bare), []
    if not law.on("the-review"):
        return None, []
    lacks, stands = [], []
    for spec in {s.name: s for n in changed for s in law.covering(n)}.values():
        review = Review(law, spec)
        stands += review.stands
        if review.changed or review.lacks:
            lacks.append(f"The review of {spec.name} is not whole. Run `tools/rules.py review {spec.name}` and answer from the code:\n" + "\n".join(f"- {x}" for x in review.lacks))
    return "\n".join(lacks)[:8000] or None, stands


def at_end(event):
    law = Law()
    if not law.on("done-is-proved"):
        return
    kept = remember(event, law)
    state, now = json.loads(kept.read_text(encoding="utf-8")), program(law)
    changed = differing(now, state["code"])
    if not changed or not now:
        return
    why, stands = unproved(law, changed)
    whole = digest(json.dumps(listing(law), sort_keys=True).encode())
    if why is None:
        kept.write_text(json.dumps({"code": now, "sent_back": None}), encoding="utf-8")
        print(json.dumps({"systemMessage": "PROVED: every gate passed and every review question is answered." + "".join(f"\nStands: {s}" for s in stands)}))
    elif state["sent_back"] == whole:
        print(json.dumps({"systemMessage": f"NOT DONE. {why[:1500]}"}))
    else:
        kept.write_text(json.dumps(state | {"sent_back": whole}), encoding="utf-8")
        print(json.dumps({"decision": "block", "reason": f"Not done yet. {why}\n\nIf you cannot go on without the operator, say what is not done and why, and end the turn again."}))


def command_hook():
    event = json.load(sys.stdin)
    shell = event.get("tool_name") == "Bash"
    given = event.get("tool_input") or {}
    here = Path(event.get("cwd") or ".")
    target = None if shell else given.get("file_path") or given.get("notebook_path")
    if not stand_in((here / target).resolve().parent if target else here.resolve()):
        return 0
    act = {
        "SessionStart": at_start,
        "UserPromptSubmit": at_message,
        "PreToolUse": before_shell if shell else before_edit,
        "PostToolUse": after_shell if shell else None,
        "PostToolUseFailure": after_shell if shell else None,
        "Stop": at_end,
    }.get(event["hook_event_name"])
    if act:
        act(event)
    return 0


if __name__ == "__main__":
    match sys.argv[1:]:
        case ["check"]:
            sys.exit(command_check())
        case ["show", *whens]:
            sys.exit(command_show(whens))
        case ["spec", name, *whens]:
            sys.exit(command_spec(name, whens))
        case ["review", name]:
            sys.exit(command_review(name))
        case ["hook"]:
            sys.exit(command_hook())
    sys.exit(__doc__)
