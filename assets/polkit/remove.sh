#!/bin/sh
# Privileged helper of tuxhub Always Online, started by pkexec through the
# polkit action io.github.sirsnolte.tuxhub.always-online.remove. Removes the
# polkit policy, the helpers and the udev rule, unless Autoclicker still needs
# the rule. Takes no arguments.
set -eu
if [ "$#" -ne 0 ]; then
  echo "remove takes no arguments" >&2
  exit 2
fi
PATH=/usr/sbin:/usr/bin:/sbin:/bin
export PATH
dir=/usr/local/libexec/tuxhub-always-online
rm -f /usr/share/polkit-1/actions/io.github.sirsnolte.tuxhub.always-online.policy
rm -f "$dir/input-access" "$dir/remove"
rmdir "$dir" 2>/dev/null || true

# One udev rule serves Always Online and Autoclicker, and the setup of the other
# one writes no second. It goes unless the other tool is still there: by the
# files of its setup, or by its launcher for the user who asks.
rule=/etc/udev/rules.d/60-tuxhub-uinput.rules
home=$(getent passwd "${PKEXEC_UID:-}" | cut -d: -f6)
if [ -n "$home" ] && [ ! -e /usr/local/libexec/tuxhub-autoclicker ] &&
    [ ! -e "$home/.local/share/applications/io.github.sirsnolte.TuxhubAutoclicker.desktop" ]; then
    rm -f "$rule"
    udevadm control --reload-rules
    udevadm trigger --name-match=uinput
fi
