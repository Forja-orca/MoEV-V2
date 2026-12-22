<#
.SYNOPSIS
Arranca un worker ggml-rpc-server seguro en Windows (fail-closed).
Rechaza bind a 0.0.0.0 o IPs públicas salvo -AllowPublicInsecure.
#>
param(
    [Parameter(Mandatory = $true)][string]$BindHost,
    [int]$Port = 50052,
    [int]$Threads = 4,
    [string]$CacheDir = "",
    [string]$RpcBin = "ggml-rpc-server.exe",
    [switch]$AllowPublicInsecure
)

$ErrorActionPreference = "Stop"

if ($Port -lt 1 -or $Port -gt 65535) {
    throw "Puerto inválido: $Port"
}
if ($BindHost -eq "0.0.0.0" -and -not $AllowPublicInsecure) {
    throw "RECHAZADO (fail-closed): 0.0.0.0 expone ggml-rpc sin auth en todas las interfaces."
}
if ($BindHost -notin @("localhost", "127.0.0.1", "::1") -and -not $AllowPublicInsecure) {
    $ip = [System.Net.IPAddress]::Parse($BindHost)
    $b = $ip.GetAddressBytes()
    $isPrivate = ($b.Length -eq 4 -and (
        $b[0] -eq 10 -or
        ($b[0] -eq 172 -and $b[1] -ge 16 -and $b[1] -le 31) -or
        ($b[0] -eq 192 -and $b[1] -eq 168) -or
        ($b[0] -eq 169 -and $b[1] -eq 254) -or
        ($b[0] -eq 100 -and $b[1] -ge 64 -and $b[1] -le 127)
    ))
    if (-not $isPrivate) {
        throw "RECHAZADO (fail-closed): $BindHost no es IP privada/loopback/Tailscale CGNAT."
    }
}

$argsList = @("-H", $BindHost, "-p", "$Port", "-t", "$Threads")
if ($CacheDir -ne "") {
    New-Item -ItemType Directory -Force -Path $CacheDir | Out-Null
    $env:LLAMA_CACHE = $CacheDir
    $argsList += "-c"
}

Write-Host "[moev-worker] Iniciando $RpcBin $($argsList -join ' ')"
Write-Host "[moev-worker] Firewall Windows recomendado: New-NetFirewallRule -DisplayName 'MoEV-RPC' -Direction Inbound -Protocol TCP -LocalPort $Port -RemoteAddress <COORD_IP> -Action Allow"
& $RpcBin @argsList
