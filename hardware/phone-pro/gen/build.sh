#!/bin/sh
# Full regen: schematic -> netlist check -> placement -> routing -> pours -> silk -> DRC summary.
set -e
cd "$(dirname "$0")/.."
KPY=/Applications/KiCad/KiCad.app/Contents/Frameworks/Python.framework/Versions/Current/bin/python3
python3 gen/board.py | tail -1
kicad-cli sch export netlist --format kicadsexpr phone-pro.kicad_sch -o /tmp/phonepro.net >/dev/null
python3 gen/netcheck.py /tmp/phonepro.net | tail -1
for s in pcb route; do $KPY -u gen/$s.py 2>&1 | grep -v traits | tail -1; done
gen/fr.sh
for s in zones silk; do $KPY -u gen/$s.py 2>&1 | grep -v traits | tail -1; done
gen/drc.sh | head -8
