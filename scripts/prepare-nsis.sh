#!/usr/bin/env bash
set -euo pipefail
haopaper_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
haopaper_nsis="${XDG_CACHE_HOME:-$HOME/.cache}/haopaper-nsis"
mkdir -p "$haopaper_nsis/downloads" "$haopaper_nsis/wrapper"
if [[ ! -x "$haopaper_nsis/usr/bin/makensis" ]]; then
  cd "$haopaper_nsis/downloads"
  apt download nsis nsis-common
  for haopaper_deb in nsis_*.deb nsis-common_*.deb; do
    dpkg-deb -x "$haopaper_deb" "$haopaper_nsis"
  done
fi
{
  printf '#!/usr/bin/env bash\nset -euo pipefail\n'
  printf 'export NSISDIR=%q\n' "$haopaper_nsis/usr/share/nsis"
  printf 'exec node %q %q "$@"\n' "$haopaper_root/scripts/nsis-wsl.mjs" "$haopaper_nsis/usr/bin/makensis"
} > "$haopaper_nsis/wrapper/makensis"
chmod +x "$haopaper_nsis/wrapper/makensis"
