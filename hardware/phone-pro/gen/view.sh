#!/bin/sh
# Render the board to /tmp/phonepro-{top,bot}.png for placement/routing review.
cd "$(dirname "$0")/.."
kicad-cli pcb export svg --mode-single --fit-page-to-board --exclude-drawing-sheet \
  --layers Edge.Cuts,F.Cu,F.Courtyard,F.Fab,User.Drawings -o /tmp/phonepro-top.svg phone-pro.kicad_pcb >/dev/null 2>&1
kicad-cli pcb export svg --mode-single --fit-page-to-board --exclude-drawing-sheet \
  --layers Edge.Cuts,B.Cu,In2.Cu,B.Courtyard,B.Fab -o /tmp/phonepro-bot.svg phone-pro.kicad_pcb >/dev/null 2>&1
for s in top bot; do rsvg-convert -z 12 -b white /tmp/phonepro-$s.svg -o /tmp/phonepro-$s.png; done
echo /tmp/phonepro-top.png /tmp/phonepro-bot.png
