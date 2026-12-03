// End-to-end test of "make this pc findable" (desktop/src/fmd.rs) against the QuitFind TEST server.
// Node creates an owner whose register holds the registration token (as the web page does); then
// `cargo test pc_agent_against_test_server -- --ignored` adds the pc, sends "locate", lets the agent
// answer and checks the owner's sync. Everything it created is deleted afterwards.
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { Client, b64, encItem, unb64 } from './quitfind_v2.mjs';

const base = process.argv[2] || 'http://127.0.0.1:8096';
assert.ok(!/:8090|:8443|debian\./.test(base), 'refusing to run against the real FMD server');
const regToken = /RegistrationToken:\s*"([^"]*)"/.exec(readFileSync(new URL('../test-instance/config.yml', import.meta.url), 'utf8'))?.[1] ?? '';
const api = new Client(base);
const ownerPw = crypto.randomBytes(18).toString('base64');
const owner = await api.register(`qf-owner-${crypto.randomBytes(8).toString('hex')}`, ownerPw, regToken);
try {
  await api.postData(owner, 'device', [encItem(owner.keks.device, 'device', owner.username, { v: 1, kind: 'settings', registrationToken: regToken })]);
  const r = spawnSync(process.env.HOME + '/.cargo/bin/cargo', ['test', '-j', '2', 'pc_agent_against_test_server', '--', '--ignored', '--nocapture'], {
    cwd: new URL('../desktop', import.meta.url).pathname, encoding: 'utf8',
    env: { ...process.env, QF_TEST_SERVER: base, QF_TEST_OWNER: owner.username, QF_TEST_OWNER_PW: ownerPw, QF_TEST_PWK64: b64(owner.pwk) },
  });
  console.log((r.stdout + r.stderr).split('\n').filter((l) => /^test |test result|panicked|error|QF_PC_USER/.test(l)).join('\n'));
  assert.equal(r.status, 0, 'cargo test failed');
  console.log('ok  pc vindbaar: eigen account in het register, "locate" één keer gelezen, locatie zichtbaar voor de eigenaar');
} finally {
  // the pc account is only known through the register: log in with its K_pwk and delete it
  for (const d of (await api.register_(owner).catch(() => [])).filter((e) => e.kind === 'device')) {
    await api.login(d.username, { pwk: unb64(d.pwk64) }).then((s) => api.deleteAccount(s)).catch((e) => console.error('opruimen pc mislukt:', e.message));
  }
  await api.deleteAccount(owner).catch((e) => console.error('opruimen eigenaar mislukt:', e.message));
  console.log('opgeruimd');
}
