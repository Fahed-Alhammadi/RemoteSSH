"""End-to-end run of the installed RemoteSSH on a Windows CI runner (desktop-e2e.yml), through tauri-driver.

Env: APP (RemoteSSH.exe), SSH_PW (the throwaway demo user's password), OUT (folder for screenshots and
results.json), THEME (light|dark), FULL (1 = every flow, 0 = screenshots only), LOCAL_DIR, REMOTE_DIR,
ICON (assets/icon.png). Every flow is recorded as seen / FAILED in results-<theme>.json; one failure does not
stop the others."""
import base64, glob, json, os, subprocess, sys, time, traceback

sys.path.insert(0, os.path.dirname(__file__))
import wd  # noqa: E402

APP, OUT, THEME = os.environ['APP'], os.environ['OUT'], os.environ.get('THEME', 'light')
FULL = os.environ.get('FULL', '1') == '1'
LOCAL_DIR, REMOTE_DIR = os.environ['LOCAL_DIR'], os.environ['REMOTE_DIR']
HERE = os.path.dirname(os.path.abspath(__file__))
os.makedirs(OUT, exist_ok=True)
R = {}


def step(name, always=False):
    def deco(f):
        if not (FULL or always):
            return
        try:
            R[name] = f() or 'seen'
        except Exception as e:  # noqa: BLE001 - recorded, the run goes on
            R[name] = f'FAILED: {e}'[:400] + ' | ' + traceback.format_exc()[-300:]
        print(f'{name} -> {R[name]}', flush=True)
    return deco


def ps(*args):
    r = subprocess.run(['powershell', '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', os.path.join(HERE, 'winui.ps1'), *args],
                       capture_output=True, text=True, timeout=60)
    if r.returncode:
        raise RuntimeError(r.stderr.strip()[-300:])
    return r.stdout.strip()


def sh(cmd):
    return subprocess.run(['powershell', '-NoProfile', '-Command', cmd], capture_output=True, text=True, timeout=60).stdout.strip()


def modal():
    return wd.js("return document.querySelector('.modal')?.innerText ?? ''")


def wait_modal(t=15):
    end = time.time() + t
    while time.time() < end:
        m = modal()
        if m:
            return m
        time.sleep(0.25)
    return ''


def close_modals():
    for _ in range(3):
        if modal():
            wd.chord('\ue00c')  # Escape
            time.sleep(0.4)


def btn(text):
    wd.click_text(text)


def remote_names():
    return wd.js("const g=document.querySelectorAll('[role=grid]')[1]; return g ? [...g.querySelectorAll('[role=row]')].slice(1).map(r=>r.innerText.split('\\n')[0]) : []")


def tab(name):
    wd.js("[...document.querySelectorAll('[role=tab]')].find(t=>t.innerText.trim().startsWith(arguments[0])).setAttribute('data-tab','1')", name)
    wd.click('[data-tab]')
    wd.js("document.querySelector('[data-tab]')?.removeAttribute('data-tab')")


def drop_target(pane):
    wd.js("document.querySelectorAll('[data-dst]').forEach(e=>e.removeAttribute('data-dst')); document.querySelectorAll('[role=grid]')[arguments[0]].setAttribute('data-dst','1')", pane)
    return '[data-dst]'


def menu_item(label):
    wd.js("[...document.querySelectorAll('[role=menuitem]')].find(e=>e.innerText.trim()===arguments[0]).setAttribute('data-mi','1')", label)
    wd.click('[data-mi]')
    wd.js("document.querySelector('[data-mi]')?.removeAttribute('data-mi')")


def right_click(css):
    wd.context_click(css)
    time.sleep(0.5)


def crop(name, css, margin=0):
    """WebDriver screenshot cropped to an element (with a margin), via the PNG's own pixel ratio."""
    full = os.path.join(OUT, '_full.png')
    wd.shot(full)
    dpr = wd.js('return devicePixelRatio')
    x, y, w, h = wd.rect(css)
    box = [int(round(v * dpr)) for v in (x - margin, y - margin, w + 2 * margin, h + 2 * margin)]
    sh(f"Add-Type -AssemblyName System.Drawing; $s=[System.Drawing.Bitmap]::FromFile('{full}'); "
       f"$r=New-Object System.Drawing.Rectangle {box[0]},{box[1]},{box[2]},{box[3]}; $c=$s.Clone($r, $s.PixelFormat); "
       f"$c.Save('{os.path.join(OUT, name)}', [System.Drawing.Imaging.ImageFormat]::Png); $s.Dispose()")


def open_about():
    try:
        ps('menu', 'Help', 'About RemoteSSH')
        how = 'Help menu (UI Automation)'
    except RuntimeError as e:
        # Same event the menu item sends; only when the native menu could not be driven.
        wd.js("return window.__TAURI_INTERNALS__.invoke('plugin:event|emit', {event: 'event:menu', payload: 'about'})")
        how = f'event fallback ({e})'
    wait_modal(5)
    return how


# --- start -----------------------------------------------------------------------------------------------
wd.new_session({'browserName': 'wry', 'tauri:options': {'application': APP}})
wd.wait_js("return !!document.querySelector('.site-list')", 60)
for _ in range(3):  # aim for a 1280 x 800 page; the window frame and menu bar are added on top
    w, h = wd.js('return [innerWidth, innerHeight]')
    rect = wd.s('GET', '/window/rect')
    wd.s('POST', '/window/rect', {'x': 0, 'y': 0, 'width': rect['width'] + 1280 - w, 'height': rect['height'] + 800 - h})
    time.sleep(0.5)
R['viewport'] = wd.js('return [innerWidth, innerHeight, devicePixelRatio]')
R['screen'] = ps('screen', os.path.join(OUT, f'_screen-start-{THEME}.png'))
icon = base64.b64encode(open(os.environ['ICON'], 'rb').read()).decode()
# Stand-in for ./icon.png while the build does not ship it (only replaces an image that failed to load).
wd.js("""const u = 'data:image/png;base64,' + arguments[0];
  const fix = () => document.querySelectorAll('img[src="./icon.png"]').forEach(i => { if (i.complete && !i.naturalWidth) i.src = u });
  fix(); new MutationObserver(fix).observe(document.body, {subtree: true, childList: true})""", icon)
R['icon.png loads'] = wd.js("const i=document.querySelector('.sidebar-brand img'); return i.getAttribute('src') === './icon.png' && i.naturalWidth > 0")


@step('keyring save (Site Manager password, Credential Manager)')
def _():
    wd.click('button[aria-label="Site Manager"]')
    time.sleep(0.8)
    wd.type_into('#site-password', os.environ['SSH_PW'])
    btn('Save')
    time.sleep(1.5)
    btn('Cancel')
    out = sh('cmdkey /list | Select-String remotessh')
    assert 'remotessh' in out.lower(), out
    return 'seen: ' + ' '.join(out.split())[:160]


@step('SFTP connect (host-key prompt on first run)', always=True)
def _():
    wd.click('button[title="Connect to Acme website"]')
    m = wait_modal(20)
    if 'host key' in m:
        if FULL:
            wd.shot(os.path.join(OUT, f'hostkey-{THEME}.png'))
        btn('Always Trust')
    wd.wait_js("const g=document.querySelectorAll('[role=grid]')[1]; return g && g.innerText.includes('sitemap.xml')", 30)
    return f'seen: prompt {m.splitlines()[0] if m else "(none, key already trusted)"}; remote {REMOTE_DIR}'


@step('screenshot: main window', always=True)
def _():
    wd.click(wd.mark_row(0, 'careers.html'))
    time.sleep(0.8)
    wd.shot(os.path.join(OUT, f'app-{THEME}.png'))


probe = "return [document.documentElement.className, getComputedStyle(document.body).userSelect, String(getSelection())]"


@step('upload by pane-to-pane pointer drag')
def _():
    during = wd.drag(wd.mark_row(0, 'team.html', 'data-src'), drop_target(1), lambda: wd.js(probe))
    for _ in range(30):
        if 'team.html' in remote_names():
            break
        time.sleep(0.5)
    assert 'team.html' in remote_names()
    return f'seen; during drag [html class, body user-select, selection] = {during}'


@step('download by pane-to-pane pointer drag')
def _():
    wd.drag(wd.mark_row(1, 'sitemap.xml', 'data-src'), drop_target(0))
    p = os.path.join(LOCAL_DIR, 'sitemap.xml')
    for _ in range(30):
        if os.path.exists(p):
            break
        time.sleep(0.5)
    return f'seen: {os.path.getsize(p)} bytes'


@step('Mark-of-the-Web on a downloaded file')
def _():
    right_click(wd.mark_row(1, '404.html'))
    menu_item('Download')
    p = os.path.join(LOCAL_DIR, '404.html')
    for _ in range(30):
        if os.path.exists(p):
            break
        time.sleep(0.5)
    time.sleep(1)
    zone = sh(f"Get-Content -LiteralPath '{p}' -Stream Zone.Identifier -ErrorAction SilentlyContinue")
    assert 'ZoneId=3' in zone, zone
    return 'seen: ' + zone.replace('\n', ' ')


@step('View/Edit round trip (default editor, change, upload back)')
def _():
    right_click(wd.mark_row(1, 'robots.txt'))
    menu_item('View / Edit')
    f = []
    for _ in range(30):
        f = sorted(glob.glob(os.path.join(os.environ['TEMP'], 'remotessh-edit-*', 'robots.txt')), key=os.path.getmtime)
        if f:
            break
        time.sleep(0.5)
    time.sleep(3)
    editor = sh("Get-Process | Where-Object { $_.MainWindowTitle -like '*robots*' } | ForEach-Object { $_.ProcessName + ': ' + $_.MainWindowTitle }")
    with open(f[-1], 'a') as fh:
        fh.write('Disallow: /drafts/\n')
    m = wait_modal(15)
    assert 'has changed' in m, m
    btn('Upload')
    time.sleep(2)
    sh("Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force")
    return f'seen: opened by {editor or "(no window title found)"}; prompt "{m.splitlines()[0]}" -> Upload'


@step('terminal (own SSH connection) + screenshot', always=True)
def _():
    tab('Terminal')
    wd.wait_js("return /[>$]\\s*$/.test(document.querySelector('.xterm-rows')?.innerText.trim() ?? '')", 30)
    wd.js("document.querySelector('.xterm-helper-textarea').focus()")
    ta = wd.find('.xterm-helper-textarea')
    for c in ['cls', 'Get-ChildItem -Name', 'Get-Content ~\\logs\\access.log -Tail 3',
              'Compress-Archive -Path * -DestinationPath ~\\site-backup.zip -Force; (Get-Item ~\\site-backup.zip).Length']:
        wd.s('POST', f'/element/{ta}/value', {'text': c + '\ue007'})
        time.sleep(2.5)
    t = wd.js("return document.querySelector('.xterm-rows').innerText")
    wd.shot(os.path.join(OUT, f'terminal-{THEME}.png'))
    assert '203.0.113.7' in t, t[-300:]


@step('drag remote file onto the terminal types its quoted path')
def _():
    wd.drag(wd.mark_row(1, 'about.html', 'data-src'), '.term-panel')
    time.sleep(1)
    last = wd.js("return document.querySelector('.xterm-rows').innerText.trim().split('\\n').slice(-1)[0]")
    wd.chord('\ue00c')  # Escape: PSReadLine clears the typed line
    assert 'about.html' in last, last
    return 'seen: ' + last


@step('zoom keys (Ctrl+= / Ctrl+0) and drop hit-test while zoomed')
def _():
    before = wd.js('return innerWidth')
    ps('keys', '^=')
    time.sleep(0.6)
    ps('keys', '^=')
    time.sleep(0.8)
    after = wd.js('return innerWidth')
    during = wd.drag(wd.mark_row(0, 'contact.html', 'data-src'), drop_target(1), lambda: wd.js(probe))
    m = wait_modal(6)
    if m:
        btn('Cancel')
    ps('keys', '^0')
    time.sleep(0.8)
    assert after < before, (before, after)
    assert 'contact.html' in m, (during, m[:100])
    return f'seen: innerWidth {before} -> {after}; overwrite prompt on drop; Ctrl+0 -> {wd.js("return innerWidth")}'


@step('F11 full screen')
def _():
    r0 = wd.s('GET', '/window/rect')
    ps('keys', '{F11}')
    time.sleep(1.5)
    r1 = wd.s('GET', '/window/rect')
    ps('keys', '{F11}')
    time.sleep(1.5)
    assert r0 != r1, (r0, r1)
    return f'seen: {r0} -> {r1} -> back'


@step('Settings: Updates switch saved + screenshot', always=True)
def _():
    close_modals()
    btn('Settings')
    time.sleep(0.8)
    wd.js("""const cb = [...document.querySelectorAll('.modal label.check')].find(l=>l.innerText.includes('Check for updates')).querySelector('input');
      if (!cb.checked) cb.click(); [...document.querySelectorAll('.modal h3')].find(h=>h.innerText==='Updates').scrollIntoView({block:'end'})""")
    time.sleep(0.5)
    crop(f'settings-updates-{THEME}.png', '.modal')
    btn('Save')
    time.sleep(1)
    data = os.path.join(os.environ['APPDATA'], 'app.remotessh.RemoteSSH', 'settings.json')
    v = json.load(open(data))['checkForUpdates']
    assert v is True, v
    return 'seen: switch on -> settings.json checkForUpdates true'


@step('Help > About RemoteSSH + screenshot', always=True)
def _():
    close_modals()
    how = open_about()
    ver = wd.js("return document.querySelector('.about-version')?.innerText")
    time.sleep(0.5)
    crop(f'about-{THEME}.png', '.modal')
    close_modals()
    assert ver == 'Version 2.0.0', ver
    return f'seen: {ver} via {how}'


@step('Help > Check for Updates (native dialog)')
def _():
    close_modals()
    ps('menu', 'Help', 'Check for Updates…')
    time.sleep(8)
    text = ps('dialogs')
    ps('screen', os.path.join(OUT, f'update-check-{THEME}.png'))
    ps('close-dialog')
    return 'seen: ' + text.replace('\n', ' || ')[:400]


@step('FTPES quickconnect with certificate pin prompt + screenshot', always=True)
def _():
    close_modals()
    wd.type_into('input[aria-label="Server address"]', 'ftp://tester@files.demo:2121/')
    wd.type_into('input[aria-label="Password"]', 'secret')
    btn('Connect')
    m = wait_modal(20)
    assert 'certificate' in m.lower(), m[:200]
    time.sleep(0.5)
    crop(f'certificate-{THEME}.png', '.modal', 20)
    if not FULL:
        btn('Cancel')
        return 'screenshot only'
    btn('Always Trust')
    wd.wait_js("const g=document.querySelectorAll('[role=grid]')[1]; return g && g.innerText.includes('sitemap.xml')", 30)
    return f'seen: {m.splitlines()[2][:160]}'


@step('quit from File > Exit cleans View/Edit temp folders')
def _():
    left = glob.glob(os.path.join(os.environ['TEMP'], 'remotessh-edit-*'))
    ps('menu', 'File', 'Exit')
    time.sleep(3)
    gone = not glob.glob(os.path.join(os.environ['TEMP'], 'remotessh-edit-*'))
    running = sh("Get-Process RemoteSSH -ErrorAction SilentlyContinue | Measure-Object | ForEach-Object Count")
    return f'seen: {len(left)} temp folder(s) before, removed: {gone}; RemoteSSH processes left: {running}'


json.dump(R, open(os.path.join(OUT, f'results-{THEME}.json'), 'w'), indent=1)
try:
    wd.s('DELETE', '')
except RuntimeError:
    pass
print(json.dumps(R, indent=1))
