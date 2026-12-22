#!/usr/bin/env python3
"""Antigravity capture probe (#578): which source holds a conversation whole.

Reads Antigravity's own files read-only and prints counts and shapes, never
content. Standard library only. For every conversation it compares:

  - the SQLite database opened immutable (the main file alone; nothing is
    written beside it),
  - with `--with-wal`, the same database opened read-only, which also sees
    the write-ahead log but makes SQLite create `-shm` and `-wal` files in
    Antigravity's folder (seen 2026-12-21),
  - the text transcript, `transcript_full.jsonl`.

and decodes every step's protobuf at the wire level (no schema) to say which
fields a capture adapter can rely on.

    python3 tools/antigravity_probe.py [--root ~/.gemini/antigravity-cli] [--json]
    python3 tools/antigravity_probe.py --tail-test     # the adapter's read path, rehearsed
    python3 tools/antigravity_probe.py --watch 120     # while a turn runs in Antigravity
    python3 tools/antigravity_probe.py --proof <home>  # every transcript line captured by the adapter?
"""
import argparse
import collections
import json
import os
import sqlite3
import subprocess
import sys
from pathlib import Path

# Step types as other readers of this format name them (field numbers read
# from data by them and checked here; there is no published schema).
STEP_NAMES = {14: "user_input", 15: "planner_reply", 132: "tool_step", 23: "checkpoint", 101: "notification", 17: "error"}


def varint(buf, i):
    out = shift = 0
    while True:
        b = buf[i]
        i += 1
        out |= (b & 0x7F) << shift
        if not b & 0x80:
            return out, i
        shift += 7


def fields(buf):
    """One message's fields: [(number, wire type, value)]. Raises on bytes that are not a message."""
    out, i, n = [], 0, len(buf)
    while i < n:
        key, i = varint(buf, i)
        num, wire = key >> 3, key & 7
        if num == 0:
            raise ValueError("field 0")
        if wire == 0:
            v, i = varint(buf, i)
        elif wire == 1:
            v, i = buf[i:i + 8], i + 8
        elif wire == 2:
            size, i = varint(buf, i)
            v, i = buf[i:i + size], i + size
            if len(v) != size:
                raise ValueError("short")
        elif wire == 5:
            v, i = buf[i:i + 4], i + 4
        else:
            raise ValueError("wire type")
        out.append((num, wire, v))
    if i != n:
        raise ValueError("overrun")
    return out


def sub(buf, *path):
    """The first value at a path of field numbers, or None."""
    for num in path:
        if not isinstance(buf, (bytes, bytearray)):
            return None
        try:
            hit = [v for (n, _, v) in fields(buf) if n == num]
        except (ValueError, IndexError):
            return None
        if not hit:
            return None
        buf = hit[0]
    return buf


def open_db(path, how):
    uri = f"file:{path}?mode=ro" if how == "ro" else f"file:{path}?immutable=1"
    return sqlite3.connect(uri, uri=True, timeout=1)


def steps_of(path, how):
    try:
        db = open_db(path, how)
        rows = db.execute("SELECT idx, step_type, status, step_format, step_payload, metadata FROM steps ORDER BY idx").fetchall()
        db.close()
        return rows, None
    except sqlite3.Error as e:
        return None, str(e)


def probe(root, conv, with_wal=False):
    db_path = root / "conversations" / f"{conv}.db"
    wal = Path(str(db_path) + "-wal")
    out = {"conversation": conv[:8], "db_bytes": db_path.stat().st_size, "wal_bytes": wal.stat().st_size if wal.exists() else None}
    im, im_err = steps_of(db_path, "immutable")
    out["steps_immutable"] = len(im) if im is not None else im_err
    ro = None
    if with_wal:
        ro, ro_err = steps_of(db_path, "ro")
        out["steps_read_only"] = len(ro) if ro is not None else ro_err
    rows = ro if ro is not None else (im or [])
    types, statuses, formats = collections.Counter(), collections.Counter(), collections.Counter()
    decoded = with_time = planner = planner_usage = type_matches = 0
    payload_field = collections.defaultdict(collections.Counter)
    first = last = None
    idxs = []
    for idx, step_type, status, fmt, payload, meta in rows:
        idxs.append(idx)
        types[STEP_NAMES.get(step_type, str(step_type))] += 1
        statuses[status] += 1
        formats[fmt] += 1
        try:
            top = fields(payload or b"")
        except (ValueError, IndexError):
            continue
        decoded += 1
        nums = {n for n, _, _ in top}
        if any(n == 1 and w == 0 and v == step_type for n, w, v in top):
            type_matches += 1
        for n in nums - {1, 4, 5}:
            payload_field[STEP_NAMES.get(step_type, str(step_type))][n] += 1
        secs = sub(payload, 5, 1, 1)
        if isinstance(secs, int):
            with_time += 1
            first = secs if first is None else min(first, secs)
            last = secs if last is None else max(last, secs)
        if step_type == 15:
            planner += 1
            usage = sub(meta or b"", 9) if meta else None
            if usage is None:
                usage = sub(payload, 5, 9)
            if usage is not None:
                planner_usage += 1
    out.update(
        idx_contiguous=idxs == list(range(len(idxs))),
        step_types=dict(types.most_common()),
        statuses=dict(sorted(statuses.items())),
        step_formats=dict(formats),
        payloads_decoded=decoded,
        type_in_payload_matches_column=type_matches,
        steps_with_timestamp=with_time,
        first_step_epoch=first,
        last_step_epoch=last,
        planner_replies=planner,
        planner_replies_with_usage=planner_usage,
        payload_fields_by_type={k: dict(v.most_common(6)) for k, v in payload_field.items()},
    )
    for table in ("gen_metadata", "executor_metadata", "parent_references", "trajectory_meta"):
        try:
            db = open_db(db_path, "ro" if ro is not None else "immutable")
            out[f"rows_{table}"] = db.execute(f"SELECT count(*) FROM {table}").fetchone()[0]
            db.close()
        except sqlite3.Error as e:
            out[f"rows_{table}"] = str(e)
    # The text transcript, line for line against the database.
    t = root / "brain" / conv / ".system_generated" / "logs" / "transcript_full.jsonl"
    if t.exists():
        lines, t_types, t_idx, bad = 0, collections.Counter(), [], 0
        keys = collections.defaultdict(set)
        with open(t, encoding="utf-8", errors="replace") as f:
            for line in f:
                if not line.strip():
                    continue
                lines += 1
                try:
                    o = json.loads(line)
                except ValueError:
                    bad += 1
                    continue
                t_types[o.get("type")] += 1
                keys[o.get("type")] |= set(o)
                if isinstance(o.get("step_index"), int):
                    t_idx.append(o["step_index"])
        missing = sorted(set(idxs) - set(t_idx))
        by_idx = {r[0]: STEP_NAMES.get(r[1], str(r[1])) for r in rows}
        out["transcript"] = {
            "lines": lines,
            "unparsed": bad,
            "types": dict(t_types.most_common()),
            "keys_by_type": {str(k): sorted(v) for k, v in keys.items()},
            "duplicate_step_indexes": len(t_idx) - len(set(t_idx)),
            "db_steps_missing_from_transcript": len(missing),
            "missing_by_db_type": dict(collections.Counter(by_idx[i] for i in missing)),
            "missing_idx_range": [missing[0], missing[-1]] if missing else None,
            "transcript_steps_not_in_db": len(set(t_idx) - set(idxs)),
        }
    else:
        out["transcript"] = None
    return out


def tail_test(root, passes_seed=7):
    """The capture adapter's read path, rehearsed: each transcript read as the
    kernel reads the other agents' files, complete lines from a saved byte
    offset, in passes of uneven size with a restart between them. Whole means
    the lines captured are the file's bytes, each once."""
    import hashlib
    import random
    rng = random.Random(passes_seed)
    out = []
    for t in sorted(root.glob("brain/*/.system_generated/logs/transcript_full.jsonl")):
        size, offset, passes, lines, got = t.stat().st_size, 0, 0, 0, hashlib.sha256()
        while offset < size:
            passes += 1
            # A restart: nothing is kept between passes but the offset.
            with open(t, "rb") as f:
                f.seek(offset)
                chunk = f.read(rng.randint(1, 400_000))
            end = chunk.rfind(b"\n")
            if end < 0:
                # No complete line in what was read: read further next pass.
                with open(t, "rb") as f:
                    f.seek(offset)
                    chunk = f.read(size)
                end = chunk.rfind(b"\n")
                if end < 0:
                    break
            whole = chunk[: end + 1]
            for line in whole.splitlines():
                json.loads(line)
                lines += 1
            got.update(whole)
            offset += len(whole)
        with open(t, "rb") as f:
            data = f.read()
        out.append({
            "conversation": t.parts[-4][:8],
            "bytes": size,
            "passes": passes,
            "lines_captured": lines,
            "lines_in_file": data.count(b"\n"),
            "captured_equals_file": got.hexdigest() == hashlib.sha256(data).hexdigest(),
            "left_unread_bytes": size - offset,
        })
    return out


def watch(root, seconds):
    """How transcripts grow while Antigravity writes: every change in size,
    whether it ended on a whole line, and whether bytes already seen changed.
    Prints step numbers, types and statuses, never content."""
    import hashlib
    import time
    seen, start = {}, time.time()
    for t in root.glob("brain/*/.system_generated/logs/transcript_full.jsonl"):
        data = t.read_bytes()
        seen[t] = (len(data), hashlib.sha256(data).hexdigest())
    print(f"watching {len(seen)} transcripts for {seconds:.0f} s: run a turn in Antigravity now")
    changes = partial = rewritten = 0
    while time.time() - start < seconds:
        for t in root.glob("brain/*/.system_generated/logs/transcript_full.jsonl"):
            data = t.read_bytes()
            was = seen.get(t, (0, hashlib.sha256(b"").hexdigest()))
            if len(data) == was[0]:
                continue
            changes += 1
            again = len(data) < was[0] or hashlib.sha256(data[: was[0]]).hexdigest() != was[1]
            whole = data.endswith(b"\n")
            rewritten += again
            partial += not whole
            new = []
            for line in data[0 if again else was[0]:].splitlines():
                try:
                    o = json.loads(line)
                    new.append((o.get("step_index"), o.get("type"), o.get("status")))
                except ValueError:
                    new.append("not yet a whole line")
            print(f"{time.time() - start:7.2f}s {t.parts[-4][:8]} {was[0]:>10,} -> {len(data):>10,} B  "
                  f"{'whole lines' if whole else 'MID-LINE'}  {'REWRITTEN' if again else 'appended'}  {new[-4:]}")
            seen[t] = (len(data), hashlib.sha256(data).hexdigest())
        time.sleep(0.05)
    print(f"changes {changes} · ended mid-line {partial} · rewrote earlier bytes {rewritten}")


def proof(root, home, adapter):
    """Every conversation: steps in its database, lines in its transcript, the
    lines the adapter says it captured (its `status --json`), and the
    database's steps missing from the transcript by type. True when every
    transcript line is captured and no transcript has bytes left."""
    try:
        run = subprocess.run([adapter, "--home", str(home), "status", "--json"], capture_output=True, text=True)
    except OSError as e:
        print(f"the adapter {adapter} could not be run: {e}")
        return False
    try:
        status = json.loads(run.stdout)
    except ValueError:
        print(f"{adapter} status --json gave no JSON (exit {run.returncode}): {run.stderr.strip()}")
        return False
    if "error" in status:
        print(f"the adapter's status could not read the database: {status['error']}")
        return False
    stopping = [p["name"] for p in status["parameters"] if p["refused"] and p["value"] is None]
    if stopping:
        print(f"capture is stopped by a refused value: {', '.join(stopping)}")
        return False
    captured = {t["conversation"]: t for t in status.get("transcripts", [])}
    dbs = {p.stem for p in (root / "conversations").glob("*.db")}
    ok = True
    for conv in sorted(dbs | set(captured)):
        if conv in dbs:
            r = probe(root, conv)
            steps, t = r["steps_immutable"], r["transcript"]
        else:
            steps, t = None, None
        lines = t["lines"] if t else 0
        got = captured.get(conv)
        took, unread = (got["lines"], got["unread"]) if got else (0, None)
        whole = (not t and not got) or (got is not None and took == lines and unread == 0)
        ok &= whole
        print(f"{conv[:8]}  db steps {steps}  transcript lines {lines}  captured {took}  unread {unread}  "
              f"db steps not in the transcript {t['missing_by_db_type'] if t else {}}  {'ok' if whole else 'NOT WHOLE'}")
    return ok


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--root", default=os.path.expanduser("~/.gemini/antigravity-cli"))
    ap.add_argument("--json", action="store_true")
    ap.add_argument("--tail-test", action="store_true", help="rehearse the adapter's read path on every transcript")
    ap.add_argument("--watch", type=float, metavar="SECONDS", help="watch the transcripts grow while a turn runs")
    ap.add_argument("--with-wal", action="store_true", help="also open read-only: sees the write-ahead log, and leaves -shm/-wal files beside each database")
    ap.add_argument("--proof", metavar="HOME", help="compare every transcript with what the adapter of the SuperX instance at HOME captured")
    ap.add_argument("--adapter", default="superx-adapter-antigravity", help="the adapter's executable, for --proof")
    args = ap.parse_args()
    root = Path(args.root)
    if args.proof:
        sys.exit(0 if proof(root, Path(args.proof), args.adapter) else 1)
    if args.watch:
        watch(root, args.watch)
        return
    if args.tail_test:
        for r in tail_test(root):
            print(r)
        return
    convs = sorted(p.stem for p in (root / "conversations").glob("*.db"))
    report = [probe(root, c, args.with_wal) for c in convs]
    if args.json:
        json.dump(report, sys.stdout, indent=1)
        print()
        return
    for r in report:
        print(f"\n== {r['conversation']}  db {r['db_bytes']:,} B  wal {r['wal_bytes']}")
        for k, v in r.items():
            if k not in ("conversation", "db_bytes", "wal_bytes"):
                print(f"  {k}: {v}")


if __name__ == "__main__":
    main()
