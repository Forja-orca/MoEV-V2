#!/data/data/com.termux/files/usr/bin/sh
# termux-install.sh — MoEV en Android SIN root vía Termux + proot-distro (RF1).
# Vía verificable entregada; Podroid queda como alternativa NO verificada
# (SUPUESTOS S-41). Instala Alpine en proot y dentro el binario musl aarch64.
set -eu
echo "moev-android: instalando proot-distro (sin root)"
pkg install -y proot-distro
pd install -y alpine
pd login alpine -- sh -c '
  set -e
  apk add --no-cache curl
  curl -fsSL https://get.moev.network/dl/moev-aarch64 -o /usr/local/bin/moev
  chmod 0755 /usr/local/bin/moev
  mkdir -p /var/lib/moev/identity /var/lib/moev/data
  moev selftest --k 1
'
echo "moev-android: OK — arranque: pd login alpine -- moev node --data-dir /var/lib/moev/data"
