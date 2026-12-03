// Test of tools/eigenaar-verhuizen.mjs against the QuitFind TEST server: an owner with settings and two
// devices moves to a new owner; the new register must hold the same items and the old one stays.
// A second run must refuse, because the new owner exists then. Everything is deleted afterwards.
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { Client, encItem } from './quitfind_v2.mjs';

const base = process.argv[2] || 'http://127.0.0.1:8096';
assert.ok(!/:8090|:8443|debian\./.test(base), 'refusing to run against the real FMD server');
const reg = /RegistrationToken:\s*"([^"]*)"/.exec(readFileSync(new URL('../test-instance/config.yml', import.meta.url), 'utf8'))?.[1] ?? '';
const api = new Client(base), rnd = () => crypto.randomBytes(6).toString('hex');
const oldPw = 'Oud' + rnd(), newPw = 'Nieuw' + rnd(), newUser = `quit${rnd()}`;
const old = await api.register(`QuitFindTest${rnd()}`, oldPw, reg);
let fresh;
try {
  await api.postData(old, 'device', [encItem(old.keks.device, 'device', old.username, { v: 1, kind: 'settings', registrationToken: reg, googleBridge: 'off' })]);
  await api.addDevice(old, { username: 'Quit', pwk64: 'AAAA', name: 'Fairphone', type: 'phone' });
  await api.addDevice(old, { username: 'pc-0123', pwk64: 'BBBB', name: 'debian', type: 'pc' });
  const run = () => spawnSync('node', [new URL('../tools/eigenaar-verhuizen.mjs', import.meta.url).pathname, base], {
    encoding: 'utf8', env: { ...process.env, QF_OLD_USER: old.username, QF_OLD_PW: oldPw, QF_NEW_USER: newUser.toUpperCase(), QF_NEW_PW: newPw, QF_NO_LLDAP: '1' },
  });
  const r = run();
  assert.equal(r.status, 0, r.stdout + r.stderr);
  fresh = await api.login(newUser, { password: newPw }); // the name was lowercased
  const items = await api.register_(fresh);
  assert.deepEqual(items.filter((i) => i.kind === 'device').map((i) => i.name).sort(), ['Fairphone', 'debian']);
  assert.equal(items.find((i) => i.kind === 'settings')?.registrationToken, reg);
  assert.equal((await api.register_(old)).length, 3, 'the old register is untouched');
  const again = run();
  assert.notEqual(again.status, 0, 'a second run must refuse');
  assert.match(again.stderr, /bestaat al/);
  console.log('ok  eigenaar verhuisd: zelfde register (2 apparaten + instellingen), naam in kleine letters, oud account onaangeroerd, tweede keer geweigerd');
} finally {
  for (const s of [fresh, old].filter(Boolean)) await api.deleteAccount(s).catch((e) => console.error('opruimen mislukt:', e.message));
}
