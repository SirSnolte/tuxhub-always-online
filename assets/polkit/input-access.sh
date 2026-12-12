#!/bin/sh
# Privileged helper of tuxhub Always Online, started by pkexec through the
# polkit action io.github.sirsnolte.tuxhub.always-online.input-access. Gives
# the logged-in user access to /dev/uinput with a udev rule, and writes the
# polkit policy and the remove helper that belong to it. Takes no arguments;
# everything it writes is part of this file.
set -eu
if [ "$#" -ne 0 ]; then
  echo "input-access takes no arguments" >&2
  exit 2
fi
PATH=/usr/sbin:/usr/bin:/sbin:/bin
export PATH
umask 022
dir=/usr/local/libexec/tuxhub-always-online
rule=/etc/udev/rules.d/60-tuxhub-uinput.rules
policy=/usr/share/polkit-1/actions/io.github.sirsnolte.tuxhub.always-online.policy

# The access itself comes first: the rest only changes the password prompt.
mkdir -p /etc/udev/rules.d
cat > "$rule.new" <<'RULE'
@UDEV_RULE@
RULE
mv -f "$rule.new" "$rule"
modprobe uinput
udevadm control --reload-rules
udevadm trigger --name-match=uinput

cat > "$dir/remove.new" <<'REMOVE'
@REMOVE@
REMOVE
chmod 0755 "$dir/remove.new"
mv -f "$dir/remove.new" "$dir/remove"

# A read-only /usr (image-based systems) keeps the standard prompt text.
if { cat > "$policy.new" && mv -f "$policy.new" "$policy"; } 2>/dev/null <<'POLICY'
@POLICY@
POLICY
then :
else
  rm -f "$policy.new" 2>/dev/null || true
  echo "could not write $policy; the password prompt keeps its standard text" >&2
fi
