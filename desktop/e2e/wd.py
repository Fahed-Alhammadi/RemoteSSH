"""Tiny W3C WebDriver client (stdlib only) for driving RemoteSSH through WebKitWebDriver or tauri-driver.
The session id is kept in a file so separate invocations can continue the same session."""
import base64, json, os, sys, time, urllib.error, urllib.request

BASE = os.environ.get("WD_URL", "http://127.0.0.1:4444")
SID_FILE = os.environ.get("WD_SID", os.path.join(os.environ.get("TEMP", "/tmp"), "wd.sid"))
ELEM = "element-6066-11e4-a52e-4f735466cecf"

def req(method, path, body=None):
    data = None if body is None else json.dumps(body).encode()
    r = urllib.request.Request(BASE + path, data=data, method=method, headers={"Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(r, timeout=120) as res:
            return json.loads(res.read() or b"{}").get("value")
    except urllib.error.HTTPError as e:
        raise RuntimeError(f"{method} {path}: {e.code} {e.read()[:500]!r}")

def new_session(caps):
    v = req("POST", "/session", {"capabilities": {"alwaysMatch": caps}})
    open(SID_FILE, "w").write(v["sessionId"])
    return v["sessionId"]

def sid():
    return open(SID_FILE).read().strip()

def s(method, path, body=None):
    return req(method, f"/session/{sid()}{path}", body)

def js(script, *args):
    return s("POST", "/execute/sync", {"script": script, "args": list(args)})

def ajs(script, *args):
    return s("POST", "/execute/async", {"script": script, "args": list(args)})

def find(css, timeout=10):
    end = time.time() + timeout
    while True:
        try:
            return s("POST", "/element", {"using": "css selector", "value": css})[ELEM]
        except RuntimeError:
            if time.time() > end: raise
            time.sleep(0.3)

def find_all(css):
    return [e[ELEM] for e in s("POST", "/elements", {"using": "css selector", "value": css})]

def click(css, timeout=10):
    s("POST", f"/element/{find(css, timeout)}/click", {})

def click_text(text, sel="button", timeout=10):
    """Clicks the first visible element matching sel whose trimmed text equals text."""
    end = time.time() + timeout
    while True:
        ok = js("""const [sel, t] = arguments; for (const el of document.querySelectorAll(sel)) {
          if (el.textContent.trim() === t && el.offsetParent !== null) { el.scrollIntoView({block:'nearest'}); el.setAttribute('data-wd','1'); return true } } return false""", sel, text)
        if ok:
            s("POST", f"/element/{find('[data-wd]')}/click", {})
            js("document.querySelector('[data-wd]')?.removeAttribute('data-wd')")
            return
        if time.time() > end: raise RuntimeError(f"no {sel} with text {text!r}")
        time.sleep(0.3)

def type_into(css, text, clear=True):
    e = find(css)
    if clear: s("POST", f"/element/{e}/clear", {})
    s("POST", f"/element/{e}/value", {"text": text})

def keys(text):
    """Sends keys to the focused element via the actions API (supports \\ue000 specials)."""
    acts = []
    for ch in text:
        acts += [{"type": "keyDown", "value": ch}, {"type": "keyUp", "value": ch}]
    s("POST", "/actions", {"actions": [{"type": "key", "id": "kb", "actions": acts}]})
    s("DELETE", "/actions")

def chord(*ks):
    acts = [{"type": "keyDown", "value": k} for k in ks] + [{"type": "keyUp", "value": k} for k in reversed(ks)]
    s("POST", "/actions", {"actions": [{"type": "key", "id": "kb", "actions": acts}]})
    s("DELETE", "/actions")

def wait_js(script, timeout=20, *args):
    end = time.time() + timeout
    while True:
        v = js(script, *args)
        if v: return v
        if time.time() > end: raise RuntimeError(f"timeout waiting for: {script}")
        time.sleep(0.3)

def shot(path):
    png = base64.b64decode(s("GET", "/screenshot"))
    open(path, "wb").write(png)
    return path

def rect(css):
    return js("const r = document.querySelector(arguments[0]).getBoundingClientRect(); return [r.x, r.y, r.width, r.height]", css)

def text(css="body"):
    return js("return document.querySelector(arguments[0])?.innerText ?? ''", css)

if __name__ == "__main__":
    # python3 wd.py js "<script>" | text <css> | shot <path> | click <css>
    cmd, *a = sys.argv[1:]
    out = globals()[cmd](*a)
    if out is not None: print(json.dumps(out, indent=1) if not isinstance(out, str) else out)

def mark_row(pane, name, attr='data-pick'):
    """Marks the row named `name` in pane 0 (local) or 1 (remote) and returns its css selector."""
    ok = js("""const [p, n, a] = arguments; document.querySelectorAll('['+a+']').forEach(e => e.removeAttribute(a));
      const g = document.querySelectorAll('[role=grid]')[p]; if (!g) return false;
      const r = [...g.querySelectorAll('[role=row]')].find(r => r.innerText.split('\\n')[0].trim() === n);
      if (!r) return false; r.setAttribute(a, '1'); return true""", pane, name, attr)
    if not ok: raise RuntimeError(f"row {name} not found in pane {pane}")
    return f'[{attr}]'

def drag(src_css, dst_css, during=None, steps=12):
    """Pointer drag (WebDriver input) from the centre of src to the centre of dst. `during` runs before release."""
    sx, sy, sw, sh = rect(src_css); dx, dy, dw, dh = rect(dst_css)
    x0, y0 = int(sx + min(sw / 4, 60)), int(sy + sh / 2); x1, y1 = int(dx + dw / 2), int(dy + dh / 2)
    acts = [{"type": "pointerMove", "duration": 0, "x": x0, "y": y0}, {"type": "pointerDown", "button": 0}]
    for i in range(1, steps + 1):
        acts.append({"type": "pointerMove", "duration": 40, "x": int(x0 + (x1 - x0) * i / steps), "y": int(y0 + (y1 - y0) * i / steps)})
    acts.append({"type": "pause", "duration": 200})
    s("POST", "/actions", {"actions": [{"type": "pointer", "id": "mouse", "parameters": {"pointerType": "mouse"}, "actions": acts}]})
    result = during() if during else None
    s("POST", "/actions", {"actions": [{"type": "pointer", "id": "mouse", "parameters": {"pointerType": "mouse"}, "actions": [{"type": "pointerUp", "button": 0}]}]})
    s("DELETE", "/actions")
    return result

def context_click(css):
    x, y, w, h = rect(css)
    acts = [{"type": "pointerMove", "duration": 0, "x": int(x + min(w / 4, 60)), "y": int(y + h / 2)}, {"type": "pointerDown", "button": 2}, {"type": "pointerUp", "button": 2}]
    s("POST", "/actions", {"actions": [{"type": "pointer", "id": "m", "parameters": {"pointerType": "mouse"}, "actions": acts}]})
    s("DELETE", "/actions")

def menu_item(label):
    click_text(label, sel='[role=menuitem], .menu button, [role=menu] button')
