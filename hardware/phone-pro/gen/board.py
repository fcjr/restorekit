#!/usr/bin/env python3
"""Phone Pro -> single-sheet wired KiCad schematic, in functional clusters.

Plugs straight into a USB-C iPhone and restores a Mac from it. The iPhone runs
the restore; the dongle only carries USB. A BL616 is the USB host for
everything, through a CH334P hub: DS1 = target Mac, DS2 = CH32X035, DS3 =
iPhone. The iPhone is a USB device on DS3 and talks to the BL616 over usbmux.
USB 2.0 only, so no lane muxes.

Power, two ways:
- Charger in J3: the dongle is the source on the phone CC (Rp from the
  CH32X035's PD block), switches charger 5 V to the phone through U9, and the
  phone is a plain USB device that charges.
- No charger: an AO3401A clamp shows the phone a dead-battery Rd while the
  board is unpowered, the phone powers the dongle, and the CH32X035 takes a
  5 V contract and sends DR_Swap. Charger and phone VBUS are diode-ORed onto
  +5V.

CH32X035G8U6 runs the PD on both ports: its own PD block on the phone CC, the
HUSB311 (TCPCI, for the SOP'' Debug Apple VDMs) on the target CC.

BOM-row discipline: resistors are only 5.1k / 10k / 5.6k, caps only 100nF /
1uF / 4.7uF plus 220pF on the CC lines.
"""
import sys, os
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "dongle-lite", "gen"))
import gen
R={"5.1k":"0402WGF5101TCE","10k":"0402WGF1002TCE","5.6k":"0402WGF5601TCE"}
C={"100nF":"CL05B104KO5NNNC","1uF":"CL05A105KA5NQNC","4.7uF":"CL05A475KP5NRNC","220pF":"0402B221K500NT"}
XTAL="X322512MSB4SI"; LED="KT-0603R"; BTN="TS3315A"
RCPT="GT-USB-9011B02-01"; PLUG="GT-USB-9804A02-02"; ESD="H5VU25U"; FET="HL2302"
PFET="AO3401A"; SCHOTTKY="B5819W_C8598"; WIFI="AI-M62-CBS"
comps=[]
def add(ref,sym,at,nets,value=None): comps.append({"ref":ref,"sym":sym,"at":at,"nets":nets,"value":value})
def r(ref,val,at,a,b): add(ref,R[val],at,{"1":a,"2":b},val)
def c(ref,val,at,a,b): add(ref,C[val],at,{"1":a,"2":b},val)
def esd(ref,at,n1,n2,n4,n5):
    # a None channel is left unconnected (both of its pads)
    # pinout: I/O on 1,2,4,5 with flow-through partners 10,9,7,6; GND 3,8
    add(ref,ESD,at,{"1":n1,"10":n1,"2":n2,"9":n2,"4":n4,"7":n4,"5":n5,"6":n5,"3":"GND","8":"GND"})

# ===== MCU cluster — CH32X035G8U6 (QFN-28, 48 MHz HSI, no crystal) =====
# Same pin map as the v2, plus:
#   PC14 (CC1 of its PD block)  PHONE_CC. PC15 (CC2) unused: a plug has one CC.
#   PA4  PHONE_VBUS_EN (10k pulldown): charger 5 V to the phone
#   PA5  RD_OFF (10k pulldown): drive high to take the dead-battery Rd off,
#        once the PD block's own Rd or Rp is on the line
#   PA0  CHG_DET   (ADC A0, charger VBUS through 10k/10k)
#   PC3  PHONE_DET (ADC A13, phone VBUS through 10k/10k)
#   PA6  BL_BOOT (BL616 IO2, high at reset = flash loader; 10k pulldown)
#   PA7  BL_EN (BL616 reset; drive low to reset, input otherwise)
#   PB0  USART4 TX -> BL616 RXD,  PB1 USART4 RX <- BL616 TXD
add("U1","CH32X035G8U6",(150,150,0),{
 "2":"+3V3","29":"GND",
 "21":"I2C_SDA","20":"I2C_SCL","19":"PD_INT","18":"TGT_VBUS_EN","17":"SBU_PU",
 "6":"LED_STAT",
 "7":"SBU1_MCU","8":"SBU2_MCU","14":"SBU2_MCU","15":"SBU1_MCU",
 "24":"SWCLK","25":"SWDIO","26":"MCU_D_N","27":"MCU_D_P",
 "28":"PHONE_CC","9":"PHONE_VBUS_EN","10":"RD_OFF","5":"CHG_DET","4":"PHONE_DET",
 "11":"BL_BOOT","12":"BL_EN","13":"BL_RXD","16":"BL_TXD",
 "1":None,"3":None,"22":None,"23":None},"CH32X035G8U6")
c("C1","100nF",(95,230,0),"+3V3","GND"); c("C2","1uF",(120,230,0),"+3V3","GND")
# BOOT: hold SW1 at power-up -> PC17 (D+) high -> ROM USB ISP, which the
# BL616 drives over the hub as restorekit does
add("SW1",BTN,(120,78,0),{"1":"BOOT_SW","2":"BOOT_SW","3":"+3V3","4":"+3V3"})
r("R1","5.1k",(160,78,0),"BOOT_SW","MCU_D_P")
r("R2","10k",(200,110,0),"TGT_VBUS_EN","GND")
r("R3","10k",(200,140,0),"PHONE_VBUS_EN","GND")
r("R4","10k",(220,170,0),"CHG_VBUS","CHG_DET"); r("R5","10k",(240,170,0),"CHG_DET","GND")
r("R14","10k",(220,200,0),"PHONE_VBUS","PHONE_DET"); r("R15","10k",(240,200,0),"PHONE_DET","GND")

# ===== USB-PD cluster — HUSB311 TCPC on the target CC (as the v2) =====
add("U2","HUSB311BLA",(150,330,0),{
 "3":"+3V3","4":"+3V3","9":"GND","8":"GND","15":"GND",
 "10":"TGT_CC1","11":"TGT_CC1","1":"TGT_CC2","14":"TGT_CC2",
 "2":"TGT_VBUS","12":None,"13":None,
 "5":"PD_INT","6":"I2C_SCL","7":"I2C_SDA"})
r("R70","10k",(230,330,0),"I2C_SDA","+3V3"); r("R71","10k",(230,360,0),"I2C_SCL","+3V3")
c("C3","1uF",(190,380,0),"+3V3","GND")
c("C22","220pF",(120,400,0),"TGT_CC1","GND"); c("C23","220pF",(100,430,0),"TGT_CC2","GND")

# ===== USB host — BL616 module (Ai-M62-CBS, 4 MB flash, BOOT pulled down inside) =====
# USB D+/D- go to the hub's upstream port. VDD11 floats (not ultra-low-power).
# IO2/NC (pin 8) is reserved; the boot strap is the IO2 test pad (pin 45).
add("U8",WIFI,(420,150,0),{
 "9":"+3V3","22":"+3V3","26":None,
 "1":"GND","3":"GND","20":"GND","31":"GND","33":"GND","36":"GND",
 "27":"BL_D_P","28":"BL_D_N","12":"BL_EN","45":"BL_BOOT",
 "37":"BL_TXD","38":"BL_RXD",
 "2":None,"4":None,"5":None,"6":None,"7":None,"8":None,"10":None,"11":None,
 "13":None,"14":None,"15":None,"16":None,"17":None,"18":None,"19":None,
 "21":None,"23":None,"24":None,"25":None,"29":None,"30":None,"32":None,
 "34":None,"35":None,"39":None,"40":None,"41":None,"42":None,"43":None,"44":None})
c("C30","4.7uF",(380,230,0),"+3V3","GND"); c("C31","100nF",(400,230,0),"+3V3","GND")
# EN: RC power-on reset, the MCU can pull it low
r("R30","10k",(440,230,0),"BL_EN","+3V3"); c("C32","1uF",(460,230,0),"BL_EN","GND")
r("R31","10k",(480,230,0),"BL_BOOT","GND")

# ===== Phone plug cluster =====
# A plug: the phone's receptacle does the cable flip, so one CC and one D+/D-.
# Plug contacts are named after the receptacle pins they mate with.
add("J1",PLUG,(360,350,0),{
 "A1":"GND","A12":"GND","B1":"GND","B12":"GND","25":"GND","26":"GND","27":"GND","28":"GND",
 "A9":"PHONE_VBUS","B4":"PHONE_VBUS","A4":None,"B9":None,
 # B5 is VCONN on a plug and stays open
 "A5":"PHONE_CC","B5":None,
 "A6":"PHONE_D_P","A7":"PHONE_D_N","B6":None,"B7":None,
 "A8":None,"B8":None,
 "A2":None,"A3":None,"B11":None,"B10":None,
 "A10":None,"A11":None,"B2":None,"B3":None})
c("C24","220pF",(330,420,0),"PHONE_CC","GND")
esd("D10",(330,450,0),"PHONE_D_N","PHONE_D_P","PHONE_CC",None)
# Dead-battery Rd: with the board unpowered the gate sits at 0 V, the phone's
# Rp lifts CC, the P-FET turns on and loads it with 5.1k. CC settles near the
# FET's threshold (~1 V), inside vRd for every Rp level, so the phone sees a
# sink and turns VBUS on. RD_OFF high takes it off; the body diode points
# from DB_RD to CC, which never sits above CC.
add("Q3",PFET,(400,420,0),{"1":"RD_OFF","2":"PHONE_CC","3":"DB_RD"})
r("R32","5.1k",(420,450,0),"DB_RD","GND"); r("R33","10k",(440,450,0),"RD_OFF","GND")
c("C33","1uF",(460,450,0),"PHONE_VBUS","GND")

# ===== Charger cluster =====
# Power only: 5.1k Rd on each CC, so any USB-C charger gives 5 V. No data.
add("J3",RCPT,(520,350,0),{
 "A1":"GND","A12":"GND","B1":"GND","B12":"GND","1":"GND","2":"GND","3":"GND","4":"GND",
 "A4":"CHG_VBUS","B9":"CHG_VBUS","A9":"CHG_VBUS","B4":"CHG_VBUS",
 "A5":"CHG_CC1","B5":"CHG_CC2",
 "A6":None,"A7":None,"B6":None,"B7":None,"A8":None,"B8":None,
 "A2":None,"A3":None,"B11":None,"B10":None,"B2":None,"B3":None,"A11":None,"A10":None})
r("R34","5.1k",(500,420,0),"CHG_CC1","GND"); r("R35","5.1k",(520,420,0),"CHG_CC2","GND")
c("C34","1uF",(540,420,0),"CHG_VBUS","GND")
# Charger to the phone: MT9700, Ilim = 6.8/5.1k = 1.33 A, EN active-high.
# Its reverse blocking keeps phone VBUS out of CHG_VBUS when the phone powers us.
add("U9","MT9700-N",(600,350,0),{"5":"CHG_VBUS","2":"GND","4":"PHONE_VBUS_EN","3":"PILIM_SET","1":"PHONE_VBUS"})
r("R36","5.1k",(600,400,0),"PILIM_SET","GND")
# Diode-OR onto +5V: charger or phone, whichever is higher
add("D3",SCHOTTKY,(660,330,0),{"2":"CHG_VBUS","1":"+5V"})
add("D4",SCHOTTKY,(660,370,0),{"2":"PHONE_VBUS","1":"+5V"})
# under 10 uF seen from either VBUS input (cSnkBulk)
c("C35","4.7uF",(700,350,0),"+5V","GND")

# ===== USB 2.0 hub cluster — CH334P =====
# Upstream = BL616. DS1 = phone, DS2 = MCU, DS4 = target. Each pair leaves the
# side of the hub facing where it goes, so none of them cross.
add("U5","CH334P",(650,150,0),{
 "12":"BL_D_P","11":"BL_D_N","10":"PHONE_D_P","9":"PHONE_D_N","8":"MCU_D_P","7":"MCU_D_N",
 "6":None,"5":None,"4":"TGT_D_P","3":"TGT_D_N","13":None,"14":None,
 "1":"HUB_XO","2":"HUB_XI","15":"+5V","16":"HUB_3V3","17":"GND"})
add("Y1",XTAL,(650,250,0),{"1":"HUB_XI","3":"HUB_XO","2":"GND","4":"GND"})
c("C7","1uF",(600,300,0),"+5V","GND"); c("C8","1uF",(630,300,0),"HUB_3V3","GND")

# ===== Target port cluster (Mac) =====
add("J2",RCPT,(950,150,0),{
 "A1":"GND","A12":"GND","B1":"GND","B12":"GND","1":"GND","2":"GND","3":"GND","4":"GND",
 "A4":"TGT_VBUS","B9":"TGT_VBUS","A9":None,"B4":None,
 "A5":"TGT_CC1","B5":"TGT_CC2",
 "A6":"TGT_D_P","A7":"TGT_D_N","B6":"TGT_D_P","B7":"TGT_D_N",
 "A8":"TGT_SBU1","B8":"TGT_SBU2",
 "A2":None,"A3":None,"B11":None,"B10":None,"B2":None,"B3":None,"A11":None,"A10":None})
esd("D11",(800,300,0),None,None,"TGT_D_N","TGT_D_P")

# ===== SBU serial cluster (as the v2) =====
add("Q1",FET,(360,530,0),{"1":"SBU_VG","2":"TGT_SBU1","3":"SBU1_MCU"})
add("Q2",FET,(440,530,0),{"1":"SBU_VG","2":"TGT_SBU2","3":"SBU2_MCU"})
r("R8","10k",(330,570,0),"SBU_PU","TGT_SBU1"); r("R9","5.6k",(355,570,0),"TGT_SBU1","GND")
r("R10","10k",(410,570,0),"SBU_PU","TGT_SBU2"); r("R11","5.6k",(435,570,0),"TGT_SBU2","GND")
r("R12","10k",(330,600,0),"SBU_PU","SBU_VG"); r("R13","10k",(355,600,0),"SBU_VG","GND")
c("C12","100nF",(380,600,0),"SBU_VG","GND")

# ===== Power cluster =====
add("U6","ME6211C33M5G-N",(560,530,0),{"1":"+5V","2":"GND","3":"+5V","4":None,"5":"+3V3"})
c("C13","1uF",(530,570,0),"+5V","GND"); c("C14","1uF",(560,570,0),"+3V3","GND")
# Target VBUS: MT9700, 0.68 A with 10k (the Mac only needs to see VBUS)
add("U7","MT9700-N",(660,530,0),{"5":"+5V","2":"GND","4":"TGT_VBUS_EN","3":"ILIM_SET","1":"TGT_VBUS"})
r("R16","10k",(660,570,0),"ILIM_SET","GND")
c("C15","1uF",(630,570,0),"+5V","GND"); c("C16","1uF",(700,570,0),"TGT_VBUS","GND")
r("R19","10k",(700,600,0),"TGT_VBUS","GND")
add("D1",LED,(530,610,0),{"1":"LEDP_A","2":"GND"}); r("R17","5.1k",(560,610,0),"+3V3","LEDP_A")
add("D2",LED,(600,610,0),{"1":"LEDS_A","2":"GND"}); r("R18","5.1k",(630,610,0),"LED_STAT","LEDS_A")
for i,rail in enumerate(["+5V","+3V3","GND","HUB_3V3","TGT_VBUS","PHONE_VBUS","CHG_VBUS"]):
    add(f"#FLG{i+1}","PWR_FLAG",(520+i*22,650,0),{"1":rail},"PWR_FLAG")

# ===== Debug / bring-up cluster =====
# Bare pads on the back, on a 2.54 mm grid for one pogo jig: power, the MCU's
# SDI (WCH-LinkE: SWDIO, SWCLK), and the BL616's UART loader (BOOT high, pulse
# EN). There is no computer on this board's USB, so a blank BL616 can only be
# loaded here. The rest are probe pads for PD sniffing and power checks.
# TC2030 Tag-Connect for the MCU, same pinout as the other dongles
# (1 VTREF, 2 SWDIO, 4 SWCLK, 5 GND; 3 and 6 are open, this MCU has no reset pin).
comps.append({"ref":"J4","sym":"TC2030","at":(900,480,0),"in_bom":False,"value":"TC2030-IDC-NL",
              "nets":{"1":"+3V3","2":"SWDIO","3":None,"4":"SWCLK","5":"GND","6":None}})
for i,(ref,net) in enumerate([("TP3","+5V"),("TP7","+3V3"),("TP8","GND"),("TP9","SWCLK"),("TP10","SWDIO"),
                              ("TP24","BL_TXD"),("TP25","BL_RXD"),("TP26","BL_BOOT"),("TP27","BL_EN"),
                              ("TP4","TGT_VBUS"),("TP5","PHONE_VBUS"),("TP6","CHG_VBUS"),
                              ("TP20","TGT_CC1"),("TP21","TGT_CC2"),("TP22","TGT_SBU1"),("TP23","TGT_SBU2"),
                              ("TP28","PHONE_CC")]):
    comps.append({"ref":ref,"sym":"TP","at":(760+(i%6)*20,580+(i//6)*25,0),"in_bom":False,"value":net,"nets":{"1":net}})

gen.build_wired(comps,"phone-pro.kicad_sch",
                {"GND":"GND","+3V3":"+3V3","+5V":"+5V"},
                wires=[], auto_wire_dist=90, paper="A0", project="phone-pro",
                force_label={"BL_D_P","BL_D_N","PHONE_D_P","PHONE_D_N","TGT_D_P","TGT_D_N","MCU_D_P","MCU_D_N",
                             "PHONE_CC","TGT_CC1","TGT_CC2","TGT_SBU1","TGT_SBU2","CHG_CC1","CHG_CC2",
                             "PHONE_VBUS","CHG_VBUS","TGT_VBUS","DB_RD","RD_OFF","PHONE_VBUS_EN","PILIM_SET",
                             "CHG_DET","PHONE_DET","BL_EN","BL_BOOT","BL_TXD","BL_RXD",
                             "I2C_SCL","I2C_SDA","PD_INT","SBU1_MCU","SBU2_MCU","SBU_PU","SBU_VG","SWCLK","SWDIO",
                             "TGT_VBUS_EN","LED_STAT","BOOT_SW","LEDP_A","LEDS_A","ILIM_SET","HUB_XI","HUB_XO","HUB_3V3"})
print(f"{len(comps)} comps")
