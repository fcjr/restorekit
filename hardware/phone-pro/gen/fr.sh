#!/bin/sh
# Autoroute what gen/route.py left: DSN -> Freerouting 2.6.0 -> import.
set -e
cd "$(dirname "$0")/.."
KPY=/Applications/KiCad/KiCad.app/Contents/Frameworks/Python.framework/Versions/Current/bin/python3
FR=${FREEROUTING:-$HOME/tools/freerouting/freerouting-2.6.0.jar}
$KPY gen/fr.py export /tmp/phonepro.dsn 2>&1 | grep -v traits
rm -f /tmp/phonepro.ses
java -jar "$FR" -de /tmp/phonepro.dsn -do /tmp/phonepro.ses --gui.enabled=false \
  --router.autorouter.max_passes=60 --router.max_threads=1 --router.optimizer.max_passes=0 \
  --profile.allow_telemetry=false --usage_and_diagnostic_data.disable_analytics=true > /tmp/phonepro-fr.log 2>&1
grep -o 'final score.*violations)' /tmp/phonepro-fr.log | tail -1
$KPY gen/fr.py import /tmp/phonepro.ses 2>&1 | grep -v traits
