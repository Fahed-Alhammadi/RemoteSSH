#!/usr/bin/env python3
"""Installs a release package as a user would and opens it, on a clean CI runner (release.yml, job `check`).

  check-package.py --new DIR --old DIR --version X.Y.Z --out DIR

The version before (--old) is installed and given a site list first; the new one (--new) goes over it and must start,
report its version and still have the sites. On Linux the AppImage is opened too. Then a site list is opened the way a
double click does it, and imported (on the Mac only the picture shows the question). On Windows it is uninstalled at the
end and must take its registry entries with it. Pictures go to --out.
Never run it on a computer someone uses: it replaces the installed RemoteSSH and its data. Needs CI=true."""
import argparse, glob, json, os, platform, plistlib, signal, subprocess, sys, time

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


# The window draws itself (2 = also what the graphics card draws), so nothing on top of it is in the picture: Windows'
# own welcome screen covers the desktop of the Arm runner.
WINDOW_PICTURE = """
Add-Type -A System.Drawing
Add-Type -ReferencedAssemblies System.Drawing @'
using System; using System.Drawing; using System.Runtime.InteropServices;
public static class Shot {
  [StructLayout(LayoutKind.Sequential)] struct R { public int L, T, Rt, B; }
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
  public static void Save(IntPtr h, string path) {
    R r; GetWindowRect(h, out r);
    using (var b = new Bitmap(r.Rt - r.L, r.B - r.T)) {
      using (var g = Graphics.FromImage(b)) { var dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc); }
      b.Save(path);
    }
  }
}
'@
[Shot]::Save((Get-Process -Id PID).MainWindowHandle, 'PATH')
"""


def picture(path, pid):
    if SYSTEM == 'Windows':
        run('powershell', '-NoProfile', '-Command', WINDOW_PICTURE.replace('PID', str(pid)).replace('PATH', path))
    elif SYSTEM == 'Linux':
        run('import', '-window', 'root', path)
    else:
        run('screencapture', '-x', path)


def double_click(file):
    """Opens the file with the program the system has registered for it. Linux: as GNOME does; without a desktop
    xdg-open does not know the file type and starts a browser."""
    if SYSTEM == 'Windows':
        os.startfile(file)
    else:
        subprocess.run(['gio', 'open', file] if SYSTEM == 'Linux' else ['open', file], check=True, timeout=30)


# Through the accessibility tree, as a screen reader does: keys would go to whatever is in front (the welcome screen).
PRESS_IMPORT = """
Add-Type -A UIAutomationClient,UIAutomationTypes
$w = [Windows.Automation.AutomationElement]::FromHandle((Get-Process -Id PID).MainWindowHandle)
$name = New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::NameProperty, 'Import')
$b = $w.FindFirst('Descendants', $name)
if ($b) { $b.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke(); 'pressed Import' } else { 'no Import button' }
"""


def press_import(pid):
    if SYSTEM == 'Windows':
        print(run('powershell', '-NoProfile', '-Command', PRESS_IMPORT.replace('PID', str(pid))))
    elif SYSTEM == 'Linux':
        run('xdotool', 'search', '--onlyvisible', '--name', '^RemoteSSH$', 'windowfocus', '--sync', 'key', 'Return')


def open_app(name, program, out, env=None, file=None, imported=None):
    """Starts the program and looks at it for a while: it must stay open and show its window. `file` is then opened
    from the desktop, and Import is pressed until `imported` is true (a slow runner may miss the first press)."""
    log = open(os.path.join(out, f'{name}.log'), 'w')
    p = subprocess.Popen([program], stdout=log, stderr=log, env={**os.environ, **(env or {})}, start_new_session=SYSTEM == 'Linux')
    try:
        end = time.time() + 60
        while p.poll() is None and not window(p.pid) and time.time() < end:
            time.sleep(1)
        time.sleep(12)  # the page itself, on a slow runner
        shown = p.poll() is None and window(p.pid)
        if shown and file:
            double_click(file)
            time.sleep(8)
        if shown:
            picture(os.path.abspath(os.path.join(out, f'{name}.png')), p.pid)
        if shown and file:
            end = time.time() + 60
            while SYSTEM != 'Darwin' and not imported() and time.time() < end:
                press_import(p.pid)
                time.sleep(4)
    finally:
        # All of it: an AppImage starts the app as a second process, which would answer the next start.
        os.killpg(p.pid, signal.SIGKILL) if SYSTEM == 'Linux' else p.kill()
        p.wait()
        time.sleep(3)
    if not shown:
        sys.exit(f'::error::{name}: the app closed or showed no window (exit code {p.returncode}); see {name}.log')
    print(f'{name}: open, with its window')


# The registry of the Windows installer, all below HKEY_CURRENT_USER\Software (src-tauri/windows/hooks.nsh).
NEIGHBOUR = r'Fahed Alhammadi\Neighbour'  # another program of the same publisher
SITES_TYPE = r'Classes\.remotessh'
OURS = [r'Fahed Alhammadi\RemoteSSH', r'Classes\RemoteSSH sites', r'Microsoft\Windows\CurrentVersion\Uninstall\RemoteSSH']


def registry(key):
    """The values of a key, None when it is not there."""
    import winreg
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, 'Software\\' + key) as k:
            return dict(winreg.EnumValue(k, n)[:2] for n in range(winreg.QueryInfoKey(k)[1]))
    except FileNotFoundError:
        return None


def give_type_to(program):
    import winreg
    with winreg.CreateKey(winreg.HKEY_CURRENT_USER, 'Software\\' + SITES_TYPE) as k:
        winreg.SetValueEx(k, '', 0, winreg.REG_SZ, program)


def uninstall_windows(case, type_after):
    """A silent uninstall leaves the user's sites, the file type as `type_after`, and nothing of the installer."""
    folder = os.path.join(os.environ['LOCALAPPDATA'], 'RemoteSSH')
    if None in map(registry, OURS):
        sys.exit(f'::error::{case}: these keys are not all there while it is installed: {OURS}')
    run(os.path.join(folder, 'uninstall.exe'), '/S')

    def left():
        return [k for k in OURS if registry(k) is not None] + [folder] * os.path.exists(folder)

    end = time.time() + 60  # it goes on in a copy of itself and returns at once
    while (left() or registry(SITES_TYPE) != type_after) and time.time() < end:
        time.sleep(2)
    if left() or registry(SITES_TYPE) != type_after:
        sys.exit(f'::error::{case}: left after the uninstall: {left()}; .remotessh is {registry(SITES_TYPE)}, not {type_after}')
    if registry(NEIGHBOUR) is None:
        sys.exit(f"::error::{case}: the uninstall removed another program's registry key")
    if not os.path.exists(os.path.join(DATA, 'sites.json')):
        sys.exit(f"::error::{case}: the uninstall removed the user's sites")
    print('uninstalled,', case)


def check_uninstalls(folder):
    """The package is installed, over the one before. Another program had the file type before both."""
    import winreg
    winreg.CreateKey(winreg.HKEY_CURRENT_USER, 'Software\\' + NEIGHBOUR).Close()
    uninstall_windows('the program before gets the file type back', {'': 'Before.Sites'})
    install(folder)
    give_type_to('Later.Sites')
    uninstall_windows('a program that took the file type over keeps it', {'': 'Later.Sites'})
    winreg.DeleteKey(winreg.HKEY_CURRENT_USER, 'Software\\' + SITES_TYPE)
    install(folder)
    install(folder)
    uninstall_windows('nobody else has the file type', None)


def main():
    a = argparse.ArgumentParser()
    for name in ('new', 'old', 'version', 'out'):
        a.add_argument(f'--{name}', required=True)
    a = a.parse_args()
    if os.environ.get('CI') != 'true':
        sys.exit('Only for CI runners: this replaces the installed RemoteSSH and its data.')
    os.makedirs(a.out, exist_ok=True)

    if SYSTEM == 'Windows':
        give_type_to('Before.Sites')
    program, version = install(a.old)
    print('before:', version)
    run(sys.executable, '-I', os.path.join(ROOT, 'desktop', 'e2e', 'seed_data.py'), DATA, 'light', '', '', 'demo.example.com', '22', '-')
    open_app('before', program, a.out)
    sites = os.path.join(DATA, 'sites.json')

    def names():
        for _ in range(5):  # Windows refuses to open the file while the app replaces it
            try:
                with open(sites, encoding='utf-8') as f:
                    return [s['name'] for s in json.load(f)]
            except (OSError, ValueError):
                time.sleep(1)
        return []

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

    file = os.path.abspath(os.path.join(a.out, 'one site.remotessh'))
    site = {'id': '5E1D7C2A-0000-4000-8000-0000000000AA', 'name': 'Opened site', 'host': 'new.example.com', 'user': 'alex',
            'serverProtocol': 'sftp', 'encryption': 'explicitIfAvailable', 'logonType': 'normal'}
    with open(file, 'w', encoding='utf-8') as f:
        json.dump({'format': 'remotessh.sites', 'version': 1, 'exportedAt': '2026-12-31T12:00:00Z', 'sites': [site]}, f)
    want = before if SYSTEM == 'Darwin' else before + ['Opened site']
    open_app('double-click', program, a.out, file=file, imported=lambda: names() == want)
    if names() != want:
        sys.exit(f'::error::opening a site list: {want} expected, the sites are {names()}')
    print('a site list opened from the desktop', 'asks before it is imported' if SYSTEM == 'Darwin' else 'is imported')
    if SYSTEM == 'Windows':
        check_uninstalls(a.new)


main()
