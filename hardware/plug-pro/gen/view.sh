#!/bin/sh
# Render the board to /tmp/plugpro-<side>.png for a quick look. usage: gen/view.sh [layers] [name]
cd "$(dirname "$0")/.."
L="${1:-F.Cu,B.Cu,F.Fab,F.Courtyard,Edge.Cuts}"; N="${2:-top}"
kicad-cli pcb export svg plug-pro.kicad_pcb -o /tmp/plugpro-$N.svg --layers "$L" --mode-single --page-size-mode 2 --exclude-drawing-sheet >/dev/null 2>&1
rsvg-convert -z 14 -b white /tmp/plugpro-$N.svg -o /tmp/plugpro-$N.png && echo /tmp/plugpro-$N.png
