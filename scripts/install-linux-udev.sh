#!/usr/bin/env bash
# Controlled — Linux device permissions installer.
#
# Grants the logged-in user access to:
#   * /dev/uinput              (create the "Controlled Virtual Gamepad")
#   * gamepad /dev/input/event* (capture + EVIOCGRAB the physical controller)
#   * DualSense / DS4 / Xbox / Switch /dev/hidraw*
# and makes sure the uinput kernel module is loaded now and on every boot.
#
# Usage:
#   sudo ./scripts/install-linux-udev.sh                 # install
#   sudo ./scripts/install-linux-udev.sh --add-to-input-group
#                                                        # also add $SUDO_USER to 'input'
#                                                        # (needed for headless / SSH sessions
#                                                        # without a logind seat)
#   sudo ./scripts/install-linux-udev.sh --uninstall
set -euo pipefail

RULES_FILE=/etc/udev/rules.d/99-controlled.rules
# uaccess ACLs are applied by 73-seat-late.rules, so the TAG must be set by a
# rules file that sorts *before* 73 — hence a second, early file.
UACCESS_FILE=/etc/udev/rules.d/70-controlled-uaccess.rules
MODULES_FILE=/etc/modules-load.d/uinput.conf

ADD_GROUP=0
UNINSTALL=0
for arg in "$@"; do
  case "$arg" in
    --add-to-input-group) ADD_GROUP=1 ;;
    --uninstall) UNINSTALL=1 ;;
    -h|--help) sed -n '2,20p' "$0"; exit 0 ;;
    *) echo "unknown option: $arg" >&2; exit 2 ;;
  esac
done

if [[ $EUID -ne 0 ]]; then
  echo "Re-running with sudo..."
  exec sudo -- "$0" "$@"
fi

TARGET_USER="${SUDO_USER:-}"

reload_udev() {
  udevadm control --reload-rules
  udevadm trigger --subsystem-match=misc --subsystem-match=input --subsystem-match=hidraw || udevadm trigger
  udevadm settle || true
}

if [[ $UNINSTALL -eq 1 ]]; then
  rm -f "$RULES_FILE" "$UACCESS_FILE" "$MODULES_FILE"
  reload_udev
  echo "Removed Controlled udev rules and uinput autoload."
  exit 0
fi

getent group input >/dev/null || groupadd --system input

echo "==> Writing $UACCESS_FILE"
cat > "$UACCESS_FILE" <<'RULES'
# Controlled — seat (uaccess) ACLs for the active local user. Must sort before 73-seat-late.rules.
KERNEL=="uinput", SUBSYSTEM=="misc", TAG+="uaccess"
SUBSYSTEM=="input", KERNEL=="event*", ENV{ID_INPUT_JOYSTICK}=="1", TAG+="uaccess"
# Sony DualShock 4 / DualSense (USB + Bluetooth)
KERNEL=="hidraw*", ATTRS{idVendor}=="054c", TAG+="uaccess"
KERNEL=="hidraw*", KERNELS=="*054C:*", TAG+="uaccess"
# Microsoft Xbox controllers
KERNEL=="hidraw*", ATTRS{idVendor}=="045e", TAG+="uaccess"
KERNEL=="hidraw*", KERNELS=="*045E:*", TAG+="uaccess"
# Nintendo Switch Pro / Joy-Con
KERNEL=="hidraw*", ATTRS{idVendor}=="057e", TAG+="uaccess"
KERNEL=="hidraw*", KERNELS=="*057E:*", TAG+="uaccess"
RULES

echo "==> Writing $RULES_FILE"
cat > "$RULES_FILE" <<'RULES'
# Controlled — group permissions (fallback for sessions without a logind seat).
KERNEL=="uinput", SUBSYSTEM=="misc", MODE="0660", GROUP="input", OPTIONS+="static_node=uinput"
SUBSYSTEM=="input", KERNEL=="event*", ENV{ID_INPUT_JOYSTICK}=="1", MODE="0660", GROUP="input"
# Sony DualShock 4 / DualSense
KERNEL=="hidraw*", ATTRS{idVendor}=="054c", MODE="0660", GROUP="input"
KERNEL=="hidraw*", KERNELS=="*054C:*", MODE="0660", GROUP="input"
# Microsoft Xbox
KERNEL=="hidraw*", ATTRS{idVendor}=="045e", MODE="0660", GROUP="input"
KERNEL=="hidraw*", KERNELS=="*045E:*", MODE="0660", GROUP="input"
# Nintendo Switch
KERNEL=="hidraw*", ATTRS{idVendor}=="057e", MODE="0660", GROUP="input"
KERNEL=="hidraw*", KERNELS=="*057E:*", MODE="0660", GROUP="input"
RULES

echo "==> Loading uinput kernel module"
modprobe uinput
echo "uinput" > "$MODULES_FILE"
echo "    persisted in $MODULES_FILE"

if [[ $ADD_GROUP -eq 1 ]]; then
  if [[ -n "$TARGET_USER" && "$TARGET_USER" != "root" ]]; then
    usermod -aG input "$TARGET_USER"
    echo "==> Added $TARGET_USER to the 'input' group (log out and back in to apply)"
  else
    echo "!! --add-to-input-group: could not determine the invoking user (run via sudo)" >&2
  fi
fi

echo "==> Reloading udev rules"
reload_udev

echo
echo "Status:"
ls -l /dev/uinput 2>/dev/null || echo "  /dev/uinput missing!"
if command -v getfacl >/dev/null && [[ -n "$TARGET_USER" ]]; then
  getfacl -p /dev/uinput 2>/dev/null | grep -E "^user:$TARGET_USER" >/dev/null \
    && echo "  $TARGET_USER has a uaccess ACL on /dev/uinput" \
    || echo "  (no ACL for $TARGET_USER yet — re-plug controllers or log out/in)"
fi
echo
echo "Done. Re-plug your controller, then restart controlled-daemon."
