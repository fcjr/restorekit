#!/usr/bin/env python3
"""Hand-route the parts of phone-pro.kicad_pcb that matter: the three USB 2.0
high-speed pairs, the connector fields and the phone charge path. Freerouting
does the rest (gen/fr.sh). Run after gen/pcb.py with KiCad's python.
Idempotent: strips every track and via first.

Everything here is straight or 45 degree, no arcs, so Freerouting can take it
as protected wiring.
"""
import os, sys
HERE = os.path.dirname(os.path.abspath(__file__))
os.chdir(os.path.join(HERE, '..'))
sys.path.insert(0, HERE)
from rl import Router
R = Router('phone-pro.kicad_pcb')
P, T, V = R.P, R.track, R.via
W, WD, GD = 0.15, 0.16, 0.19       # 0.16/0.19 coupled on F.Cu over In1 is ~90 ohm
WH = 0.5                           # phone charge path

# ---------------------------------------------------------------- phone plug
# A row on F.Cu. D+/D- drop straight into the TVS array's flow-through
# channels; CC jogs half a pitch west past the array's ground pin.
T('PHONE_D_P', 'F', ['J1.A6', 'D10.2', 'D10.9'], 0.2, r=0)
T('PHONE_D_N', 'F', ['J1.A7', 'D10.1', 'D10.10'], 0.2, r=0)
T('PHONE_CC', 'F', ['J1.A5', (111.75, 107.9), (111.25, 108.4), 'D10.4', 'D10.7'], W, r=0)

# phone pair: east of the module, down the free corridor, west under the
# module's bottom pads into hub DS1 (north pins)
R.pair('PHONE_D_N', 'PHONE_D_P', 'F',
       [(112.5, 110.4), (112.5, 110.6), (116.3, 114.4), (116.3, 127.4), (115.8, 127.9),
        (108.75, 127.9), (108.35, 128.3), (108.35, 128.4)], w=WD, gap=GD, r=0)
# 45 degree jogs between the pair's legs and the 0.5 mm pad pitch at each end
for net, pad, sx, end, sy in (('PHONE_D_N', 'D10.10', 1, (112.5, 110.4), 1), ('PHONE_D_P', 'D10.9', -1, (112.5, 110.4), 1),
                              ("PHONE_D_N", "U5.9", 1, (108.35, 128.4), -1), ("PHONE_D_P", "U5.10", -1, (108.35, 128.4), -1)):
    lx = end[0] + sx * (WD + GD) / 2; px, _ = P(pad)
    T(net, 'F', [pad, (px, end[1] - sy * abs(px - lx)), (lx, end[1])], WD, r=0)

# BL616 -> hub upstream: 2 mm, straight down
T('BL_D_P', 'F', ['U8.27', 'U5.12'], WD, r=0)
T('BL_D_N', 'F', ['U8.28', (108.0, 127.35), (107.6, 127.75), 'U5.11'], WD, r=0)

# ---------------------------------------------------------------- target port
# hub DS4 (south pins) straight into the TVS array, then the pair swaps sides
# (hub order is N west, the via field wants N east) and drops to B.Cu.
T('TGT_D_N', 'F', ['U5.3', 'D11.7', 'D11.4'], 0.2, r=0)
T('TGT_D_P', 'F', ['U5.4', 'D11.6', 'D11.5'], 0.2, r=0)
VXN, VXP = (108.1, 136.6), (108.3, 138.5)
T('TGT_D_N', 'F', ['D11.4', VXN], WD, r=0); V('TGT_D_N', VXN)
T('TGT_D_P', 'F', ['D11.5', (108.6, 138.2), VXP], WD, r=0); V('TGT_D_P', VXP)

# J2 straddles the bottom edge: A row on F.Cu, B row on B.Cu, same x. The B
# row is mirrored, so the centre pins sort out in a small via field (the Plug
# Pro's, moved): VBUS shares one via, D+ merges in one, D- crosses over on
# F.Cu and CC2 gets a via to leave on; Freerouting takes CC1 and both SBUs
# straight off their pads.
dx, dy = -3.75, 0.55
m = lambda x, y: (round(x + dx, 3), round(y + dy, 3))
V0, VDPM, VDNB, VDND = m(109.25, 142.35), m(110.75, 140.7), m(110.25, 140.4), m(111.25, 139.9)
C2A = m(111.25, 141.9)
T('TGT_D_N', 'B', [VXN, (108.95, 137.45), (108.95, 138.6), (107.5, 140.05), VDND], WD, r=0)
T('TGT_D_P', 'B', [VXP, (107.0, 139.8), VDPM], WD, r=0)
T('TGT_VBUS', 'F', ['J2.A4', V0], 0.3, r=0); T('TGT_VBUS', 'B', ['J2.B9', V0], 0.3, r=0); V('TGT_VBUS', V0, d=0.6, drill=0.3)
T('TGT_D_P', 'F', ['J2.A6', m(110.25, 141.5), m(110.75, 141.0), VDPM], 0.2, r=0)
T('TGT_D_N', 'F', ['J2.A7', m(110.75, 141.5), m(111.25, 141.0), VDND], 0.2, r=0)
T('TGT_D_P', 'B', ['J2.B6', VDPM], 0.2, r=0); V('TGT_D_P', VDPM)
T('TGT_D_N', 'B', ['J2.B7', VDNB], 0.2, r=0); V('TGT_D_N', VDNB)
T('TGT_D_N', 'F', [VDNB, (107.0, 140.45), VDND], 0.2, r=0); V('TGT_D_N', VDND)
T('TGT_CC2', 'B', ['J2.B5', C2A], W, r=0); V('TGT_CC2', C2A)

# ---------------------------------------------------------------- charge path
# Phone VBUS: plug -> one via -> a fat B.Cu trunk under the module's east pads
# -> U9 OUT, with D4 (phone powers the dongle) tapped on the way.
VJ, VD4, VU9 = (113.75, 108.45), (114.3, 132.45), (115.05, 140.55)
T('PHONE_VBUS', 'F', ['J1.A9', VJ], 0.3, r=0); T('PHONE_VBUS', 'B', ['J1.B4', VJ], 0.3, r=0)
V('PHONE_VBUS', VJ, d=0.6, drill=0.3)
T('PHONE_VBUS', 'F', [VJ, 'C33.1'], 0.4, r=0)
T('PHONE_VBUS', 'B', [VJ, (114.3, 109.0), VD4, (114.3, 139.8), VU9], WH, r=0)
V('PHONE_VBUS', VD4, d=0.6, drill=0.3); V('PHONE_VBUS', VU9, d=0.6, drill=0.3)
T('PHONE_VBUS', 'F', [VD4, (114.4, 132.55), 'D4.2'], WH, r=0)
T('PHONE_VBUS', 'F', [VU9, (115.65, 139.95), 'U9.1'], WH, r=0)
# Charger VBUS: J3's two VBUS pin pairs each share a via, tied on In2, then
# B.Cu up to U9 IN.
VC4, VC9, VU9C = (117.0, 142.85), (119.5, 142.85), (115.65, 136.2)
for pa, pb, v in (('J3.A4', 'J3.B9', VC4), ('J3.A9', 'J3.B4', VC9)):
    T('CHG_VBUS', 'F', [pa, v], 0.3, r=0); T('CHG_VBUS', 'B', [pb, v], 0.3, r=0); V('CHG_VBUS', v, d=0.6, drill=0.3)
T('CHG_VBUS', 'I2', [VC4, VC9], 0.6, r=0)
T('CHG_VBUS', 'B', [VC4, (117.0, 141.65), (116.6, 141.25), (116.6, 137.15), VU9C], WH, r=0); V('CHG_VBUS', VU9C, d=0.6, drill=0.3)
T('CHG_VBUS', 'F', [VU9C, 'U9.5'], WH, r=0)
# J3's CC pins squeeze up past the VBUS vias to their 5.1k pull-downs
T('CHG_CC1', 'F', ['J3.A5', (117.5, 142.33), (117.2, 142.03), 'R34.1'], W, r=0)
VCC2 = (120.3, 142.03)
T('CHG_CC2', 'B', ['J3.B5', (119.0, 142.33), (119.3, 142.03), VCC2], W, r=0); V('CHG_CC2', VCC2)
T('CHG_CC2', 'F', [VCC2, 'R35.1'], W, r=0)

# ---------------------------------------------------------------- module escapes
# BL_BOOT is a pad under the module: a short stub to a tented via beside it.
VBB = (106.84, 119.2)
T('BL_BOOT', 'F', ['U8.45', VBB], 0.2, r=0); V('BL_BOOT', VBB)
# the console UART crosses the phone pair: vias between the pads and the pair
for net, pad in (('BL_TXD', 'U8.37'), ('BL_RXD', 'U8.38')):
    x, y = P(pad); v = (115.35, y)
    T(net, 'F', [pad, v], W, r=0); V(net, v)

# ---------------------------------------------------------------- exposed pads
for xy in ((107.85, 130.3), (119.85, 130.85), (120.95, 131.95), (103.2, 139.6)):
    V('GND', xy)

R.save('phone-pro.kicad_pcb')
import runpy
runpy.run_path(os.path.join(HERE, 'project.py'))['write_pro']()
print(R.count, 'track pieces')
sys.stdout.flush(); os._exit(0)
