#!/usr/bin/env python3
"""Silkscreen. Run with KiCad's python after gen/zones.py.

Front: the footprints' own silk is stripped (the board is too dense for
designators) and replaced with pin-1 dots and the few labels a person needs.
Back: the flashing jig's pogo pads, labelled, and the name.
"""
import os, sys, math
os.chdir(os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
import pcbnew

PCB = 'phone-pro.kicad_pcb'
board = pcbnew.LoadBoard(PCB)
F, B = pcbnew.F_SilkS, pcbnew.B_SilkS
MM = pcbnew.FromMM
V = pcbnew.VECTOR2I_MM

pad = {}
for fp in board.GetFootprints():
    for p in fp.Pads():
        pad[(fp.GetReference(), p.GetNumber())] = (p.GetPosition().x / 1e6, p.GetPosition().y / 1e6)
fps = {fp.GetReference(): fp for fp in board.GetFootprints()}

# ---- strip footprint silk, park designators on the fab layer.
# Field edits first, removals last: pcbnew's bindings go stale after a Remove.
doomed = []
for fp in board.GetFootprints():
    for fld in fp.GetFields():
        if fld.GetLayer() in (F, B):
            fld.SetLayer(pcbnew.F_Fab)
        fld.SetVisible(False)
    for g in fp.GraphicalItems():
        if g.GetLayer() in (F, B):
            doomed.append((fp, g))
for fp, g in doomed:
    g.SetLayer(pcbnew.F_Fab)

def text(s, x, y, layer, size, th=None, angle=0, w_ratio=0.9, italic=False):
    t = pcbnew.PCB_TEXT(board)
    t.SetText(s); t.SetPosition(V(x, y)); t.SetLayer(layer)
    t.SetTextSize(pcbnew.VECTOR2I(MM(size * w_ratio), MM(size)))
    t.SetTextThickness(MM(th if th else max(0.12, size * 0.15)))
    t.SetTextAngle(pcbnew.EDA_ANGLE(angle, pcbnew.DEGREES_T))
    t.SetHorizJustify(pcbnew.GR_TEXT_H_ALIGN_CENTER); t.SetVertJustify(pcbnew.GR_TEXT_V_ALIGN_CENTER)
    t.SetItalic(italic)
    if layer == B: t.SetMirrored(True)
    board.Add(t)

def seg(a, b, layer, w):
    s = pcbnew.PCB_SHAPE(board); s.SetShape(pcbnew.SHAPE_T_SEGMENT)
    s.SetStart(V(*a)); s.SetEnd(V(*b)); s.SetLayer(layer); s.SetWidth(MM(w)); board.Add(s)

def dot(x, y, r, layer):
    s = pcbnew.PCB_SHAPE(board); s.SetShape(pcbnew.SHAPE_T_CIRCLE)
    s.SetStart(V(x, y)); s.SetEnd(V(x + r, y)); s.SetFilled(True); s.SetLayer(layer); s.SetWidth(0); board.Add(s)

# ======================================================================= back
LBL = {'TP3': '5v', 'TP7': '3v3', 'TP8': 'gnd', 'TP9': 'clk', 'TP10': 'dio', 'TP24': 'tx', 'TP25': 'rx',
       'TP26': 'boot', 'TP27': 'en', 'TP4': 'tvb', 'TP5': 'pvb', 'TP6': 'cvb', 'TP20': 'cc1', 'TP21': 'cc2',
       'TP22': 's1', 'TP23': 's2', 'TP28': 'pcc'}
for ref, s in LBL.items():
    x, y = pad[(ref, '1')]; text(s, x, y + 1.05, B, 0.8, w_ratio=0.7)
text('restorekit', 119.5, 124.0, B, 2.6, th=0.42, angle=90)
text('phone pro', 122.7, 124.0, B, 1.2, th=0.2, angle=90)
text('restorekit.org', 107.6, 131.0, B, 0.85)
text('PHONE', 106.0, 108.6, B, 1.1, th=0.22)
text('MAC', 106.75, 142.2, B, 1.1, th=0.22)
text('CHARGER', 118.25, 142.2, B, 1.0, th=0.2, w_ratio=0.8)

# ====================================================================== front
boxes = []
for fp in board.GetFootprints():
    for p in fp.Pads():
        bb = p.GetBoundingBox()
        boxes.append((bb.GetLeft() / 1e6, bb.GetTop() / 1e6, bb.GetRight() / 1e6, bb.GetBottom() / 1e6))
def clear(x, y, r):
    for x0, y0, x1, y1 in boxes:
        if math.hypot(max(x0 - x, 0, x - x1), max(y0 - y, 0, y - y1)) < r + 0.12: return False
    return True
# pin-1 dots: off the end of the pin-1 row if there's room, else the nearest clear spot
for ref in ('U1', 'U2', 'U5', 'U6', 'U7', 'U8', 'U9'):
    (x1, y1), (x2, y2) = pad[(ref, '1')], pad[(ref, '2')]
    a0 = math.atan2(y1 - y2, x1 - x2)
    for d in (0.55, 0.7, 0.85):
        spot = next(((x1 + d * math.cos(a0 + k * math.pi / 8), y1 + d * math.sin(a0 + k * math.pi / 8))
                     for k in (0, 1, -1, 2, -2, 3, -3, 4, -4) if clear(x1 + d * math.cos(a0 + k * math.pi / 8),
                                                                     y1 + d * math.sin(a0 + k * math.pi / 8), 0.15)), None)
        if spot: dot(*spot, 0.15, F); break
    else: print('no room for a pin-1 dot on', ref)
for ref in ('D10', 'D11'):
    (x1, y1), (x2, y2) = pad[(ref, '1')], pad[(ref, '2')]
    l = math.hypot(x1 - x2, y1 - y2)
    dot(x1 + (x1 - x2) / l * 0.45, y1 + (y1 - y2) / l * 0.45, 0.15, F)
for ref in ('D1', 'D2'):
    x, y = pad[(ref, '2')]; ax, ay = pad[(ref, '1')]
    ux, uy = (x - ax), (y - ay); l = math.hypot(ux, uy); ux, uy = ux / l, uy / l
    cx_, cy_ = x + ux * 0.7, y + uy * 0.7
    seg((cx_ - uy * 0.4, cy_ + ux * 0.4), (cx_ + uy * 0.4, cy_ - ux * 0.4), F, 0.15)
text('boot', 120.6, 121.4, F, 0.8)

pcbnew.SaveBoard(PCB, board)
import runpy
runpy.run_path(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'project.py'))['write_pro']()
print('silk done')
sys.stdout.flush(); os._exit(0)
