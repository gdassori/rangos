#!/bin/sh
# T09.10: the telemetry client and its allowlist on the host, with a loopback stub endpoint.
# Needs no VM, no /data and no external network. Checks the measurable parts of the
# Done-check: off => zero sends to the endpoint; usage on => `rang telemetry show` bytes
# equal the captured payload and the local sent log; an extra field is dropped by the
# client; beta refuses machine-class fields in every payload; a stable cohort below 20
# installs is folded into "other" (R09.8).
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

RANG=${RANG_BIN:-}
if [ -z "$RANG" ]; then
  if [ -x out/bin/rang ]; then
    RANG=$ROOT/out/bin/rang
  else
    target=${CARGO_TARGET_DIR:-/tmp/cli-target-t0910}
    PRODUCT_ID=${PRODUCT_ID:-rangos} CARGO_TARGET_DIR="$target" sh -c 'cd cli && cargo build --release' >/dev/null
    RANG=$target/release/rang
  fi
fi

tmp=$(mktemp -d)
trap 'kill "${stub_pid:-}" 2>/dev/null || :; rm -rf "$tmp"' EXIT
mkdir -p "$tmp/recv" "$tmp/state"

cat > "$tmp/stub.py" <<'PY'
import http.server
import os
import sys

outdir, portfile = sys.argv[1], sys.argv[2]
count = [0]

class Handler(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get('Content-Length', '0')))
        count[0] += 1
        with open(os.path.join(outdir, f'{count[0]}.body'), 'wb') as f:
            f.write(body)
        with open(os.path.join(outdir, f'{count[0]}.path'), 'w') as f:
            f.write(self.path)
        self.send_response(200)
        self.send_header('Content-Length', '0')
        self.end_headers()

    def log_message(self, *args):
        pass

srv = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
with open(portfile, 'w') as f:
    f.write(str(srv.server_address[1]))
srv.serve_forever()
PY

python3 "$tmp/stub.py" "$tmp/recv" "$tmp/port" &
stub_pid=$!
i=0
while [ ! -s "$tmp/port" ]; do
  i=$((i + 1))
  [ "$i" -lt 60 ] || { echo "FAIL - stub endpoint did not start"; exit 1; }
  sleep 0.05
done
PORT=$(cat "$tmp/port")
ENDPOINT="http://127.0.0.1:$PORT/v1"

os_release="$tmp/os-release"
cat > "$os_release" <<'EOF'
ID=rangos
VERSION_ID=0.1.0
VARIANT_ID=core-vm
CHANNEL=stable
EOF
now=1767225600 # 2026-01-01 (UTC), ISO 2026-W01
env RANG_TELEMETRY_ROOT="$tmp/state" RANG_TELEMETRY_OS_RELEASE="$os_release" \
    RANG_TELEMETRY_ENDPOINT="$ENDPOINT" RANG_TELEMETRY_NOW="$now" \
    RANG="$RANG" TMP="$tmp" python3 - <<'PY'
import json
import os
import subprocess

rang = os.environ['RANG']
tmp = os.environ['TMP']
base = {
    'RANG_TELEMETRY_ROOT': os.path.join(tmp, 'state'),
    'RANG_TELEMETRY_OS_RELEASE': os.path.join(tmp, 'os-release'),
    'RANG_TELEMETRY_ENDPOINT': os.environ['RANG_TELEMETRY_ENDPOINT'],
    'RANG_TELEMETRY_NOW': os.environ['RANG_TELEMETRY_NOW'],
}
fails = []

def ok(msg):
    print(f'ok   - {msg}')

def bad(msg):
    print(f'FAIL - {msg}')
    fails.append(msg)

def call(*args):
    e = dict(os.environ)
    e.update(base)
    return subprocess.run([rang, 'telemetry', *args], env=e, capture_output=True)

def received():
    d = os.path.join(tmp, 'recv')
    return sorted(f for f in os.listdir(d) if f.endswith('.body'))

def body(n):
    with open(os.path.join(tmp, 'recv', f'{n}.body'), 'rb') as f:
        return f.read()

# 1. Off by default, status prints off, zero packets to the endpoint in a session.
r = call('status')
if r.returncode == 0 and r.stdout == b'off\n':
    ok('telemetry is off by default and status prints off')
else:
    bad(f'status off: {r.returncode} {r.stdout!r} {r.stderr!r}')

for args in [('status',), ('show',), ('off',)]:
    call(*args)
r = call('show', '--send')
if r.returncode != 0 and b'off' in r.stderr and received() == []:
    ok('with telemetry off, a session produces zero packets to the endpoint')
else:
    bad(f'off sent packets or accepted --send: {r.returncode} {r.stderr!r} {received()}')

# 2. Usage on: show bytes equal the captured/emitted payload and the local log.
r = call('on', '--usage')
if r.returncode == 0 and b'usage=true' in r.stdout:
    ok('rang telemetry on --usage enables only the usage switch')
else:
    bad(f'on --usage: {r.returncode} {r.stdout!r} {r.stderr!r}')

r = call('show')
shown = r.stdout
if r.returncode == 0 and shown.startswith(b'{"schema_version":1,') and shown.endswith(b'\n') and shown.count(b'\n') == 1:
    ok('show prints one deterministic canonical JSON line')
else:
    bad(f'show: {r.returncode} {shown!r} {r.stderr!r}')
try:
    payload = json.loads(shown)
except Exception as exc:
    payload = {}
    bad(f'show output is not JSON: {exc}')
if payload.get('week') == '2026-W01' and payload.get('channel') == 'stable' and payload.get('install_id') and len(payload['install_id']) == 32:
    ok('report carries schema version, version, channel, variant, random install id and week')
else:
    bad(f'always fields: {payload}')
if payload.get('boots') == 0 and not any(k in payload for k in ('crash_kind', 'cpu_vendor_family', 'ram_bucket', 'secure_boot')):
    ok('usage-only report carries usage counters and no crash or machine-class fields')
else:
    bad(f'usage-only report: {payload}')

before = received()
r = call('show', '--send')
if r.returncode == 0 and r.stdout == shown and len(received()) == len(before) + 1:
    emitted = body(len(received()))
    if emitted == shown:
        ok('with usage on, rang telemetry show bytes equal the captured/emitted payload')
    else:
        bad(f'captured payload differs from show: {emitted!r} != {shown!r}')
    with open(os.path.join(tmp, 'state', 'logs', 'sent.jsonl'), 'rb') as f:
        logged = f.read()
    if logged == emitted:
        ok('the local sent log under logs/sent.jsonl holds the exact bytes sent')
    else:
        bad(f'sent log differs from captured payload: {logged!r} != {emitted!r}')
else:
    bad(f'show --send: {r.returncode} {r.stdout!r} {r.stderr!r} packets={len(received()) - len(before)}')

# 3. A payload with an extra field (top level or nested) is dropped by the client.
extra = dict(payload)
extra['command_line'] = 'secret command with /path'
with open(os.path.join(tmp, 'extra.json'), 'w') as f:
    json.dump(extra, f)
nested = json.loads(shown)
nested['update_outcomes']['package'] = 'vim'
with open(os.path.join(tmp, 'nested.json'), 'w') as f:
    json.dump(nested, f)
for name, path in [('extra top-level field', 'extra.json'), ('extra nested field', 'nested.json')]:
    before = received()
    r = call('show', '--payload', os.path.join(tmp, path), '--send')
    if r.returncode == 1 and b'dropped' in r.stderr and received() == before:
        ok(f'a payload with an {name} is dropped by the client with zero sends')
    else:
        bad(f'{name}: {r.returncode} {r.stderr!r} new packets={len(received()) - len(before)}')

# 4. Beta channel: machine-class fields are absent from every payload (schema test).
with open('telemetry/schema.json') as f:
    schema = json.load(f)
mc_fields = schema['classes']['machine_class']['fields']
if 'machine_class' in schema['channel_constraints']['beta']['forbid_classes'] and len(mc_fields) == 5:
    ok('the schema explicitly forbids machine_class on beta')
else:
    bad('schema beta constraint or machine_class fields missing')

with open(os.path.join(tmp, 'os-release'), 'w') as f:
    f.write('ID=rangos\nVERSION_ID=0.1.0\nVARIANT_ID=core-vm\nCHANNEL=beta\n')
r = call('on', '--usage', '--machine-class')
if r.returncode == 2 and b'forbidden on channel beta' in r.stderr:
    ok('on --machine-class is refused on beta')
else:
    bad(f'on --machine-class beta: {r.returncode} {r.stderr!r}')
# Coarse machine-class buckets exist locally, but beta must never emit them.
with open(os.path.join(tmp, 'state', 'machine-class.json'), 'w') as f:
    json.dump({
        'cpu_vendor_family': 'amd_ryzen',
        'ram_bucket': '16',
        'gpu_vendor': 'amd',
        'firmware_vendor_class': 'ami',
        'secure_boot': 'on',
    }, f)
before = received()
r = call('show', '--send')
if r.returncode != 0 or len(received()) != len(before) + 1:
    bad(f'beta show --send: {r.returncode} {r.stderr!r}')
else:
    emitted = body(len(received()))
    if all(field.encode() not in emitted for field in mc_fields):
        ok('beta channel emits no machine-class field in any payload')
    else:
        bad(f'beta payload holds a machine-class field: {emitted!r}')
# Even a prepared stable payload with machine class is dropped on beta.
stable_mc = dict(payload)
stable_mc.update({
    'cpu_vendor_family': 'amd_ryzen',
    'ram_bucket': '16',
    'gpu_vendor': 'amd',
    'firmware_vendor_class': 'ami',
    'secure_boot': 'on',
})
with open(os.path.join(tmp, 'beta-mc.json'), 'w') as f:
    json.dump(stable_mc, f)
before = received()
r = call('show', '--payload', os.path.join(tmp, 'beta-mc.json'), '--send')
if r.returncode == 1 and b'forbidden on channel beta' in r.stderr and received() == before:
    ok('a prepared payload with machine-class fields is dropped on beta with zero sends')
else:
    bad(f'beta prepared payload: {r.returncode} {r.stderr!r} new packets={len(received()) - len(before)}')

# 5. Simulated stable cohort below the floor is reported as "other", not its own row (R09.8).
with open(os.path.join(tmp, 'os-release'), 'w') as f:
    f.write('ID=rangos\nVERSION_ID=0.1.0\nVARIANT_ID=core-vm\nCHANNEL=stable\n')
reply = {
    'schema_version': 1,
    'channel': 'stable',
    'week': '2026-W01',
    'rows': [
        {'cohort': 'intel_core 16 amd', 'installs': 19},
        {'cohort': 'amd_ryzen 32 nvidia', 'installs': 20},
        {'cohort': 'arm_generic 8 none', 'installs': 3},
    ],
}
with open(os.path.join(tmp, 'cohorts.json'), 'w') as f:
    json.dump(reply, f)
r = call('status', '--cohorts', os.path.join(tmp, 'cohorts.json'))
lines = r.stdout.decode().splitlines()
if r.returncode == 0 and lines == ['amd_ryzen 32 nvidia 20', 'other 22']:
    ok(f'stable cohort below {schema["cohort_floor"]["min_installs"]} installs is reported as other, not its own row')
else:
    bad(f'stable cohort reply: {r.returncode} {lines!r} {r.stderr!r}')

# Unknown field in a cohort reply is dropped too.
reply['extra'] = 'nope'
with open(os.path.join(tmp, 'cohorts-extra.json'), 'w') as f:
    json.dump(reply, f)
r = call('status', '--cohorts', os.path.join(tmp, 'cohorts-extra.json'))
if r.returncode == 1 and b'unknown field' in r.stderr:
    ok('a cohort reply with an unknown field is refused')
else:
    bad(f'cohort extra field: {r.returncode} {r.stderr!r}')

# 6. forget sends a delete request and rotates the install id.
old_id = payload['install_id']
before = received()
r = call('forget')
if r.returncode == 0 and len(received()) == len(before) + 1:
    forgot = json.loads(body(len(received())))
    r2 = call('show')
    new_id = json.loads(r2.stdout)['install_id'] if r2.returncode == 0 else ''
    if forgot.get('action') == 'forget' and forgot.get('install_id') == old_id and new_id and new_id != old_id:
        ok('forget sends a delete request for the old install id and rotates it')
    else:
        bad(f'forget payload or rotation: {forgot} {new_id}')
else:
    bad(f'forget: {r.returncode} {r.stderr!r} new packets={len(received()) - len(before)}')

if fails:
    raise SystemExit(1)
PY
