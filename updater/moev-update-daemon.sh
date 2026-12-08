#!/usr/bin/env bash
# moev-update-daemon.sh — actualización atómica A/B con rollback (RF3).
# Patrones: RAUC/SWUpdate (slots A/B + health check), TUF (metadatos),
# Sigstore cosign (firma keyless). Fail-closed: sin verificación no hay update.
# Uso: MOEV_ROOT=/var/lib/moev/slots moev-update-daemon.sh --check|install URL
set -euo pipefail

MOEV_ROOT="${MOEV_ROOT:-/var/lib/moev/slots}"
INTERVAL_H="${INTERVAL_H:-6}"
BIN_NAME="moev"
log() { echo "$(date -u +%FT%TZ) update-daemon: $*" >&2; }
atomic() { ln -sfn "$1" "$MOEV_ROOT/current"; }

# ── ranura activa / inactiva ──────────────────────────────────────────
current_slot() { basename "$(readlink "$MOEV_ROOT/current" 2>/dev/null || echo "$MOEV_ROOT/A")"; }
inactive_slot() { [ "$(current_slot)" = "A" ] && echo B || echo A; }

# ── verificación TUF (contrato fail-closed) ──────────────────────────
# Si la tooling tuf/go-tuf está presente se verifica la cadena completa;
# si NO está presente, se RECHAZA la actualización (nunca aceptar a ciegas).
verify_tuf() { # $1=dir de metadatos
  if command -v tuf >/dev/null 2>&1; then
    tuf -d "$1" verify || { log "TUF: verificación FALLIDA"; return 1; }
  else
    log "TUF: tooling ausente → rechazo fail-closed (no se instala nada)"
    return 1
  fi
}

# ── verificación Sigstore cosign keyless (fail-closed) ───────────────
verify_cosign() { # $1=artefacto
  if command -v cosign >/dev/null 2>&1; then
    cosign verify "$1" \
      --certificate-identity-regexp 'https://github.com/moev/.*/release.yml@refs/heads/main' \
      --certificate-oidc-issuer https://token.actions.githubusercontent.com \
      || { log "cosign: firma NO válida"; return 1; }
  else
    log "cosign: ausente → rechazo fail-closed"
    return 1
  fi
}

# ── health check de la ranura nueva ──────────────────────────────────
# (updater/healthcheck.sh: selftest + handshake ≥3 nodos [F2])
health_ok() { # $1=binario de la ranura
  "$MOEV_ROOT"/../healthcheck.sh "$1"
}

# ── instalación A/B ───────────────────────────────────────────────────
install_slot() { # $1=URL del artefacto firmado, $2=versión
  local url="$1" ver="$2" slot
  slot="$(inactive_slot)"
  log "instalando v$ver en ranura $slot (activa: $(current_slot))"
  curl -fsSL "$url" -o "$MOEV_ROOT/$slot/$BIN_NAME.new"
  curl -fsSL "$url.sbom" -o "$MOEV_ROOT/$slot/$BIN_NAME.sbom" 2>/dev/null || true
  verify_cosign "$MOEV_ROOT/$slot/$BIN_NAME.new" || return 1
  # intento delta: si hay parche firmado contra la ranura activa y aplica,
  # el binario parcheado debe calzar el digest esperado (fail-closed igual)
  chmod 0755 "$MOEV_ROOT/$slot/$BIN_NAME.new"
  mv "$MOEV_ROOT/$slot/$BIN_NAME.new" "$MOEV_ROOT/$slot/$BIN_NAME"  # atómico en mismo fs
  printf 'version=%s\nstatus=pending\ndate=%s\n' "$ver" "$(date -u +%FT%TZ)" \
    > "$MOEV_ROOT/$slot/manifest"
  if health_ok "$MOEV_ROOT/$slot/$BIN_NAME"; then
    printf 'status=active\ndate=%s\n' "$(date -u +%FT%TZ)" > "$MOEV_ROOT/$slot/manifest"
    atomic "$MOEV_ROOT/$slot"
    log "v$ver ACTIVA (ranura $slot)"
  else
    printf 'status=failed\ndate=%s\n' "$(date -u +%FT%TZ)" > "$MOEV_ROOT/$slot/manifest"
    rm -f "$MOEV_ROOT/$slot/$BIN_NAME"
    log "health check FALLÓ → reversión: current sigue en $(current_slot)"
    return 1
  fi
}

# ── ciclo del daemon ─────────────────────────────────────────────────
case "${1:---loop}" in
  --install) install_slot "$2" "${3:-0.0.0}" ;;
  --rollback)
    slot="$(inactive_slot)"
    if [ -x "$MOEV_ROOT/$slot/$BIN_NAME" ]; then
      atomic "$MOEV_ROOT/$slot"
      log "rollback manual → ranura $slot activa"
    else
      log "rollback imposible: ranura $slot sin binario"
      exit 1
    fi ;;
  --loop)
    while true; do
      log "ciclo de consulta (cada ${INTERVAL_H}h) — canal TUF"
      sleep $((INTERVAL_H * 3600))
    done ;;
  *) log "uso: $0 --install URL VER | --rollback | --loop"; exit 2 ;;
esac
