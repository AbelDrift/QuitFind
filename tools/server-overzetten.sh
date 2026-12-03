#!/usr/bin/env bash
# Zet de echte FMD-server over op het QuitFind-image, met back-up en een weg terug.
#   tools/server-overzetten.sh           overzetten (vraagt eerst bevestiging)
#   tools/server-overzetten.sh --bijwerken   later: de nieuwste broncode uitrollen (bouwen, back-up,
#                                            herstarten; mislukt de controle, dan vanzelf terug)
#   tools/server-overzetten.sh --terug   terug naar de laatste back-up (oude image en database)
# Getest op een kopie van de echte database: "nothing to migrate", zelfde accounts (zie NOTES.md).
# FMD_DIR / FMD_PORT / QF_IMAGE / JA=1 bestaan alleen om dit script op een proefserver te testen.
set -euo pipefail
DIR="${FMD_DIR:-$HOME/fmd-server}"
PORT="${FMD_PORT:-8090}"
NEW="${QF_IMAGE:-quitfind-server:dev}"
COMPOSE="$DIR/docker-compose.yml"
dc() { (cd "$DIR" && docker compose "$@"); }
# het totaal ("out of N"): het eerste getal hangt af van wanneer apparaten het laatst gezien zijn
users() { docker exec "$(dc ps -q fmd)" /opt/fmd-server-ctl listusers -r -l 100000 2>/dev/null | grep -o 'out of [0-9]*'; }
healthy() { # zelfde aantal accounts, versie en webpagina
  for _ in $(seq 1 20); do
    [[ "$(curl -s "http://127.0.0.1:$PORT/version" || true)" == 0.17.* ]] && break
    sleep 1
  done
  [[ "$(curl -s -o /dev/null -w '%{http_code}' "http://127.0.0.1:$PORT/")" == 200 && "$(users)" == "$1" ]]
}

terug() {
  local b kept; b="$(ls -d "$DIR"/backup-* 2>/dev/null | tail -1)"
  [[ -n "$b" && -s "$b/db/fmd.sqlite" && -f "$b/docker-compose.yml" ]] || { echo "Geen volledige back-up in $DIR (${b:-geen}): niets veranderd."; exit 1; }
  # na --bijwerken heeft de nieuwe versie dezelfde naam: dan is de bewaarde vorige versie nodig
  if grep -q "image: $NEW" "$b/docker-compose.yml" && ! docker image inspect "${NEW%:*}:vorige" >/dev/null 2>&1; then
    echo "${NEW%:*}:vorige ontbreekt: niets veranderd."; exit 1
  fi
  echo "Terug naar $b …"
  dc stop fmd
  kept="$DIR/fmddata/db-voor-terug-$(date +%Y%m%d-%H%M%S)"
  mv "$DIR/fmddata/db" "$kept" # bewaard, niet gewist: alles wat sinds de back-up is opgeslagen
  cp -a "$b/db" "$DIR/fmddata/db"
  cp "$b/docker-compose.yml" "$COMPOSE"
  if docker image inspect "${NEW%:*}:vorige" >/dev/null 2>&1; then docker tag "${NEW%:*}:vorige" "$NEW"; fi
  dc up -d fmd
  echo "Teruggezet: $(grep -m1 'image:' "$COMPOSE" | xargs). De database van daarvoor staat in $kept"
}

# De nieuwste broncode uitrollen: bouwen als :nieuw, de draaiende versie bewaren als :vorige, wisselen
# en controleren. Mislukt de controle, dan vanzelf terug naar :vorige en de database van vlak ervoor.
bijwerken() {
  local repo="${NEW%:*}" src before b a
  grep -q "image: $NEW" "$COMPOSE" || { echo "De server draait nog niet op $NEW: eerst overzetten."; exit 1; }
  src="$(cd "$(dirname "$0")/../server" && pwd)"
  echo "Nieuwe versie bouwen (een paar minuten)…"
  docker build -q -t "$repo:nieuw" "$src" >/dev/null
  before="$(users)"
  if [[ "${JA:-}" != 1 ]]; then
    read -r -p "De server gaat ±10 s uit en start daarna met de nieuwe versie. Eerst komt er een back-up. Doorgaan? [j/N] " a
    [[ "$a" == j ]] || { echo "Niets gedaan."; exit 0; }
  fi
  docker tag "$(docker inspect -f '{{.Image}}' "$(dc ps -q fmd)")" "$repo:vorige"
  b="$DIR/backup-$(date +%Y%m%d-%H%M%S)"
  dc stop fmd # stilgezet, zodat de database (met WAL) consistent gekopieerd wordt
  # set -e stopt niet bij een fout midden in een &&-reeks: daarom expliciet, en dan niets wisselen
  { mkdir -p "$b" && cp -a "$DIR/fmddata/db" "$b/db" && cp "$COMPOSE" "$b/docker-compose.yml"; } ||
    { rm -rf "$b"; dc start fmd; echo "Back-up mislukt: niets gewisseld, de oude versie draait weer."; exit 1; }
  # shortcut: Ctrl-C tussen stoppen en starten laat de server uit; dan --terug of `docker compose start fmd`
  if docker tag "$repo:nieuw" "$NEW" && dc up -d fmd && healthy "$before"; then
    echo "Klaar: de nieuwe versie draait ($before). Back-up: $b"
    echo "Terug kan altijd met: tools/server-overzetten.sh --terug"
  else
    echo "Controle mislukt (versie, webpagina of aantal accounts): automatisch terug."
    terug
    exit 1
  fi
}

if [[ "${1:-}" == "--terug" ]]; then
  if [[ "${JA:-}" != 1 ]]; then
    read -r -p "Server en database terug naar de laatste back-up? De huidige database wordt bewaard, niet gewist. [j/N] " a
    [[ "$a" == j ]] || { echo "Niets gedaan."; exit 0; }
  fi
  terug; exit 0
fi
if [[ "${1:-}" == "--bijwerken" ]]; then bijwerken; exit 0; fi

docker image inspect "$NEW" >/dev/null 2>&1 || { echo "Bouw eerst het image: cd server && docker build -t $NEW ."; exit 1; }
grep -q "image: $NEW" "$COMPOSE" && { echo "Draait al op $NEW."; exit 0; }
before="$(users)"
echo "Nu: $(grep -m1 'image:' "$COMPOSE" | xargs) — $before"
if [[ "${JA:-}" != 1 ]]; then
  read -r -p "De server gaat ±10 s uit en start daarna als QuitFind. Eerst komt er een back-up. Doorgaan? [j/N] " a
  [[ "$a" == j ]] || { echo "Niets gedaan."; exit 0; }
fi
b="$DIR/backup-$(date +%Y%m%d-%H%M%S)"
dc stop fmd # stilgezet, zodat de database (met WAL) consistent gekopieerd wordt
mkdir -p "$b" && cp -a "$DIR/fmddata/db" "$b/db" && cp "$COMPOSE" "$b/docker-compose.yml"
sed -i "s|^\(\s*image:\s*\).*fmd-server.*$|\1$NEW|" "$COMPOSE"
dc up -d fmd
if healthy "$before"; then
  echo "Klaar: de server draait nu als QuitFind ($before). Back-up: $b"
  echo "Terug kan altijd met: tools/server-overzetten.sh --terug"
else
  echo "Controle mislukt (versie, webpagina of aantal accounts): automatisch terug."
  terug
  exit 1
fi
