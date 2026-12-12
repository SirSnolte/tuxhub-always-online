#!/bin/sh
# Privileged helper of tuxhub Always Online, started by pkexec through the
# polkit action io.github.sirsnolte.tuxhub.always-online.remove. Removes the
# polkit policy and the helpers. Takes no arguments. The udev rule stays: the
# other tuxhub tools share it.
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
