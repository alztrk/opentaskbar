# Compiles the lightweight native Win32 updater helper (~20 KB, zero cmd.exe)
param (
    [ValidateSet('x64', 'x86')]
    [string]$Architecture = 'x64',
    [Parameter(Mandatory = $true)]
    [string]$OutputDir,
    [switch]$Force,
    [switch]$NoFallback
)

$ErrorActionPreference = "Stop"

$source = Join-Path $PSScriptRoot "updater.c"
$expectedMachine = if ($Architecture -eq 'x86') { 0x014C } else { 0x8664 }

function Get-PeMachine {
    param ([string]$Path)
    $stream = $null
    try {
        $stream = [IO.File]::OpenRead($Path)
        $reader = [IO.BinaryReader]::new($stream)
        if ($reader.ReadUInt16() -ne 0x5A4D) { return 0 }
        $stream.Position = 0x3C
        $offset = $reader.ReadInt32()
        if ($offset -le 0 -or ($offset + 6) -gt $stream.Length) { return 0 }
        $stream.Position = $offset
        if ($reader.ReadUInt32() -ne 0x00004550) { return 0 }
        return $reader.ReadUInt16()
    } catch {
        return 0
    } finally {
        if ($stream) { $stream.Dispose() }
    }
}

if (-not (Test-Path -LiteralPath $OutputDir -PathType Container)) {
    New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null
}
$outputExe = Join-Path $OutputDir "OpenTaskbarUpdater.exe"

if (-not $Force -and (Test-Path -LiteralPath $outputExe -PathType Leaf) `
    -and (Get-PeMachine -Path $outputExe) -eq $expectedMachine `
    -and (Get-Item $outputExe).LastWriteTimeUtc -ge (Get-Item $source).LastWriteTimeUtc) {
    exit 0
}

$objectFile = Join-Path $env:TEMP ("opentaskbar-updater-{0}-{1}.obj" -f $Architecture, $PID)
if (Test-Path -LiteralPath $objectFile) { Remove-Item -LiteralPath $objectFile -Force }
$env:SOURCE_DATE_EPOCH = '315532800'

function Test-CompiledBinary {
    if (-not (Test-Path -LiteralPath $outputExe -PathType Leaf)) { return $false }
    $machine = Get-PeMachine -Path $outputExe
    if ($machine -eq $expectedMachine) { return $true }
    Remove-Item -LiteralPath $outputExe -Force -ErrorAction SilentlyContinue
    return $false
}

function Invoke-Compiler {
    param ([string]$Label, [scriptblock]$Compile)
    try {
        & $Compile | Out-Null
        if ($LASTEXITCODE -eq 0 -and (Test-CompiledBinary)) {
            return $true
        }
    } catch {
        Write-Warning "$Label failed: $_"
    } finally {
        Remove-Item -LiteralPath $objectFile -Force -ErrorAction SilentlyContinue
    }
    return $false
}

$gcc = $null
$gccCmd = Get-Command gcc.exe -ErrorAction SilentlyContinue
if ($gccCmd) {
    $gcc = $gccCmd.Source
} elseif (Test-Path "C:\Strawberry\c\bin\gcc.exe") {
    $gcc = "C:\Strawberry\c\bin\gcc.exe"
}
if ($gcc) {
    $gccArch = if ($Architecture -eq 'x86') { '-m32' } else { '' }
    $built = Invoke-Compiler -Label "GCC $gcc" -Compile {
        if ($gccArch) { & $gcc -O2 -s $gccArch -municode -mwindows $source -o $outputExe -luser32 -lshell32 -lbcrypt }
        else { & $gcc -O2 -s -municode -mwindows $source -o $outputExe -luser32 -lshell32 -lbcrypt }
    }
    if ($built) { exit 0 }
}

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
if (Test-Path $vswhere) {
    $vsPath = & $vswhere -latest -products '*' -requires 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64' -property installationPath
    $vcvarsall = if ($vsPath) { Join-Path $vsPath 'VC\Auxiliary\Build\vcvarsall.bat' }
    if ($vcvarsall -and (Test-Path $vcvarsall)) {
        $cmdFile = Join-Path $env:TEMP ("opentaskbar-updater-{0}-{1}.cmd" -f $Architecture, $PID)
        $batch = @"
@echo off
call "$vcvarsall" $Architecture
if errorlevel 1 exit /b 1
cl.exe /nologo /O2 /W4 /Brepro /Fo:"$objectFile" /Fe:"$outputExe" "$source" user32.lib shell32.lib bcrypt.lib /link /subsystem:windows
exit /b %errorlevel%
"@
        try {
            Set-Content -LiteralPath $cmdFile -Value $batch -Encoding ASCII
            $built = Invoke-Compiler -Label "MSVC ($Architecture)" -Compile { & cmd.exe /c $cmdFile }
            if ($built) { exit 0 }
        } finally {
            Remove-Item -LiteralPath $cmdFile -Force -ErrorAction SilentlyContinue
        }
    }
}

throw "Failed to compile OpenTaskbarUpdater.exe for $Architecture."
