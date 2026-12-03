#!/usr/bin/env bash
# Reservekopie van de QuitFind-releasesleutel (~/ontwikkeling/quitfind-sleutel), versleuteld met een
# wachtwoordzin die je zelf kiest. Zonder die sleutel kun je QuitFind op je telefoon nooit meer bijwerken
# (alleen verwijderen en opnieuw installeren). Zet de kopie op een USB-stick of in je eigen cloud en
# bewaar de wachtwoordzin ergens anders, bijvoorbeeld in je wachtwoordbeheerder.
#   android/sleutel-backup.sh <map>        bijv. android/sleutel-backup.sh /media/$USER/MIJNSTICK
# Terugzetten: gpg -d <bestand> | tar -x -C ~/ontwikkeling
set -euo pipefail
src="${QF_SLEUTEL_DIR:-$HOME/ontwikkeling/quitfind-sleutel}"
dest="${1:-}"
if [[ -z "$dest" || ! -d "$dest" ]]; then
  echo "Geef de map van je USB-stick op. Aangesloten:"
  ls -d "/media/$USER"/*/ 2>/dev/null || echo "  (niets; steek de stick in en open hem één keer in Dolphin)"
  exit 1
fi
[[ -f "$src/quitfind-release.jks" ]] || { echo "Geen sleutel gevonden in $src"; exit 1; }
out="${dest%/}/quitfind-sleutel-$(date +%Y%m%d).tar.gpg"
[[ ! -e "$out" ]] || { echo "Bestaat al: $out"; exit 1; }
echo "Kies een wachtwoordzin (je typt hem twee keer). Bewaar hem niet op dezelfde stick."
tar -C "$(dirname "$src")" -c "$(basename "$src")" | gpg --symmetric --cipher-algo AES256 --output "$out"
echo "Controle: de kopie wordt geopend (typ de wachtwoordzin nog eens als erom gevraagd wordt)."
gpg --decrypt --quiet "$out" | tar -t | grep -q 'quitfind-release.jks$' || { echo "Controle mislukt: $out is niet bruikbaar"; exit 1; }
sync
echo "Klaar en gecontroleerd: $out"
