# Board outline, shared by the gen scripts (exec'd).
X0, Y0, X1, Y1 = 100.0, 106.0, 125.0, 153.0
CX = (X0 + X1) / 2
# J2 (Mac) and J3 (charger) sit in slots so their mouths stick out 1.3 mm, like the v2's:
# JS = slot floor (where the body butts), TY = tongue under the pads, SW/TW half widths
XJ2, XJ3 = CX - 5.75, CX + 5.75
JS = Y1 - 8.0; TY = JS + 0.55; SW, TW = 4.55, 3.25
