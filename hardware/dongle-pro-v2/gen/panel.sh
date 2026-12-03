#!/bin/sh
# Two panels for JLCPCB assembly. The receptacles overhang the top and bottom
# edges, so rails only go left and right and mouse bites never sit in front of
# a receptacle.
#   panel/      3-up, 81 x 48 mm, for small runs.
#   panel-2x6/  12-up, 150 x 101 mm, for volume: rows face host to host, tied
#               by tabs at the host-end corners (gen/panel_tabs.py).
# Needs KiKit:
#   KPY -m venv --system-site-packages ~/.local/share/kikit-venv && ~/.local/share/kikit-venv/bin/pip install kikit
set -e
cd "$(dirname "$0")/.."
K="${KIKIT:-$HOME/.local/share/kikit-venv/bin/kikit}"
KPY="${KPY:-/Applications/KiCad/KiCad.app/Contents/Frameworks/Python.framework/Versions/Current/bin/python3}"
KIKIT_LIB="$("$(dirname "$K")/python" -c 'import kikit, os; print(os.path.join(os.path.dirname(kikit.__file__), "resources", "kikit.pretty"))')"

# panelize <src board> <out dir> <out name> <layout> <tabs>
panelize() {
 mkdir -p "$2"
 $K panelize \
  --layout "$4" \
  --tabs "$5" \
  --cuts 'mousebites; drill: 0.5mm; spacing: 0.8mm; offset: 0mm; prolong: 0.5mm' \
  --framing 'railslr; width: 5mm; space: 2mm' \
  --tooling '3hole; hoffset: 2.5mm; voffset: 3mm; size: 1.5mm' \
  --fiducials '3fid; hoffset: 3.85mm; voffset: 7mm; coppersize: 1mm; opening: 2mm' \
  --post 'millradius: 1mm; refillzones: true' \
  "$1" "$2/$3.kicad_pcb" 2>&1 | grep -iE "error|warn" || true
 rm -rf "$2/mfg-jlcpcb"
 $K fab jlcpcb --assembly --schematic dongle-pro-v2.kicad_sch --field LCSC --no-drc \
  "$2/$3.kicad_pcb" "$2/mfg-jlcpcb" 2>&1 | grep -iE "error|warn" || true
 python3 gen/panel_ids.py "$2/mfg-jlcpcb"
 kicad-cli pcb drc "$2/$3.kicad_pcb" -o "/tmp/$3-drc.rpt" --severity-error | head -2
 rm -f "$2"/*.lck "$2"/*.kicad_prl "$2"/~*.lck 2>/dev/null || true
}

panelize dongle-pro-v2.kicad_pcb panel dongle-pro-v2-panel \
 'grid; rows: 1; cols: 3; space: 2mm' \
 'fixed; hcount: 2; vcount: 0; width: 3mm'

# Tabbed copy sits next to the original so KiKit picks up the same project rules.
cp dongle-pro-v2.kicad_pro panel-tabs.kicad_pro
"$KPY" gen/panel_tabs.py dongle-pro-v2.kicad_pcb panel-tabs.kicad_pcb "$KIKIT_LIB" 2>&1 | grep -v wxApp || true
panelize panel-tabs.kicad_pcb panel-2x6 dongle-pro-v2-panel-2x6 \
 'grid; rows: 2; cols: 6; hspace: 2mm; vspace: 5mm; rotation: 180deg; alternation: rows' \
 annotation
rm -f panel-tabs.kicad_pcb panel-tabs.kicad_pro panel-tabs.kicad_prl
