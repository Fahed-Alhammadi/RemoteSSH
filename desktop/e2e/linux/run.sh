#!/usr/bin/env bash
# Inside the screenshot container: demo servers, sample files, then one app run per theme. Pictures go to /out.
set -euo pipefail
mkdir -p /out && chown alex /out
/usr/sbin/sshd
openssl req -x509 -newkey rsa:2048 -nodes -keyout /tmp/ftp.key -out /tmp/ftp.crt -days 2 -subj "/CN=localhost" 2>/dev/null
umask 022
mkdir -p /srv/ftp/public_html && python3 /e2e/demo_site.py /srv/ftp/public_html remote
python3 - <<'PY' &
from pyftpdlib.authorizers import DummyAuthorizer
from pyftpdlib.handlers import TLS_FTPHandler
from pyftpdlib.servers import FTPServer
a = DummyAuthorizer(); a.add_user("tester", "secret", "/srv/ftp", perm="elradfmwMT")
h = TLS_FTPHandler; h.authorizer = a; h.certfile = "/tmp/ftp.crt"; h.keyfile = "/tmp/ftp.key"
h.passive_ports = range(30000, 30050)
FTPServer(("127.0.0.1", 2121), h).serve_forever()
PY
sudo -u alex -H bash -c '
  set -e
  umask 022
  python3 /e2e/demo_site.py ~/public_html remote
  mkdir -p ~/Projects/acme-website ~/logs && python3 /e2e/demo_site.py ~/Projects/acme-website local
  printf "%s\n" \
    "203.0.113.7 - - [17/Dec/2026:08:58:02 +0000] \"GET /pricing.html HTTP/1.1\" 200 10702" \
    "203.0.113.24 - - [17/Dec/2026:08:58:40 +0000] \"GET /index.html HTTP/1.1\" 200 13489" \
    "198.51.100.9 - - [17/Dec/2026:08:59:13 +0000] \"GET /contact.html HTTP/1.1\" 200 6081" > ~/logs/access.log
  chmod -R u=rwX,go=rX ~/public_html ~/Projects ~/logs
  echo "umask 022" >> ~/.bashrc'
APP=$(grep -m1 '^/usr/bin/' < <(dpkg -L remote-ssh))
echo "app: $APP"
Xvfb :99 -screen 0 2800x1900x24 -nolisten tcp &
export DISPLAY=:99 GDK_SCALE=2 TAURI_WEBVIEW_AUTOMATION=true
sleep 1
for theme in light dark; do
  rm -rf /home/alex/.local/share/app.remotessh.RemoteSSH
  sudo -u alex -H CHECK_UPDATES=true python3 /e2e/seed_data.py /home/alex/.local/share/app.remotessh.RemoteSSH "$theme" \
    /home/alex/Projects/acme-website /home/alex/public_html demo 22 -
  sudo -u alex -H --preserve-env=DISPLAY,GDK_SCALE,TAURI_WEBVIEW_AUTOMATION bash -c \
    'dbus-launch --exit-with-session WebKitWebDriver --port=4444 >/tmp/wd-'"$theme"'.log 2>&1 & echo $! > /tmp/wd.pid'
  sleep 2
  sudo -u alex -H --preserve-env=DISPLAY APP="$APP" THEME="$theme" OUT=/out python3 /e2e/linux_shots.py || { echo "flow failed ($theme), WebKitWebDriver log:"; tail -20 /tmp/wd-$theme.log; }
  kill "$(cat /tmp/wd.pid)" 2>/dev/null || true; pkill -u alex -x "$(basename "$APP")" || true; sleep 1
done
chmod -R a+rw /out
