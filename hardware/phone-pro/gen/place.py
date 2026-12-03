# Placement table: ref -> (x mm, y mm, rot deg[, 'B']). exec'd by gen/pcb.py with
# P, CX, X0, Y0, X1, Y1, XJ2, XJ3, JS in scope. Board x 100..125, y 106..Y1.
#
# Floorplan: phone plug on the top edge with the phone CC/ESD cluster under it.
# The BL616 module fills the upper middle, turned so its USB pads face down,
# with the hub right under them (short, straight BL616 pair). The phone pair
# runs down the right side of the module into the hub. MCU and SBU cells on the
# right, target PD and power bottom left, charger bits bottom right, both
# receptacles in slots in the bottom edge.
P.update({
 # ---- phone end (top) ----
 # D10 sits right under the plug, turned so its D+/D- channels line up with
 # A6/A7 and CC jogs 0.5 mm onto its own channel
 "J1": (CX, Y0 + 1.08, 180),
 "D10": (111.75, 109.35, 180),
 "Q3": (108.2, 110.4, 0), "R32": (106.9, 112.5, 90), "R33": (109.35, 112.55, 90),
 "C24": (110.5, 111.6, 90),
 "C33": (115.1, 108.45, 0),
 # ---- LDO + module supply, top left ----
 "U6": (102.6, 109.4, 90), "C13": (100.9, 111.6, 90), "C14": (104.8, 110.6, 90),
 "C30": (103.6, 112.6, 0), "C31": (105.7, 112.5, 90),
 "R30": (101.6, 113.2, 0), "C32": (105.2, 108.0, 0),
 # ---- BL616 module, USB pads down ----
 "U8": (108.0, 120.5, 270),
 # ---- hub under the module, crystal and supply caps to its left ----
 "U5": (107.85, 130.3, 0),
 "C7": (105.3, 129.4, 90), "C8": (104.3, 129.4, 90),
 "Y1": (103.6, 132.4, 0),
 # ---- right column: SBU cells, boot, LEDs, MCU, dividers ----
 "R12": (118.3, 113.0, 0), "R13": (120.4, 113.0, 0), "C12": (122.5, 113.0, 0),
 "Q2": (119.3, 115.6, 90), "R10": (121.6, 115.0, 90), "R11": (122.9, 115.0, 90),
 "Q1": (119.3, 119.6, 90), "R8": (121.6, 119.0, 90), "R9": (122.9, 119.0, 90),
 "R17": (123.8, 108.6, 90), "D1": (123.8, 110.8, 90),
 "SW1": (120.6, 123.6, 0), "R1": (117.6, 126.4, 90),
 "R18": (122.4, 127.0, 0), "D2": (123.9, 125.2, 90),
 "U1": (120.4, 131.4, 0),
 "C1": (119.0, 134.6, 0), "C2": (121.0, 134.6, 0),
 "R14": (123.9, 129.6, 90), "R15": (123.9, 131.4, 90),
 "R4": (123.9, 133.2, 90), "R5": (123.9, 135.0, 90),
 "R31": (117.2, 129.0, 90),
 # Tag-Connect between the hub and J2; its holes sit inside the back mark
 "J4": (111.45, 135.4, 90),
 # ---- target (Mac) side, bottom left ----
 "D11": (107.6, 135.2, 0),
 "U2": (103.2, 139.6, 0),
 "C3": (102.0, 141.8, 0), "C22": (105.3, 138.6, 90), "C23": (101.2, 139.5, 90),
 "R70": (116.3, 134.3, 90), "R71": (117.3, 134.3, 90),
 "U7": (102.6, 136.0, 0), "R16": (104.6, 136.6, 90), "C15": (100.9, 134.8, 90),
 "C16": (100.9, 137.1, 90), "R19": (105.6, 136.2, 90), "R2": (104.8, 134.9, 90),
 # ---- charger side, bottom right ----
 "R34": (116.0, 141.6, 90), "R35": (121.0, 141.6, 90), "C34": (118.5, 142.0, 0),
 "U9": (116.6, 138.4, 0), "R36": (114.3, 139.3, 90), "R3": (119.0, 139.4, 90),
 "D3": (122.2, 139.2, 90), "D4": (114.4, 135.2, 90),
 "C35": (124.1, 139.4, 90),
 # ---- receptacles: A row on top, body in a slot in the bottom edge ----
 "J2": (XJ2, Y1 - 8.9, 0), "J3": (XJ3, Y1 - 8.9, 0),
})
# bare pogo / probe pads on the back, a 2.54 mm grid for the flashing jig
_jig = ["TP3", "TP7", "TP8", "TP9", "TP10", "TP24", "TP25", "TP26", "TP27"]
for i, ref in enumerate(_jig):
    P[ref] = (102.5 + (i % 5) * 2.54, 116.0 + (i // 5) * 2.54, 0, 'B')
for i, ref in enumerate(["TP4", "TP5", "TP6", "TP20", "TP21", "TP22", "TP23", "TP28"]):
    P[ref] = (102.5 + (i % 4) * 2.54, 124.5 + (i // 4) * 2.54, 0, 'B')
