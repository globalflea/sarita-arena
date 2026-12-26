#!/usr/bin/env python3
# Copyright (c) 2026 the Sarita project authors
"""Compares the outputs of one outputs.sh run with the expected outputs stored in this folder, or stores them.

usage: expected.py check ACTUAL [CASE…]     compare; exit 1 when a case differs, is missing or is new
       expected.py update ACTUAL [CASE…]    write ACTUAL's outputs over the stored ones (review with git diff)

ACTUAL is the folder outputs.sh wrote. CASE selects cases by prefix of their id (cli/run/…, cli/explore/NAME,
cli/sweep, replay/NAME, live/NAME); default all. Absolute paths are stored as $OUT (the output folder) and $ROOT (the
workspace folder), also in their JSON-escaped form. A live case is stored as a summary of its outcome (live timing
varies): exit code, status, failures with clock times, process ids and error numbers masked; the sequence of frame
sources and types (UUT_LOG lines only counted as present or not; frames of different nodes may interleave
differently, each node's own sequence must match); the JUnit structure; a suite's stdout without timing lines;
processes left running.
A file CASE.why beside a case holds why its expected output is the Rust tool's own rather than the Swift tool's;
update keeps it. Nothing is ever updated on a mismatch: update is a separate, deliberate command.
"""
import difflib, fnmatch, json, os, re, sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
RUN_FILES = ('.exit', '.json', '.err', '.junit.xml', '.jsonl', '.coverage.json', '.console.exit', '.console.txt')
CLOCK = re.compile(r"\d\d:\d\d:\d\d\.\d{3}")
# In live failure messages: a started process's id and the operating system's error number (61 on macOS, 111 on
# Linux for a refused connection; the text beside it is the same).
NOISE = [(re.compile(r'running as pid \d+'), 'running as pid N'), (re.compile(r'\(os error \d+\)'), '(os error N)')]


def mask(text):
    for pattern, token in NOISE:
        text = pattern.sub(token, text)
    return CLOCK.sub('T', text)


def normaliser(out):
    pairs = []
    for path, token in ((str(out), '$OUT'), (str(ROOT), '$ROOT')):
        pairs += [(path, token), (path.replace('/', '\\/'), token)]
    if out.is_relative_to(ROOT):  # the tools print paths below the working folder relative to it
        rel = str(out.relative_to(ROOT))
        pairs += [(rel, '$OUT'), (rel.replace('/', '\\/'), '$OUT')]
    def norm(text):
        for path, token in pairs:
            text = text.replace(path, token)
        return text
    return norm


def adler32(text):
    a, b = 1, 0
    for byte in text.encode('utf-8'):
        a = (a + byte) % 65521
        b = (b + a) % 65521
    return (b << 16) | a


def frame_checksum(frame, payload):
    """A trace frame's checksum (the tool's `Frame::expected_checksum`) with `payload` in place of its own."""
    text = f"{frame['sequenceID']}|{frame['timestamp']['microseconds']}|{frame['sourceNode']}|{frame['eventType']}|{payload}"
    if 'sourceTime' in frame:
        text += f"|{frame['sourceTime']['microseconds']}"
    return adler32(text)


def normalise_trace(text, norm):
    """A trace's lines with paths normalised. A frame whose payload holds a path (a JavaScript error's stack) has a
    checksum that depends on where the workspace is: when the tool's checksum is right for the real payload, it is
    replaced by the checksum of the normalised payload (so it compares across machines); a wrong one is kept."""
    lines = []
    for line in text.split('\n'):
        try:
            frame = json.loads(line)
            payload = frame['payload']
            stored = frame['checksum']
        except (ValueError, KeyError, TypeError):
            lines.append(norm(line)); continue
        prefix = f'{{"checksum":{stored},'
        if norm(payload) != payload and line.startswith(prefix) and frame_checksum(frame, payload) == stored:
            line = f'{{"checksum":{frame_checksum(frame, norm(payload))},' + line[len(prefix):]
        lines.append(norm(line))
    return '\n'.join(lines)


def read(path, norm=None):
    try:
        text = path.read_bytes().decode('utf-8', 'replace')
    except OSError:
        return None
    if norm and path.name.endswith('.jsonl'):
        return normalise_trace(text, norm)
    return norm(text) if norm else text


def tree(root, skip=lambda rel: False):
    return sorted(str(p.relative_to(root)) for p in root.rglob('*') if p.is_file() and not skip(str(p.relative_to(root)))
                  and not str(p).endswith('.why'))


def cases(base, norm):
    """Case id → {file name: text} for the cli, replay and live parts under `base` (a run's output folder, normalised
    with `norm`, or this folder with norm None)."""
    found, cli = {}, base / 'cli'
    for part in ('run', 'probe'):
        d = cli / part
        if d.is_dir():
            for n in sorted(f.name[:-5] for f in d.iterdir() if f.name.endswith('.exit') and not f.name.endswith('.console.exit')):
                files = {n + x: read(d / (n + x), norm) for x in RUN_FILES if (d / (n + x)).exists()}
                found[f'cli/{part}/{n}'] = files
    d = cli / 'fmt'
    if d.is_dir():
        for n in sorted(f.name[:-5] for f in d.iterdir() if f.name.endswith('.exit')):
            found[f'cli/fmt/{n}'] = {n + x: read(d / (n + x), norm) for x in ('.exit', '.out')}
    for part in ('explore', 'folder', 'contract'):
        d = cli / part
        if d.is_dir():
            for c in sorted(p for p in d.iterdir() if p.is_dir()):
                skip = (lambda rel: False) if part == 'contract' else (lambda rel: rel == 'stderr.txt')
                found[f'cli/{part}/{c.name}'] = {r: read(c / r, norm) for r in tree(c, skip)}
    d = cli / 'sweep'
    if d.is_dir():
        found['cli/sweep'] = {r: read(d / r, norm) for r in tree(d, lambda rel: rel.startswith('stderr'))}
    d = base / 'replay'
    if d.is_dir():
        for c in sorted(p for p in d.iterdir() if p.is_dir()):
            found[f'replay/{c.name}'] = {r: read(c / r, norm) for r in ('stdout.txt', 'exit', 'trace.jsonl') if (c / r).exists()}
    d = base / 'live'
    if d.is_dir():
        for c in sorted(p for p in d.iterdir() if p.is_dir() or p.suffix == '.json'):
            found[f'live/{c.stem}'] = {c.stem + '.json': summary(c, norm) if c.is_dir() else read(c)}
    return found


def summary(d, norm):
    """A live case's outcome as stable JSON text (see the module's doc)."""
    text = lambda name: read(d / name, norm) or ''
    out = {'exit': text('exit').strip()}
    trace = d / 'trace.jsonl'
    if trace.exists() or d.name.startswith(('svc', 'example', 'l0')):
        try:
            rep = json.loads(text('stdout.txt'))
        except ValueError:
            rep = {'unparsed': text('stdout.txt')[:300]}
        out['status'] = rep.get('status')
        if 'error' in rep:
            out['failures'] = [['ERROR', mask(rep['error'])]]
        else:
            out['failures'] = [[f.get('kind'), mask(f.get('message', ''))] for f in rep.get('failures', [])]
        frames, logs = [], False
        for line in text('trace.jsonl').splitlines():
            try:
                f = json.loads(line)
            except ValueError:
                continue
            if f.get('eventType') == 'UUT_LOG':
                logs = True
            else:
                frames.append(f"{f.get('sourceNode')}:{f.get('eventType')}")
        out['frames'], out['uutLog'] = frames, logs
    else:
        out['stdout'] = [mask(l) for l in text('stdout.txt').splitlines()
                         if not ('│' in l or 'Mock listener' in l or 'UUT ready' in l)]
    junit = text('junit.xml')
    out['junit'] = {'testcases': re.findall(r'<testcase[^>]*name="([^"]*)"', junit),
                    'counts': {k: len(re.findall(f'<{k}[ >]', junit)) for k in ('failure', 'flakyFailure', 'rerunFailure', 'error')},
                    'testsuites': re.findall(r'<testsuite [^>]*>', junit)}
    out['leftovers'] = text('leftovers').strip().splitlines()
    return json.dumps(out, indent=1, ensure_ascii=False) + '\n'


def json_fields(a, b, prefix=''):
    if isinstance(a, dict) and isinstance(b, dict):
        return [x for k in sorted(set(a) | set(b)) for x in json_fields(a.get(k), b.get(k), f'{prefix}.{k}')]
    if isinstance(a, list) and isinstance(b, list) and len(a) == len(b):
        return [x for i, (p, q) in enumerate(zip(a, b)) for x in json_fields(p, q, f'{prefix}[{i}]')]
    return [] if a == b else [f'{prefix}: expected {json.dumps(a)[:160]}, got {json.dumps(b)[:160]}']


def explain(name, want, got):
    """A readable account of how one file differs: a unified diff (at most 40 lines), and the differing fields of JSON."""
    if want is None or got is None:
        return [f'  {name}: ' + ('not expected, but written' if want is None else 'expected, but not written')]
    lines = [f'  {name}:']
    diff = list(difflib.unified_diff(want.splitlines(), got.splitlines(), 'expected', 'actual', n=1, lineterm=''))
    lines += ['    ' + l[:300] for l in diff[:40]] + (['    … (%d more diff lines)' % (len(diff) - 40)] if len(diff) > 40 else [])
    if name.endswith('.json'):
        try:
            fields = json_fields(json.loads(want), json.loads(got))
            lines.append('    fields: ' + ('; '.join(fields[:6]) if fields else 'none (layout only)'))
        except ValueError:
            pass
    return lines


def interleaving_only(want, got):
    """Whether two live outcome summaries differ only in how the frames of different nodes interleave: a live run's
    nodes run concurrently in real time, so on a slower machine (x86-64 emulated on Apple silicon, 2026-11-18) one
    node's frames can come before or after another's. Every node's own sequence, and everything else, must be equal."""
    try:
        a, b = json.loads(want), json.loads(got)
    except (TypeError, ValueError):
        return False
    if {k: v for k, v in a.items() if k != 'frames'} != {k: v for k, v in b.items() if k != 'frames'}:
        return False
    def per_node(frames):
        nodes = {}
        for f in frames or []:
            nodes.setdefault(f.split(':', 1)[0], []).append(f)
        return nodes
    return a.get('frames') != b.get('frames') and per_node(a.get('frames')) == per_node(b.get('frames'))


def selected(case, prefixes):
    return not prefixes or any(case == p or case.startswith(p.rstrip('/') + '/') or case.startswith(p) for p in prefixes)


def skipped_live(actual):
    path = actual / 'live' / 'skipped.txt'
    return {f'live/{l.split()[0]}': l for l in (read(path) or '').splitlines() if l.strip()}


def left_out(actual, prefixes, stored):
    """Case id → the part of the workspace it needs, for the cases outputs.sh did not run because that part is not in
    this copy (left_out.txt). A line whose case ends in `*` stands for the stored cases that begin so."""
    found = {}
    for line in (read(actual / 'left_out.txt') or '').splitlines():
        case, part = line.split(' needs ', 1)
        for name in fnmatch.filter(stored, case) if case.endswith('*') else [case]:
            if selected(name, prefixes):
                found[name] = part
    return found


def check(actual, prefixes):
    want = {c: f for c, f in cases(HERE, None).items() if selected(c, prefixes)}
    got = {c: f for c, f in cases(actual, normaliser(actual)).items() if selected(c, prefixes)}
    skipped, absent = skipped_live(actual), left_out(actual, prefixes, want)
    differ, same, skips, notes = [], 0, [], []
    for case in sorted(set(want) | set(got)):
        if case not in got and case in absent:
            continue
        if case not in got and case in skipped:
            skips.append(f'skip {case}: {skipped[case]}'); continue
        if case not in got:
            differ.append(case); print(f'DIFF {case}: expected, but this run has no such case'); continue
        if case not in want:
            differ.append(case); print(f'DIFF {case}: new case without an expected output (Tools/update-expected.sh)'); continue
        bad = [n for n in sorted(set(want[case]) | set(got[case])) if want[case].get(n) != got[case].get(n)]
        if bad and case.startswith('live/') and interleaving_only(want[case].get(bad[0]), got[case].get(bad[0])):
            notes.append(f"note {case}: the nodes' frames interleave differently (each node's own sequence is the "
                         "expected one; accepted)")
            bad = []
        if not bad:
            same += 1; continue
        differ.append(case); print(f'DIFF {case}')
        for n in bad[:8]:
            print('\n'.join(explain(n, want[case].get(n), got[case].get(n))))
    print('\n'.join(skips + notes))
    for part in sorted(set(absent.values())):
        print(f'left out, {part} is not in this copy: {sum(1 for p in absent.values() if p == part)} cases')
    without = f', {len(absent)} left out (inputs not in this copy)' if absent else ''
    print(f'{same + len(differ)} cases compared, {len(differ)} with differences, {len(skips)} skipped{without}')
    if absent and os.environ.get('ARENA_CI_STRICT') == '1':
        print(f'ARENA_CI_STRICT=1: no case may be left out; missing: {", ".join(sorted(set(absent.values())))}')
        return 1
    if skips and os.environ.get('ARENA_CI_STRICT') == '1':
        print('ARENA_CI_STRICT=1: no case may be skipped')
        return 1
    return 1 if differ else 0


def update(actual, prefixes):
    got = {c: f for c, f in cases(actual, normaliser(actual)).items() if selected(c, prefixes)}
    old = {c: f for c, f in cases(HERE, None).items() if selected(c, prefixes)}
    changed, absent = 0, left_out(actual, prefixes, old)
    for case in sorted(set(old) | set(got)):
        files, before = got.get(case), old.get(case, {})
        if files is None and case in absent:
            continue
        if files is None and case.startswith('live/') and case in skipped_live(actual):
            continue
        folder = HERE / case.rsplit('/', 1)[0] if case.startswith(('cli/run/', 'cli/probe/', 'cli/fmt/', 'live/')) else HERE / case
        for name in before:
            if files is None or name not in files:
                (folder / name).unlink(); changed += 1
        for name, text in (files or {}).items():
            if before.get(name) != text:
                (folder / name).parent.mkdir(parents=True, exist_ok=True)
                (folder / name).write_bytes(text.encode('utf-8')); changed += 1
        if files is None and (HERE / (case + '.why')).exists():
            print(f'note: {case}.why remains, but the case is gone')
    for d in sorted((p for p in HERE.rglob('*') if p.is_dir()), reverse=True):
        if not any(d.iterdir()):
            d.rmdir()
    print(f'{len(got)} cases written, {changed} files changed (git diff tests/expected shows them)')
    return 0


if __name__ == '__main__':
    if len(sys.argv) < 3 or sys.argv[1] not in ('check', 'update'):
        print(__doc__); sys.exit(2)
    command, actual = sys.argv[1], Path(sys.argv[2]).resolve()
    sys.exit((check if command == 'check' else update)(actual, sys.argv[3:]))
