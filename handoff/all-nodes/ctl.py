import json, os, pathlib, secrets, socket, subprocess, time
ROOT = pathlib.Path(__file__).resolve().parent
BUILD = pathlib.Path('/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-gui-bench-20261211/b04462bc')
SBS = pathlib.Path('/home/vangel/data-XFS/worktrees/materialcraft-value-processor-gpu/assets/sbs')
STATE = ROOT / 'window.json'

def launch(path=None):
    token = secrets.token_hex(32)
    with socket.socket() as s:
        s.bind(('127.0.0.1', 0)); port = s.getsockname()[1]
    env = dict(os.environ, MATERIALCRAFT_CONTROL_TOKEN=token, MATERIALCRAFT_SBS_DIR=str(SBS),
               VK_DRIVER_FILES='/usr/share/vulkan/icd.d/nvidia_icd.json', WGPU_BACKEND='vulkan')
    log = (ROOT / 'window.log').open('w')
    cmd = [str(BUILD / 'materialcraft'), '--control', str(port)] + ([str(path)] if path else [])
    if os.environ.get('UNDER_GDB'):
        cmd = ['gdb', '-q', '-batch', '-ex', 'set pagination off', '-ex', 'handle SIGPIPE nostop noprint pass',
               '-ex', 'handle SIGUSR1 stop print nopass', '-ex', 'run', '-ex', 'thread apply all bt 30',
               '-ex', 'continue', '--args'] + cmd
    app = subprocess.Popen(cmd, env=env, stdin=subprocess.DEVNULL,
                           stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
    STATE.write_text(json.dumps({'port': port, 'token': token, 'pid': app.pid}))
    return app

class Ctl:
    def __init__(self):
        st = json.loads(STATE.read_text())
        for _ in range(300):
            try:
                self.sock = socket.create_connection(('127.0.0.1', st['port']), timeout=.2); break
            except OSError:
                time.sleep(.1)
        self.sock.settimeout(120)
        self.f = self.sock.makefile('r'); self.n = 0
        self.call('auth', {'token': st['token']})
    def call(self, method, params=None):
        self.n += 1
        self.sock.sendall((json.dumps({'id': self.n, 'method': method, 'params': params or {}}) + '\n').encode())
        r = json.loads(self.f.readline())
        if not r.get('ok'):
            raise RuntimeError(f'{method} {json.dumps(params)[:300]}: {r.get("error")}')
        return r['result']
    def cmd(self, cid, **p):
        return self.call('command.run', {'id': cid, 'params': p})
