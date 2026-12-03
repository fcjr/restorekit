#!/usr/bin/env python3
"""Silkscreen. Run with KiCad's python after gen/zones.py. Re-runnable: it
clears the board's own silk first.

Front: the footprints' own silk is stripped (the board is too dense for
designators) and replaced with pin-1 dots, cathode bars and the few labels a
person needs. Back: the flashing jig's pogo pads, and the artwork. A flatline
leaves the phone plug, beats its way down past the pads and runs through the
restorekit mark into the Mac's port.
"""
import os, sys, math
os.chdir(os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
import pcbnew

PCB = 'phone-pro.kicad_pcb'
board = pcbnew.LoadBoard(PCB)
F, B = pcbnew.F_SilkS, pcbnew.B_SilkS
MM = pcbnew.FromMM
V = pcbnew.VECTOR2I_MM
X0, Y0, X1, Y1 = 100.0, 106.0, 125.0, 153.0

pad = {}
for fp in board.GetFootprints():
    for p in fp.Pads():
        pad[(fp.GetReference(), p.GetNumber())] = (p.GetPosition().x / 1e6, p.GetPosition().y / 1e6)
fps = {fp.GetReference(): fp for fp in board.GetFootprints()}

# where a mark can go: clear of copper that's left bare, of the board edge and
# (so it's still visible once the board is built) of every other part's body
front = [fp for fp in board.GetFootprints() if not fp.IsFlipped()]
bare = []
for fp in front:
    for p in fp.Pads():
        if p.IsOnLayer(pcbnew.F_Mask):
            bb = p.GetBoundingBox(); bare.append((bb.GetLeft() / 1e6, bb.GetTop() / 1e6, bb.GetRight() / 1e6, bb.GetBottom() / 1e6))
def crt(fp):
    bb = fp.GetCourtyard(pcbnew.F_CrtYd).BBox()
    return (bb.GetLeft() / 1e6, bb.GetTop() / 1e6, bb.GetRight() / 1e6, bb.GetBottom() / 1e6)
bodies = {fp.GetReference(): crt(fp) for fp in front}

# ---- strip footprint silk, park designators on the fab layer.
# Field edits first, removals last: pcbnew's bindings go stale after a Remove.
for fp in board.GetFootprints():
    for fld in fp.GetFields():
        if fld.GetLayer() in (F, B):
            fld.SetLayer(pcbnew.F_Fab)
        fld.SetVisible(False)
    for g in fp.GraphicalItems():
        if g.GetLayer() in (F, B):
            g.SetLayer(pcbnew.F_Fab)
for d in [d for d in board.GetDrawings() if d.GetLayer() in (F, B)]:
    board.Remove(d)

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

def poly(pts, layer, w):
    for a, b in zip(pts, pts[1:]): seg(a, b, layer, w)

def arc(start, mid, end, layer, w):
    s = pcbnew.PCB_SHAPE(board); s.SetShape(pcbnew.SHAPE_T_ARC)
    s.SetArcGeometry(V(*start), V(*mid), V(*end)); s.SetLayer(layer); s.SetWidth(MM(w)); board.Add(s)

def dot(x, y, r, layer):
    s = pcbnew.PCB_SHAPE(board); s.SetShape(pcbnew.SHAPE_T_CIRCLE)
    s.SetStart(V(x, y)); s.SetEnd(V(x + r, y)); s.SetFilled(True); s.SetLayer(layer); s.SetWidth(0); board.Add(s)

def rrect(cx, cy, w, h, r, layer, lw, gap=0):
    """Rounded square; gap > 0 breaks the top and bottom sides at cx for a line to pass."""
    x0, x1, y0, y1 = cx - w / 2, cx + w / 2, cy - h / 2, cy + h / 2; k = r * (1 - math.sqrt(0.5))
    for y in (y0, y1):
        if gap: seg((x0 + r, y), (cx - gap, y), layer, lw); seg((cx + gap, y), (x1 - r, y), layer, lw)
        else: seg((x0 + r, y), (x1 - r, y), layer, lw)
    seg((x1, y0 + r), (x1, y1 - r), layer, lw); seg((x0, y1 - r), (x0, y0 + r), layer, lw)
    arc((x1 - r, y0), (x1 - k, y0 + k), (x1, y0 + r), layer, lw); arc((x1, y1 - r), (x1 - k, y1 - k), (x1 - r, y1), layer, lw)
    arc((x0 + r, y1), (x0 + k, y1 - k), (x0, y1 - r), layer, lw); arc((x0, y0 + r), (x0 + k, y0 + k), (x0 + r, y0), layer, lw)

def beat(bx, yc, a, sx=1):
    """One heartbeat along +y on baseline x=bx; spikes go +x (sx=-1 flips)."""
    f = lambda dx, dy: (bx + sx * dx * a, yc + dy)
    return [f(0, -1.9), f(0.12, -1.5), f(0, -1.1), f(0, -0.7), f(-0.18, -0.5), f(1.0, -0.1),
            f(-0.45, 0.35), f(0, 0.6), f(0, 1.0), f(0.22, 1.5), f(0, 2.0)]

# ======================================================================= back
# (seen from the back, so +x is on the left)
BX, MX = 114.3, 112.5                 # the line past the pogo pads, the mark between the ports
MARK_Y, MARK = 135.3, 8.2
line = [(BX, 111.7)] + beat(BX, 114.0, 0.9) + beat(BX, 121.6, 2.0) + [(BX, 128.2), (MX, 130.0)]
line += beat(MX, MARK_Y, 3.3) + [(MX, 140.5)]
poly(line, B, 0.32)
dot(BX, 111.7, 0.32, B); dot(MX, 140.5, 0.32, B)
rrect(MX, MARK_Y, MARK, MARK, 1.6, B, 0.38, gap=0.9)
text('restorekit', 122.0, 124.0, B, 3.1, th=0.5, angle=90)
text('phone pro', 119.6, 112.6, B, 1.15, th=0.2)
text('liberate your mac', 118.0, 122.3, B, 1.0, angle=270, italic=True)
text('restorekit.org', MX, 141.75, B, 0.85)
text('PHONE', 112.5, 109.0, B, 1.4, th=0.26)
text('the one that works', 112.5, 110.55, B, 0.8, w_ratio=0.75)
text('the one that', 104.8, 138.2, B, 0.8, w_ratio=0.66)
text('doesn\'t', 104.8, 139.25, B, 0.8, w_ratio=0.85)
text('MAC', 104.8, 141.3, B, 1.3, th=0.26)
text('optional', 120.2, 139.25, B, 0.8, w_ratio=0.75)
text('CHARGER', 120.2, 141.3, B, 1.1, th=0.22, w_ratio=0.8)
text('LEFTSHIFT', 101.1, 110.6, B, 0.8, angle=90, w_ratio=0.85)
text('<< LOGICAL', 102.4, 110.6, B, 0.8, angle=90, w_ratio=0.85)
# the jig's pogo pads
LBL = {'TP3': '5v', 'TP7': '3v3', 'TP8': 'gnd', 'TP9': 'clk', 'TP10': 'dio', 'TP24': 'tx', 'TP25': 'rx',
       'TP26': 'boot', 'TP27': 'en', 'TP4': 'tvb', 'TP5': 'pvb', 'TP6': 'cvb', 'TP20': 'cc1', 'TP21': 'cc2',
       'TP22': 's1', 'TP23': 's2', 'TP28': 'pcc'}
for ref, s in LBL.items():
    x, y = pad[(ref, '1')]; text(s, x, y + 1.05, B, 0.8, w_ratio=0.7)

# ====================================================================== front
def dist(x, y, b):
    x0, y0, x1, y1 = b
    return math.hypot(max(x0 - x, 0, x - x1), max(y0 - y, 0, y - y1))
def clear(x, y, r, own=None):
    if not (X0 + 0.4 + r < x < X1 - 0.4 - r and Y0 + 0.4 + r < y < Y1 - 0.4 - r): return False
    if any(dist(x, y, b) < r + 0.12 for b in bare): return False
    return all(dist(x, y, b) > r - 0.05 for ref, b in bodies.items() if ref != own)

def pin1_dot(ref, r=0.18):
    """Just outside the part's courtyard, as close to pin 1 as there's room."""
    px, py = pad[(ref, '1')]; x0, y0, x1, y1 = bodies[ref]
    o = r + 0.02; x0, y0, x1, y1 = x0 - o, y0 - o, x1 + o, y1 + o
    ring = []
    n = 200
    for k in range(n):
        t = k / n
        ring += [(x0 + (x1 - x0) * t, y0), (x1, y0 + (y1 - y0) * t), (x1 - (x1 - x0) * t, y1), (x0, y1 - (y1 - y0) * t)]
    for x, y in sorted(ring, key=lambda q: math.hypot(q[0] - px, q[1] - py)):
        if clear(x, y, r, own=ref):
            dot(x, y, r, F); return
    print('no room for a pin-1 dot on', ref)

for ref in ('U1', 'U2', 'U5', 'U6', 'U7', 'U8', 'U9', 'Y1'):
    pin1_dot(ref)
# ESD arrays: dot just past pin 1, in line with the pin row
for ref in ('D10', 'D11'):
    (x1, y1), (x2, y2) = pad[(ref, '1')], pad[(ref, '2')]
    l = math.hypot(x1 - x2, y1 - y2)
    dot(x1 + (x1 - x2) / l * 0.45, y1 + (y1 - y2) / l * 0.45, 0.15, F)
# cathode bars just past the cathode pad: LEDs (pad 2) and the Schottkys (pad 1)
for ref, k, a, d, h in (('D1', '2', '1', 0.7, 0.4), ('D2', '2', '1', 0.7, 0.4), ('D3', '1', '2', 0.85, 0.75), ('D4', '1', '2', 0.85, 0.75)):
    (x, y), (ax, ay) = pad[(ref, k)], pad[(ref, a)]
    ux, uy = (x - ax), (y - ay); l = math.hypot(ux, uy); ux, uy = ux / l, uy / l
    cx_, cy_ = x + ux * d, y + uy * d
    seg((cx_ - uy * h, cy_ + ux * h), (cx_ + uy * h, cy_ - ux * h), F, 0.15)
text('boot', 120.3, 126.0, F, 0.8)
text('pwr', 122.75, 110.8, F, 0.8, angle=270, w_ratio=0.8)
text('act', 123.9, 122.85, F, 0.8, angle=270, w_ratio=0.8)
text('mac', 101.15, 149.2, F, 0.8, angle=90, w_ratio=0.8)
text('charger', 123.85, 149.2, F, 0.8, angle=270, w_ratio=0.75)
# top-right corner: the mark, small
mx, my, ms = 119.3, 108.35, 2.6
rrect(mx, my, ms, ms, 0.7, F, 0.2)
poly([(mx - 1.95, my), (mx - 1.0, my), (mx - 0.62, my - 0.85), (mx, my + 0.9), (mx + 0.5, my), (mx + 1.95, my)], F, 0.2)
text('restorekit', mx, 110.45, F, 0.8, th=0.14, w_ratio=0.78)
text('phone pro', mx, 111.55, F, 0.8, w_ratio=0.78)

pcbnew.SaveBoard(PCB, board)
import runpy
runpy.run_path(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'project.py'))['write_pro']()
print('silk done')
sys.stdout.flush(); os._exit(0)
