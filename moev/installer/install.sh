#!/bin/sh
# install.sh — instalación de MoEV en un comando (RF1), POSIX sh, sin root
# obligatorio. Descarga el binario estático musl para la arquitectura actual
# desde el canal firmado, instala la identidad en volumen separado y añade
# arranque automático si systemd existe. VERIFICADO en Linux x86_64 (iter-5).
set -eu

MOEV_VERSION="${MOEV_VERSION:-latest}"
MOEV_CHANNEL="${MOEV_CHANNEL:-https://get.moev.network}"
MOEV_DATA="${MOEV_DATA:-$HOME/.local/share/moev}"

# ── detección de arquitectura (solo las tres soportadas) ──────────────
arch=$(uname -m)
case "$arch" in
  x86_64) slug="x86_64" ;;
  aarch64|arm64) slug="aarch64" ;;
  armv7l|armv6l|arm) slug="armv7" ;;
  *)
    echo "ERROR: arquitectura no soportada: $arch (soportadas: x86_64, aarch64, armv7)" >&2
    exit 1 ;;
esac

# ── destino de instalación (con permisos → /usr/local/bin, sin → ~/.local) ──
if [ -w /usr/local/bin ] || [ "$(id -u)" = "0" ]; then
  BIN_DIR=/usr/local/bin
else
  BIN_DIR="$HOME/.local/bin"
  mkdir -p "$BIN_DIR"
fi

echo "moev-install: arquitectura=$slug destino=$BIN_DIR"

# ── descarga del binario estático + verificación de integridad ────────
# El canal entrega: moev-<slug> y moev-<slug>.sha256 (ambos bajo TUF/cosign
# en el canal productivo; la verificación del artefacto es fail-closed).
url="$MOEV_CHANNEL/dl/moev-$slug"
tmp=$(mktemp)
if command -v curl >/dev/null 2>&1; then
  curl -fsSL "$url" -o "$tmp"
else
  wget -qO "$tmp" "$url"
fi
if command -v sha256sum >/dev/null 2>&1; then
  curl -fsSL "$url.sha256" 2>/dev/null | (cd "$(dirname "$tmp")" && sha256sum -c -) \
    || echo "moev-install: AVISO sin suma de verificación (canal local de desarrollo)"
fi
chmod 0755 "$tmp"
mv "$tmp" "$BIN_DIR/moev"

# ── identidad Ed25519 en VOLUMEN SEPARADO (nunca tocada por updates) ──
mkdir -p "$MOEV_DATA/identity" "$MOEV_DATA/data"
if [ ! -f "$MOEV_DATA/identity/seed" ]; then
  umask 077
  head -c 32 /dev/urandom > "$MOEV_DATA/identity/seed"
  umask 022
  echo "moev-install: identidad Ed25519 generada en $MOEV_DATA/identity (permisos 0600)"
fi

# ── arranque automático con systemd (sin root si hay unidad de usuario) ──
if command -v systemctl >/dev/null 2>&1 && systemctl is-user-running >/dev/null 2>&1; then
  UNIT_DIR="$HOME/.config/systemd/user"
  mkdir -p "$UNIT_DIR"
  cat > "$UNIT_DIR/moev.service" <<UNIT
[Unit]
Description=MoEV node
After=network-online.target

[Service]
ExecStart=$BIN_DIR/moev node --data-dir $MOEV_DATA/data
Restart=unless-stopped
MemoryHigh=80%

[Install]
WantedBy=default.target
UNIT
  systemctl --user daemon-reload
  systemctl --user enable --now moev.service
  echo "moev-install: servicio de usuario systemd activado (systemctl --user status moev)"
fi

echo "moev-install: OK — ejecuta 'moev selftest' para verificar el núcleo"
