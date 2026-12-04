<#
.SYNOPSIS
Measures stable and nightly-only Rust compile speed options on the current commit.

.DESCRIPTION
Runs each selected scenario in its own isolated CARGO_TARGET_DIR with the CI debug profile
(CARGO_PROFILE_DEV_DEBUG=0, CARGO_PROFILE_TEST_DEBUG=0, CARGO_INCREMENTAL=0) and records:

  clean        cargo build --locked -p <Package> --timings (cold target directory)
  tests        cargo test --locked --workspace --no-run (on top of the clean build)
  incr-prime   the same build with CARGO_INCREMENTAL=1, to create incremental state
  incr-touch   the same build after a one-file edit of <TouchFile>; the edit is always reverted

Nothing here changes Cargo.toml, .cargo/config.toml, rust-toolchain files or the default rustup
toolchain. Nightly options are passed only through `cargo +<toolchain>`, `-Z` flags, `--config`
TOML files in the output directory and environment variables of the child process, so they cannot
reach CI or release builds. Results go to <OutputDir>/summary.json and summary.md.

Scenarios:
  stable              stable toolchain, no experimental flags (baseline)
  nightly             nightly toolchain, no -Z speed flags (separates toolchain delta from flags)
  parallel-frontend   nightly + RUSTFLAGS=-Zthreads=<FrontendThreads>
  jobs-frontend       nightly + RUSTFLAGS="-Zunstable-options --jobs-frontend=<FrontendThreads>"
  hint-windows        nightly + -Zprofile-hint-mostly-unused for every `windows` version in Cargo.lock
  hint-windows-sys    nightly + -Zprofile-hint-mostly-unused for every `windows-sys` version
  section-timings     nightly + -Zsection-timings (diagnostic only)
  build-analysis      nightly + -Zbuild-analysis (diagnostic only)
  cranelift           nightly + -Zcodegen-backend with profile.dev.codegen-backend = "cranelift"

.PARAMETER Scenario
Scenarios to run. Defaults to all of them.

.PARAMETER Package
Package to build for the clean and incremental phases. Defaults to opentaskbar-app.

.PARAMETER StableToolchain
Toolchain used by the stable scenario. Defaults to stable.

.PARAMETER NightlyToolchain
Toolchain used by every other scenario. Defaults to nightly.

.PARAMETER FrontendThreads
Thread count for the parallel front end scenarios. Defaults to 8.

.PARAMETER TouchFile
Repository-relative file edited for the incremental rebuild. Restored byte for byte afterwards.

.PARAMETER OutputDir
Where results and per-scenario target directories are written. Defaults to
artifacts/bench-nightly-compile-<timestamp> under the repository root.

.PARAMETER SkipTests
Skip the test compile phase.

.PARAMETER SkipIncremental
Skip the incremental phases.

.PARAMETER KeepTargets
Keep each scenario's target directory. By default it is deleted after the scenario.

.PARAMETER WaitForIdleSeconds
Before each phase, wait up to this many seconds until no other cargo or rustc process is running.
The default is 0 (do not wait). Overlap is recorded either way.

.PARAMETER InstallCranelift
Install the rustc-codegen-cranelift-preview component on the nightly toolchain when it is missing.
Without it the cranelift scenario is skipped when the component is absent.

.PARAMETER SummaryOnly
Rebuild summary.json and summary.md from the results already saved in OutputDir and exit.

.PARAMETER DryRun
Print the resolved plan and exit without building anything.

.EXAMPLE
./tools/benchmark-nightly-compile.ps1 -DryRun

.EXAMPLE
./tools/benchmark-nightly-compile.ps1 -Scenario stable,nightly,parallel-frontend -WaitForIdleSeconds 600
#>
[CmdletBinding()]
param(
    [string[]]$Scenario = @('stable', 'nightly', 'parallel-frontend', 'jobs-frontend', 'hint-windows', 'hint-windows-sys', 'section-timings', 'build-analysis', 'cranelift'),
    [string]$Package = 'opentaskbar-app',
    [string]$StableToolchain = 'stable',
    [string]$NightlyToolchain = 'nightly',
    [ValidateRange(1, 64)][int]$FrontendThreads = 8,
    [string]$TouchFile = 'crates/opentaskbar-app/src/window_picker.rs',
    [string]$OutputDir,
    [switch]$SkipTests,
    [switch]$SkipIncremental,
    [switch]$KeepTargets,
    [ValidateRange(0, 7200)][int]$WaitForIdleSeconds = 0,
    [switch]$InstallCranelift,
    [switch]$SummaryOnly,
    [switch]$DryRun
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
# Keep decimal points in logs and reports regardless of the machine locale.
[System.Threading.Thread]::CurrentThread.CurrentCulture = [System.Globalization.CultureInfo]::InvariantCulture

$knownScenarios = @('stable', 'nightly', 'parallel-frontend', 'jobs-frontend', 'hint-windows', 'hint-windows-sys', 'section-timings', 'build-analysis', 'cranelift')
# `pwsh -File` passes "a,b" as one string, so accept comma separated values as well.
$Scenario = @($Scenario | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })
foreach ($name in $Scenario) {
    if ($knownScenarios -notcontains $name) { throw "Unknown scenario '$name'. Known: $($knownScenarios -join ', ')" }
}
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
if (-not $OutputDir) { $OutputDir = Join-Path $repoRoot "artifacts/bench-nightly-compile-$stamp" }
# Resolve relative paths against the PowerShell location, not the process working directory.
$OutputDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDir)
$baselineScenarios = @('stable', 'nightly')
$buildProcessNames = @('cargo', 'rustc', 'rust-lld', 'link', 'cl', 'rustdoc', 'clippy-driver', 'cargo-clippy')
# Variables that would change the comparison if they were already set in the caller's shell.
$ambientVariables = @('RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS', 'RUSTC_WRAPPER', 'RUSTC_WORKSPACE_WRAPPER', 'CARGO_BUILD_RUSTFLAGS', 'CARGO_BUILD_TARGET', 'CARGO_BUILD_JOBS', 'CARGO_TARGET_DIR', 'CARGO_BUILD_BUILD_DIR')

function Get-ToolchainVersion([string]$Toolchain) {
    try {
        $text = (& rustc "+$Toolchain" --version 2>$null | Out-String).Trim()
        if ($LASTEXITCODE -eq 0 -and $text) { return $text }
    } catch { }
    return $null
}

function Get-NamedPackageSpecs([string]$Name) {
    # `windows` and `windows-sys` exist in several versions; a profile override by bare name is ambiguous.
    $lock = [System.IO.File]::ReadAllText((Join-Path $repoRoot 'Cargo.lock'))
    $pattern = '\[\[package\]\]\r?\nname = "' + [regex]::Escape($Name) + '"\r?\nversion = "([^"]+)"'
    return @([regex]::Matches($lock, $pattern) | ForEach-Object { "$Name@$($_.Groups[1].Value)" } | Sort-Object -Unique)
}

function Assert-NoConfiguredRustflags {
    # RUSTFLAGS replaces (does not merge with) target.*.rustflags and build.rustflags from config files.
    # Linking is configured through target.<triple>.linker, which RUSTFLAGS does not touch, but a future
    # rustflags entry would be silently dropped, so refuse to run an unfair comparison.
    foreach ($name in @('config.toml', 'config')) {
        $path = Join-Path $repoRoot ".cargo/$name"
        if ((Test-Path -LiteralPath $path) -and (Select-String -LiteralPath $path -Pattern '^\s*rustflags\s*=' -Quiet)) {
            throw "$path defines rustflags. RUSTFLAGS would override them; merge the flags into the scenario first."
        }
    }
}

function New-ConfigFile([string]$Name, [string]$Content) {
    $path = Join-Path $OutputDir "config-$Name.toml"
    if (-not $DryRun) {
        New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null
        [System.IO.File]::WriteAllText($path, $Content, (New-Object System.Text.UTF8Encoding($false)))
    }
    return $path
}

function Get-ScenarioPlan([string]$Name) {
    $plan = [ordered]@{
        name      = $Name
        toolchain = $NightlyToolchain
        env       = [ordered]@{}
        cargoArgs = @()
        note      = ''
    }
    switch ($Name) {
        'stable' { $plan.toolchain = $StableToolchain }
        'nightly' { }
        'parallel-frontend' { $plan.env['RUSTFLAGS'] = "-Zthreads=$FrontendThreads" }
        'jobs-frontend' { $plan.env['RUSTFLAGS'] = "-Zunstable-options --jobs-frontend=$FrontendThreads" }
        { $_ -in 'hint-windows', 'hint-windows-sys' } {
            $crate = if ($Name -eq 'hint-windows') { 'windows' } else { 'windows-sys' }
            $specs = @(Get-NamedPackageSpecs $crate)
            if ($specs.Count -eq 0) { throw "No package named $crate in Cargo.lock" }
            $toml = ($specs | ForEach-Object { "[profile.dev.package.`"$_`"]`nhint-mostly-unused = true`n" }) -join "`n"
            $plan.cargoArgs = @('-Zprofile-hint-mostly-unused', '--config', (New-ConfigFile $Name $toml))
            $plan.note = ($specs -join ', ')
        }
        'section-timings' { $plan.cargoArgs = @('-Zsection-timings') }
        'build-analysis' {
            $plan.cargoArgs = @('-Zbuild-analysis', '--config', (New-ConfigFile $Name "[build.analysis]`nenabled = true`n"))
        }
        'cranelift' {
            $plan.cargoArgs = @('-Zcodegen-backend', '--config', (New-ConfigFile $Name "[profile.dev]`ncodegen-backend = `"cranelift`"`n"))
        }
    }
    return $plan
}

function ConvertTo-ArgumentString([string[]]$Arguments) {
    return ($Arguments | ForEach-Object { if ($_ -match '[\s"]') { '"' + $_.Replace('"', '\"') + '"' } else { $_ } }) -join ' '
}

function Get-ForeignBuildProcesses([int[]]$OwnRoots) {
    $all = @(Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name)
    $own = New-Object 'System.Collections.Generic.HashSet[int]'
    foreach ($id in $OwnRoots) { [void]$own.Add($id) }
    do {
        $before = $own.Count
        foreach ($process in $all) { if ($own.Contains([int]$process.ParentProcessId)) { [void]$own.Add([int]$process.ProcessId) } }
    } while ($own.Count -ne $before)
    return @($all | Where-Object { -not $own.Contains([int]$_.ProcessId) -and ($buildProcessNames -contains ($_.Name -replace '\.exe$', '').ToLowerInvariant()) })
}

function Wait-ForIdleHost {
    if ($WaitForIdleSeconds -le 0) { return 0 }
    $started = Get-Date
    while (((Get-Date) - $started).TotalSeconds -lt $WaitForIdleSeconds) {
        if (@(Get-ForeignBuildProcesses @()).Count -eq 0) { break }
        Start-Sleep -Seconds 5
    }
    return [math]::Round(((Get-Date) - $started).TotalSeconds, 1)
}

function Invoke-Phase {
    param([string]$Scenario, [string]$Phase, [string[]]$CargoArguments, [hashtable]$Environment, [string]$LogDirectory)

    $waited = Wait-ForIdleHost
    $saved = @{}
    foreach ($key in $Environment.Keys) {
        $saved[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
        [Environment]::SetEnvironmentVariable($key, $Environment[$key], 'Process')
    }
    $outLog = Join-Path $LogDirectory "$Scenario-$Phase.out.log"
    $errLog = Join-Path $LogDirectory "$Scenario-$Phase.err.log"
    $samples = 0; $foreignSamples = 0; $maxForeign = 0; $cpuTotal = 0.0
    $foreignNames = New-Object 'System.Collections.Generic.HashSet[string]'
    try {
        $watch = [System.Diagnostics.Stopwatch]::StartNew()
        $process = Start-Process -FilePath (Get-Command cargo -CommandType Application | Select-Object -First 1).Source `
            -ArgumentList (ConvertTo-ArgumentString $CargoArguments) -WorkingDirectory $repoRoot -NoNewWindow -PassThru `
            -RedirectStandardOutput $outLog -RedirectStandardError $errLog
        $null = $process.Handle
        while (-not $process.HasExited) {
            $foreign = @(Get-ForeignBuildProcesses @($process.Id))
            $samples++
            if ($foreign.Count -gt 0) {
                $foreignSamples++
                if ($foreign.Count -gt $maxForeign) { $maxForeign = $foreign.Count }
                foreach ($item in $foreign) { [void]$foreignNames.Add(($item.Name -replace '\.exe$', '').ToLowerInvariant()) }
            }
            $load = (Get-CimInstance Win32_Processor | Measure-Object -Property LoadPercentage -Average).Average
            if ($null -ne $load) { $cpuTotal += [double]$load }
            [void]$process.WaitForExit(1500)
        }
        $process.WaitForExit()
        $watch.Stop()
        $exitCode = $process.ExitCode
        try {
            $elapsedSeconds = ($process.ExitTime - $process.StartTime).TotalSeconds
        } catch {
            $elapsedSeconds = $watch.Elapsed.TotalSeconds
        }
    } finally {
        foreach ($key in $saved.Keys) { [Environment]::SetEnvironmentVariable($key, $saved[$key], 'Process') }
    }
    $result = [ordered]@{
        phase            = $Phase
        command          = 'cargo ' + (ConvertTo-ArgumentString $CargoArguments)
        seconds          = [math]::Round($elapsedSeconds, 2)
        exitCode         = $exitCode
        status           = if ($exitCode -eq 0) { 'ok' } else { 'failed' }
        idleWaitSeconds  = $waited
        samples          = $samples
        foreignSamples   = $foreignSamples
        maxForeignProcs  = $maxForeign
        foreignProcesses = @($foreignNames | Sort-Object)
        avgCpuPercent    = if ($samples -gt 0) { [math]::Round($cpuTotal / $samples, 1) } else { $null }
        errorTail        = @()
    }
    if ($exitCode -ne 0 -and (Test-Path -LiteralPath $errLog)) { $result.errorTail = @(Get-Content -LiteralPath $errLog -Tail 25) }
    $label = "{0,-18} {1,-11} {2,8:N1}s  {3}" -f $Scenario, $Phase, $result.seconds, $result.status
    Write-Host $label
    return $result
}

function Get-TimingSummary([string]$TargetDirectory, [string]$Destination) {
    $report = Join-Path $TargetDirectory 'cargo-timings/cargo-timing.html'
    if (-not (Test-Path -LiteralPath $report)) { return $null }
    Copy-Item -LiteralPath $report -Destination $Destination -Force
    $html = [System.IO.File]::ReadAllText($report)
    $match = [regex]::Match($html, 'const UNIT_DATA = (\[.*?\r?\n\]);', 'Singleline')
    if (-not $match.Success) { return $null }
    # Windows PowerShell 5.1 returns a JSON array as one object; the pipeline unrolls it.
    $units = @((ConvertFrom-Json $match.Groups[1].Value) | ForEach-Object { $_ })
    $compile = @($units | Where-Object { $_.mode -ne 'run-custom-build' -and "$($_.target)" -notmatch 'build script' })
    $key = New-Object System.Collections.Generic.List[object]
    foreach ($name in @('windows', 'windows-sys', 'gpui', $Package)) {
        $sortKey = { (([string]$_.version -replace '[-+].*$', '') -split '\.' | ForEach-Object { $_.PadLeft(8, '0') }) -join '.' }
        foreach ($unit in ($compile | Where-Object { $_.name -eq $name } | Sort-Object $sortKey)) {
            $sections = @{}
            foreach ($section in @($unit.sections)) {
                if ($section -and $section.Count -ge 2) { $sections[[string]$section[0]] = [math]::Round($section[1].end - $section[1].start, 2) }
            }
            $key.Add([ordered]@{ name = $unit.name; version = $unit.version; seconds = [double]$unit.duration; sections = $sections })
        }
    }
    return [ordered]@{
        units           = $units.Count
        sumUnitSeconds  = [math]::Round(($units | Measure-Object -Property duration -Sum).Sum, 1)
        keyUnits        = $key.ToArray()
        report          = (Split-Path -Leaf $Destination)
    }
}

function Get-FlagEvidence([string]$ErrLog) {
    if (-not (Test-Path -LiteralPath $ErrLog)) { return $null }
    $running = @(Select-String -LiteralPath $ErrLog -Pattern '^\s*Running `' | ForEach-Object { $_.Line })
    $count = { param($pattern) @($running | Where-Object { $_ -match $pattern }).Count }
    $hintCrates = @($running | Where-Object { $_ -match 'hint-mostly-unused' } | ForEach-Object { if ($_ -match '--crate-name (\S+)') { $Matches[1] } } | Sort-Object -Unique)
    return [ordered]@{
        rustcInvocations    = $running.Count
        withLinkerRustLld   = (& $count '-C linker=\S*rust-lld')
        withZThreads        = (& $count '-Zthreads=')
        withJobsFrontend    = (& $count '--jobs-frontend=')
        withHintMostlyUnused = (& $count 'hint-mostly-unused')
        hintCrates          = $hintCrates
        withCraneliftBackend = (& $count 'codegen-backend=cranelift')
    }
}

function Remove-ScenarioTarget([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path)) { return }
    $item = Get-Item -LiteralPath $Path -Force
    if ($item.LinkType) { throw "Refusing to delete link $Path ($($item.LinkType))" }
    if (-not $Path.StartsWith($OutputDir, [System.StringComparison]::OrdinalIgnoreCase)) { throw "Refusing to delete outside the output directory: $Path" }
    Remove-Item -LiteralPath $Path -Recurse -Force
}

function Invoke-Scenario([System.Collections.IDictionary]$Plan) {
    $name = $Plan.name
    $targetDirectory = Join-Path $OutputDir "target-$name"
    $logDirectory = Join-Path $OutputDir 'logs'
    $timingDirectory = Join-Path $OutputDir 'timings'
    foreach ($directory in @($logDirectory, $timingDirectory)) { New-Item -ItemType Directory -Force -Path $directory | Out-Null }
    $scenarioResult = [ordered]@{
        scenario  = $name
        toolchain = $Plan.toolchain
        rustc     = Get-ToolchainVersion $Plan.toolchain
        note      = $Plan.note
        env       = $Plan.env
        cargoArgs = $Plan.cargoArgs
        status    = 'ok'
        phases    = @()
        timings   = $null
        evidence  = $null
    }
    $commonEnvironment = [ordered]@{
        CARGO_TARGET_DIR         = $targetDirectory
        CARGO_PROFILE_DEV_DEBUG  = '0'
        CARGO_PROFILE_TEST_DEBUG = '0'
        CARGO_INCREMENTAL        = '0'
    }
    foreach ($key in $Plan.env.Keys) { $commonEnvironment[$key] = $Plan.env[$key] }
    $cargo = @("+$($Plan.toolchain)")
    $analysisLog = Join-Path ($(if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' })) 'log'
    $analysisBefore = @()
    if ($name -eq 'build-analysis' -and (Test-Path -LiteralPath $analysisLog)) { $analysisBefore = @(Get-ChildItem -LiteralPath $analysisLog -File | ForEach-Object Name) }

    function Add-Phase($result) {
        $scenarioResult.phases += , $result
        if ($result.status -ne 'ok') { $scenarioResult.status = 'failed' }
    }

    try {
        $clean = Invoke-Phase $name 'clean' ($cargo + @('build', '--locked', '-v', '--timings', '-p', $Package) + $Plan.cargoArgs) $commonEnvironment $logDirectory
        Add-Phase $clean
        if ($clean.status -eq 'ok') {
            $scenarioResult.timings = Get-TimingSummary $targetDirectory (Join-Path $timingDirectory "$name-clean.html")
            $scenarioResult.evidence = Get-FlagEvidence (Join-Path $logDirectory "$name-clean.err.log")
        }
        if ($clean.status -eq 'ok' -and -not $SkipTests) {
            Add-Phase (Invoke-Phase $name 'tests' ($cargo + @('test', '--locked', '--workspace', '--no-run') + $Plan.cargoArgs) $commonEnvironment $logDirectory)
        }
        if ($clean.status -eq 'ok' -and -not $SkipIncremental) {
            $incrementalEnvironment = [ordered]@{}
            foreach ($key in $commonEnvironment.Keys) { $incrementalEnvironment[$key] = $commonEnvironment[$key] }
            $incrementalEnvironment['CARGO_INCREMENTAL'] = '1'
            $buildArguments = $cargo + @('build', '--locked', '-p', $Package) + $Plan.cargoArgs
            $prime = Invoke-Phase $name 'incr-prime' $buildArguments $incrementalEnvironment $logDirectory
            Add-Phase $prime
            if ($prime.status -eq 'ok') {
                $touchPath = Join-Path $repoRoot $TouchFile
                $original = [System.IO.File]::ReadAllBytes($touchPath)
                try {
                    $edit = "`n#[allow(dead_code)]`nconst BENCH_NIGHTLY_COMPILE_TOUCH: u64 = $([DateTime]::UtcNow.Ticks);`n"
                    $bytes = $original + [System.Text.Encoding]::UTF8.GetBytes($edit)
                    [System.IO.File]::WriteAllBytes($touchPath, $bytes)
                    Add-Phase (Invoke-Phase $name 'incr-touch' ($buildArguments + @('-v')) $incrementalEnvironment $logDirectory)
                } finally {
                    [System.IO.File]::WriteAllBytes($touchPath, $original)
                }
                if ($name -eq 'build-analysis') {
                    $reportDirectory = Join-Path $OutputDir 'build-analysis'
                    New-Item -ItemType Directory -Force -Path $reportDirectory | Out-Null
                    foreach ($report in @('sessions', 'rebuilds')) {
                        $savedTarget = [Environment]::GetEnvironmentVariable('CARGO_TARGET_DIR', 'Process')
                        $savedPreference = $ErrorActionPreference
                        [Environment]::SetEnvironmentVariable('CARGO_TARGET_DIR', $targetDirectory, 'Process')
                        try {
                            # cargo prints these reports on stderr; Windows PowerShell 5.1 turns that into errors under 'Stop'.
                            $ErrorActionPreference = 'Continue'
                            $text = & cargo "+$($Plan.toolchain)" -Zbuild-analysis report $report 2>&1 | ForEach-Object { if ($_ -is [System.Management.Automation.ErrorRecord]) { $_.Exception.Message } else { "$_" } } | Out-String
                        } finally {
                            $ErrorActionPreference = $savedPreference
                            [Environment]::SetEnvironmentVariable('CARGO_TARGET_DIR', $savedTarget, 'Process')
                        }
                        [System.IO.File]::WriteAllText((Join-Path $reportDirectory "report-$report.txt"), $text)
                    }
                }
            }
        }
    } catch {
        $scenarioResult.status = 'failed'
        $scenarioResult.error = $_.Exception.Message
        Write-Warning "$name failed: $($_.Exception.Message) at $($_.ScriptStackTrace -replace '\r?\n', ' <- ')"
    } finally {
        if ($name -eq 'build-analysis' -and (Test-Path -LiteralPath $analysisLog)) {
            # Only the logs created by this scenario are copied and removed.
            $reportDirectory = Join-Path $OutputDir 'build-analysis'
            New-Item -ItemType Directory -Force -Path $reportDirectory | Out-Null
            foreach ($file in @(Get-ChildItem -LiteralPath $analysisLog -File | Where-Object { $analysisBefore -notcontains $_.Name })) {
                Copy-Item -LiteralPath $file.FullName -Destination $reportDirectory -Force
                Remove-Item -LiteralPath $file.FullName -Force
            }
        }
        if (-not $KeepTargets) { Remove-ScenarioTarget $targetDirectory }
    }
    return $scenarioResult
}

function Format-Seconds($Value) { if ($null -eq $Value) { 'n/a' } else { '{0:N1}' -f $Value } }

function Get-PhaseSeconds($Result, [string]$Phase) {
    $match = @($Result.phases | Where-Object { $_.phase -eq $Phase -and $_.status -eq 'ok' } | Select-Object -First 1)
    if ($match.Count -eq 0) { return $null }
    return $match[0].seconds
}

function Get-UnitSeconds($Result, [string]$Name) {
    if (-not $Result.timings) { return $null }
    $units = @($Result.timings.keyUnits | Where-Object { $_.name -eq $Name })
    if ($units.Count -eq 0) { return $null }
    # key units are sorted by version, so the last one carries the highest version. A package can have
    # several units at that version (feature sets, lib and bin); the longest one is the one that matters.
    $latest = $units[-1].version
    return (@($units | Where-Object { $_.version -eq $latest }) | Measure-Object -Property seconds -Maximum).Maximum
}

function Get-ContentionLabel($Result) {
    $samples = 0; $foreign = 0; $max = 0
    foreach ($phase in $Result.phases) { $samples += $phase.samples; $foreign += $phase.foreignSamples; if ($phase.maxForeignProcs -gt $max) { $max = $phase.maxForeignProcs } }
    if ($samples -eq 0) { return 'n/a' }
    if ($foreign -eq 0) { return 'none' }
    return "{0}/{1} samples, max {2} procs" -f $foreign, $samples, $max
}

function Save-ScenarioResult($Result) {
    $directory = Join-Path $OutputDir 'results'
    New-Item -ItemType Directory -Force -Path $directory | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $directory "$($Result.scenario).json"), ($Result | ConvertTo-Json -Depth 12), (New-Object System.Text.UTF8Encoding($false)))
}

function Write-Summary($ToolchainVersions) {
    # Every scenario is saved as soon as it finishes, so a later invocation with the same -OutputDir
    # can add more scenarios and the summary always covers all of them.
    $Results = @($knownScenarios | ForEach-Object { Join-Path (Join-Path $OutputDir 'results') "$_.json" } |
            Where-Object { Test-Path -LiteralPath $_ } | ForEach-Object { Get-Content -LiteralPath $_ -Raw | ConvertFrom-Json })
    $json = [ordered]@{
        generated = (Get-Date).ToString('o')
        commit    = (& git -C $repoRoot rev-parse HEAD 2>$null | Out-String).Trim()
        package   = $Package
        cpu       = (Get-CimInstance Win32_Processor | Select-Object -First 1).Name
        logicalCpus = [Environment]::ProcessorCount
        memoryGiB = [math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB, 1)
        toolchains = $ToolchainVersions
        profile   = 'CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 (clean/tests); CARGO_INCREMENTAL=1 (incremental)'
        scenarios = $Results
    }
    [System.IO.File]::WriteAllText((Join-Path $OutputDir 'summary.json'), ($json | ConvertTo-Json -Depth 12), (New-Object System.Text.UTF8Encoding($false)))

    $lines = New-Object System.Collections.Generic.List[string]
    $lines.Add("# Nightly compile evaluation ($Package)")
    $lines.Add('')
    $lines.Add("Commit: ``$($json.commit)``  CPU: $($json.cpu) ($($json.logicalCpus) logical)  RAM: $($json.memoryGiB) GiB")
    foreach ($key in $ToolchainVersions.Keys) { $lines.Add("- ${key}: $($ToolchainVersions[$key])") }
    $lines.Add('')
    $lines.Add('| Scenario | Clean build s | windows unit s | windows-sys unit s | app unit s | Test compile s | Incr prime s | 1-file rebuild s | Host contention | Status |')
    $lines.Add('|---|---:|---:|---:|---:|---:|---:|---:|---|---|')
    foreach ($result in $Results) {
        $row = '| {0} | {1} | {2} | {3} | {4} | {5} | {6} | {7} | {8} | {9} |' -f $result.scenario,
            (Format-Seconds (Get-PhaseSeconds $result 'clean')),
            (Format-Seconds (Get-UnitSeconds $result 'windows')),
            (Format-Seconds (Get-UnitSeconds $result 'windows-sys')),
            (Format-Seconds (Get-UnitSeconds $result $Package)),
            (Format-Seconds (Get-PhaseSeconds $result 'tests')),
            (Format-Seconds (Get-PhaseSeconds $result 'incr-prime')),
            (Format-Seconds (Get-PhaseSeconds $result 'incr-touch')),
            (Get-ContentionLabel $result), $result.status
        $lines.Add($row)
    }
    $lines.Add('')
    $lines.Add('Unit columns come from --timings: the longest unit at the highest version of `windows`, of `windows-sys`, and of the package.')
    $failed = @($Results | Where-Object { $_.status -ne 'ok' })
    foreach ($result in $failed) {
        $lines.Add('')
        $lines.Add("### $($result.scenario): $($result.status)")
        if ($result.PSObject.Properties.Name -contains 'error') { $lines.Add($result.error) }
        foreach ($phase in @($result.phases | Where-Object { $_.status -ne 'ok' })) {
            $lines.Add("Phase ``$($phase.phase)`` exited with $($phase.exitCode):")
            $lines.Add('```text')
            foreach ($line in $phase.errorTail) { $lines.Add($line) }
            $lines.Add('```')
        }
    }
    [System.IO.File]::WriteAllText((Join-Path $OutputDir 'summary.md'), (($lines -join "`n") + "`n"), (New-Object System.Text.UTF8Encoding($false)))
    return ($lines -join "`n")
}

# ---- main ----
$saved = @{}
Push-Location $repoRoot
try {
    if (@($Scenario | Where-Object { $_ -ne 'stable' }).Count -gt 0) { Assert-NoConfiguredRustflags }

    $touchPath = Join-Path $repoRoot $TouchFile
    if (-not (Test-Path -LiteralPath $touchPath)) { throw "TouchFile not found: $touchPath" }
    if ((& git -C $repoRoot status --porcelain -- $TouchFile | Out-String).Trim()) { throw "$TouchFile has uncommitted changes; commit or revert them first." }

    $versions = [ordered]@{}
    foreach ($pair in @(@('stable', $StableToolchain), @('nightly', $NightlyToolchain))) {
        $version = Get-ToolchainVersion $pair[1]
        $versions[$pair[0]] = if ($version) { $version } else { "$($pair[1]) (not installed)" }
    }

    foreach ($key in $ambientVariables) {
        $value = [Environment]::GetEnvironmentVariable($key, 'Process')
        if ($null -ne $value) {
            $saved[$key] = $value
            Write-Warning "Clearing ambient $key for this run"
            [Environment]::SetEnvironmentVariable($key, $null, 'Process')
        }
    }

    if ($SummaryOnly) {
        if (-not (Test-Path -LiteralPath $OutputDir)) { throw "Output directory not found: $OutputDir" }
        Write-Host (Write-Summary $versions)
        return
    }

    $plans = foreach ($name in $Scenario) { Get-ScenarioPlan $name }
    if ($DryRun) {
        Write-Host "Output directory: $OutputDir"
        foreach ($key in $versions.Keys) { Write-Host "$key toolchain: $($versions[$key])" }
        foreach ($plan in $plans) {
            Write-Host ''
            Write-Host "[$($plan.name)] cargo +$($plan.toolchain) $($plan.cargoArgs -join ' ')"
            foreach ($key in $plan.env.Keys) { Write-Host "    env $key=$($plan.env[$key])" }
            if ($plan.note) { Write-Host "    packages: $($plan.note)" }
            Write-Host "    phases: clean$(if (-not $SkipTests) { ', tests' })$(if (-not $SkipIncremental) { ", incr-prime, incr-touch ($TouchFile)" })"
        }
        return
    }

    New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null

    $results = New-Object System.Collections.Generic.List[object]
    foreach ($plan in $plans) {
        $skipReason = $null
        if (-not (Get-ToolchainVersion $plan.toolchain)) {
            $skipReason = "toolchain '$($plan.toolchain)' is not installed (rustup toolchain install $($plan.toolchain) --profile minimal)"
        } elseif ($plan.name -eq 'cranelift') {
            $installed = (& rustup component list --toolchain $plan.toolchain --installed 2>$null | Out-String)
            if ($installed -notmatch 'rustc-codegen-cranelift') {
                if ($InstallCranelift) {
                    $savedPreference = $ErrorActionPreference
                    $ErrorActionPreference = 'Continue'
                    & rustup component add rustc-codegen-cranelift-preview --toolchain $plan.toolchain 2>&1 | ForEach-Object { Write-Host "$_" }
                    $ErrorActionPreference = $savedPreference
                    if ($LASTEXITCODE -ne 0) { $skipReason = 'rustc-codegen-cranelift-preview is not available for this toolchain and target' }
                } else {
                    $skipReason = 'rustc-codegen-cranelift-preview is not installed (pass -InstallCranelift)'
                }
            }
        }
        if ($skipReason) {
            Write-Warning "$($plan.name) skipped: $skipReason"
            $skipped = [ordered]@{ scenario = $plan.name; toolchain = $plan.toolchain; status = 'skipped'; error = $skipReason; phases = @(); timings = $null; evidence = $null }
            Save-ScenarioResult $skipped
            $results.Add($skipped)
            continue
        }
        $finished = Invoke-Scenario $plan
        Save-ScenarioResult $finished
        $results.Add($finished)
    }

    $summary = Write-Summary $versions
    Write-Host ''
    Write-Host $summary
    Write-Host ''
    Write-Host "Results: $OutputDir"
    $brokenBaseline = @($results | Where-Object { $baselineScenarios -contains $_.scenario -and $_.status -ne 'ok' })
    if ($brokenBaseline.Count -gt 0) { exit 1 }
} catch {
    Write-Host $_.InvocationInfo.PositionMessage
    throw
} finally {
    foreach ($key in $saved.Keys) { [Environment]::SetEnvironmentVariable($key, $saved[$key], 'Process') }
    Pop-Location
}
