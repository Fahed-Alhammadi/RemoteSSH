"""Screenshots of the installed RemoteSSH on Linux, driven through WebKitWebDriver (run by linux/run.sh inside the
screenshot container, never on a real desktop). Env: APP (the binary), THEME (light|dark), OUT (folder).
Pictures: app, terminal, certificate, settings-updates and about, each as <name>-<theme>.png at 2x."""
import os, sys, time

sys.path.insert(0, os.path.dirname(__file__))
import wd  # noqa: E402
from PIL import Image  # noqa: E402

APP, THEME, OUT = os.environ['APP'], os.environ['THEME'], os.environ['OUT']
os.makedirs(OUT, exist_ok=True)


def say(*a):
    print(f'[{THEME}]', *a, flush=True)


def modal():
    return wd.js("return document.querySelector('.modal')?.innerText ?? ''")


def wait_modal(t=20):
    end = time.time() + t
    while time.time() < end:
        m = modal()
        if m:
            return m
        time.sleep(0.25)
    return ''


def escape():
    wd.chord('\ue00c')
    time.sleep(0.6)


def shot(name):
    p = os.path.join(OUT, f'{name}-{THEME}.png')
    wd.shot(p)
    return p


def rest_pointer():
    """Moves the pointer to a corner, so no row is shown as hovered."""
    wd.s("POST", "/actions", {"actions": [{"type": "pointer", "id": "m", "parameters": {"pointerType": "mouse"},
                                           "actions": [{"type": "pointerMove", "duration": 0, "x": 1, "y": 1}]}]})
    wd.s("DELETE", "/actions")


def crop(name, css, margin=0):
    rest_pointer()
    time.sleep(0.3)
    full = shot('_full')
    dpr = wd.js('return devicePixelRatio')
    x, y, w, h = wd.rect(css)
    box = [int(round(v * dpr)) for v in (x - margin, y - margin, x + w + margin, y + h + margin)]
    Image.open(full).crop(box).save(os.path.join(OUT, f'{name}-{THEME}.png'))
    os.remove(full)


def tab(name):
    wd.js("[...document.querySelectorAll('[role=tab]')].find(t=>t.innerText.trim().startsWith(arguments[0])).setAttribute('data-tab','1')", name)
    wd.click('[data-tab]')
    wd.js("document.querySelector('[data-tab]')?.removeAttribute('data-tab')")


def answer_prompts(password):
    """Accepts host-key and certificate questions and answers a password question, until none is left."""
    for _ in range(4):
        m = wait_modal(8)
        if not m:
            return
        if 'host key' in m.lower():
            wd.click_text('Always Trust')
        elif 'password' in m.lower():
            wd.type_into('.modal input[type=password]', password)
            wd.click_text('OK')
        else:
            return
        time.sleep(1)


# --- start ---------------------------------------------------------------------------------------------------
wd.new_session({'webkitgtk:browserOptions': {'binary': APP, 'args': ['--automation']}})
wd.wait_js("return !!document.querySelector('.site-list')", 60)
for _ in range(3):  # a 1280 x 800 page, like the other screenshots
    w, h = wd.js('return [innerWidth, innerHeight]')
    r = wd.s('GET', '/window/rect')
    wd.s('POST', '/window/rect', {'x': 0, 'y': 0, 'width': r['width'] + 1280 - w, 'height': r['height'] + 800 - h})
    time.sleep(0.5)
say('viewport', wd.js('return [innerWidth, innerHeight, devicePixelRatio]'))

# Main window: connected over SFTP, comparison on, one local file selected.
wd.click('button[title="Connect to Acme website"]')
answer_prompts('demo')
wd.wait_js("const g=document.querySelectorAll('[role=grid]')[1]; return g && g.innerText.includes('sitemap.xml')", 30)
wd.click(wd.mark_row(0, 'careers.html'))
time.sleep(1)
shot('app')
say('app')

# Terminal: a shell in the remote folder, a few everyday commands.
tab('Terminal')
time.sleep(1)
try:
    wd.click_text('Open Terminal', timeout=3)
except RuntimeError:
    pass
wd.wait_js("return (document.querySelector('.xterm-rows')?.innerText ?? '').includes('public_html$')", 30)
wd.click('.xterm')
for cmd in ('ls', 'tail -n 3 ~/logs/access.log', 'tar -czf ~/site-backup.tgz . && ls -lh ~/site-backup.tgz'):
    wd.keys(cmd + '\ue007')
    time.sleep(1.2)
shot('terminal')
say('terminal')

# Settings, scrolled so the Updates switch shows.
wd.js("document.activeElement?.blur()")
wd.chord('\ue009', ',')
if not wait_modal(5):
    wd.click('button[aria-label="Settings"], .sidebar-footer button')
    wait_modal(5)
time.sleep(0.8)
crop('settings-updates', '.modal')
say('settings')
escape()

# About, opened by the same event the Help menu sends (the native menu cannot be driven here).
wd.js("return window.__TAURI_INTERNALS__.invoke('plugin:event|emit', {event: 'event:menu', payload: 'about'})")
wait_modal(5)
time.sleep(0.8)
crop('about', '.modal')
say('about')
escape()

# The certificate question of the demo FTPS server (a self-signed certificate), from the address bar.
wd.type_into('.address-field input', 'ftpes://tester@files.demo:2121/')
wd.type_into('.password-field input', 'secret')
wd.click_text('Connect')
m = wait_modal(20)
time.sleep(0.8)
if 'certificate' in m.lower():
    crop('certificate', '.modal', margin=20)
    say('certificate')
else:
    say('no certificate question, got:', m[:200])
wd.click_text('Cancel')
wd.s('DELETE', '')
