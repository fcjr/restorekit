#!/usr/bin/env python3
"""Route plug-pro.kicad_pcb by hand. Run after gen/pcb.py with KiCad's
python. Idempotent: strips every track and via first.

Layer plan: F.Cu = components + the A-row SuperSpeed pairs and the plug-to-mux
corridor; In1/In2 = solid GND; B.Cu = the B-row SuperSpeed pairs at each end,
the USB 2.0 trunks, and slow signals crossing the corridor.
Every bend is an arc; pair legs bend on concentric arcs.
"""
import os, sys
HERE = os.path.dirname(os.path.abspath(__file__))
os.chdir(os.path.join(HERE, '..'))
sys.path.insert(0, HERE)
from rl import Router
R = Router('plug-pro.kicad_pcb')
P, T, V = R.P, R.track, R.via
W_SS = 0.13           # 90 ohm coupled on JLC04081H-3313 outer layers (with 0.127 gap)
DX = (W_SS + 0.127) / 2
CX = 110.5
# A through-hole-row pair turns 90 degrees into the mux's side pins, which leaves
# the inside leg about 0.8 mm short. It gets that back in two small bumps toward
# the empty ground-pin column of the TVS array (tuned with gen/audit.py).
BUMP_H = 0.54
def bumps(x, y, s, n=2):
    d = 1 if x < CX else -1; pts = [(x, y)]
    for _ in range(n):
        pts += [(x + d * BUMP_H, y + s * BUMP_H), (x, y + 2 * s * BUMP_H)]; y += 2 * s * BUMP_H
    return pts

# ---------------------------------------------------------------- SuperSpeed, target end
# J2 straddles the bottom edge like the plug: A row on F.Cu, B row on B.Cu, same
# x. The A-row pairs (TX1, RX2) run straight up on F.Cu into the ESD arrays. The
# B-row pairs (RX1, TX2) sit right under them, step outward on B.Cu and come up
# through two vias outside the F.Cu pairs, so past those vias B.Cu has no lanes.
# Pin pitch up to the arrays: 0.18 mm traces with a 0.32 mm gap, ~90 ohm.
W_PL = 0.18; G = 0.5 - W_PL
R.pair('TGT_TX1_P', 'TGT_TX1_N', 'F', [(108.5, 143.8), (108.5, 139.2), (108.65, 138.6), (108.65, 136.63)], w=W_PL, gap=G, r=0.8)
R.pair('TGT_RX2_N', 'TGT_RX2_P', 'F', [(112.5, 143.8), (112.5, 139.2), (112.35, 138.6), (112.35, 136.63)], w=W_PL, gap=G, r=0.8)
VR1P, VR1N, VT2N, VT2P = (106.9, 140.75), (107.4, 140.2), (113.6, 140.2), (114.1, 140.75)
R.pair('TGT_RX1_P', 'TGT_RX1_N', 'B', [(108.5, 143.8), (108.5, 142.55), (107.15, 141.2), (107.15, 140.75)],
       w=W_PL, gap=G, r=0.5, ends=((), (VR1P, VR1N)))
R.pair('TGT_TX2_N', 'TGT_TX2_P', 'B', [(112.5, 143.8), (112.5, 142.55), (113.85, 141.2), (113.85, 140.75)],
       w=W_PL, gap=G, r=0.5, ends=((), (VT2N, VT2P)))
for net, v, pad in (('TGT_RX1_P', VR1P, 'D14.1'), ('TGT_RX1_N', VR1N, 'D14.2'), ('TGT_TX2_N', VT2N, 'D15.4'), ('TGT_TX2_P', VT2P, 'D15.5')):
    V(net, v); T(net, 'F', [v, pad], W_PL)
for xy in ((106.35, 140.2), (114.65, 140.2)): V('GND', xy)

def esd_to_mux(D, a, b, U):
    """ESD array to the mux, unchanged from the v2. a/b = (esd near, esd far, mux)
    per leg for the A-row and B-row pair."""
    for en, ef, pm in a:
        net = R.netof(f'{D}.{en}'); xe, _ = P(f'{D}.{en}'); xm, _ = P(f'{U}.{pm}')
        T(net, 'F', [f'{D}.{en}', f'{D}.{ef}'], W_SS)
        T(net, 'F', [f'{D}.{ef}', (xe, 135.2), (xm, 133.9), f'{U}.{pm}'], W_SS, r=0.9)
    outer_x = max((P(f'{D}.{l[0]}')[0] for l in b), key=lambda x: abs(x - CX))
    for en, ef, pm in b:
        net = R.netof(f'{D}.{en}'); xe, _ = P(f'{D}.{en}'); _, ym = P(f'{U}.{pm}'); yf = P(f'{D}.{ef}')[1]
        T(net, 'F', [f'{D}.{en}', f'{D}.{ef}'], W_SS)
        # into the mux side pin: the leg further from the mux takes the larger arc
        if abs(xe - outer_x) < 1e-3: T(net, 'F', [f'{D}.{ef}', (xe, ym), f'{U}.{pm}'], W_SS, r=0.85)
        else:
            bp = bumps(xe, yf - 0.55, -1)
            T(net, 'F', [f'{D}.{ef}'] + bp, W_SS, r=0.1); T(net, 'F', [bp[-1], (xe, ym), f'{U}.{pm}'], W_SS, r=0.35)
esd_to_mux('D14', (('4', '7', '1'), ('5', '6', '2')), (('1', '10', '15'), ('2', '9', '16')), 'U4')
esd_to_mux('D15', (('2', '9', '4'), ('1', '10', '3')), (('5', '6', '6'), ('4', '7', '5')), 'U4')

# ---------------------------------------------------------------- host plug
# The plug straddles the top edge: A row on F.Cu, B row on B.Cu, 0.5 mm pitch,
# A1 on the -x side. Both SuperSpeed pairs sit on the left: SSB (A2/A3) on
# F.Cu, SSA (B11/B10) right under it on B.Cu. SSA steps west on B.Cu and comes
# up just left of SSB, which is the order the ESD array and the target mux
# want. Then all four lanes jog east together at 45 degrees on concentric arcs.
# Pin pitch the whole way: 0.18 mm traces with a 0.32 mm gap are ~90 ohm here.
W = 0.15; WP = 0.3; W_PL = 0.18; G = 0.5 - W_PL
YA = 109.8; YB = YA + 0.414   # SSA bends 1.0 mm outside SSB, so the diagonals sit 1.0 apart
VSAP, VSAN = (107.25, 109.2), (107.75, 109.75)
R.pair('SSA_N', 'SSA_P', 'B', [(108.5, 107.05), (108.5, 107.95), (107.5, 108.95), (107.5, 109.2)],
       w=W_PL, gap=G, r=0.5, ends=((), (VSAN, VSAP)))
V('SSA_P', VSAP); V('SSA_N', VSAN); V('GND', (106.45, 109.4))
R.pair('SSB_N', 'SSB_P', 'F', [(108.5, 107.05), (108.5, YA), (111.5, YA + 3), (111.5, 113.97)], w=W_PL, gap=G, r=0.8)
R.pair('SSA_N', 'SSA_P', 'F', [(107.5, 109.75), (107.5, YB), (110.0, YB + 2.5), (110.0, 113.97)], w=W_PL, gap=G, r=1.8,
       ends=((VSAN, VSAP), ()))
for net, en, ef in (('SSA_P', '10', '1'), ('SSA_N', '9', '2'), ('SSB_P', '7', '4'), ('SSB_N', '6', '5')):
    T(net, 'F', [f'D12.{en}', f'D12.{ef}'], W_SS)
# CC pull-down right under the CC contact
VGR = (109.65, 109.95); V('GND', VGR)
T('HOST_CC', 'F', ['J1.A5', 'R6.1'], W); T('GND', 'F', ['R6.2', VGR], 0.2)

# corridor: two coupled pairs straight down the middle on F.Cu, ESD array to target mux
for (pa, pb), xc in ((('1', '12'), 110.0), (('2', '11'), 110.0), (('4', '10'), 111.0), (('5', '9'), 111.0)):
    net = R.netof(f'D12.{pa}'); xa, ya = P(f'D12.{pa}'); xb, yb = P(f'U4.{pb}')
    dx = -DX if xb < xc else DX
    T(net, 'F', [f'D12.{pa}', (xa, ya + 0.9), (xc + dx, ya + 0.9 + abs(xa - xc - dx) + 0.3), (xc + dx, yb - 1.25), (xb, yb - 0.55), f'U4.{pb}'], W_SS, r=1.2)
# the array's ground column is boxed in by the four lanes: its own via just below
VG12 = (110.75, 115.45); V('GND', VG12); T('GND', 'F', ['D12.3', VG12], 0.2); T('GND', 'F', ['D12.8', 'D12.3'], 0.2)

# +5V: A9 (F.Cu) and B4 (B.Cu) share one via, then F.Cu east to the LDO feed
# +5V: A9 (F.Cu) and B4 (B.Cu) share one via, then one straight run east past
# the test pad; the LDO and its input cap drop off it
V5P = (111.75, 108.35)
T('+5V', 'F', ['J1.A9', V5P], WP); T('+5V', 'B', ['J1.B4', V5P], WP); V('+5V', V5P, d=0.6, drill=0.3)
T('+5V', 'F', [V5P, (120.45, 108.35), (120.45, 112.0), (120.15, 112.32), 'C13.1'], WP, r=0.4)
T('+5V', 'F', [(118.55, 108.35), 'U6.3'], WP); T('+5V', 'F', ['TP3.1', (119.6, 108.35)], WP)

# USB 2.0: drop to B.Cu under the plug, step west clear of the lane ESD array,
# then south to the hub-side ESD array. Via pitch the whole way.
VDP, VDN = (110.3, 108.45), (110.85, 109.0)
VHP, VHN = (108.25, 118.75), (108.85, 119.35)
T('HOST_D_P', 'F', ['J1.A6', VDP], 0.2); T('HOST_D_N', 'F', ['J1.A7', VDN], 0.2)
V('HOST_D_P', VDP); V('HOST_D_N', VDN)
R.pair('HOST_D_N', 'HOST_D_P', 'B', [(110.575, 109.55), (110.575, 110.7), (108.55, 112.725), (108.55, 118.2)],
       w=0.18, gap=0.37, r=0.6, ends=((VDN, VDP), (VHN, VHP)))
V('HOST_D_P', VHP); V('HOST_D_N', VHN)
T('HOST_D_P', 'F', ['U5.12', 'D10.9']); T('HOST_D_P', 'F', ['D10.9', 'D10.2']); T('HOST_D_P', 'F', ['D10.2', VHP], 0.2)
T('HOST_D_N', 'F', ['U5.11', 'D10.10']); T('HOST_D_N', 'F', ['D10.10', 'D10.1']); T('HOST_D_N', 'F', ['D10.1', (108.5, 119.25), VHN], 0.2, r=0.3)

# ---------------------------------------------------------------- target port centre
# The B row mirrors the A row, so the centre pins come out on B.Cu reversed
# (SBU2, D-, D+, CC2 under CC1, D+, D-, SBU1). A small via field sorts them:
# VBUS shares one via, D+ merges in one, D- crosses over on F.Cu, CC1 and SBU1
# drop to B.Cu, and CC2 and SBU2 leave on In2, west and east.
V0, VC1D, VDPM, VDNB, VDND = (109.25, 142.35), (109.25, 141.4), (110.75, 140.7), (110.25, 140.4), (111.25, 139.9)
C2A, S2A, VS1D = (111.25, 141.9), (109.75, 141.0), (111.75, 141.3)
T('TGT_VBUS', 'F', ['J2.A4', V0], 0.3); T('TGT_VBUS', 'B', ['J2.B9', V0], 0.3); V('TGT_VBUS', V0)
T('TGT_CC1', 'F', ['J2.A5', (109.75, 142.0), (109.25, 141.5), VC1D], W, r=0.3); V('TGT_CC1', VC1D)
T('TGT_D_P', 'F', ['J2.A6', (110.25, 141.5), (110.75, 141.0), VDPM], 0.2, r=0.3)
T('TGT_D_N', 'F', ['J2.A7', (110.75, 141.5), (111.25, 141.0), VDND], 0.2, r=0.3)
T('TGT_SBU1', 'F', ['J2.A8', (111.25, 142.7), (111.75, 142.2), VS1D], W, r=0.3); V('TGT_SBU1', VS1D)
T('TGT_D_P', 'B', ['J2.B6', VDPM], 0.2); V('TGT_D_P', VDPM)
T('TGT_D_N', 'B', ['J2.B7', VDNB], 0.2); V('TGT_D_N', VDNB)
T('TGT_D_N', 'F', [VDNB, VDND], 0.2); V('TGT_D_N', VDND)
T('TGT_SBU2', 'B', ['J2.B8', S2A], W); V('TGT_SBU2', S2A)
T('TGT_CC2', 'B', ['J2.B5', C2A], W); V('TGT_CC2', C2A)

# ---------------------------------------------------------------- hub: target and MCU ports
# port 1 (east pins) -> ESD -> vias -> B.Cu trunk east, then south down the centre
T('TGT_D_P', 'F', ['U5.10', (106.4, 119.75), 'D11.6'], 0.2, r=0.5); T('TGT_D_P', 'F', ['D11.6', 'D11.5'], 0.2)
T('TGT_D_N', 'F', ['U5.9', (105.9, 120.25), 'D11.7'], 0.2, r=0.3); T('TGT_D_N', 'F', ['D11.7', 'D11.4'], 0.2)
VTN, VTP = (105.9, 126.3), (106.45, 126.85)
T('TGT_D_N', 'F', ['D11.4', VTN], 0.2); T('TGT_D_P', 'F', ['D11.5', (106.4, 126.4), VTP], 0.2, r=0.3)
V('TGT_D_N', VTN); V('TGT_D_P', VTP)
R.pair('TGT_D_N', 'TGT_D_P', 'B', [(107.2, 126.6), (110.5, 126.6), (110.5, 136.0), (111.0, 136.5), (111.0, 138.8)],
       w=0.16, gap=0.19, r=0.9, ends=((VTN, VTP), (VDND, VDPM)))
# port 2 (south pins) -> vias -> B.Cu east under the corridor to the MCU
VMN, VMP = (103.6, 125.2), (104.2, 125.75)
T('MCU_D_N', 'F', ['U5.7', (104.05, 121.6), (103.75, 122.15), (103.75, 124.8), VMN], 0.2, r=0.4)
T('MCU_D_P', 'F', ['U5.8', (104.55, 121.55), (104.1, 122.15), (104.1, 125.3), VMP], 0.2, r=0.4)
V('MCU_D_N', VMN); V('MCU_D_P', VMP)
VN, VP = (112.3, 127.9), (113.25, 128.55)
R.pair('MCU_D_N', 'MCU_D_P', 'B', [(104.9, 125.475), (111.3, 125.475), (111.3, 128.075), (111.7, 128.075)],
       w=0.16, gap=0.19, r=0.8, ends=((VMN, VMP), (VN, VP)))
V('MCU_D_N', VN); V('MCU_D_P', VP)
T('MCU_D_N', 'F', ['U1.26', (112.9, 127.4), VN], 0.2, r=0.4)
T('MCU_D_P', 'F', ['U1.27', (113.35, 127.8), VP], 0.2, r=0.3)
T('MCU_D_P', 'F', [VP, 'R1.2'], W)

# ---------------------------------------------------------------- target CC, VBUS, SBU
VC1P, VC1M = (103.35, 132.35), (108.05, 130.75)
T('TGT_CC1', 'B', [VC1D, (109.25, 139.2), (109.55, 138.9), (109.55, 130.4), (109.15, 130.0), (103.75, 130.0), (103.35, 130.4), VC1P], W, r=0.3)
T('TGT_CC1', 'B', [(109.55, 130.75), VC1M], W)
V('TGT_CC1', VC1P); V('TGT_CC1', VC1M)
T('TGT_CC1', 'F', ['U2.11', VC1P], W); T('TGT_CC1', 'F', ['U4.13', (108.45, 131.15), VC1M], W, r=0.2)
VC2P, VC2M = (105.95, 131.05), (107.5, 131.5)
C2B = (105.9, 139.4)
T('TGT_CC2', 'I2', [C2A, (108.75, 141.9), (108.75, 139.4), C2B], W, r=0.1); V('TGT_CC2', C2B)
T('TGT_CC2', 'B', [C2B, (104.6, 139.4), (103.1, 137.9), (103.1, 133.7), (103.6, 133.2), (105.45, 133.2), (105.95, 132.7), VC2P], W, r=0.6)
T('TGT_CC2', 'B', [(105.45, 133.2), (107.0, 133.2), (107.5, 132.7), VC2M], W, r=0.5)
V('TGT_CC2', VC2P); V('TGT_CC2', VC2M)
T('TGT_CC2', 'F', ['U2.1', VC2P], W); T('TGT_CC2', 'F', ['U4.14', (107.9, 131.65), VC2M], W, r=0.2)
T('TGT_CC1', 'F', ['C22.1', 'U2.10'], W); T('TGT_CC2', 'F', [VC2P, 'C23.1'], W)
VVB = (103.65, 137.65)
T('TGT_VBUS', 'F', ['U7.1', VVB], WP); T('TGT_VBUS', 'F', ['U7.1', 'C16.1'], WP)
V('TGT_VBUS', VVB, d=0.6, drill=0.3)
T('TGT_VBUS', 'B', [V0, (107.95, 141.05), (107.95, 137.35), (107.55, 136.95), (104.35, 136.95), VVB], WP, r=0.4)
T('TGT_VBUS', 'F', ['C16.1', (102.9, 138.5), 'TP4.1'], 0.25, r=0.4); T('TGT_VBUS', 'F', ['TP4.1', 'R19.1'], 0.25)
# VBUS sense for the PD controller
VVS = (106.4, 136.95); V('TGT_VBUS', VVS)
T('TGT_VBUS', 'F', [VVS, (106.45, 136.5), (106.45, 130.8), (106.0, 130.35), 'U2.2'], W, r=0.3)
# SBU1 goes up the right side on B.Cu, SBU2 comes over on In2 and follows it
VS1, VS2 = (117.05, 121.4), (117.05, 118.4)
T('TGT_SBU1', 'B', [VS1D, (111.75, 135.4), (112.35, 134.8), (116.55, 134.8), (117.05, 134.3), VS1], W, r=0.6); V('TGT_SBU1', VS1)
S2B = (115.9, 139.4)
T('TGT_SBU2', 'I2', [S2A, (109.75, 139.4), S2B], W, r=0.4); V('TGT_SBU2', S2B)
T('TGT_SBU2', 'B', [S2B, (119.8, 139.4), (120.2, 139.0), (120.2, 118.0), (119.8, 117.6), (117.5, 117.6), VS2], W, r=0.6); V('TGT_SBU2', VS2)

# ---------------------------------------------------------------- power
VB2, VH5, V5U = (118.55, 113.4), (104.9, 117.3), (101.3, 134.5)
T('+5V', 'F', ['C13.1', 'U6.1'], WP)
T('GND', 'F', ['C13.2', (119.75, 110.85)], 0.25); V('GND', (119.75, 110.85))
T('+5V', 'F', ['U6.1', VB2], WP); V('+5V', VB2, d=0.6, drill=0.3)
T('+5V', 'B', [VB2, (117.2, 114.75), (116.3, 115.2), (116.3, 119.5), (115.9, 119.9), (110.2, 119.9)], WP, r=0.8)
T('+5V', 'B', [(110.2, 119.9), (109.8, 120.3), (101.3, 120.3), (100.9, 120.7), (100.9, 134.1), V5U], WP, r=0.4)
T('+5V', 'B', [(104.9, 120.3), VH5], WP); V('+5V', VH5, d=0.6, drill=0.3); V('+5V', V5U, d=0.6, drill=0.3)
T('+5V', 'F', [VH5, 'C7.1'], 0.25); T('+5V', 'F', ['C7.1', (103.55, 117.5), 'U5.15'], 0.2, r=0.2)
T('+5V', 'F', [V5U, 'C15.1'], WP); T('+5V', 'F', ['C15.1', (102.3, 135.3), (103.3, 135.3), 'U7.5'], 0.25, r=0.3)
T('HUB_3V3', 'F', ['U5.16', 'C8.1'], 0.25)
T('ILIM_SET', 'F', ['U7.3', 'R16.1'], W)
# +3V3: LDO -> lane down the right column -> B.Cu under the MCU
V3A, V3M, V3T, V3S = (115.15, 120.6), (116.0, 130.2), (112.9, 130.6), (114.9, 134.0)
T('+3V3', 'F', ['U6.5', 'C14.1'], WP)
T('+3V3', 'F', ['C14.1', (115.15, 113.3), V3A], 0.25, r=0.4); V('+3V3', V3A, d=0.6, drill=0.3)
T('+3V3', 'B', [V3A, (115.15, 129.3), V3M], 0.25, r=0.5); V('+3V3', V3M, d=0.6, drill=0.3)
T('+3V3', 'B', [(115.15, 129.3), (114.6, 130.0), (113.4, 130.0), V3T], 0.25, r=0.4); V('+3V3', V3T)
T('+3V3', 'B', [V3M, (116.0, 132.9), V3S], 0.25, r=0.5); V('+3V3', V3S)
T('+3V3', 'F', [V3M, 'C1.1'], 0.25); T('+3V3', 'F', ['U1.2', 'C1.1'], 0.2); T('+3V3', 'F', [V3M, 'C2.1'], 0.25)
T('+3V3', 'F', [V3T, 'C10.1'], 0.2); T('+3V3', 'F', ['U4.8', (112.6, 131.15), 'C10.1'], 0.2, r=0.2); T('+3V3', 'F', ['U4.7', (112.6, 131.65), 'C10.1'], 0.2, r=0.2)
T('+3V3', 'F', [V3S, 'SW1.3'], 0.25)
T('+3V3', 'F', ['SW1.3', (115.95, 135.4), (118.85, 135.4), 'SW1.4'], 0.2, r=0.4)
T('+3V3', 'F', ['SW1.4', 'R17.1'], 0.2); 
T('LEDP_A', 'F', ['R17.2', 'D1.1'], W)

# ---------------------------------------------------------------- the under-corridor field
# five slow nets cross the SuperSpeed corridor on B.Cu between two staggered via fields
FX_R = lambda k: (111.75 + 0.45 * k, 121.0 + 0.55 * k)
FX_L = lambda k: (109.25 - 0.45 * k, 121.0 + 0.55 * k)
for k, net in ((0, '+3V3'), (2, 'PD_INT'), (3, 'I2C_SCL'), (4, 'I2C_SDA')):
    w = 0.25 if net == '+3V3' else W
    V(net, FX_R(k)); V(net, FX_L(k)); T(net, 'B', [FX_R(k), FX_L(k)], w)
V('TGT_VBUS_EN', FX_R(1)); VEN = (101.6, 132.6)
T('TGT_VBUS_EN', 'B', [FX_R(1), (102.0, 121.55), (101.6, 121.95), VEN], W, r=0.4); V('TGT_VBUS_EN', VEN)
T('TGT_VBUS_EN', 'F', [VEN, (101.6, 133.0), (102.0, 133.4), (105.55, 133.4), 'U7.4'], W, r=0.4)
# right side: MCU north pins fan into the field, each wrapping outside the last
T('I2C_SDA', 'F', ['U1.21', (114.8, 124.4), FX_R(4)], W, r=0.4)
T('I2C_SCL', 'F', ['U1.20', (115.2, 123.95), (114.25, 123.0), (113.9, 122.65), FX_R(3)], W, r=0.4)
T('PD_INT', 'F', ['U1.19', (115.6, 123.55), (114.5, 122.45), (114.15, 122.1), FX_R(2)], W, r=0.4)
T('TGT_VBUS_EN', 'F', ['U1.18', (116.0, 123.15), (114.75, 121.9), (114.4, 121.55), FX_R(1)], W, r=0.4)
T('TGT_VBUS_EN', 'F', ['R2.1', (113.6, 121.55)], W)
T('+3V3', 'F', [(115.15, 119.6), (112.45, 119.6), (111.75, 120.3), FX_R(0)], 0.25, r=0.5)
# left side: straight down, then west into the PD controller's north pins
for k, net, pin, y in ((4, 'I2C_SDA', 'U2.7', 127.45), (3, 'I2C_SCL', 'U2.6', 127.8), (2, 'PD_INT', 'U2.5', 128.15), (0, '+3V3', 'U2.4', 128.5)):
    x, _ = FX_L(k); px, _ = P(pin)
    T(net, 'F', [FX_L(k), (x, y), (px, y), pin], 0.25 if net == '+3V3' else W, r=0.5)
T('+3V3', 'F', ['U2.4', 'U2.3'], 0.2); T('+3V3', 'F', ['U2.3', 'C3.1'], 0.2)
# I2C pull-ups hang off the top of the left via field
T('I2C_SDA', 'F', [FX_L(4), (107.45, 122.2), (107.1, 121.75), 'R70.1'], W, r=0.2)
T('I2C_SCL', 'F', [FX_L(3), (107.9, 122.05), (108.05, 121.75), 'R71.1'], W, r=0.1)
T('+3V3', 'F', [FX_L(0), (108.9, 120.44), 'R71.2'], 0.2, r=0.2); T('+3V3', 'F', ['R71.2', 'R70.2'], 0.2)

# ---------------------------------------------------------------- hub crystal
T('HUB_XI', 'F', ['Y1.1', (101.3, 115.3), (101.3, 118.85), (101.7, 119.25), 'U5.2'], W, r=0.4)
T('HUB_XO', 'F', ['Y1.3', (102.6, 112.55), (102.6, 115.4), (102.5, 115.9), (102.5, 118.3), 'U5.1'], W, r=0.3)

# ---------------------------------------------------------------- SBU level-shifter cells
T('SBU_PU', 'F', ['U1.17', (116.4, 123.0), (115.87, 122.4), 'R8.1'], W, r=0.4)
T('SBU_PU', 'F', ['R8.1', 'R10.1'], W); T('SBU_PU', 'F', ['R10.1', 'R12.1'], W)
T('TGT_SBU1', 'F', ['R8.2', VS1], 0.2); T('TGT_SBU1', 'F', [VS1, 'Q1.2'], 0.2); T('TGT_SBU1', 'F', ['R9.1', 'R8.2'], 0.2)
T('TGT_SBU2', 'F', ['R10.2', VS2], 0.2); T('TGT_SBU2', 'F', [VS2, 'Q2.2'], 0.2); T('TGT_SBU2', 'F', ['R11.1', 'Q2.2'], 0.2)
T('SBU_VG', 'F', ['R12.2', 'R13.1'], W); T('SBU_VG', 'F', ['R13.1', 'C12.1'], W)
T('SBU_VG', 'F', ['C12.1', (120.25, 116.25), (120.25, 117.75), 'Q2.1'], W, r=0.3)
T('SBU_VG', 'F', ['Q2.1', 'Q1.1'], W)
T('SBU1_MCU', 'F', ['U1.15', (117.2, 124.3), (118.45, 124.3), 'Q1.3'], W, r=0.4)
T('SBU1_MCU', 'F', ['U1.7', (117.2, 129.75), (119.6, 129.75), (119.6, 123.95), 'Q1.3'], W, r=0.5)
VD2, VD2B = (118.9, 121.25), (119.0, 125.8)
T('SBU2_MCU', 'F', ['Q2.3', VD2], 0.2); V('SBU2_MCU', VD2); V('SBU2_MCU', VD2B)
T('SBU2_MCU', 'B', [VD2, (118.9, 125.0), VD2B], W, r=0.4)
T('SBU2_MCU', 'F', [VD2B, 'U1.14'], W); T('SBU2_MCU', 'F', [VD2B, (119.0, 127.9), (118.7, 128.2), 'U1.8'], W, r=0.3)

# ---------------------------------------------------------------- debug pads, boot, LEDs
T('SWCLK', 'F', ['U1.24', (113.2, 126.6), (113.2, 125.6), (112.75, 124.95), 'TP9.1'], W, r=0.4)
T('SWDIO', 'F', ['U1.25', (113.25, 127.0), (112.85, 126.8), 'TP10.1'], W, r=0.3)
T('BOOT_SW', 'F', ['R1.1', (114.3, 130.03), (114.55, 130.3), (114.55, 132.0), (114.9, 132.5), 'SW1.1'], W, r=0.4)
T('BOOT_SW', 'F', ['SW1.1', (116.25, 133.6), (118.55, 133.6), 'SW1.2'], W, r=0.5)
T('LED_STAT', 'F', ['U1.6', (116.8, 130.4), 'R18.1'], W, r=0.3); T('LEDS_A', 'F', ['R18.2', 'D2.1'], W)
T('TGT_CC1', 'F', ['U2.10', 'U2.11'], W); T('TGT_CC2', 'F', ['U2.1', 'U2.14'], W)

# ---------------------------------------------------------------- Tag-Connect
# SWCLK and SWDIO cross the corridor on B.Cu just below the field and run down
# the left edge between the Tag-Connect's alignment holes. 3V3 comes over from
# the boot button on In2, under the target lanes.
VK, VD = (112.4, 123.65), (112.3, 125.58)
VKT, VDT, V3E, V3W, VGT = (102.05, 140.5), (104.6, 144.45), (116.6, 138.85), (105.5, 138.85), (103.55, 143.2)
T('SWCLK', 'F', ['TP9.1', VK], W); V('SWCLK', VK); T('SWDIO', 'F', ['TP10.1', VD], W); V('SWDIO', VD)
T('SWCLK', 'B', [VK, (112.1, 123.95), (102.45, 123.95), (102.05, 124.35), VKT], W, r=0.3); V('SWCLK', VKT)
T('SWDIO', 'B', [VD, (111.5, 124.6), (102.9, 124.6), (102.5, 125.0), (102.5, 144.05), (102.9, 144.45), VDT], W, r=0.3); V('SWDIO', VDT)
T('+3V3', 'F', [(116.6, 135.4), V3E], 0.2); V('+3V3', V3E)
T('+3V3', 'I2', [V3E, V3W], 0.2); V('+3V3', V3W)
T('SWCLK', 'F', [VKT, (102.3, 141.0), (102.3, 143.6), 'J4.4'], W, r=0.2)
T('SWDIO', 'F', [VDT, (104.1, 144.935), (102.3, 144.935), 'J4.2'], W, r=0.2)
T('+3V3', 'F', [V3W, (105.25, 139.1), (105.25, 145.2), (104.8, 145.57), 'J4.1'], W, r=0.2)
T('GND', 'F', ['J4.5', VGT], W); V('GND', VGT)
T('TGT_SBU2', 'B', [(119.95, 127.3), (120.2, 127.3)], W)

# ---------------------------------------------------------------- ground
# exposed pads get their own vias (placed between the B.Cu traces passing underneath)
for xy in ((111.15, 131.9), (116.1, 126.3), (116.1, 127.7), (103.6, 119.2)):
    V('GND', xy)
T('GND', 'F', ['C10.2', (113.75, 130.72)], 0.2); V('GND', (113.75, 130.72))
# the skew bumps close off each TVS array's ground-pin column, so it gets its own via
for xy in ((107.9, 136.2), (113.1, 136.2)): V('GND', xy)

R.save('plug-pro.kicad_pcb')
import runpy
runpy.run_path(os.path.join(HERE, 'project.py'))['write_pro']()
print(R.count, 'track pieces')
sys.stdout.flush(); os._exit(0)
