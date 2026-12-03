#!/usr/bin/env python3
"""Copy the board with KiKit tab annotations added, for `--tabs annotation`.
Two tabs on each long edge, and two on the host edge at the corners, clear of
J1 (its courtyard runs x 5.5..15.2, the bites stay 0.5 mm off the GND vias).
Arrows point into the board. Run with KiCad's python.
usage: gen/panel_tabs.py src.kicad_pcb dst.kicad_pcb path/to/kikit.pretty"""
import sys
import pcbnew

src, dst, lib = sys.argv[1:4]
X0, Y0 = 100, 100  # board top-left in the source file
WIDTH = '2.5mm'
TABS = [  # (x, y, angle) board-relative mm; 0 = arrow towards +x, 270 = towards +y
    (0, 12, 0), (0, 36, 0),
    (21, 12, 180), (21, 36, 180),
    (2.9, 0, 270), (18.1, 0, 270),
]

b = pcbnew.LoadBoard(src)
for i, (x, y, a) in enumerate(TABS):
    fp = pcbnew.FootprintLoad(lib, 'Tab')
    fp.SetFPID(pcbnew.LIB_ID('kikit', 'Tab'))  # KiKit matches on lib:name
    fp.SetReference(f'KT{i + 1}')
    fp.SetPosition(pcbnew.VECTOR2I(pcbnew.FromMM(X0 + x), pcbnew.FromMM(Y0 + y)))
    fp.SetOrientationDegrees(a)
    for it in fp.GraphicalItems():
        if isinstance(it, pcbnew.PCB_TEXT) and it.GetText().startswith('KIKIT:'):
            it.SetText(f'KIKIT: width: {WIDTH}')
    b.Add(fp)
pcbnew.SaveBoard(dst, b)
