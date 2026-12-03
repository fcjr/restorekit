# Plug Pro: KiCad hardware

A Dongle-Pro v2 with a USB-C plug where the host receptacle used to be. It
plugs straight into the computer, and one cable goes to the Mac you're
restoring. The target receptacle straddles the board in a slot at the other
end, so the plug and the port sit on the same line, and it sticks out 1.3 mm
like the v2's. 21 x 46.5 mm board plus about 10.5 mm of plug. 4 layers, 0.8 mm
thick, 19 BOM lines. Not built yet. Nothing here has been on a bench.

The circuit is the [v2](../dongle-pro-v2) minus the host mux: CH9441P,
HUSB311, hub, MCU, SBU, power. Read its README for how those work.

![top](renders/top.png)

## What changed against the v2

| | Pro v2 | Plug Pro |
|---|---|---|
| Host side | 24-pin receptacle + CH9441P lane mux | 24-pin straddle plug (SHOU HAN TYPE-C 24P GTJB, C49287224), no mux |
| Host CC | 5.1k on CC1 and CC2 | 5.1k on the plug's one CC pin (A5), VCONN (B5) open |
| Host USB 2.0 | A6/A7 and B6/B7 joined through an In2 jumper | A6/A7 only |
| Host VBUS | A4/B9 | A9/B4, one via joins them |
| Host lane ESD | two arrays | one array |
| Target port | 24-pin receptacle on top of the board | straddle receptacle (G-Switch GT-USB-9011B02-01, C48601362) in a slot, on the board's centre line |
| Debug | Tag-Connect, clk/dio pads, 4-pin header (not fitted) | Tag-Connect, clk/dio pads |
| Board | 21 x 48 mm, 1.6 mm, JLC04161H-7628 | 21 x 46.5 mm, 0.8 mm, JLC04081H-3313 |
| Lane pairs | 0.211 mm / 0.127 mm gap | 0.13 mm / 0.127 mm gap, 0.18 mm at 0.5 mm pitch off the plug |
| Assembly | single-sided | standard, double-sided (both connectors have pads on both sides) |

The computer's own receptacle handles cable flip on the host side, so the host
lane mux, its two caps, the second Rd and the second ESD array are gone. The
target side still flips through the CH9441P.

## The plug end

A plug's contacts are named after the receptacle pins they touch. So the
dongle *receives* on A2/A3 (the computer's TX1) and *sends* on B11/B10 (the
computer's RX1). That's backwards from a receptacle. Here SSB (host to target)
comes in on A2/A3 and SSA (target to host) goes out on B11/B10.

The plug straddles the top edge: A row on the top copper, B row on the bottom,
same x. Rotated 180 so it points off the board, which puts A1 on the left and
both SuperSpeed pairs at the left end of the row. SSB runs straight down on
F.Cu. SSA sits right under it on B.Cu, steps west and comes up through two
vias so it ends up left of SSB, which is the order the ESD array and the
target mux want. All four lanes then jog east together at 45 degrees into the
ESD array, at the plug's 0.5 mm pitch, and run down the middle to the mux as
coupled pairs. CC gets its 5.1k right under the contact.
D+/D- drop to B.Cu under the plug and run down to the hub's ESD array. +5V
leaves A9 east on F.Cu to the LDO.

Only one CC pin, and B5 stays open. An Rd on B5 as well would make the dongle
look like a debug accessory to the computer.

## The target end

Same idea as the plug, flipped: A row on top, B row on the bottom. The body
sits in a 9.1 mm slot cut into the bottom of the board, with the board running
down both sides of it, so only the last 1.3 mm sticks out. A 6.5 mm tongue at
the top of the slot goes into the receptacle's back, under the pads. The
fan-out between the pads and the ESD arrays needs about 6 mm that the slot
can't give, which is why the board is 4.5 mm longer than before. TX1 and RX2
run straight up on the top copper into the ESD arrays. RX1 and TX2 sit right
under them, step out on the bottom copper and come up through vias outside the
top pairs, so the bottom copper has no lanes past that point.

The middle pins are the annoying part. The B row is the A row mirrored, so
SBU2, D-, D+, CC2 come out on the bottom in the opposite order from CC1, D+,
D-, SBU1 above them. A small via field sorts that out: VBUS shares one via, D+
merges in another, D- crosses over on the top copper, CC1 and SBU1 drop to the
bottom, and CC2 and SBU2 go out sideways on In2. 3V3 for the Tag-Connect also
crosses on In2. Nothing fast runs over those In2 cuts.

The v2's 4-pin debug header is gone. It needed traces under the old
receptacle, and nothing gets under a straddle one. The Tag-Connect and the
clk/dio pads are still there, and the firmware updates over USB anyway.

## Stackup

The plug's contact rows are 0.70 mm apart, so the board has to be about
0.8 mm. JLC's 0.8 mm 4-layer impedance stackup is JLC04081H-3313 (3313
prepreg, 0.0994 mm, Er 4.1). A 2D field solve puts 0.13 mm traces with a
0.127 mm gap in the low 90s differential, and 0.18 mm traces at 0.5 mm pitch
(the plug-to-ESD run) at about 90. The USB 2.0 pairs are 0.16 mm with a
0.19 mm gap (0.18/0.37 off the plug), also about 90; the v2's 0.2/0.15 would
be 78 on this stackup. Check it all in JLC's impedance calculator before
ordering; that is the number that counts.

Lane skew: SSA 0.01 mm, SSB 0.08 mm, target lanes 0.04 mm or less
(`gen/lengths.py`, `gen/audit.py`). Plug-to-ESD and receptacle-to-ESD runs are
0.18 mm at the connectors' 0.5 mm pitch.

## Regenerating

```sh
cd hardware/plug-pro
gen/build.sh        # schematic, netlist check, placement, routing, pours, silk, DRC summary
KPY=/Applications/KiCad/KiCad.app/Contents/Frameworks/Python.framework/Versions/Current/bin/python3
$KPY gen/fab.py     # mfg-jlcpcb/: gerbers, drill, BOM, CPL, STEP
```

Same pipeline as the v2. Current state: netcheck 0 problems, DRC 0 errors,
0 warnings, 0 unconnected.

## Firmware

Same as the v2, nothing to port. The host mux never touched firmware. The
board enumerates as `Dongle-Pro-v2` until the firmware gets its own product
string.

## Check before ordering

1. JLC's calculator agrees with 0.13/0.127, 0.18/0.32, 0.16/0.19 and 0.18/0.37
   on JLC04081H-3313, and the order says 0.8 mm with impedance control.
2. Both connectors' 3D models sit where the real parts sit. The housings
   should butt against the board edge and the tails should land on the pads.
   EasyEDA's models were moved to fit; nobody has held the real parts against
   them. The receptacle's tongue cutout comes from its datasheet's PCB layout.
   The slot's inside corners get the router's radius, which could keep the
   body from seating against the slot floor. Ask JLC, or add relief cuts.
3. CPL rotation for J1 (180) and J2 (0) against JLC's preview, A rows on top.
   Standard assembly wants rails and fiducials, and there's no panel yet. The
   v2's host-to-host 2x6 layout can't work with a plug sticking out.
4. A 21 mm wide body next to the plug may block the next port over on a
   MacBook. Measure before settling the width.
5. The board hangs off the computer's port with a cable pulling on it, and it's
   0.8 mm thick. The case has to take that load, not the connectors' solder
   joints, and both connectors hang off the board's ends. The v2 case doesn't
   fit this board.
6. C48601362 had 505 in stock on 2026-12-02. Check before ordering.
7. Everything on the v2 list that's still open for the target side.
