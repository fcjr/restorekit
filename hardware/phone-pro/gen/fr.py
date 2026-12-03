#!/usr/bin/env python3
"""Freerouting in and out (KiCad python), driven by gen/fr.sh.
export: Specctra DSN with In1 as a GND plane and gen/route.py's wiring protected.
import: add the session's new wires and vias, leave existing copper alone.
usage: fr.py export /tmp/x.dsn | fr.py import /tmp/x.ses"""
import os, re, sys
os.chdir(os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
import pcbnew

PCB = 'phone-pro.kicad_pcb'
X0, Y0, X1, Y1 = 100.0, 106.0, 125.0, 153.0
board = pcbnew.LoadBoard(PCB)
nets = {str(k): v for k, v in board.GetNetsByName().items()}

if sys.argv[1] == 'export':
    z = pcbnew.ZONE(board)
    z.AddPolygon(pcbnew.VECTOR_VECTOR2I([pcbnew.VECTOR2I_MM(x, y) for x, y in
                                         ((X0, Y0), (X1, Y0), (X1, Y1), (X0, Y1))]))
    z.SetLayer(pcbnew.In1_Cu); z.SetNet(nets['GND']); board.Add(z)
    dsn = sys.argv[2]
    pcbnew.ExportSpecctraDSN(board, dsn)
    s = open(dsn).read()
    l1 = board.GetLayerName(pcbnew.In1_Cu)
    s = re.sub(r'\(layer %s\s*\(type signal\)' % re.escape(l1), '(layer %s (type power)' % l1, s)
    s = s.replace('(via "Via[0-3]_450:200_um" "Via[0-3]_600:300_um")', '(via "Via[0-3]_450:200_um")')
    s = s.replace('(type route)', '(type protect)')
    # keep Freerouting off the board edge (it has no edge clearance of its own):
    # thin strips down the sides and along the top, everything below the
    # receptacle pads
    ko = [(X0, Y0, X1, Y0 + 0.28), (X0, Y0, X0 + 0.3, Y1), (X1 - 0.3, Y0, X1, Y1), (X0, 145.25, X1, Y1)]
    ks = ''.join('    (keepout "" (rect %s %d %d %d %d))\n' % (l, x0 * 1000, -y1 * 1000, x1 * 1000, -y0 * 1000)
                 for x0, y0, x1, y1 in ko for l in ('F.Cu', 'In2', 'B.Cu'))
    # no F.Cu wiring under the BL616 module
    # (split around the BL_BOOT stub)
    for x0, y0, x1, y1 in ((102.95, 115.45, 113.05, 117.2), (102.95, 120.0, 113.05, 125.55),
                           (102.95, 117.2, 105.9, 120.0), (107.8, 117.2, 113.05, 120.0)):
        ks += '    (keepout "" (rect F.Cu %d %d %d %d))\n' % (x0 * 1000, -y1 * 1000, x1 * 1000, -y0 * 1000)
    s = s.replace('    (via "Via[0-3]_450:200_um")', ks + '    (via "Via[0-3]_450:200_um")', 1)
    open(dsn, 'w').write(s)
    print('dsn written')
    sys.stdout.flush(); os._exit(0)

# import: add Freerouting's new wires and vias, leave existing copper alone
def key(layer, a, b):
    p = (round(a[0] * 100), round(a[1] * 100)); q = (round(b[0] * 100), round(b[1] * 100))
    return (layer, min(p, q), max(p, q))
have_t, have_v = set(), set()
for t in board.GetTracks():
    if t.Type() == pcbnew.PCB_VIA_T:
        pp = t.GetPosition(); have_v.add((round(pp.x / 1e4), round(pp.y / 1e4)))
    else:
        a, b = t.GetStart(), t.GetEnd()
        have_t.add(key(t.GetLayer(), (a.x / 1e6, a.y / 1e6), (b.x / 1e6, b.y / 1e6)))
LAYER = {'F.Cu': pcbnew.F_Cu, 'GND1': pcbnew.In1_Cu, 'In1.Cu': pcbnew.In1_Cu, 'In2.Cu': pcbnew.In2_Cu, 'In2': pcbnew.In2_Cu, 'B.Cu': pcbnew.B_Cu}

def blocks(s, tag):
    out = []
    for mm in re.finditer(r'\(%s[\s("]' % tag, s):
        depth = 0; j = mm.start()
        while True:
            c = s[j]
            if c == '(': depth += 1
            elif c == ')':
                depth -= 1
                if depth == 0: break
            j += 1
        out.append(s[mm.start():j + 1])
    return out

src = open(sys.argv[2]).read()
body = src[src.find('(network_out'):]
at = av = 0
for nb in blocks(body, 'net'):
    mm = re.match(r'\(net\s+(?:"([^"]+)"|(\S+))', nb)
    name = mm.group(1) or mm.group(2)
    net = nets[name]
    for wb in blocks(nb, 'wire'):
        w = re.search(r'\(path\s+(\S+)\s+(\d+)\s+([\s\d.-]+)\)', wb)
        if not w: continue
        layer, width, c = w.group(1).strip('"'), int(w.group(2)), w.group(3).split()
        pts = [(float(c[k]) / 1e4, -float(c[k + 1]) / 1e4) for k in range(0, len(c), 2)]
        for a, b in zip(pts, pts[1:]):
            if a == b or key(LAYER[layer], a, b) in have_t: continue
            t = pcbnew.PCB_TRACK(board)
            t.SetStart(pcbnew.VECTOR2I_MM(*a)); t.SetEnd(pcbnew.VECTOR2I_MM(*b))
            t.SetLayer(LAYER[layer]); t.SetWidth(pcbnew.FromMM(width / 1e4)); t.SetNet(net)
            board.Add(t); at += 1
    for vm in re.finditer(r'\(via\s+"?Via\[[^"]*?_(\d+):(\d+)_um"?\s+(-?[\d.]+)\s+(-?[\d.]+)', nb):
        d, drill = int(vm.group(1)) / 1000, int(vm.group(2)) / 1000
        x, y = float(vm.group(3)) / 1e4, -float(vm.group(4)) / 1e4
        if (round(x * 100), round(y * 100)) in have_v: continue
        v = pcbnew.PCB_VIA(board)
        v.SetPosition(pcbnew.VECTOR2I_MM(x, y)); v.SetWidth(pcbnew.FromMM(d)); v.SetDrill(pcbnew.FromMM(drill))
        v.SetViaType(pcbnew.VIATYPE_THROUGH); v.SetNet(net); board.Add(v); av += 1
pcbnew.SaveBoard(PCB, board)
import runpy
runpy.run_path(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'project.py'))['write_pro']()
print(f'added {at} tracks, {av} vias')
sys.stdout.flush(); os._exit(0)
