use super::shipped;
use super::*;

/// What `command` does, run in `/w/kite`.
fn of(command: &str) -> Shell {
    Shell::of(command, Some("/w/kite"))
}

/// The files a command writes, with the lines put in and whether each is whole;
/// `?` for one it does not name.
fn written(command: &str) -> Vec<(String, Option<u64>, bool)> {
    let all = of(command).writes.into_iter().flatten();
    let one = |w: Written| {
        let file = w.file.map_or_else(|| "?".to_string(), |f| f.to_string());
        (file, w.added, w.is_whole)
    };
    all.map(one).collect()
}

fn looks_at(command: &str) -> Vec<String> {
    let files = of(command).looks_at;
    files.iter().map(ToString::to_string).collect()
}

fn labels(command: &str) -> Vec<String> {
    let all = stages::stages(command, None).into_iter();
    all.map(|stage| stage.label).collect()
}

#[test]
fn a_command_is_named_by_the_programs_it_runs() {
    for (command, names) in [
        (
            "cd /w/kite && cargo test --workspace 2>&1 | tail -5",
            vec!["cargo test", "tail"],
        ),
        (
            "FOO=1 sudo /usr/bin/git -C ../tail commit -m 'a; b | c'",
            vec!["git commit"],
        ),
        (
            "npm run build; (cd ui && npx tsc -b)",
            vec!["npm run build", "npx tsc"],
        ),
        ("for f in *; do echo $f; done", vec![]),
        ("cat <<'EOF' > a.md\ngit push\nEOF\nls", vec!["cat", "ls"]),
        ("git --no-pager log > out.txt", vec!["git log"]),
        ("", vec![]),
    ] {
        assert_eq!(labels(command), names, "{command}");
    }
}

#[test]
fn a_test_or_a_build_verifies() {
    for command in [
        "cargo test",
        "cargo check",
        "cd ui && npm run build",
        "python3 -m x; pytest -q",
        "make",
        "tsc -b",
    ] {
        assert!(of(command).verifies, "{command}");
    }
    for command in ["cargo fmt", "cat test.log", "git commit -m 'cargo test'"] {
        assert!(!of(command).verifies, "{command}");
    }
}

/// From `shell_inspection_counts_as_reading`, `a_shell_call_is_judged_file_by_file`
/// and `exposure_is_every_stage_that_looked`.
#[test]
fn a_command_that_changes_nothing_only_looks() {
    for command in [
        "grep -i fixme src/lib.rs",
        "sed -n '1,5p' a.rs | head",
        "git log --oneline && git status",
        "gh pr view 7",
        "find . -name '*.rs' -exec grep -l x {} \\;",
        "sed -fscript.sed src/lib.rs",
        "echo here; cat a.rs",
    ] {
        assert!(of(command).only_looks, "{command}");
    }
    for command in [
        "echo done",
        "sed -i 's/a/b/' a.rs",
        "cat a.rs && cargo build",
        "find . -name '*.log' -delete",
        "find . -exec rm {} \\;",
        "git config --get credential.helper; cat a.rs",
        "gh pr merge 7",
    ] {
        assert!(!of(command).only_looks, "{command}");
    }
}

/// From `a_shell_call_reads_and_writes_where_it_stands` and
/// `exposure_is_every_stage_that_looked`.
#[test]
fn what_a_command_looks_at_is_a_file_where_it_stands() {
    for (command, files) in [
        ("cat src/../docs/README", vec!["/w/kite/docs/README"]),
        ("git diff origin/main...HEAD", vec![]),
        (
            "git log --oneline -- src/lib.rs",
            vec!["/w/kite/src/lib.rs"],
        ),
        ("cd /x && cat ssh/sshd_config", vec!["/x/ssh/sshd_config"]),
        (
            "sed -n '/^fn x/,/^}/p' src/lib.rs",
            vec!["/w/kite/src/lib.rs"],
        ),
        (
            "grep -n -v '/generated/' ui/app.ts",
            vec!["/w/kite/ui/app.ts"],
        ),
        (
            "awk -F / '/src/' src/main.rs | grep -v '/dist/'",
            vec!["/w/kite/src/main.rs"],
        ),
        (
            "cat \"/x/My Files/notes.txt\"",
            vec!["/x/My Files/notes.txt"],
        ),
        ("head -5 src/{a,b}.rs", vec![]),
        (
            "grep -e /x/ -A 3 ui/a.ts ui/b.ts",
            vec!["/w/kite/ui/a.ts", "/w/kite/ui/b.ts"],
        ),
        ("jq --arg a /b/ '.c' d/e.json", vec!["/w/kite/d/e.json"]),
        ("cat /etc/hosts > /dev/null && git status", vec![]),
        ("cat ./a.d/b ./a.d/b https://x.y/z", vec!["/w/kite/a.d/b"]),
        ("cd $HOME && cat a/b", vec![]),
    ] {
        assert_eq!(looks_at(command), files, "{command}");
    }
    let home = looks_at("ls ~/.netrc && grep -i x -A2 ~/.netrc");
    assert!(home.len() == 1 && home[0].ends_with("~/.netrc"), "{home:?}");
}

/// From `shell_edits_count_as_writing`, `the_walk_reads_what_a_call_actually_did`,
/// `a_shell_call_reads_and_writes_where_it_stands` and
/// `each_heredoc_is_its_own_files_text`.
#[test]
fn a_text_put_into_a_file_is_written_there() {
    let whole = |file: &str, lines| (file.to_string(), Some(lines), true);
    let one = "cat > crates/new.rs <<'EOF'\nfn x() {}\nfn y() {}\nEOF";
    assert_eq!(written(one), [whole("/w/kite/crates/new.rs", 2)]);
    let two = "cat > a.rs <<'A'\none\nA\ncat > b.rs <<'B'\none\ntwo\nthree\nB";
    assert_eq!(
        written(two),
        [whole("/w/kite/a.rs", 1), whole("/w/kite/b.rs", 3)]
    );
    let moved = "(cd ui && npm run build) && cat > top.rs <<'EOF'\nfn top() {}\nEOF";
    assert_eq!(written(moved), [whole("/w/kite/top.rs", 1)]);
    let tee = "cd ui && tee app.ts <<EOF\na\nEOF";
    assert_eq!(written(tee), [whole("/w/kite/ui/app.ts", 1)]);
    let added = "cat >> a.rs <<EOF\na\n\nEOF";
    assert_eq!(
        written(added),
        [("/w/kite/a.rs".to_string(), Some(1), false)]
    );
}

#[test]
fn a_command_that_changes_files_names_them_where_it_can() {
    let changed = |file: &str| vec![(file.to_string(), None, false)];
    for (command, file) in [
        ("sed -i '' 's/a/b/' src/lib.rs", "/w/kite/src/lib.rs"),
        ("cp a.rs ../tail/b.rs", "/w/tail/b.rs"),
        ("cargo run > out/log.txt 2> err.txt", "/w/kite/out/log.txt"),
        ("awk -i inplace '{print}' a.csv", "/w/kite/a.csv"),
        ("find src -name '*.rs' -exec sed -i 's/a/b/' {} +", "?"),
        ("grep -rl foo src | xargs perl -pi -e 's/foo/bar/'", "?"),
        ("git apply fix.patch", "?"),
    ] {
        assert_eq!(written(command), changed(file), "{command}");
    }
    let script = "python3 - <<'EOF'\np = 'src/stats.rs'\nopen(p, 'w').write(s)\nEOF";
    assert_eq!(written(script), changed("?"));
    let named = "python3 - <<'EOF'\nopen('src/a.rs', 'w').write(s)\nEOF";
    assert_eq!(written(named), changed("/w/kite/src/a.rs"));
    let both = "cat > a.rs <<EOF\nx\nEOF\nsed -i 's/x/y/' a.rs";
    assert_eq!(
        written(both),
        [("/w/kite/a.rs".to_string(), Some(1), true)],
        "written whole, then changed: one file"
    );
}

#[test]
fn a_command_that_only_runs_writes_nothing() {
    for command in [
        "grep -i fixme src/lib.rs",
        "perl -MList::Util=sum -e 'print sum(1, 2)'",
        "perl -Ilib -e 'print 1'",
        "cargo test 2>&1 | tail -3",
        "ls > /dev/null",
        "python3 - <<'EOF'\nprint(1)\nEOF",
        "grep '>' a.rs",
        "echo x > $OUT",
    ] {
        assert_eq!(of(command).writes, None, "{command}");
    }
}

/// Whether a command ships `wanted`, by what came back and whether it failed.
fn ships(command: &str, (printed, failed): (&str, bool), wanted: Option<&str>) {
    let all = shipped::each(&of(command), Printed::of(printed).as_deref(), failed);
    let last = all.last().map(|(_, said)| said.as_str());
    assert_eq!(last, wanted, "{command}: {printed}");
}

/// From `shipping_is_read_from_the_shell` and
/// `what_shipped_is_what_each_stage_printed`.
#[test]
fn a_commit_is_one_when_git_says_so_or_nothing_against_it() {
    let clean = "nothing to commit, working tree clean";
    let made = Some("commit 5e6f7a8b");
    let four = "[main 5e6f7a8b] four\n 2 files changed";
    ships("git commit -m four", (four, false), made);
    let hook = "[WARNING] Unstaged.\n[main 5e6f7a8b] four";
    ships("git commit -m four", (hook, false), made);
    let then = "git commit -q -m one && git status";
    ships(then, (clean, false), Some("commit"));
    ships("git commit -m one", (clean, false), None);
    ships("git commit -m one && git status -s", (clean, false), None);
    let never = "git add gone.rs && git commit -q -m two";
    ships(never, ("fatal: pathspec 'gone.rs'", true), None);
}

#[test]
fn a_push_is_one_unless_it_was_turned_down_or_never_reached() {
    ships("git push -q", ("", false), Some("pushed"));
    let moved = "To github.com:ann/kite\n   1a..2b  x -> x";
    ships("git push", (moved, true), Some("pushed"));
    let not = "To x\n ! [rejected] main -> main";
    ships("git push", (not, true), None);
    ships("git push", ("Everything up-to-date", false), None);
    ships(
        "sleep 600 && git push -q",
        ("Command timed out", true),
        None,
    );
    let both = "git commit -m a && git push";
    ships(both, ("[x 1a2b3c4] a", false), Some("pushed"));
    let half = "[x 1a2b3c4] a\n[rejected]";
    ships(both, (half, true), Some("commit 1a2b3c4"));
}

#[test]
fn a_pull_request_is_opened_by_its_address_and_merged_unless_refused() {
    let create = "gh pr create --fill";
    let address = "https://github.com/ann/kite/pull/12\n";
    ships(create, (address, false), Some("PR #12 opened"));
    let there = "a pull request already exists: https://x/pull/11";
    ships(create, (there, true), None);
    ships(create, ("", false), None);
    let merged = "✓ Squashed and merged pull request #12";
    ships(
        "gh pr merge 12 --squash",
        (merged, false),
        Some("PR #12 merged"),
    );
    ships("gh pr merge --squash", ("", false), Some("PR merged"));
    let not = "X Pull request #12 is not mergeable";
    ships("gh pr merge 12", (not, true), None);
    ships("gh pr view 12", ("/pull/12", false), None);
    ships("git merge x", ("Merge made", false), None);
    let fed = "cat > a.sh <<'EOF'\ngh pr merge 7\nEOF";
    ships(fed, ("", false), None);
    assert_eq!(
        Printed::of("a.rs\nb.rs"),
        None,
        "nothing is kept of nothing"
    );
}

/// From `lines_are_read_from_the_recorded_diff` and
/// `notebook_edits_count_their_lines_and_their_file`.
#[test]
fn the_lines_of_an_edit_are_what_it_says_or_what_was_recorded() {
    use serde_json::json;
    let edit = |added, replaced| Some(Edit { added, replaced });
    for (input, wanted) in [
        (json!({ "content": "1\n2\n3" }), edit(3, Some(0))),
        (
            json!({ "old_string": "a\nb", "new_string": "c" }),
            edit(1, Some(2)),
        ),
        (
            json!({ "edits": [{ "old_string": "a", "new_string": "b\nc" }, { "old_string": "d", "new_string": "" }] }),
            edit(2, Some(2)),
        ),
        (
            json!({ "notebook_path": "n", "new_source": "a\nb", "edit_mode": "insert" }),
            edit(2, Some(0)),
        ),
        (
            json!({ "notebook_path": "n", "new_source": "a\nb" }),
            edit(2, None),
        ),
        (
            json!({ "notebook_path": "n", "edit_mode": "delete", "new_source": "" }),
            edit(0, None),
        ),
        (json!({ "notebook_path": "n" }), None),
        (json!({ "file_path": "a" }), None),
        (json!({ "edits": 1 }), None),
    ] {
        assert_eq!(edits::asked(&input), wanted, "{input}");
    }
    let patch = json!([{ "lines": [" 1", "-x", "+2", "+3", " 4"] }, { "lines": ["+9"] }]);
    for (result, wanted) in [
        (json!({ "structuredPatch": patch }), edit(3, Some(1))),
        (
            json!({ "type": "create", "content": "a\nb", "structuredPatch": [] }),
            edit(2, Some(0)),
        ),
        (json!({ "type": "text" }), None),
        (json!("Error: not found"), None),
    ] {
        assert_eq!(edits::recorded(&result), wanted, "{result}");
    }
}
