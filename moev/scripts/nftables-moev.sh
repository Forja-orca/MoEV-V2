#!/bin/bash
# nftables-moev.sh — egreso default-deny con allowlist de 3 destinos (MoEV v1.3)
# REQUIERE root/CAP_NET_ADMIN en el HOST objetivo (no en el sandbox de desarrollo).
# Fail-closed por construcción: si el load falla, la red NO se degrada a "permitir todo".
set -euo pipefail

IFACE="${MOEV_IFACE:-eth0}"
USER_MOEV="${MOEV_USER:-moev}"
# Los tres destinos de la allowlist (NETWORK_POLICY.md §1). Rangos pinneados,
# NO DNS en runtime: el updater resuelve con DNS pinning y carga los sets aquí.
CDN_UPDATE_CIDRS="${MOEV_CDN_CIDRS:-203.0.113.0/24}"
BOOTSTRAP_GUARD_CIDRS="${MOEV_GUARD_CIDRS:-198.51.100.0/24}"
COMMITTEE_CIDRS="${MOEV_COMMITTEE_CIDRS:-192.0.2.0/24}"   # de la asignación vigente

nft -f /dev/stdin <<RULES
flush ruleset

table inet moev {
    set cdn_update { type ipv4_addr; flags interval; elements = { ${CDN_UPDATE_CIDRS} } }
    set bootstrap_guard { type ipv4_addr; flags interval; elements = { ${BOOTSTRAP_GUARD_CIDRS} } }
    set committee { type ipv4_addr; flags interval; elements = { ${COMMITTEE_CIDRS} } }

    chain output {
        type filter hook output priority 0; policy drop;
        oif "lo" accept
        ct state established,related accept
        udp dport 443 ip daddr @committee accept
        udp dport 443 ip daddr @bootstrap_guard accept
        tcp dport 443 ip daddr @cdn_update accept
        # explícito: lo no declarado cae por la policy drop y se registra
        limit rate 10/second log prefix "moev-egress-deny " level warn
    }
}
RULES

echo "nftables moev cargado (fail-closed). Verificar: nft list ruleset"
echo "Test de descarte esperado: conectar a un endpoint NO declarado debe agotar timeout."
