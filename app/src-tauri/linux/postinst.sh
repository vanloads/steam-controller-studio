#!/bin/sh
# Apply the udev rules now, so the controller and the virtual controller work without a reboot
# or replug. uhid (the virtual controller) also loads at every boot (modules-load.d/scpad-uhid.conf).
modprobe uhid 2>/dev/null || true
udevadm control --reload-rules 2>/dev/null || true
udevadm trigger --subsystem-match=hidraw --subsystem-match=misc 2>/dev/null || true
exit 0
