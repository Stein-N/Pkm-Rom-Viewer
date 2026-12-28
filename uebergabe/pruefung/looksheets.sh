#!/bin/bash
# looksheets.sh <probe.exe> <out>: overviews of maps and battle grounds, colors of all materials (X, then AS)
p=$1; o=$2; mkdir -p "$o"
for g in x:"Pokemon X" as:"Alpha Sapphire"; do
  rom=$(ls "${GAMES:-/e/PkmViewer/Games}"/3ds/*"${g#*:}"*.cci); n=${g%%:*}
  mkdir -p "$o/$n"; "$p" model-sheets "$rom" "$o/$n" "Karten;24;170;10" "Kampfhintergr;5;170;8" 2>&1 | tail -2
  "$p" looks "$rom" > "$o/$n.looks" 2>/dev/null
done
