# Phone Pro: KiCad hardware

A dongle that plugs straight into a USB-C iPhone and restores a Mac from it.
The iPhone runs the restore (the same idevicerestore stack restorekit uses,
built for iOS). The dongle just carries USB between the phone and the Mac.
Laid out, nothing built yet.

![top](renders/top.png)

Based on the [Plug Pro](../plug-pro): plug on one end, Mac receptacle on the
other, plus a charger receptacle. USB 2.0 only, so both CH9441P lane muxes
and their ESD are gone.

## How it works

iOS doesn't let apps touch USB devices, so the phone can't talk to the Mac
directly. Instead the dongle is the USB host for both of them:

```
iPhone --plug--> CH334P DS1 --+
Mac ----J2-----> CH334P DS4 --+-- CH334P upstream -- BL616 (USB host)
CH32X035 ------> CH334P DS2 --+
```

The iPhone is a normal USB device on DS1. The BL616 speaks a small part of
usbmux to it, the same protocol Xcode uses, and opens a connection to the
restorekit app listening on a localhost port. Over that connection the app
sends USB transfers for the Mac (control, bulk, set config) and the BL616
replays them on DS4 and sends back the results. The CH32X035 is the same
dongle MCU as the v2: PD on both ports, the Apple DFU VDMs through the
HUSB311, target power. The BL616 reaches it over the hub with the existing
vendor protocol.

Every restore byte crosses the hub's upstream link twice (phone to BL616, BL616
to Mac), so I expect roughly 15 to 20 MB/s. Not measured.

## Power

Two ways, and the charger is optional:

- **Charger in J3.** J3 is power only, 5.1k Rd on each CC, so any USB-C
  charger gives 5 V. The CH32X035 puts Rp on the phone's CC from its own PD
  block, then U9 switches charger 5 V to the phone (1.33 A limit). The phone
  sees a power source, becomes a USB device and charges.
- **No charger.** The phone powers the dongle. With the board dead, Q3 shows the
  phone a dead-battery Rd: its gate sits at 0 V, the phone's Rp lifts CC, the
  P-FET turns on and loads CC with R32. CC settles near the FET threshold,
  about 1 V, which reads as Rd at every Rp level. The phone turns on VBUS, the
  MCU boots, switches on its PD block's own Rd, drives RD_OFF high, takes a
  5 V contract and sends DR_Swap so the dongle becomes the USB host.

D3 and D4 diode-OR charger and phone VBUS onto +5V, so plugging the charger
in mid-restore just moves the load over. It doesn't start charging the phone,
that would need a PR_Swap. U9's reverse blocking keeps phone VBUS out of J3.

Firmware rule: never turn U9 on while the phone is sourcing VBUS (check
PHONE_DET first).

## What the bench says so far

2026-12-03, Dongle-Pro v2 with a `sink` test added to its bench firmware, an
iPhone 15 Pro (A17 Pro) in the target port:

- With Rd on CC, the phone turns on VBUS and offers one PDO: fixed 5 V, 900 mA
  (4.5 W), with the dual-role power, USB comms and dual-role data bits set.
- It answers Discover Identity as USB host and USB device capable.
- It **accepts DR_Swap**.
- It did **not** then show up as a USB device on the computer, on USB 2.0 or
  SuperSpeed. But in the same session the phone also stopped enumerating in
  the normal direction (dongle as source), so that run proves nothing yet. It
  was probably locked (USB Restricted Mode) or the v2's target data path is bad
  in one cable orientation. Retest with the phone unlocked.

If the phone never comes up as a device after DR_Swap, the no-charger mode is
dead and this board needs the charger, with no hardware change.

## Layout

25 x 47 mm, 4 layers, 0.8 mm (JLC04081H-3313, same as the Plug Pro, which
the plug needs). The plug sticks out of the top edge, J2 (Mac) and J3
(charger) sit in slots in the bottom edge like the Plug Pro's target port.

- **F.Cu:** every part, and the three high-speed pairs at 0.16 mm with a
  0.19 mm gap over In1, about 90 ohms.
- **In1:** solid GND.
- **In2:** power and slow signals, GND fill elsewhere.
- **B.Cu:** the pogo pads for the flashing jig, the phone VBUS trunk, the
  rest.

The BL616 module sits in the middle with its USB pads facing down, and the
hub right under them, so that pair is 2.4 mm long. The phone pair runs down
the free strip east of the module and comes into the hub's north side (31 mm,
no vias, no skew). The Mac pair leaves the hub's south side, goes through its
TVS array, swaps sides on two vias and ends in the Plug Pro's via field at J2.
Hub ports got picked so none of the three pairs cross.

The phone's charge current runs J3, U9, J1 on a 0.5 mm trunk on B.Cu (outer
layer, 1 oz) and 0.45 mm everywhere else. No F.Cu under the module except the
stub to its boot pad. The datasheet's bottom view shows nothing bare under
there besides the 44 pads and that IO2 pad, and every via under it is tented.

`gen/route.py` hand-routes the pairs, both receptacle fields and the charge
path. Freerouting 2.6.0 does the rest (`gen/fr.sh`), then `gen/zones.py` pours
and stitches GND. DRC is clean: 0 violations, 0 unconnected.

## Pin map, new against the v2

| CH32X035 | Net | |
|---|---|---|
| PC14 (CC1) | PHONE_CC | PD block, Rp/Rd and BMC to the phone |
| PA4 | PHONE_VBUS_EN | U9, 10k pulldown |
| PA5 | RD_OFF | Q3 gate, 10k pulldown (Rd on by default) |
| PA0 | CHG_DET | charger VBUS, 10k/10k |
| PC3 | PHONE_DET | phone VBUS, 10k/10k |
| PA6 | BL_BOOT | BL616 IO2, high at reset = flash loader |
| PA7 | BL_EN | BL616 reset |
| PB0 / PB1 | BL_RXD / BL_TXD | USART4 to the BL616 console |

BL616 module (Ai-M62-CBS, BLIFN4, 4 MB flash): VDD11 floats, pin 8 (IO2/NC)
stays open, the boot strap is the IO2 test pad (pin 45).

## Firmware

- **CH32X035:** the v2 firmware plus the phone port (Rp or Rd, a sink contract,
  DR_Swap, U9) and BL616 reset/boot control.
- **BL616:** CherryUSB host with hub support, a usbmux client, and the tunnel.
  It needs an A/B image with rollback: there's no computer on this board's
  USB, so a bad BL616 image can only be fixed over the TP24 to TP27 pads.
- The MCU is flashed over the pogo pads on the back at the factory. After
  that the BL616 can update it through its ROM USB loader over the hub, the
  way restorekit does. There's also a TC2030 Tag-Connect for it on the front
  (J4, same pinout as the other dongles) for a WCH-LinkE on the bench.

## BOM

About $4.70 in parts at 100 (LCSC, 2026-12-04), 22 lines. The BL616 module is
half of it ($2.08). The two straddle receptacles are $0.37 each and only 505
in stock; J3 carries no data, so a cheaper power-only receptacle would do if
the layout allows. The plug is a G-Switch GT-USB-9804A02-02 (C49188416, $0.34,
1049 in stock), picked over the Plug Pro's SHOU HAN because JLC will place it
on economic assembly. Every line in the BOM is economic now. Its datasheet
wants a 2.6 x 0.9 mm tab on the board edge between the pin rows, so the top
edge has one.

## Check before ordering

1. The iPhone enumerates as a device after DR_Swap (above).
2. An untrusted host can open a usbmux connection to an app's localhost port.
   If not, the whole design is dead.
3. CherryUSB host + hub on the BL616 at high speed, and its throughput.
4. Q3's clamp voltage with a real iPhone, and that it stays out of the way of
   BMC once RD_OFF is high.
5. The CH32X035 PD block's internal Rd (CC_PD) and Rp, unpowered and powered,
   and what its CC pin does with no VDD.
6. MT9700 reverse blocking with 5 V on OUT and nothing on IN.
7. CH334P V5 at about 4.6 V behind the Schottky.

## Building

```sh
gen/build.sh      # schematic, netlist check, placement, routing, pours, silk, DRC
$KPY gen/fab.py   # mfg-jlcpcb/: gerbers, drill, BOM, CPL, STEP
```

`KPY` is KiCad's bundled python. `gen/fr.sh` wants Freerouting 2.6.0 in
`~/tools/freerouting/` (or `FREEROUTING=/path/to.jar`).
