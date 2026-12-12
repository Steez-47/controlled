#!/usr/bin/env bash
# Install a user-writable copy so signed updates can replace the AppImage.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
data=${XDG_DATA_HOME:-"$HOME/.local/share"}
dest="$data/controlled/Controlled.AppImage"
if (( $# != 1 )) || [[ ! -f $1 ]]; then
    echo "Usage: $0 path/to/Controlled.AppImage" >&2
    exit 1
fi

install -Dm755 "$1" "$dest.new"
mv -f "$dest.new" "$dest"
install -Dm644 "$root/assets/icon.svg" "$data/icons/hicolor/scalable/apps/controlled.svg"
install -Dm644 "$root/assets/icon.svg" "$data/controlled/icon.svg"
mkdir -p "$data/applications"
python3 - "$root/assets/controlled.desktop" "$dest" "$data/applications/controlled.desktop" <<'PY'
from pathlib import Path
import sys
template, binary, entry = sys.argv[1:]
escaped = ''.join('\\' + c if c in '\\"$`' else c for c in binary)
escaped = escaped.replace('\\', '\\\\').replace('%', '%%')
Path(entry).write_text(Path(template).read_text().replace('Exec=controlled-desktop', f'Exec="{escaped}"'))
PY
if command -v update-desktop-database >/dev/null; then
    update-desktop-database "$data/applications"
fi
desktop_dir=$(xdg-user-dir DESKTOP 2>/dev/null || echo "$HOME/Desktop")
for shortcut in "$desktop_dir/Controlled.desktop" "$desktop_dir/controlled.desktop"; do
    if [[ -f "$shortcut" ]]; then
        install -Dm755 "$data/applications/controlled.desktop" "$shortcut"
    fi
done
echo "Installed Controlled at $dest"
