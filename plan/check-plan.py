#!/usr/bin/env python3
# Plan consistency check: task ids, the three fields, acyclic dependencies, milestone order.
# Usage: python3 plan/check-plan.py   (run from the repository root)
import re, sys, glob, os
root = os.path.dirname(os.path.abspath(__file__))
area = {}
for p in glob.glob(root + '/design/[01][0-9]-*.md'):
    for m in re.finditer(r'^(?:- |### )(T\d\d\.\d+)\b', open(p).read(), re.M):
        area[m.group(1)] = os.path.basename(p)
txt = open(root + '/tasks.md').read()
blocks = re.split(r'^(?=### T\d\d\.\d+ )', txt, flags=re.M)[1:]
tasks, errors = {}, []
for b in blocks:
    m = re.match(r'### (T\d\d\.\d+) .*?\[(M\d)\]', b)
    if not m:
        errors.append('bad heading: ' + b.splitlines()[0]); continue
    tid, ms = m.groups()
    retired = re.search(r'^- Status: \[-\]', b, re.M) is not None
    f = {k: re.search(r'^- %s: (.+)$' % k, b, re.M) for k in ('Depends', 'Done-check', 'Out of scope')}
    for k, v in f.items():
        if not v or not v.group(1).strip():
            errors.append('%s missing %s' % (tid, k))
    deps = re.findall(r'T\d\d\.\d+', re.sub(r'\([^)]*\)', '', f['Depends'].group(1))) if f['Depends'] else []  # ids inside (...) are notes, not dependencies
    tasks[tid] = (int(ms[1]), deps, retired)
for t, (ms, deps, retired) in tasks.items():
    if t not in area: errors.append('%s not in an area file' % t)
    if retired:
        continue  # [-] Retired: exempt from the dependency/milestone rules; must still exist in both places (checked above).
    for d in deps:
        if d not in tasks: errors.append('%s depends on unknown %s' % (t, d))
        elif tasks[d][0] > ms: errors.append('%s (M%d) depends on later milestone %s (M%d)' % (t, ms, d, tasks[d][0]))
for t in area:
    if t not in tasks: errors.append('%s is in an area file but not in tasks.md' % t)
for t in re.findall(r'\bT\d\d\.\d+\b', txt):
    if t not in area: errors.append('tasks.md references %s, absent from the area files' % t)
# Kahn topological sort
indeg = {t: len([d for d in set(v[1]) if d in tasks]) for t, v in tasks.items()}
users = {t: [] for t in tasks}
for t, v in tasks.items():
    for d in set(v[1]):
        if d in tasks: users[d].append(t)
q = sorted(t for t, n in indeg.items() if n == 0); order = []
while q:
    t = q.pop(0); order.append(t)
    for u in sorted(users[t]):
        indeg[u] -= 1
        if indeg[u] == 0: q.append(u)
if len(order) != len(tasks):
    errors.append('cycle among: ' + ' '.join(sorted(set(tasks) - set(order))))
print('tasks in tasks.md: %d; in area files: %d' % (len(tasks), len(area)))
print('topological order covers %d of %d tasks' % (len(order), len(tasks)))
for e in errors: print('ERROR', e)
print('RESULT', 'FAIL' if errors else 'OK')
sys.exit(1 if errors else 0)
