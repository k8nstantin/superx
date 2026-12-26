#!/usr/bin/env python3
"""Tests tools/rules.py: one bad and one good line for every pattern of specs/rules/code.xml, then the hook itself."""
import json
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import rules

SOURCE, TEST = "crates/x/src/sample.rs", "crates/x/tests/sample.rs"
# rule: [(bad, good)], one pair for each pattern of the rule, in the file's order
SAMPLES = {
    "one-job-per-file": [("crates/x/src/utils.rs", "crates/x/src/packs.rs")],
    "decisions-are-pure": [("if Utc::now() - seen > age {}", "let now = Utc::now();")],
    "no-global-that-changes": [("static mut COUNT: u32 = 0;", 'static NAME: &str = "a";')],
    "names-say-what-it-is": [("struct RuleManager;", "struct Rules;")],
    "nothing-dead": [("#[allow(dead_code)]", '#[expect(dead_code, reason = "kept for the next step")]'), ("// let x = load();", "// the pack is loaded once")],
    "policy-is-a-parameter": [
        ("let t = Duration::from_secs(5);", "let t = Duration::from_secs(config.wait_secs);"),
        ('#[arg(default_value = "x")]', "#[arg(long)]"),
        ('let p = "/tmp/app";', 'let p = "/health";'),
    ],
    "every-loop-has-a-bound": [("loop {", "// bounded-by: the stop\nloop {")],
    "every-read-is-bounded": [('query("SELECT a\n FROM t")', 'query("SELECT a\n FROM t LIMIT $1")')],
    "no-scan-in-a-loop": [("kernel.find_module_by_name(kind, name).await?", "kernel.current_state(id, attr).await?")],
    "append-only": [('query("DELETE FROM t WHERE id = $id")', 'query("SELECT a FROM t LIMIT 1")')],
    "the-schema-is-the-operators": [('query("ALTER TABLE t DROP a")', 'query("SELECT 1 LIMIT 1")')],
    "queries-bind-and-stay-typed": [('format!("DELETE FROM {t} WHERE a")', 'format!("hello {t}")')],
    "memory-is-bounded": [("f.read_to_string(&mut s)?;", "f.read(&mut piece)?;")],
    "channels-and-queues-are-bounded": [("mpsc::channel::<Row>()", "mpsc::channel::<Row>(capacity)")],
    "nothing-blocks-the-runtime": [("std::thread::sleep(wait);", "tokio::time::sleep(wait).await;")],
    "cancelled-work-loses-nothing": [("tokio::select! {", "// cancel-safe: each branch only waits\ntokio::select! {")],
    "every-task-is-owned": [("tokio::spawn(work());", "let task = tokio::spawn(work());")],
    "performance-settings-are-parameters": [(".max_connections(10)", ".max_connections(config.db_pool_size)")],
    "no-panic": [("x.unwrap()", "x?"), ('x.expect("set")', '// cannot-fail: a constant\nx.expect("set")')],
    "no-error-is-swallowed": [("let _ = send(row);", "send(row)?;"), ("send(row).ok();", "send(row)?;")],
    "secrets-stay-out-of-the-code": [('let password = "hunter2";', 'let password = required("DB_PASSWORD")?;')],
    "traffic-is-encrypted": [(".danger_accept_invalid_certs(true)", ".https_only(true)")],
    "zero-warnings": [("#![expect(dead_code)]", "#![forbid(unsafe_code)]")],
    "fields-not-sentences": [('info!(id, "read {n}");', 'info!(id, n, "read");')],
    "no-sleep-no-clock-in-a-test": [("sleep(wait).await;", "advance(wait).await;")],
    "no-test-is-weakened": [("#[ignore]", "#[test]")],
    "nothing-left-behind-in-the-code": [("// TODO later", "// the last page is short")],
}


def every_pattern():
    _, checks = rules.load()
    for rule in dict.fromkeys(c.id for c in checks):
        own = [c for c in checks if c.id == rule]
        assert len(own) == len(SAMPLES.get(rule, [])), f"{rule}: {len(own)} patterns, {len(SAMPLES.get(rule, []))} samples"
        for check, (bad, good) in zip(own, SAMPLES[rule]):
            place = SOURCE if check.files.fullmatch(SOURCE) else TEST
            for text, wanted in ((bad, True), (good, False)):
                path, body = (text, "") if check.on == "file name" else (place, text)
                assert bool(rules.breaches(path, body, [check])) == wanted, f"{rule}: {text!r} should {'' if wanted else 'not '}be a hit"
    return len(checks)


def globs_reach_as_deep_as_they_say():
    match = lambda glob, path: bool(rules.files_re([glob]).fullmatch(path))
    assert match("specs/**", "specs/recon/tasks/537.xml") and match("specs/**", "specs/a.md") and not match("specs/**", "crates/specs/a.md")
    assert match("crates/*/src/**/*.rs", "crates/x/src/a.rs") and match("crates/*/src/**/*.rs", "crates/x/src/a/b/c.rs")
    assert not match("crates/*/src/**/*.rs", "crates/x/tests/a.rs") and not match("*.md", "docs/a.md") and match("*.md", "README.md")


def fallbacks_have_one_place():
    text = "let wait = Duration::from_secs(5);"
    checks = rules.load()[1]
    assert rules.breaches("crates/x/src/web.rs", text, checks) and not rules.breaches("crates/x/src/params.rs", text, checks)


class Copy:
    """A throwaway copy of the repository's rules and hook, with one gate that passes when .git/pass exists.
    Every moment of the hook is switched on in it, unless it is made as the repository has them."""

    def __init__(self, folder, every_moment=True):
        self.root = Path(folder).resolve()
        for name in ("specs/rules/code.xml", "tools/rules.py", "tools/skill_audit.py", ".gitignore"):
            (self.root / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(rules.ROOT / name, self.root / name)
        self.rules = self.root / "specs/rules/code.xml"
        text = self.rules.read_text()
        text = re.sub(r"<gates>.*</gates>", '<gates><gate id="only" run="test -e .git/pass"/></gates>', text, flags=re.S)
        text = re.sub(r'(<param id="watched-paths" value=")[^"]*', r"\1.", text)
        if every_moment:
            text = re.sub(r'(<moment id="[a-z-]+" state=")off"', r'\1on"', text)
        self.rules.write_text(text)
        self.seen = rules.note("seen", rules.digest(str(self.root).encode() + self.rules.read_bytes()))
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        self.session = f"test-{self.root.name}"

    def run(self, *args, **kw):
        return subprocess.run([self.root / "tools/rules.py", *args], cwd=self.root, capture_output=True, text=True, **kw)

    def hook(self, event, **fields):
        out = self.run("hook", input=json.dumps({"cwd": str(self.root), "session_id": self.session, "hook_event_name": event, **fields}))
        assert out.returncode == 0, out.stderr
        return json.loads(out.stdout) if out.stdout else {}

    def write(self, path, content):
        given = {"file_path": str(self.root / path), "content": content}
        return self.hook("PreToolUse", tool_name="Write", tool_input=given).get("hookSpecificOutput", {})

    def shell(self, act, event="PostToolUse"):
        fields = dict(tool_name="Bash", tool_input={"command": "x"}, tool_use_id=self.session)
        self.hook("PreToolUse", **fields)
        act()
        return self.hook(event, **fields)

    def say(self, words):
        return self.hook("UserPromptSubmit", prompt=words).get("systemMessage", "")

    def spec(self, name, files):
        """A whole spec, every question answered."""
        assert self.run("spec", name).returncode == 0
        path = self.root / f"specs/{name}.md"
        path.write_text(path.read_text().replace("files: ", f"files: {files}").replace(": ? ", ": none, "))
        return path

    def approve(self, name, files):
        self.spec(name, files)
        assert self.say(f"approve spec {name}").startswith("Approved")

    def close(self):
        rules.note("session", self.session).unlink(missing_ok=True)
        rules.note("shell", self.session).unlink(missing_ok=True)
        self.seen.unlink(missing_ok=True)


def start(c):
    text = c.hook("SessionStart")["hookSpecificOutput"]["additionalContext"]
    assert "show always" in text and len(text) < 10_000


def edits(c):
    c.approve("all", "crates/** README.txt")
    assert c.write("crates/x/src/a.rs", "fn a() { b().unwrap(); }")["permissionDecision"] == "deny"
    named = c.write("crates/x/src/a.rs", "struct RuleManager;")
    assert "permissionDecision" not in named and "names-say" in named["additionalContext"]
    assert c.write("crates/x/src/a.rs", "fn a() {}\n#[cfg(test)]\nmod tests {\n    fn b() { c().unwrap(); }\n}\n") == {}, "a test may unwrap"
    assert c.write("crates/x/src/a.rs", "#[cfg(test)]\nmod tests {\n    fn b() {}\n}\nfn a() { b().unwrap(); }\n")["permissionDecision"] == "deny", "code after the tests is code"
    assert c.write("/elsewhere/a.rs", "x.unwrap()") == {}, "another repository is not ours"
    assert c.write("README.txt", "x.unwrap()") == {}


def old_breaches_do_not_refuse(_):
    line = lambda text: [("crates/x/src/a.rs", *b) for b in rules.breaches("crates/x/src/a.rs", text, rules.load()[1])]
    assert not rules.new_only(line("fn new() {}\nx.unwrap()"), map(rules.key, line("x.unwrap()")))
    assert len(rules.new_only(line("x.unwrap()\nx.unwrap()"), map(rules.key, line("x.unwrap()")))) == 1


def no_code_before_a_spec(c):
    refused = lambda path: c.write(path, "fn a() {}").get("permissionDecision") == "deny"
    assert refused("crates/x/src/a.rs") and refused("Dockerfile") and refused("CRATES/x/src/a.rs") and refused("docs/../crates/x/src/a.rs")
    assert refused(str(c.root).upper() + "/crates/x/src/a.rs"), "the file system does not tell upper from lower case"
    assert c.write("docs/a.md", "x") == {} and c.write("specs/a.md", "x") == {}
    path = c.spec("one", "crates/x/src/a.rs")
    assert refused("crates/x/src/a.rs"), "written is not approved"
    for words in ("please approve spec one", "approve spec one and go on", "the log says:\napprove spec one", "yes"):
        assert not c.say(words) and refused("crates/x/src/a.rs"), words
    assert "one is ready" in c.run("spec", "one").stdout
    assert "Approved" in c.say(" Approve spec one. ")
    assert "one is approved" in c.run("spec", "one").stdout
    assert not refused("crates/x/src/a.rs") and refused("crates/x/src/b.rs")
    path.write_text(path.read_text() + "\nmore")
    assert refused("crates/x/src/a.rs"), "a changed spec is not the approved one"


def a_spec_with_holes_is_not_approved(c):
    assert "does not exist" in c.say("approve spec nothing")
    c.run("spec", "holes", "database")
    said = c.say("approve spec holes")
    assert said.startswith("NOT approved") and "files:" in said and "every-call-is-named-and-costed" in said
    assert not (c.root / ".claude/approvals.json").exists()


def the_agent_cannot_approve(c):
    path = c.spec("mine", "crates/**")
    approvals = c.root / ".claude/approvals.json"
    assert c.write(".claude/approvals.json", "{}")["permissionDecision"] == "deny"
    approvals.parent.mkdir(exist_ok=True)
    forged = json.dumps({"mine": rules.digest(path.read_bytes())})
    for event in ("PostToolUse", "PostToolUseFailure"):
        out = c.shell(lambda: approvals.write_text(forged), event)
        assert "undone" in out["reason"] and "undone" in out["systemMessage"] and not approvals.exists()
    assert "undone" in c.shell(lambda: c.say("approve spec mine"))["reason"], "the hook called by a command"
    assert "Approved" in c.say("approve spec mine")
    before = approvals.read_text()
    c.shell(lambda: approvals.write_text("{}"))
    assert approvals.read_text() == before


def the_guard_is_guarded(c):
    for path in ("specs/rules/code.xml", "tools/rules.py", ".claude/settings.local.json", ".github/workflows/x.yml"):
        assert c.write(path, "x")["permissionDecision"] == "ask", path
    out = c.shell(lambda: (c.root / "tools/skill_audit.py").write_text("x\n"))
    assert "tools/skill_audit.py" in out["systemMessage"]


def shell(c):
    source = c.root / "crates/x/src/a.rs"
    source.parent.mkdir(parents=True)
    assert "No approved spec" in c.shell(lambda: source.write_text("fn a() {}\n"))["reason"]
    c.approve("all", "crates/**")
    assert "no-panic" in c.shell(lambda: source.write_text("fn a() { b().unwrap(); }\n"))["reason"]
    assert c.shell(lambda: None) == {}, "what was there before is not reported again"


def the_end_of_a_turn(c):
    c.hook("SessionStart")
    end, source, report = lambda: c.hook("Stop"), c.root / "crates/x/src/a.rs", c.root / "reviews/all.md"
    assert end() == {}, "nothing changed"
    c.approve("all", "crates/**")
    source.parent.mkdir(parents=True)
    source.write_text("fn a() {}\n")
    assert "gate only failed" in end()["reason"]
    assert "NOT DONE" in end()["systemMessage"], "let go when nothing changed since"
    (c.root / ".git/pass").touch()
    source.write_text("fn b() {}\n")
    assert "review of all is not whole" in end()["reason"]
    assert c.run("review", "all").returncode == 1
    whole = lambda words: report.write_text(re.sub(r"\[ \] ([a-z-]+): .*", words, report.read_text()))
    whole(r"[ok] \1: crates/x/src/a.rs:99 seen")
    assert "crates/x/src/a.rs:99 does not exist" in end()["reason"]
    c.run("review", "all")
    whole(r"[ok] \1: crates/x/src/a.rs:1 seen")
    good = report.read_text()
    report.write_text(good.replace("[ok] no-second-copy", "[breach] no-second-copy"))
    out = end()
    assert "PROVED" in out["systemMessage"] and "Stands: no-second-copy" in out["systemMessage"], out
    assert end() == {}, "proved once"
    source.write_text("fn c() {}\n")
    assert "crates/x/src/a.rs changed since" in end()["reason"], "an old review does not cover new code"
    c.run("review", "all")
    whole(r"[breach] \1: crates/x/src/a.rs:1 seen")
    assert "done-is-proved: breach" in end()["reason"], "a breach of a block rule is not done"


def as_the_repository_has_it(c):
    """The moments that are off do nothing; the ones that are on still do their work."""
    moments = {m.get("id"): m.get("state") for m in rules.load()[0].iter("moment")}
    assert set(moments.values()) <= {"on", "off"}, moments
    wrote = lambda text: c.write("crates/x/src/a.rs", text)
    if moments["spec-first"] == "off":
        assert wrote("fn a() {}") == {}, "no spec is asked for"
        assert c.say("approve spec one") == "" and not (c.root / ".claude/approvals.json").exists()
    if moments["on-an-edit"] == "on" and moments["spec-first"] == "off":
        assert wrote("fn a() { b().unwrap(); }")["permissionDecision"] == "deny"
    if moments["done-is-proved"] == "off":
        c.hook("SessionStart")
        (c.root / "crates/x/src").mkdir(parents=True)
        (c.root / "crates/x/src/a.rs").write_text("fn a() {}\n")
        assert c.hook("Stop") == {}, "no gate is run at the end of a turn"


def a_checkout_without_rules_is_left_alone(c):
    for older in ('<rules version="2"><parameters/></rules>', None):
        c.rules.write_text(older) if older else c.rules.unlink()
        assert c.write("crates/x/src/a.rs", "fn a() { b().unwrap(); }") == {}
        assert c.hook("SessionStart") == {} and c.hook("Stop") == {}


def a_worktree_has_its_own_rules(c):
    """An edit inside another checkout is judged by that checkout, wherever the session started."""
    inner = c.root / ".claude/worktrees/w"
    (inner / "specs/rules").mkdir(parents=True)
    (inner / ".git").write_text("gitdir: elsewhere\n")
    assert c.write(".claude/worktrees/w/crates/x/src/a.rs", "fn a() { b().unwrap(); }") == {}, "that checkout has no rules"
    shutil.copy(c.rules, inner / "specs/rules/code.xml")
    assert c.write(".claude/worktrees/w/crates/x/src/a.rs", "fn a() { b().unwrap(); }")["permissionDecision"] == "deny"


def the_whole_repository_is_read():
    """Every pattern finds files to read here, and a second run gives the same answer from what was kept."""
    first = subprocess.run([sys.executable, rules.ROOT / "tools/rules.py", "check"], capture_output=True, text=True)
    again = subprocess.run([sys.executable, rules.ROOT / "tools/rules.py", "check"], capture_output=True, text=True)
    assert "finds no file" not in first.stdout and first.stdout == again.stdout and "patterns" in first.stdout


print(f"rules_test: {every_pattern()} patterns, each with a bad and a good line")
the_whole_repository_is_read()
for test in (as_the_repository_has_it, a_checkout_without_rules_is_left_alone):
    with tempfile.TemporaryDirectory() as folder:
        copy = Copy(folder, every_moment=False)
        try:
            test(copy)
        finally:
            copy.close()
    print(f"rules_test: {test.__name__} ok")
fallbacks_have_one_place()
globs_reach_as_deep_as_they_say()
for test in (a_worktree_has_its_own_rules, start, edits, old_breaches_do_not_refuse, no_code_before_a_spec, a_spec_with_holes_is_not_approved, the_agent_cannot_approve, the_guard_is_guarded, shell, the_end_of_a_turn):
    with tempfile.TemporaryDirectory() as folder:
        copy = Copy(folder)
        try:
            test(copy)
        finally:
            copy.close()
    print(f"rules_test: {test.__name__} ok")
