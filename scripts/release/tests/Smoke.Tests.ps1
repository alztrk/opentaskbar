$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
foreach ($file in @(Get-ChildItem -LiteralPath $root -Filter '*.ps1' -File) + @(Get-Item (Join-Path $root '../release.ps1'))) {
    $tokens = $null
    $errors = $null
    [void][System.Management.Automation.Language.Parser]::ParseFile($file.FullName, [ref]$tokens, [ref]$errors)
    if ($errors.Count) { throw ($errors -join "`n") }
}
. (Join-Path $root 'Context.ps1')
. (Join-Path $root 'Common.ps1')
if ((Get-TagParts 'v0.3.5-dev.2').Channel -ne 'dev.2') { throw 'Dev tag parsing failed.' }
if ((Get-TagParts 'v0.3.5-stable').Version -ne '0.3.5') { throw 'Stable tag parsing failed.' }
$rejected = $false
try { Get-TagParts 'invalid' | Out-Null } catch { $rejected = $true }
if (-not $rejected) { throw 'Invalid tag accepted.' }
if ((Get-ReleaseArchitecture 'win-x64').PeMachine -ne 0x8664) { throw 'x64 mapping failed.' }
if ((Get-ReleaseArchitecture 'win-x86').PeMachine -ne 0x014C) { throw 'x86 mapping failed.' }
$temp = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $temp | Out-Null
try {
    $source = Join-Path $temp 'payload.txt'
    $zip = Join-Path $temp 'payload.zip'
    Set-Content -LiteralPath $source -Value 'release regression'
    New-DeterministicZip -Destination $zip -Entries ([ordered]@{'payload.txt' = $source})
    Assert-ZipEntryHash -ZipPath $zip -EntryName 'payload.txt' -ExpectedHash (Get-Sha256 $source)
    $first = Get-Sha256 $zip
    New-DeterministicZip -Destination $zip -Entries ([ordered]@{'payload.txt' = $source})
    if ((Get-Sha256 $zip) -ne $first) { throw 'ZIP is not deterministic.' }
} finally { Remove-Item -LiteralPath $temp -Recurse -Force }
Write-Host 'Release regression checks passed.'

# Exercise the public CLI without invoking any packaging tools.
$entry = Join-Path $root '../release.ps1'
$helpText = (& $entry --help | Out-String)
if ($helpText -notmatch 'SkipTargetInstall' -or $helpText -notmatch 'Plan') { throw 'CLI help is incomplete.' }
$planText = (& $entry -Step all -Plan | Out-String)
foreach ($name in @('portable:x64', 'portable:x86', 'msi:x64', 'msix:x86', 'package', 'manifests')) {
    if ($planText -notmatch [regex]::Escape($name)) { throw "Missing planned operation: $name" }
}
