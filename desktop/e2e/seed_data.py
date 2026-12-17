"""Writes the neutral demo sites and settings into RemoteSSH's data folder (never the user's own: run it only in a
throwaway VM, container or CI runner). Usage: seed_data.py <data_dir> <light|dark> <local_dir> <remote_dir> <sftp_host> <sftp_port> <ftp_host>"""
import json, os, sys
d, theme, local_dir, remote_dir, sftp_host, sftp_port, ftp_host = sys.argv[1:8]
os.makedirs(d, exist_ok=True)
def site(i, name, host, user, proto="sftp", folder="", port=0, enc="explicitIfAvailable", logon="normal", ld="", rd=""):
    return {"id": f"5E1D7C2A-0000-4000-8000-00000000000{i}", "name": name, "folder": folder, "host": host, "port": port,
            "serverProtocol": proto, "encryption": enc, "logonType": logon, "user": user, "keyFilePath": "",
            "transferMode": "passive", "defaultLocalDirectory": ld, "defaultRemoteDirectory": rd, "comments": "",
            "trustInvalidCertificate": False}
sites = [
    site(1, "Acme website", sftp_host, "alex", port=int(sftp_port), ld=local_dir, rd=remote_dir),
    site(2, "Docs server", "docs.example.com", "deploy"),
    site(3, "Media archive", "media.example.org", "media", proto="ftp", enc="requireExplicit"),
    site(4, "Northwind shop", "shop.example.net", "northwind", folder="Clients"),
    site(5, "Old blog", "blog.example.net", "blog", proto="ftp", enc="plain", folder="Clients"),
]
if ftp_host != "-":
    sites.insert(1, site(6, "Acme files", ftp_host, "tester", proto="ftp", port=2121, enc="requireExplicit", ld=local_dir, rd="/public_html"))
json.dump(sites, open(os.path.join(d, "sites.json"), "w"), indent=2)
p = os.path.join(d, "settings.json")
s = json.load(open(p)) if os.path.exists(p) else {}
s["theme"] = theme
s["checkForUpdates"] = os.environ.get("CHECK_UPDATES", "false") == "true"
json.dump(s, open(p, "w"), indent=2)
print("seeded", d)
