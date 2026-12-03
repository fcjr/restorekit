#!/bin/sh
# DRC summary: counts by type, then the first few of each error. usage: gen/drc.sh [n]
cd "$(dirname "$0")/.."
kicad-cli pcb drc plug-pro.kicad_pcb -o /tmp/plugpro-drc.rpt --severity-all >/dev/null 2>&1
grep -E "^\[" /tmp/plugpro-drc.rpt | sed -E 's/\]:.*//; s/^\[//' | sort | uniq -c | sort -rn
grep -cE "^\[unconnected_items" /tmp/plugpro-drc.rpt
