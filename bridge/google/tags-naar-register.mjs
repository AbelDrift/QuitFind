// Puts every Find Hub tracker from the Google bridge (geheim/tags.json) into the owner's register as an FMDN tag
// with its own account t-…, unless its EIK is already there, and writes canonic id -> t-account to
// geheim/tag-accounts.json. Prints names only: the EIKs stay in files only Abel can read.
import { readFileSync, writeFileSync } from 'node:fs';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { Client, b64, unb64 } from '../../lib/quitfind_v2.mjs';

const B = fileURLToPath(new URL('.', import.meta.url)), G = `${B}geheim`;
const tags = JSON.parse(readFileSync(`${G}/tags.json`, 'utf8'));
const ownerName = /^QF_OWNER=(\S+)$/m.exec(readFileSync(`${B}.env`, 'utf8'))[1];
const api = new Client(process.env.QF_SERVER || 'http://127.0.0.1:8090');
const owner = await api.login(ownerName, { pwk: unb64(readFileSync(`${G}/eigenaar-pwk64`, 'utf8').trim()) });
const reg = await api.register_(owner);
const token = reg.findLast((e) => e.kind === 'settings')?.registrationToken ?? '';
const have = new Map(reg.filter((e) => e.kind === 'device' && e.type === 'tag' && e.tag?.kind === 'fmdn')
  .map((e) => [e.tag.id.split(':')[0].toLowerCase(), e]));

const map = {};
for (const t of tags) {
  if (!t.eik || !/^[0-9a-f]{64}$/i.test(t.eik)) { console.log(`overgeslagen: ${t.name} (${t.error ?? 'geen sleutel'})`); continue; }
  let e = have.get(t.eik.toLowerCase());
  if (e) console.log(`al in register: ${t.name} -> ${e.username}`);
  else {
    const username = `t-${crypto.randomBytes(8).toString('hex')}`;
    const acc = await api.register(username, crypto.randomBytes(24).toString('base64'), token);
    try {
      await api.addDevice(owner, { username, pwk64: b64(acc.pwk), name: t.name, type: 'tag', tag: { kind: 'fmdn', id: `${t.eik.toLowerCase()}:${t.pair_date}` } });
    } catch (err) {
      await api.deleteAccount(acc).catch(() => {}); // no tag account without a register entry
      throw err;
    }
    e = { username };
    have.set(t.eik.toLowerCase(), e);
    console.log(`toegevoegd: ${t.name} -> ${username}`);
  }
  for (const cid of t.canonic_ids) map[cid] = e.username;
}
writeFileSync(`${G}/tag-accounts.json`, JSON.stringify(map, null, 1) + '\n', { mode: 0o600 });
console.log(`${Object.keys(map).length} Google-apparaat-ID's gekoppeld aan een tag-account`);
