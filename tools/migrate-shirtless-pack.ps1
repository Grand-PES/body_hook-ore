<#
.SYNOPSIS
    Migrates a legacy ShirtlessCelebration LiveCPK pack into the unified
    body_hook `Asset\model\character\face\real\<id>\` layout.
.DESCRIPTION
    Click-to-run ready: place this script next to an `Asset\` folder (or a legacy
    ShirtlessCelebration folder) and run it to generate `.\Shirtless\Asset\...`.
    Optional `-Source`, `-Destination`, and `-WhatIf` parameters are supported for CLI use.
    - Preserves global `parts\{naked,torso,undershirt}\` and `parts\shirtless\{shorts,lower}\` (skipping `*.disabled`).
    - Moves `players\<id>\` and `parts\shirtless\players\<id>\` assets into `face\real\<id>\#Win\` and `sourceimages\#windx11\`.
    - Normalizes flat `face\real\<id>\sourceimages\*.ftex` files into `face\real\<id>\sourceimages\#windx11\`.
    - Converts `[id]` entries from `shirtless_player_profiles.ini` into `Asset\model\character\face\real\<id>\body.ini`.
#>
[CmdletBinding(SupportsShouldProcess = $true)]
param(
    [string]$Source = '',
    [string]$Destination = ''
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if ([string]::IsNullOrWhiteSpace($Source)) {
    $Source = if ($PSScriptRoot) { $PSScriptRoot } else { (Get-Location).Path }
}
if ([string]::IsNullOrWhiteSpace($Destination)) {
    $Destination = Join-Path $Source 'Shirtless'
}

$destNorm = [System.IO.Path]::GetFullPath($Destination).TrimEnd('\')

function Resolve-SourceAssetRoot {
    param([string]$Root)
    if (-not (Test-Path -LiteralPath $Root)) {
        throw "Source path not found: $Root"
    }
    $resolved = (Resolve-Path -LiteralPath $Root).Path
    if (Test-Path -LiteralPath (Join-Path $resolved 'Asset\model\character')) {
        return $resolved
    }
    $nested = Join-Path $resolved 'livecpk\ShirtlessCelebration'
    if (Test-Path -LiteralPath (Join-Path $nested 'Asset\model\character')) {
        return $nested
    }
    $candidate = Get-ChildItem -LiteralPath $resolved -Directory -Recurse -Depth 3 -ErrorAction SilentlyContinue |
        Where-Object {
            $full = [System.IO.Path]::GetFullPath($_.FullName).TrimEnd('\')
            ($full -ne $destNorm) -and (-not $full.StartsWith($destNorm + '\', [System.StringComparison]::OrdinalIgnoreCase)) -and
            (Test-Path -LiteralPath (Join-Path $_.FullName 'Asset\model\character'))
        } |
        Select-Object -First 1
    if ($null -ne $candidate) {
        return $candidate.FullName
    }
    throw "Could not find Asset\model\character under: $resolved"
}

function Copy-MigratedFile {
    param(
        [string]$SrcFile,
        [string]$DstFile
    )
    $dstDir = Split-Path -Parent $DstFile
    if ($PSCmdlet.ShouldProcess($DstFile, "Copy from $SrcFile")) {
        if (-not (Test-Path -LiteralPath $dstDir)) {
            $null = New-Item -ItemType Directory -Path $dstDir -Force
        }
        Copy-Item -LiteralPath $SrcFile -Destination $DstFile -Force
    }
}

$srcPackRoot = Resolve-SourceAssetRoot -Root $Source
$srcChar = Join-Path $srcPackRoot 'Asset\model\character'
$dstChar = Join-Path $Destination 'Asset\model\character'

$sharedDirs = @('parts\naked', 'parts\torso', 'parts\undershirt', 'parts\shirtless\shorts', 'parts\shirtless\lower')

$sharedCount = 0
foreach ($relDir in $sharedDirs) {
    $dirPath = Join-Path $srcChar $relDir
    if (-not (Test-Path -LiteralPath $dirPath)) {
        continue
    }
    foreach ($f in Get-ChildItem -LiteralPath $dirPath -Recurse -File) {
        if ($f.Extension -ieq '.disabled') {
            continue
        }
        $sub = $f.FullName.Substring($srcChar.Length).TrimStart('\')
        $dstFile = Join-Path $dstChar $sub
        Copy-MigratedFile -SrcFile $f.FullName -DstFile $dstFile
        $sharedCount++
    }
}

$playerCount = 0

# 1. Legacy Asset\model\character\players\<id>\*.fmdl
$legacyPlayersDir = Join-Path $srcChar 'players'
if (Test-Path -LiteralPath $legacyPlayersDir) {
    foreach ($pdir in Get-ChildItem -LiteralPath $legacyPlayersDir -Directory) {
        if ($pdir.Name -notmatch '^\d+$') { continue }
        foreach ($f in Get-ChildItem -LiteralPath $pdir.FullName -File -Filter '*.fmdl') {
            $dstFile = Join-Path $dstChar "face\real\$($pdir.Name)\#Win\$($f.Name)"
            Copy-MigratedFile -SrcFile $f.FullName -DstFile $dstFile
            $playerCount++
        }
    }
}

# 2. Legacy Asset\model\character\parts\shirtless\players\<id>\<variant>\...
$spPlayersDir = Join-Path $srcChar 'parts\shirtless\players'
if (Test-Path -LiteralPath $spPlayersDir) {
    foreach ($pdir in Get-ChildItem -LiteralPath $spPlayersDir -Directory) {
        if ($pdir.Name -notmatch '^\d+$') { continue }
        foreach ($variant in @('naked', 'undershirt')) {
            $vDir = Join-Path $pdir.FullName $variant
            if (-not (Test-Path -LiteralPath $vDir)) { continue }
            foreach ($f in Get-ChildItem -LiteralPath $vDir -Recurse -File) {
                if ($f.Extension -ieq '.fmdl') {
                    $dstFile = Join-Path $dstChar "face\real\$($pdir.Name)\#Win\$($f.Name)"
                    Copy-MigratedFile -SrcFile $f.FullName -DstFile $dstFile
                    $playerCount++
                }
                elseif ($f.Extension -ieq '.ftex') {
                    $dstFile = Join-Path $dstChar "face\real\$($pdir.Name)\sourceimages\#windx11\$($f.Name)"
                    Copy-MigratedFile -SrcFile $f.FullName -DstFile $dstFile
                    $playerCount++
                }
            }
        }
    }
}

# 3. Existing Asset\model\character\face\real\<id>\...
$faceRealDir = Join-Path $srcChar 'face\real'
if (Test-Path -LiteralPath $faceRealDir) {
    foreach ($pdir in Get-ChildItem -LiteralPath $faceRealDir -Directory) {
        if ($pdir.Name -notmatch '^\d+$') { continue }
        foreach ($f in Get-ChildItem -LiteralPath $pdir.FullName -Recurse -File) {
            if ($f.Extension -ieq '.disabled') { continue }
            if ($f.Extension -ieq '.fmdl') {
                $dstFile = Join-Path $dstChar "face\real\$($pdir.Name)\#Win\$($f.Name)"
                Copy-MigratedFile -SrcFile $f.FullName -DstFile $dstFile
                $playerCount++
            }
            elseif ($f.Extension -ieq '.ftex') {
                $dstFile = Join-Path $dstChar "face\real\$($pdir.Name)\sourceimages\#windx11\$($f.Name)"
                Copy-MigratedFile -SrcFile $f.FullName -DstFile $dstFile
                $playerCount++
            }
        }
    }
}

# 4. Optional shirtless_player_profiles.ini -> face\real\<id>\body.ini
$profileCandidates = @(
    (Join-Path $Source 'shirtless_player_profiles.ini'),
    (Join-Path (Split-Path -Parent $srcPackRoot) 'shirtless_player_profiles.ini')
)
$profilesIni = $profileCandidates | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1

$iniCount = 0
if ($null -ne $profilesIni) {
    $currentId = $null
    $entries = @{}
    foreach ($rawLine in Get-Content -LiteralPath $profilesIni) {
        $line = $rawLine.Trim()
        if ($line -eq '' -or $line.StartsWith('#') -or $line.StartsWith(';')) { continue }
        if ($line -match '^\[(\d+)\]$') {
            $currentId = $Matches[1]
            if (-not $entries.ContainsKey($currentId)) {
                $entries[$currentId] = @{}
            }
            continue
        }
        if ($null -ne $currentId -and $line -match '^([A-Za-z0-9_]+)\s*=\s*(.+)$') {
            $k = $Matches[1].Trim().ToLowerInvariant()
            $v = $Matches[2].Trim().Trim('"').Trim("'")
            $entries[$currentId][$k] = $v
        }
    }

    foreach ($playerId in ($entries.Keys | Sort-Object)) {
        $kv = $entries[$playerId]
        if ($kv.ContainsKey('enabled') -and $kv['enabled'] -in @('0', 'false', 'no', 'off')) {
            continue
        }
        $lines = @('[shirtless]')
        if ($kv.ContainsKey('mode') -and $kv['mode'] -in @('naked', 'undershirt', 'random')) {
            $lines += "mode = $($kv['mode'])"
        }
        foreach ($skinKey in @('skin_tone', 'fallback_skin', 'skin')) {
            if ($kv.ContainsKey($skinKey) -and $kv[$skinKey] -match '^[1-6]$') {
                $lines += "skin_tone = $($kv[$skinKey])"
                break
            }
        }
        if ($lines.Count -gt 1) {
            $dstIni = Join-Path $dstChar "face\real\$playerId\body.ini"
            $iniDir = Split-Path -Parent $dstIni
            if ($PSCmdlet.ShouldProcess($dstIni, "Write per-player body.ini")) {
                if (-not (Test-Path -LiteralPath $iniDir)) {
                    $null = New-Item -ItemType Directory -Path $iniDir -Force
                }
                [System.IO.File]::WriteAllLines($dstIni, $lines)
            }
            $iniCount++
        }
    }
}

Write-Output ("Output folder: {0}" -f $Destination)
Write-Output ("Migration summary: shared_files={0}, player_files={1}, body_ini={2}" -f $sharedCount, $playerCount, $iniCount)

if ($PSBoundParameters.Count -eq 0 -and [Environment]::UserInteractive -and -not [Console]::IsInputRedirected) {
    $null = Read-Host 'Press Enter to close'
}
