#!/usr/bin/env python3
# Sets, in the Google bridge (gfmt), one forwarding endpoint per tag: every 15 minutes to the QuitFind adapter.
# Reads geheim/tags.json and geheim/tag-accounts.json (see LEESMIJ.md); prints tag names only, never the key.
#   python3 doorsturen-instellen.py      (GFMT=http://127.0.0.1:4321, ADAPTER=http://172.31.250.1:5055)
import base64
import json
import os
import re
import urllib.parse
import urllib.request

B = os.path.dirname(os.path.abspath(__file__))
G = os.path.join(B, 'geheim')
GFMT = os.environ.get('GFMT', 'http://127.0.0.1:4321')
ADAPTER = os.environ.get('ADAPTER', 'http://172.31.250.1:5055')

env = dict(l.split('=', 1) for l in open(os.path.join(G, 'gfmt.env')).read().splitlines() if '=' in l)
auth = 'Basic ' + base64.b64encode(f"{env['HTTP_USER']}:{env['HTTP_PASSWORD']}".encode()).decode()
key = urllib.parse.quote(open(os.path.join(G, 'adapter-sleutel')).read().strip(), safe='')  # base64: + / =
names = {c: t['name'] for t in json.load(open(os.path.join(G, 'tags.json'))) for c in t['canonic_ids']}

for cid, account in json.load(open(os.path.join(G, 'tag-accounts.json'))).items():
    url = (f"{ADAPTER}/?id={account}&key={key}&lat={{{{latitude}}}}&lon={{{{longitude}}}}"
           f"&timestamp={{{{google_timestamp}}}}&accuracy={{{{accuracy_m}}}}&status={{{{status}}}}")
    doc = ("display_name: ''\nendpoints:\n- transport: http\n  method: GET\n"
           f"  url: '{url}'\n  cron: '*/15 * * * *'\n  alias: QuitFind\n")
    req = urllib.request.Request(f"{GFMT}/settings/devices/{urllib.parse.quote(cid)}/yaml", method='POST',
                                 data=urllib.parse.urlencode({'yaml_text': doc}).encode(),
                                 headers={'Authorization': auth})
    with urllib.request.urlopen(req) as r:
        body = r.read().decode(errors='replace')
    error = re.search(r'(?i)(not a valid|must be)[^<]{0,120}', body)
    print(f"{names.get(cid, cid)}: {'FOUT ' + error.group(0) if error else 'ingesteld'}")
