#!/usr/bin/env python3
"""Installs a release package as a user would and opens it, on a clean CI runner (release.yml, job `check`).

  check-package.py --new DIR --old DIR --version X.Y.Z --out DIR

The version before (--old) is installed and given a site list first; the new one (--new) goes over it and must start,
report its version and still have the sites. On Linux the AppImage is opened too. Pictures of the screen go to --out.
Never run it on a computer someone uses: it replaces the installed RemoteSSH and its data. Needs CI=true."""
import argparse, glob, json, os, platform, plistlib, subprocess, sys, time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SYSTEM = platform.system()
ARM = platform.machine().lower() in ('arm64', 'aarch64')
HOME = os.path.expanduser('~')
DATA = {
    'Windows': os.path.join(os.environ.get('APPDATA', ''), 'app.remotessh.RemoteSSH'),
    'Darwin': f'{HOME}/Library/Application Support/app.remotessh.RemoteSSH',
    'Linux': f'{HOME}/.local/share/app.remotessh.RemoteSSH',
}[SYSTEM]


def run(*cmd):
    print('$', *cmd, flush=True)
    return subprocess.run(cmd, check=True, capture_output=True, text=True).stdout.strip()


def package(folder, pattern):
    found = glob.glob(os.path.join(folder, pattern))
    if len(found) != 1:
        sys.exit(f'::error::expected one {pattern} in {folder}, found {found}')
    return os.path.abspath(found[0])


def install(folder):
    """Installs the package of this system; returns the program and the version it reports."""
    if SYSTEM == 'Windows':
        run(package(folder, f'RemoteSSH_*_{"arm64" if ARM else "x64"}-setup.exe'), '/S')
        key = r'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\RemoteSSH'
        version = run('powershell', '-NoProfile', '-Command', f"(Get-ItemProperty '{key}').DisplayVersion")
        return os.path.join(os.environ['LOCALAPPDATA'], 'RemoteSSH', 'remotessh.exe'), version
    if SYSTEM == 'Linux':
        run('sudo', 'apt-get', 'install', '-y', package(folder, f'RemoteSSH_*_{"arm64" if ARM else "amd64"}.deb'))
        exe = next(f for f in run('dpkg', '-L', 'remote-ssh').splitlines() if f.startswith('/usr/bin/'))
        return exe, run('dpkg-query', '-W', '-f', '${Version}', 'remote-ssh')
    app, mount = '/Applications/RemoteSSH.app', '/tmp/remotessh-dmg'
    run('hdiutil', 'attach', '-nobrowse', '-readonly', '-mountpoint', mount, package(folder, 'RemoteSSH_*_universal.dmg'))
    run('rm', '-rf', app)
    run('ditto', f'{mount}/RemoteSSH.app', app)
    run('hdiutil', 'detach', mount)
    with open(f'{app}/Contents/Info.plist', 'rb') as f:
        info = plistlib.load(f)
    return f'{app}/Contents/MacOS/{info["CFBundleExecutable"]}', info['CFBundleShortVersionString']


def window(pid):
    """Whether the program shows a window. On the Mac only the picture tells."""
    if SYSTEM == 'Windows':
        return run('powershell', '-NoProfile', '-Command', f'(Get-Process -Id {pid}).MainWindowTitle') == 'RemoteSSH'
    if SYSTEM == 'Linux':
        return subprocess.run(['xdotool', 'search', '--onlyvisible', '--name', '^RemoteSSH$'], capture_output=True).returncode == 0
    return True


def picture(path):
    if SYSTEM == 'Windows':
        run('powershell', '-NoProfile', '-Command',
            'Add-Type -A System.Windows.Forms,System.Drawing; $b=[Windows.Forms.Screen]::PrimaryScreen.Bounds;'
            '$i=New-Object Drawing.Bitmap $b.Width,$b.Height; [Drawing.Graphics]::FromImage($i).CopyFromScreen(0,0,0,0,$i.Size);'
            f"$i.Save('{path}')")
    elif SYSTEM == 'Linux':
        run('import', '-window', 'root', path)
    else:
        run('screencapture', '-x', path)


def open_app(name, program, out, env=None):
    """Starts the program and looks at it for a while: it must stay open and show its window."""
    log = open(os.path.join(out, f'{name}.log'), 'w')
    p = subprocess.Popen([program], stdout=log, stderr=log, env={**os.environ, **(env or {})})
    try:
        end = time.time() + 60
        while p.poll() is None and not window(p.pid) and time.time() < end:
            time.sleep(1)
        time.sleep(12)  # the page itself, on a slow runner
        shown = p.poll() is None and window(p.pid)
        picture(os.path.abspath(os.path.join(out, f'{name}.png')))
    finally:
        p.kill()
        p.wait()
        time.sleep(3)
    if not shown:
        sys.exit(f'::error::{name}: the app closed or showed no window (exit code {p.returncode}); see {name}.log')
    print(f'{name}: open, with its window')


def main():
    a = argparse.ArgumentParser()
    for name in ('new', 'old', 'version', 'out'):
        a.add_argument(f'--{name}', required=True)
    a = a.parse_args()
    if os.environ.get('CI') != 'true':
        sys.exit('Only for CI runners: this replaces the installed RemoteSSH and its data.')
    os.makedirs(a.out, exist_ok=True)

    program, version = install(a.old)
    print('before:', version)
    run(sys.executable, '-I', os.path.join(ROOT, 'desktop', 'e2e', 'seed_data.py'), DATA, 'light', '', '', 'demo.example.com', '22', '-')
    open_app('before', program, a.out)
    sites = os.path.join(DATA, 'sites.json')
    names = lambda: [s['name'] for s in json.load(open(sites, encoding='utf-8'))]
    before = names()

    program, version = install(a.new)
    if version != a.version:
        sys.exit(f'::error::the installed app says it is {version}, not {a.version}')
    open_app('installed', program, a.out)
    if SYSTEM == 'Linux':
        image = package(a.new, f'RemoteSSH_*_{"aarch64" if ARM else "amd64"}.AppImage')
        os.chmod(image, 0o755)
        open_app('appimage', image, a.out, {'APPIMAGE_EXTRACT_AND_RUN': '1'})
    if names() != before or len(before) != 5:
        sys.exit(f'::error::the sites changed with the update: {before} -> {names()}')
    print('installed:', version, 'with its', len(before), 'sites')


main()
