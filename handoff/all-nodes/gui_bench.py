"""Desktop app benchmark: time until the user sees the material (cook done, 2D and 3D view drawn).

Open: process start with the file argument -> first idle state with a 3D frame.
Edit: Weathering 0.27 -> 0.82 through the control channel -> next idle state with a new 3D frame.
Usage: gui_bench.py <label> <executable> [compute] ; appends one JSON line to gui-ab.jsonl
"""
import json, os, pathlib, secrets, socket, subprocess, sys, time

root = pathlib.Path(__file__).resolve().parent
asset = pathlib.Path('/home/vangel/Projects/Linux-FIXING/materialcraft-tests/Weathered-Copper-Panels.mcraft')
sbs = pathlib.Path('/home/vangel/data-XFS/worktrees/materialcraft-value-processor-gpu/assets/sbs')
label, exe = sys.argv[1], sys.argv[2]
compute = sys.argv[3] if len(sys.argv) > 3 else 'gpu'

token = secrets.token_hex(32)
with socket.socket() as s:
    s.bind(('127.0.0.1', 0))
    port = s.getsockname()[1]
env = dict(os.environ, MATERIALCRAFT_NO_PREFS='1', MATERIALCRAFT_CONTROL_TOKEN=token, MATERIALCRAFT_SBS_DIR=str(sbs),
           RAYON_NUM_THREADS='8', VK_DRIVER_FILES='/usr/share/vulkan/icd.d/nvidia_icd.json', WGPU_BACKEND='vulkan',
           XDG_CONFIG_HOME=str(root / 'config'), MATERIALCRAFT_COMPUTE=compute)
for knob in ('MATERIALCRAFT_BRANCH_WORKERS', 'MATERIALCRAFT_COMPUTE_TIMESTAMPS'):
    env.pop(knob, None)

log = (root / f'window-{label}.log').open('w')
t0 = time.perf_counter()
app = subprocess.Popen([exe, '--control', str(port), str(asset)], env=env, stdin=subprocess.DEVNULL,
                       stdout=log, stderr=subprocess.STDOUT, start_new_session=True)


class Channel:
    def __init__(self):
        for _ in range(400):
            if app.poll() is not None:
                raise SystemExit(f'{label}: app exited {app.returncode}')
            try:
                self.sock = socket.create_connection(('127.0.0.1', port), timeout=.1)
                break
            except OSError:
                time.sleep(.05)
        else:
            raise SystemExit(f'{label}: no control port')
        self.sock.settimeout(90)
        self.file = self.sock.makefile('r')
        self.n = 0
        self.call('auth', {'token': token})

    def call(self, method, params=None):
        self.n += 1
        self.sock.sendall((json.dumps({'id': self.n, 'method': method, 'params': params or {}}) + '\n').encode())
        reply = json.loads(self.file.readline())
        if not reply.get('ok'):
            raise RuntimeError(f'{method}: {reply.get("error")}')
        return reply['result']


def idle(state, frames_before):
    return (not state.get('cooking') and state.get('cookProgress') is None and not state.get('render3dBusy')
            and (state.get('render3dFrames') or 0) > frames_before)


def wait_idle(ch, frames_before, start, limit=180):
    stable = 0
    while time.perf_counter() - start < limit:
        st = ch.call('ui.inspect', {'query': '\x00', 'limit': 1})
        if idle(st, frames_before):
            stable += 1
            if stable == 1:
                hit = time.perf_counter()
            if stable >= 3:  # three polls in a row: nothing pending
                return hit - start, st
        else:
            stable = 0
        time.sleep(.01)
    raise SystemExit(f'{label}: not idle within {limit}s')


def rss_peak():
    for line in pathlib.Path(f'/proc/{app.pid}/status').read_text().splitlines():
        if line.startswith('VmHWM'):
            return int(line.split()[1]) // 1024


result = {'label': label, 'compute': compute}
try:
    ch = Channel()
    result['open_s'], st = wait_idle(ch, 0, t0)
    result['render3dBackend'] = st.get('render3dBackend')
    frames = st.get('render3dFrames') or 0
    t1 = time.perf_counter()
    ch.call('command.run', {'id': 'graph.exposed.set', 'params': {'id': 'weathering', 'value': .82}})
    result['edit_s'], st = wait_idle(ch, frames, t1)
    result['uiMs'] = st.get('uiMs')
    result['rss_mib'] = rss_peak()
except Exception as e:  # keep the line so a failing variant shows in the table
    result['error'] = str(e)
finally:
    os.killpg(app.pid, 15)
    try:
        app.wait(10)
    except subprocess.TimeoutExpired:
        os.killpg(app.pid, 9)
print(json.dumps(result))
with (root / 'gui-ab.jsonl').open('a') as f:
    f.write(json.dumps(result) + '\n')
