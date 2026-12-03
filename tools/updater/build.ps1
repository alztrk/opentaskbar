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
$scriptPath = if ($PSCommandPath) { $PSCommandPath } else { Join-Path $PSScriptRoot "build.ps1" }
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

function Get-Sha256Hex {
    param ([byte[]]$Bytes)
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $hash = $sha.ComputeHash($Bytes)
        return ([System.BitConverter]::ToString($hash) -replace '-', '').ToLowerInvariant()
    } finally {
        $sha.Dispose()
    }
}

function Get-FileSha256Hex {
    param ([string]$Path)
    return Get-Sha256Hex -Bytes ([System.IO.File]::ReadAllBytes($Path))
}

function Get-BuildStamp {
    param (
        [string]$Arch,
        [uint16]$ExpectedMachine,
        [string]$SourcePath,
        [string]$BuildScriptPath
    )
    $sourceHash = Get-FileSha256Hex -Path $SourcePath
    $scriptHash = Get-FileSha256Hex -Path $BuildScriptPath
    $envPayload = "{0}`0{1}`0{2}" -f ([string]$env:CL), ([string]$env:_CL_), ([string]$env:LINK)
    $envHash = Get-Sha256Hex -Bytes ([System.Text.Encoding]::UTF8.GetBytes($envPayload))
    return (@(
        "schema=1"
        "arch=$Arch"
        ("machine=0x{0:X4}" -f $ExpectedMachine)
        "source_sha256=$sourceHash"
        "script_sha256=$scriptHash"
        "env_sha256=$envHash"
    ) -join "`n") + "`n"
}

function Test-OutputUpToDate {
    param (
        [string]$OutputPath,
        [string]$StampPath,
        [uint16]$ExpectedMachine,
        [string]$ExpectedStamp,
        [string[]]$Inputs
    )
    if (-not (Test-Path -LiteralPath $OutputPath -PathType Leaf)) { return $false }
    if (-not (Test-Path -LiteralPath $StampPath -PathType Leaf)) { return $false }
    if ((Get-PeMachine -Path $OutputPath) -ne $ExpectedMachine) { return $false }
    $outputTime = (Get-Item -LiteralPath $OutputPath).LastWriteTimeUtc
    foreach ($inputPath in $Inputs) {
        if (-not (Test-Path -LiteralPath $inputPath -PathType Leaf)) { return $false }
        if ($outputTime -lt (Get-Item -LiteralPath $inputPath).LastWriteTimeUtc) { return $false }
    }
    try {
        $actualStamp = [System.IO.File]::ReadAllText($StampPath, [System.Text.UTF8Encoding]::new($false))
        return $actualStamp -ceq $ExpectedStamp
    } catch {
        return $false
    }
}

if (-not (Test-Path -LiteralPath $OutputDir -PathType Container)) {
    New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null
}
# Normalize to an absolute path: .NET File APIs resolve relative paths against
# [Environment]::CurrentDirectory, which does not follow Set-Location/Push-Location.
$OutputDir = (Resolve-Path -LiteralPath $OutputDir).Path
$outputExe = Join-Path $OutputDir "OpenTaskbarUpdater.exe"
$stampFile = "$outputExe.stamp"
$expectedStamp = Get-BuildStamp -Arch $Architecture -ExpectedMachine $expectedMachine -SourcePath $source -BuildScriptPath $scriptPath

if (-not $Force -and (Test-OutputUpToDate -OutputPath $outputExe -StampPath $stampFile -ExpectedMachine $expectedMachine -ExpectedStamp $expectedStamp -Inputs @($source, $scriptPath))) {
    exit 0
}

Remove-Item -LiteralPath $stampFile -Force -ErrorAction SilentlyContinue
# Drop any stale binary too, so a failed compile can never leave an old EXE behind.
Remove-Item -LiteralPath $outputExe -Force -ErrorAction SilentlyContinue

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
            [System.IO.File]::WriteAllText($stampFile, $expectedStamp, [System.Text.UTF8Encoding]::new($false))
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
