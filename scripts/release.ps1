<#
.SYNOPSIS
    Single entry point for OpenTaskbar release packaging steps.

.DESCRIPTION
    Every step prints its own progress; the script ends with one consolidated
    summary (status, detail and failure count) and exits non-zero on failure.

    Steps: portable, msi, msix, package, manifests, all.

.PARAMETER Step
    Operations to run in dependency order. Defaults to all.
.PARAMETER Runtime
    Target architecture for individual build steps. All builds both architectures.
.PARAMETER Tag
    Release tag, e.g. v0.3.5-dev.2 or v0.3.5-stable.
.PARAMETER RepoRoot
    Override the repository root.
.PARAMETER OutputDir
    Override the portable and release artifact directory.
.PARAMETER MsiDir
    Override the MSI output directory.
.PARAMETER MsixDir
    Override the MSIX output directory.
.PARAMETER WixVersion
    Required WiX tool version (default 5.0.2).
.PARAMETER Version
    Legacy MSIX version argument retained for compatibility.
.PARAMETER Commit
    Commit identifier recorded in release metadata.
.PARAMETER SkipTargetInstall
    Do not install missing Rust targets.
.PARAMETER InstallTool
    Allow installation of the required WiX tool and extension.
.PARAMETER SignForLocalTest
    Sign MSIX for local testing only.
.PARAMETER Prerelease
    Mark the release as prerelease; dev tags also imply this.
.PARAMETER Help
    Show usage without creating directories or building.
.PARAMETER Plan
    Print selected operations without executing them.
.EXAMPLE
    ./scripts/release.ps1 --help
.EXAMPLE
    ./scripts/release.ps1 -Step portable -Runtime win-x64 -SkipTargetInstall
.EXAMPLE
    ./scripts/release.ps1 -Step msi -Runtime win-x64 -InstallTool
.EXAMPLE
    ./scripts/release.ps1 -Step all -Tag v0.3.5-stable -Plan
#>
[CmdletBinding()]
param (
    [ValidateSet('portable', 'msi', 'msix', 'manifests', 'package', 'all')]
    [string[]]$Step = @('all'),
    [ValidateSet('win-x64', 'win-x86')]
    [string]$Runtime = 'win-x64',
    [string]$Tag = '',
    [string]$RepoRoot = '',
    [string]$OutputDir = '',
    [string]$MsiDir = '',
    [string]$MsixDir = '',
    [string]$WixVersion = '5.0.2',
    [string]$Version = '',
    [string]$Commit = '',
    [switch]$SkipTargetInstall,
    [switch]$InstallTool,
    [switch]$SignForLocalTest,
    [switch]$Prerelease,
    [Alias('-help', 'h', '?')]
    [switch]$Help,
    [Alias('-plan')]
    [switch]$Plan
)

# Help is deliberately handled before loading modules or resolving paths.
if ($Help) {
    Get-Help -Name $PSCommandPath -Full
    return
}

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression -ErrorAction SilentlyContinue

. (Join-Path $PSScriptRoot 'release/Context.ps1')

. (Join-Path $PSScriptRoot 'release/Common.ps1')

. (Join-Path $PSScriptRoot 'release/Steps.ps1')

#region Dispatch

function Get-Operations {
    param([string[]]$Steps, [string]$FallbackRuntime, [bool]$RunAll)
    $names = foreach ($name in $Steps) {
        if ($name -eq 'all') { @('portable', 'msi', 'msix', 'package', 'manifests') } else { $name }
    }
    $requested = @($names | Select-Object -Unique)
    $names = @('portable', 'msi', 'msix', 'package', 'manifests' | Where-Object { $_ -in $requested })
    $runtimes = if ($RunAll) { @('win-x64', 'win-x86') } else { @($FallbackRuntime) }
    $operations = @()
    foreach ($name in $names) {
        if ($name -in @('portable', 'msi', 'msix')) {
            foreach ($runtime in $runtimes) {
                $operations += [pscustomobject]@{
                    Step = $name; Runtime = $runtime; Name = '{0}:{1}' -f $name, ($runtime -split '-')[-1]
                }
            }
        } else {
            $operations += [pscustomobject]@{ Step = $name; Runtime = $null; Name = $name }
        }
    }
    return $operations
}

# Resolve the execution plan before creating output directories.
$operations = @(Get-Operations -Steps $Step -FallbackRuntime $Runtime -RunAll ($Step -contains 'all'))
if ($Plan) {
    $operations | Format-Table Name, Step, Runtime -AutoSize
    return
}

$context = New-ReleaseContext
$handlers = @{
    portable  = { param($op) Invoke-PortableStep -Context $context -TargetRuntime $op.Runtime }
    msi       = { param($op) Invoke-MsiStep -Context $context -TargetRuntime $op.Runtime }
    msix      = { param($op) Invoke-MsixStep -Context $context -TargetRuntime $op.Runtime }
    package   = { param($op) Invoke-PackageStep -Context $context }
    manifests = { param($op) Invoke-ManifestsStep -Context $context }
}

# Skip dependent operations after a prerequisite failure.
foreach ($operation in $operations) {
    $blocked = @($script:StepResults | Where-Object {
        $_.Status -ne 'OK' -and (
            ($operation.Step -in @('msi', 'msix') -and $_.Step -eq ('portable:' + (Get-ReleaseArchitecture $operation.Runtime).Name)) -or
            ($operation.Step -eq 'package') -or
            ($operation.Step -eq 'manifests' -and $_.Step -eq 'package')
        )
    })
    if ($blocked.Count -gt 0) {
        Add-StepResult -Name $operation.Name -Status 'SKIPPED' -Detail 'A prerequisite failed.'
        continue
    }
    try {
        $detail = & $handlers[$operation.Step] $operation
        Add-StepResult -Name $operation.Name -Status 'OK' -Detail ([string]$detail)
    } catch {
        Add-StepResult -Name $operation.Name -Status 'FAIL' -Detail $_.Exception.Message
        Write-Host ('  ERROR in {0}: {1}' -f $operation.Name, $_.Exception.Message) -ForegroundColor Red
    }
}

$failed = Show-StepSummary
if ($failed -gt 0) { throw "$failed release step(s) failed." }
#endregion
