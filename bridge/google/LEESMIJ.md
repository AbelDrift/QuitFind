# Google-brug A (optioneel, standaard uit)

Hiermee komen de locaties van je **Google Find Hub-tags** (zoals Fresh 'n Rebel) in QuitFind, ook als
geen van je eigen apparaten in de buurt was: Google's netwerk van telefoons vindt ze, de brug haalt het
resultaat op. QuitFind zelf bevat **geen Google-code**; dat doet een apart open-sourceproject.

> Status (4 dec 2026): draait en getest met drie Fresh 'n Rebel-tags (locaties via Google, ±100 m).
> De image staat vast op commit `159f4a8` van GoogleFindMyToolsWebUi; die code is nagelezen: hij praat
> alleen met Google, met de downloadplek van Chrome (eenmalige login) en met je eigen doorstuuradressen.

## Hoe het werkt
```
Google Find Hub ──► gfmt (container, netwerk "brug") ──OsmAnd + sleutel──► adapter ──► QuitFind-server
                    web-UI alleen op 127.0.0.1:4321        172.31.250.1:5055        127.0.0.1:8090
```
- De Google-brug is [GoogleFindMyToolsWebUi](https://github.com/P6g9YHK6/GoogleFindMyToolsWebUi)
  (GPL-3.0), een afgeleide van GoogleFindMyTools. Het doet zich bij Google voor als de Find Hub-app.
- De adapter (`ingest.mjs`) draait in het netwerk van de pc, omdat de server alleen op 127.0.0.1 luistert.
  Zelf luistert hij alleen op het adres van netwerk "brug": de Google-brug kan erbij, het LAN niet.
- De adapter accepteert alleen meldingen met de juiste sleutel, voor tags die in je register staan, en
  alleen als op de webpagina **"Google-brug: A, via de server"** gekozen is.

## Risico's (lees dit eerst)
- **Account:** dit is geen officiële toegang. Google kan tokens intrekken of het account blokkeren.
  Een reserve-Google-account waarmee je de tags deelt is veiliger dan je hoofdaccount.
- **Piepen:** gebruikers melden dat tags soms piepen bij opvragen. Houd het aantal opvragingen laag
  (hier: elke tag eens per kwartier, hooguit 6 Google-verzoeken per minuut).
- **Onderhoud:** als Google iets verandert, werkt de brug tijdelijk niet tot het project is bijgewerkt.
  QuitFind blijft gewoon werken.

## Stappen
1. **Geheimen** (buiten git, `umask 077`):
   - `geheim/adapter-sleutel`: `openssl rand -base64 32`;
   - `geheim/eigenaar-pwk64`: de opgeslagen sleutel van je eigenaar-account (bv. uit
     `~/.config/open-find/devices.json` van de desktopapp);
   - `geheim/gfmt.env`: `HTTP_USER`/`HTTP_PASSWORD` (web-UI), `SECRETS_ENCRYPTION_KEY`, `TZ`,
     `EID_UPLOAD=off` (als een Android-telefoon met Google de codes van de tags al uploadt),
     `QUERY_THROTTLE_MAX=6`, `DEFAULT_POLL_INTERVAL_S=900`;
   - `.env`: `QF_OWNER=<eigenaar-account>`.
2. **Starten:** `docker compose up -d`, open `http://127.0.0.1:4321` → **Config** → **Sign in with
   Google**. Twee stappen: inloggen, daarna de versleuteling bevestigen (schermvergrendeling van je
   Android-telefoon). Chrome gebruikt daarbij tijdelijk ±1 GB.
   *Bekend probleem (commit 159f4a8):* de brug pakt Chrome uit zonder uitvoerrecht voor
   `chrome_crashpad_handler`, waardoor Chrome crasht ("cannot connect to chrome"). Oplossing:
   `docker exec google-gfmt-1 chmod 755 /run/gfmt-browser/chrome-linux64/chrome_crashpad_handler`
   en opnieuw **Sign in with Google**. Na een geslaagde login is Chrome niet meer nodig.
3. **Tags ophalen** (sleutel en koppelmoment, alleen in `geheim/`):
   `(umask 077; docker exec -i google-gfmt-1 sh -c 'cd /app && python3 -' < tags-uit-brug.py > geheim/tags.json)`
4. **Tags in je register:** `node tags-naar-register.mjs` (per tag een account `t-…` van soort FMDN;
   tags die er al staan worden overgeslagen, dus veilig om opnieuw te draaien).
5. **Doorsturen:** `python3 doorsturen-instellen.py` (per tag elk kwartier naar de adapter).
6. **Aanzetten:** webpagina → **Instellingen** → **Google-brug** → **A: via de server**.

Nieuwe tag in Find Hub? Herhaal stap 3–5.

## Optie B (reservetelefoon)
Voorbereid in de instellingen, maar nog niet gebouwd: de onderzochte manieren (meldingen of het scherm
van de Find Hub-app uitlezen) zijn breekbaar. Optie A is aanbevolen.
