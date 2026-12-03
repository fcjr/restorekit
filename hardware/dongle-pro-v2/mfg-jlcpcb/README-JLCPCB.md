# Ordering from JLCPCB

Common to all options: 4 layers, 1.6 mm, stackup JLC04161H-7628, impedance
control on, Economic PCBA, top side only. Part rotations were checked in
JLCPCB's placement preview on 2026-12-02 (2x6 panel, both rows): every pin-1
lands on its silk dot and both LEDs face their cathode bars.

Both USB-C receptacles hang 1.3 mm over the top and bottom board edges. That is
the constraint behind every layout below: rails can only go on the long sides,
and no mouse bites sit in front of a receptacle.

Which one: Economic PCBA takes at most 50 pieces per order and only mouse-bite
panels; Standard PCBA wants panels at least 70 x 70 mm. The 3-up is 48 mm tall,
so past 150 dongles (50 panels) it fits neither. Use the 2x6 for volume.
`gen/panel.sh` regenerates both after any board change.

## Option 1: 3-up panel, small runs (KiKit)

Files in `../panel/mfg-jlcpcb/`: `gerbers.zip`, `bom.csv`, `pos.csv`.

- 81.1 x 48.1 mm, three boards side by side, 2 mm apart.
- 5 mm rails left and right with three tooling holes and three fiducials.
- Two 3 mm mouse-bite tabs on each long edge. Top and bottom are open.
- Every part has its own designator (`C1_1`, `C1_2`, `C1_3`), so the placement
  file has no repeats and uploads under Delivery Format "Single PCB" as one
  81 x 48 mm board. JLCPCB's review can still see three boards in the gerbers
  and may reclassify it as "Panel by Customer"; if it does, pick that with
  1 design and 3 boards per panel. Quantity is panels: 5 is 15 dongles.

## Option 2: 2x6 panel, volume (KiKit)

Files in `../panel-2x6/mfg-jlcpcb/`: `gerbers.zip`, `bom.csv`, `pos.csv`.
Render in `../renders/panel-2x6.png`.

- 150.1 x 101.1 mm, twelve boards in two rows of six. Fits both Economic and
  Standard PCBA.
- The rows face each other host end to host end with a 5 mm gap, so the facing
  receptacles clear by about 2.4 mm and the target ends (TC2030, header holes)
  sit on the open outer edges.
- Same rails, tooling holes and fiducials as the 3-up. 2.5 mm tabs: two on each
  long edge, and two between the rows at the host-end corners, either side of
  J1 (`gen/panel_tabs.py`).
- Designators run `C1_1` to `C1_12`. Upload as "Panel by Customer", 6 columns
  x 2 rows, tooling holes "Added by Customer", and pick "Complete File" for the
  BOM/CPL (they already hold all twelve boards). Quantity is panels, and
  Economic PCBA takes 20 of them. Quoted 2026-12-02: $806 for 20 panels
  assembled (240 dongles) before shipping.
- The bites leave nubs on the long edges and the host end. The case allows
  0.3 mm a side, so file them flush.

## Option 3: let JLCPCB panel it

Files in this directory: `dongle-pro-v2-gerbers-jlcpcb.zip`, `bom.csv`,
`cpl.csv`. This is the single 21 x 48 mm board.

- Delivery Format "Panel by JLCPCB", 3 columns x 1 row, edge rails on the left
  and right.
- Their panels are V-cut. One row keeps the receptacles clear, but check the
  form accepts a 48 mm tall panel; if it insists on 70 mm, use option 1 or 2.
- Do not pick two rows: the receptacles of stacked boards would collide.
- If you order single boards with no panel, expect them to add rails for
  assembly because of the overhanging connectors.
