#!/usr/bin/env python3
"""(Re)write phone-pro.kicad_pro from the 1s4l project template.
pcbnew.SaveBoard clobbers the sibling .kicad_pro with default project settings,
so gen/pcb.py calls write_pro() after every save. Also runnable standalone."""
import json, copy, os

HERE = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')

def write_pro():
    p = json.load(open(os.path.join(HERE, '..', 'dongle-lite', 'dongle-lite-1s4l.kicad_pro')))
    p['meta']['filename'] = 'phone-pro.kicad_pro'
    p['schematic']['top_level_sheets'] = [{
        'filename': 'phone-pro.kicad_sch', 'name': 'phone-pro',
        'uuid': '00000000-0000-0000-0000-000000000000'}]
    p['pcbnew']['last_paths']['specctra_dsn'] = 'phone-pro.dsn'

    default = p['net_settings']['classes'][0]
    # Power distribution: fatter tracks (no planes on this 4-layer; pours are GND)
    pwr = copy.deepcopy(default)
    pwr.update({'name': 'PWR', 'priority': 1, 'track_width': 0.3})
    p['net_settings']['classes'].append(pwr)
    # the phone's charge current (U9 limit 1.33 A) runs J3 -> U9 -> J1
    hc = copy.deepcopy(default)
    hc.update({'name': 'HC', 'priority': 0, 'track_width': 0.45})
    p['net_settings']['classes'].append(hc)
    p['net_settings']['netclass_patterns'] = (
        [{'netclass': 'PWR', 'pattern': pat} for pat in ['+5V', '+3V3', 'HUB_3V3', 'TGT_VBUS']] +
        [{'netclass': 'HC', 'pattern': pat} for pat in ['PHONE_VBUS', 'CHG_VBUS']])

    # ERC policy per README: LCSC symbols mistype passive pins as Input/Unspecified
    # 0.4/0.5mm-pitch QFN/USON parts + TVS thru-links make KiCad's mask-bridge
    # check fire on adjacent pads; JLCPCB's mask rules handle these. Downgrade.
    p['board']['design_settings']['rule_severities']['solder_mask_bridge'] = 'warning'
    # gen/silk.py strips every footprint's silkscreen on purpose
    p['board']['design_settings']['rule_severities']['lib_footprint_mismatch'] = 'ignore'
    # the receptacle's own through-hole rows sit 0.8 mm apart (0.4 mm hole to hole)
    p['board']['design_settings']['rules']['min_hole_to_hole'] = 0.25
    p['erc'] = {'erc_exclusions': [], 'meta': {'version': 0},
                'rule_severities': {
                    'pin_not_driven': 'ignore', 'pin_to_pin': 'ignore',
                    'lib_symbol_issues': 'ignore', 'lib_symbol_mismatch': 'ignore'}}

    json.dump(p, open(os.path.join(HERE, 'phone-pro.kicad_pro'), 'w'), indent=2)

if __name__ == '__main__':
    write_pro()
    print('phone-pro.kicad_pro written')
