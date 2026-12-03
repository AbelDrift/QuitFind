#!/usr/bin/env node
// Verhuis je QuitFind-register naar een ander eigenaar-account, bijvoorbeeld naar je QuitSuite-ID
// (`quit`, met je QuitSuite-wachtwoord). Alle apparaten, tags en instellingen gaan mee; de accounts
// van de apparaten zelf blijven hetzelfde. Wachtwoorden typ je hier zelf; ze worden nergens bewaard.
//   node tools/eigenaar-verhuizen.mjs [server]     (standaard het adres uit ~/.config/quitfind/adres)
// Zonder vragen (alleen voor tests): QF_OLD_USER, QF_OLD_PW, QF_NEW_USER, QF_NEW_PW, QF_NO_LLDAP=1.
import { createInterface } from 'node:readline';
import { readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { Client, decItem, encItem } from '../lib/quitfind_v2.mjs';

const env = process.env;
const server = (process.argv[2] || readFileSync(`${homedir()}/.config/quitfind/adres`, 'utf8')).trim();
const api = new Client(server);

function ask(question, { hidden = false, fallback = '' } = {}) {
  const rl = createInterface({ input: process.stdin, output: process.stdout, terminal: true });
  if (hidden) rl._writeToOutput = (s) => { if (s.includes(question)) process.stdout.write(question); }; // geen tekens tonen
  return new Promise((resolve) => rl.question(question, (a) => {
    rl.close();
    if (hidden) process.stdout.write('\n');
    resolve(hidden ? a : a.trim() || fallback);
  }));
}

// Het nieuwe wachtwoord moet je QuitSuite-wachtwoord zijn: de accountserver controleert het.
async function checkAccountServer(user, password) {
  const r = await fetch('http://127.0.0.1:17170/auth/simple/login', {
    method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ username: user, password }),
  }).catch(() => null);
  if (!r) return console.log('Let op: de accountserver is niet bereikbaar; het wachtwoord is niet gecontroleerd.');
  if (!r.ok) throw new Error(`dit is niet het QuitSuite-wachtwoord van ${user} (accountserver: HTTP ${r.status})`);
}

const accountExists = (user) =>
  api.call('GET', `/account/${encodeURIComponent(user)}/salt`).then(() => true, (e) => (e.status === 404 ? false : Promise.reject(e)));

try {
  const oldUser = env.QF_OLD_USER ?? await ask('Huidig eigenaar-account [QuitFind]: ', { fallback: 'QuitFind' });
  const old = await api.login(oldUser, { password: env.QF_OLD_PW ?? await ask(`Wachtwoord van ${oldUser}: `, { hidden: true }) }); // geheimen-check: ok (vraagt het wachtwoord, bevat er geen)
  const items = (await api.getData(old, 'device')).map((it) => decItem(old.keks.device, 'device', old.username, it));
  const settings = items.find((i) => i.kind === 'settings') ?? {};
  console.log(`Gevonden: ${items.filter((i) => i.kind === 'device').length} apparaten en tags${items.some((i) => i.kind === 'settings') ? ', plus instellingen' : ''}.`);

  const newUser = (env.QF_NEW_USER ?? await ask('Nieuw eigenaar-account [quit]: ', { fallback: 'quit' })).toLowerCase();
  if (await accountExists(newUser)) throw new Error(`${newUser} bestaat al op de server; er is niets veranderd`);
  const newPw = env.QF_NEW_PW ?? await ask(`QuitSuite-wachtwoord voor ${newUser}: `, { hidden: true });
  if (!env.QF_NO_LLDAP) await checkAccountServer(newUser, newPw);

  const fresh = await api.register(newUser, newPw, settings.registrationToken ?? '');
  await api.postData(fresh, 'device', items.map((obj) => encItem(fresh.keks.device, 'device', fresh.username, obj)));
  const copied = (await api.getData(fresh, 'device')).map((it) => decItem(fresh.keks.device, 'device', fresh.username, it));
  const key = (i) => `${i.kind}|${i.username ?? ''}|${i.pwk64 ?? ''}|${i.name ?? ''}`;
  if (copied.length !== items.length || !items.every((i) => copied.some((c) => key(c) === key(i)))) {
    throw new Error(`het nieuwe register klopt niet (${copied.length} van ${items.length}); het oude account is niet aangeraakt`);
  }
  console.log(`Klaar: ${newUser} heeft hetzelfde register (${copied.length} items). Het oude account ${oldUser} bestaat nog.`);
  console.log(`Daarna: log op de webpagina in als ${newUser}; koppel de app (tab Kaart) en de desktopapp opnieuw met ${newUser}.`);
  console.log(`Werkt alles, verwijder dan ${oldUser}: log daarmee in op de webpagina → Instellingen → Account verwijderen (je apparaten blijven).`);
} catch (e) {
  console.error('Niet gelukt:', e.message);
  process.exitCode = 1;
}
