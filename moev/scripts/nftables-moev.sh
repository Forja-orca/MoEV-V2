#!/bin/bash
# nftables-moev.sh — egreso default-deny con allowlist de 3 destinos (MoEV v1.3)
# REQUIERE root/CAP_NET_ADMIN en el HOST objetivo (no en el sandbox de desarrollo).
# Fail-closed por construcción: si el load falla, la red NO se degrada a "permitir todo".
set -euo pipefail

IFACE="${MOEV_IFACE:-eth0}"
USER_MOEV="${MOEV_USER:-moev}"
if [[ ! "$IFACE" =~ ^[A-Za-z0-9._-]{1,15}$ ]]; then
    echo "ERROR: MOEV_IFACE inválido: $IFACE" >&2
    exit 2
fi
if [[ ! "$USER_MOEV" =~ ^[a-z_][a-z0-9_-]{0,31}$ ]]; then
    echo "ERROR: MOEV_USER inválido: $USER_MOEV" >&2
    exit 2
fi
# Los tres destinos de la allowlist (NETWORK_POLICY.md §1). Rangos pinneados,
# NO DNS en runtime. Fail-closed (`FE-06`): exige definir rangos reales o
# MOEV_ALLOW_TESTNET=1 explícito, y NUNCA ejecuta `flush ruleset` global.
if [ "${MOEV_ALLOW_TESTNET:-0}" != "1" ]; then
    : "${MOEV_CDN_CIDRS:?Define MOEV_CDN_CIDRS reales (o MOEV_ALLOW_TESTNET=1 para pruebas)}"
    : "${MOEV_GUARD_CIDRS:?Define MOEV_GUARD_CIDRS reales (o MOEV_ALLOW_TESTNET=1 para pruebas)}"
    : "${MOEV_COMMITTEE_CIDRS:?Define MOEV_COMMITTEE_CIDRS reales (o MOEV_ALLOW_TESTNET=1 para pruebas)}"
fi
CDN_UPDATE_CIDRS="${MOEV_CDN_CIDRS:-203.0.113.0/24}"
BOOTSTRAP_GUARD_CIDRS="${MOEV_GUARD_CIDRS:-198.51.100.0/24}"
COMMITTEE_CIDRS="${MOEV_COMMITTEE_CIDRS:-192.0.2.0/24}"   # de la asignación vigente
validate_cidrs() {
    local label="$1" raw="$2"
    if [[ ! "$raw" =~ ^[0-9.,/[:space:]]+$ ]]; then
        echo "ERROR: $label contiene caracteres inválidos: $raw" >&2
        exit 2
    fi
}
validate_cidrs MOEV_CDN_CIDRS "$CDN_UPDATE_CIDRS"
validate_cidrs MOEV_GUARD_CIDRS "$BOOTSTRAP_GUARD_CIDRS"
validate_cidrs MOEV_COMMITTEE_CIDRS "$COMMITTEE_CIDRS"

# Reemplaza únicamente `table inet moev` sin destruir reglas del host (SSH, NAT, VPN).
nft list table inet moev >/dev/null 2>&1 && DELETE_OLD="delete table inet moev" || DELETE_OLD=""

nft -f /dev/stdin <<RULES
${DELETE_OLD}
table inet moev {
    set cdn_update { type ipv4_addr; flags interval; elements = { ${CDN_UPDATE_CIDRS} } }
    set bootstrap_guard { type ipv4_addr; flags interval; elements = { ${BOOTSTRAP_GUARD_CIDRS} } }
    set committee { type ipv4_addr; flags interval; elements = { ${COMMITTEE_CIDRS} } }

    chain output {
        type filter hook output priority 0; policy accept;
        meta skuid != "${USER_MOEV}" accept
        oif "lo" accept
        ct state established,related accept
        oifname "${IFACE}" udp dport 443 ip daddr @committee accept
        oifname "${IFACE}" udp dport 443 ip daddr @bootstrap_guard accept
        oifname "${IFACE}" tcp dport 443 ip daddr @cdn_update accept
        # Todo tráfico saliente del usuario ${USER_MOEV} no declarado se descarta (IPv4/IPv6).
        limit rate 10/second log prefix "moev-egress-deny " level warn
        drop
    }
}
RULES

echo "nftables inet moev cargado (aislado por skuid=${USER_MOEV}, oif=${IFACE}). Verificar: nft list table inet moev"
