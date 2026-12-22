#requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Binary
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

function Assert-True {
    param([bool]$Condition, [string]$Message)
    if (-not $Condition) {
        throw $Message
    }
}

function Start-CapturedProcess {
    param(
        [Parameter(Mandatory = $true)][string]$FilePath,
        [string[]]$Arguments = @(),
        [Parameter(Mandatory = $true)][string]$WorkingDirectory,
        [hashtable]$Environment = @{}
    )
    $startInfo = New-Object System.Diagnostics.ProcessStartInfo
    $startInfo.FileName = $FilePath
    foreach ($argument in @($Arguments)) {
        [void]$startInfo.ArgumentList.Add([string]$argument)
    }
    $startInfo.WorkingDirectory = $WorkingDirectory
    $startInfo.UseShellExecute = $false
    $startInfo.CreateNoWindow = $true
    $startInfo.RedirectStandardOutput = $true
    $startInfo.RedirectStandardError = $true
    $startInfo.RedirectStandardInput = $false
    $startInfo.StandardOutputEncoding = [System.Text.Encoding]::UTF8
    $startInfo.StandardErrorEncoding = [System.Text.Encoding]::UTF8
    foreach ($key in $Environment.Keys) {
        if ($null -eq $Environment[$key]) {
            [void]$startInfo.EnvironmentVariables.Remove([string]$key)
        } else {
            $startInfo.EnvironmentVariables[[string]$key] = [string]$Environment[$key]
        }
    }
    $process = New-Object System.Diagnostics.Process
    $process.StartInfo = $startInfo
    if (-not $process.Start()) {
        throw "cannot start $FilePath"
    }
    $stdout = $process.StandardOutput.ReadToEndAsync()
    $stderr = $process.StandardError.ReadToEndAsync()
    return [pscustomobject]@{
        Process = $process
        Stdout = $stdout
        Stderr = $stderr
        FilePath = $FilePath
        Arguments = @($Arguments)
    }
}

function Wait-CapturedProcess {
    param(
        [Parameter(Mandatory = $true)]$Handle,
        [int]$TimeoutMs = 180000
    )
    if (-not $Handle.Process.WaitForExit($TimeoutMs)) {
        try {
            $Handle.Process.Kill()
        } catch {
        }
        throw "timed out waiting for $($Handle.FilePath) $($Handle.Arguments -join ' ')"
    }
    $Handle.Process.WaitForExit()
    $stdout = $Handle.Stdout.GetAwaiter().GetResult()
    $stderr = $Handle.Stderr.GetAwaiter().GetResult()
    $exitCode = $Handle.Process.ExitCode
    $Handle.Process.Dispose()
    return [pscustomobject]@{
        ExitCode = $exitCode
        StdOut = $stdout
        StdErr = $stderr
    }
}

function Invoke-Process {
    param(
        [Parameter(Mandatory = $true)][string]$FilePath,
        [string[]]$Arguments = @(),
        [Parameter(Mandatory = $true)][string]$WorkingDirectory,
        [hashtable]$Environment = @{},
        [int]$TimeoutMs = 180000
    )
    $handle = Start-CapturedProcess -FilePath $FilePath -Arguments $Arguments `
        -WorkingDirectory $WorkingDirectory -Environment $Environment
    return Wait-CapturedProcess -Handle $handle -TimeoutMs $TimeoutMs
}

function Invoke-Sclk {
    param(
        [Parameter(Mandatory = $true)][string[]]$Arguments,
        [switch]$AllowFailure,
        [hashtable]$Environment = @{},
        [int]$TimeoutMs = 180000
    )
    $result = Invoke-Process -FilePath $script:BinaryPath -Arguments $Arguments `
        -WorkingDirectory $script:WorkDir -Environment $Environment -TimeoutMs $TimeoutMs
    $stdout = $result.StdOut.Trim()
    if ($stdout.Length -eq 0) {
        throw "sclk produced no stdout (exit $($result.ExitCode)): $($result.StdErr)"
    }
    try {
        $data = $stdout | ConvertFrom-Json
    } catch {
        throw "sclk stdout is not one JSON object: $stdout`n$($result.StdErr)"
    }
    if ($AllowFailure) {
        if ($result.ExitCode -eq 0) {
            throw "sclk unexpectedly succeeded: $stdout"
        }
        if ($data.ok -ne $false) {
            throw "sclk failure must have ok:false: $stdout"
        }
        if (-not ($data.error -is [string]) -or $data.error.Trim().Length -eq 0) {
            throw "sclk failure has no error message: $stdout"
        }
    } else {
        if ($result.ExitCode -ne 0) {
            throw "sclk failed (exit $($result.ExitCode)): $stdout`n$($result.StdErr)"
        }
        if ($data.ok -ne $true) {
            throw "sclk result must have ok:true: $stdout"
        }
    }
    return [pscustomobject]@{
        Data = $data
        Process = $result
    }
}

function Write-Utf8File {
    param(
        [Parameter(Mandatory = $true)][string]$Path,
        [Parameter(Mandatory = $true)][AllowEmptyString()][string]$Content
    )
    $encoding = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($Path, $Content, $encoding)
}

function Same-Path {
    param([string]$Left, [string]$Right)
    return [string]::Equals(
        [System.IO.Path]::GetFullPath($Left),
        [System.IO.Path]::GetFullPath($Right),
        [System.StringComparison]::OrdinalIgnoreCase
    )
}

function Get-PathWithoutGodot {
    param([string]$PathValue)
    $entries = @()
    foreach ($entry in ($PathValue -split ';')) {
        if ([string]::IsNullOrWhiteSpace($entry)) {
            continue
        }
        if (Test-Path -LiteralPath (Join-Path $entry 'godot.exe') -PathType Leaf) {
            continue
        }
        $entries += $entry
    }
    return ($entries -join ';')
}

function Restore-EnvironmentVariable {
    param(
        [Parameter(Mandatory = $true)][string]$Name,
        $Value
    )
    if ($null -eq $Value) {
        Remove-Item -Path "Env:$Name" -ErrorAction SilentlyContinue
    } else {
        Set-Item -Path "Env:$Name" -Value $Value
    }
}

$Binary = (Resolve-Path -LiteralPath $Binary).Path
Assert-True (Test-Path -LiteralPath $Binary -PathType Leaf) "sclk binary not found: $Binary"
$script:BinaryPath = $Binary
$work = Join-Path ([System.IO.Path]::GetTempPath()) ("sclk-windows-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
$script:WorkDir = $work
$tempDir = Join-Path $work 'tmp'
New-Item -ItemType Directory -Path $tempDir | Out-Null
$scripts = Join-Path $work 'scripts dir'
New-Item -ItemType Directory -Path $scripts | Out-Null

$oldGodotBin = $env:GODOT_BIN
$oldPath = $env:PATH
$oldTemp = $env:TEMP
$oldTmp = $env:TMP
$oldXdgCache = $env:XDG_CACHE_HOME
$oldOffline = $env:SCLK_OFFLINE
$env:TEMP = $tempDir
$env:TMP = $tempDir
$success = $false

try {
    Write-Host "windows: checking sclk version and help"
    $version = Invoke-Process -FilePath $Binary -Arguments @('--version') -WorkingDirectory $work
    Assert-True ($version.ExitCode -eq 0) "sclk --version failed: $($version.StdErr)"
    Assert-True ($version.StdOut.Trim().StartsWith('sclk ')) "unexpected sclk version: $($version.StdOut.Trim())"
    $help = Invoke-Process -FilePath $Binary -Arguments @('--help') -WorkingDirectory $work
    Assert-True ($help.ExitCode -eq 0) "sclk --help failed: $($help.StdErr)"

    $godotUrl = 'https://github.com/godotengine/godot/releases/download/4.8-stable/Godot_v4.8-stable_win64.exe.zip'
    $archiveHash = 'a7e86c1dcbf8a1846f5f26c3d35a2bdd222459b5fc74c52f13f4422941e38001'
    $editorHash = '8c7728414c31641c0ce9411dc0e00f2f06915890d7fbf94e63b6592379ee491c'
    $consoleHash = 'ed6b4ff9746751385a42427bc2000307002a220d3672a9aed9c0fea44669527e'

    Write-Host "windows: checking empty-cache engine status and first managed Godot install"
    $cleanPath = Get-PathWithoutGodot -PathValue $oldPath
    $env:PATH = $cleanPath
    Remove-Item Env:GODOT_BIN -ErrorAction SilentlyContinue
    Remove-Item Env:SCLK_OFFLINE -ErrorAction SilentlyContinue
    if (Get-Command godot -CommandType Application -ErrorAction SilentlyContinue) {
        throw 'godot is still visible on PATH'
    }
    $noTools = Join-Path $work 'no-tools'
    New-Item -ItemType Directory -Path $noTools | Out-Null
    $cacheDir = Join-Path $work 'cache'
    $env:XDG_CACHE_HOME = $cacheDir
    $cold = Join-Path $work 'cold'
    New-Item -ItemType Directory -Path $cold | Out-Null
    $env:PATH = $noTools
    Remove-Item Env:SCLK_OFFLINE -ErrorAction SilentlyContinue
    $missingStatus = Invoke-Sclk @('engine', 'status') -AllowFailure
    Assert-True (-not (Test-Path -LiteralPath $cacheDir)) 'empty-cache engine status created the cache'
    $coldOffline = Invoke-Sclk @('--offline', 'eval', $cold, 'return 42') -AllowFailure
    Assert-True (-not (Test-Path -LiteralPath $cacheDir)) '--offline cold eval created the cache'
    $env:SCLK_OFFLINE = '1'
    $coldEnv = Invoke-Sclk @('eval', $cold, 'return 42') -AllowFailure
    Assert-True (-not (Test-Path -LiteralPath $cacheDir)) 'SCLK_OFFLINE cold eval created the cache'
    Remove-Item Env:SCLK_OFFLINE -ErrorAction SilentlyContinue
    $env:PATH = $cleanPath
    $firstEval = Invoke-Sclk @('eval', $cold, 'return 42') -TimeoutMs 300000
    Assert-True ([int]$firstEval.Data.value -eq 42) "first managed eval returned $($firstEval.Data.value)"
    $godot = Join-Path $cacheDir 'scenelark\4.8-stable\Godot_v4.8-stable_win64.exe'
    Assert-True (Test-Path -LiteralPath $godot -PathType Leaf) "managed Godot missing: $godot"
    $managedEditorActual = (Get-FileHash -LiteralPath $godot -Algorithm SHA256).Hash.ToLowerInvariant()
    Assert-True ($managedEditorActual -eq $editorHash) "managed Godot editor SHA-256 mismatch: $managedEditorActual"

    Write-Host "windows: checking offline managed reuse without download tools"
    $env:PATH = $noTools
    Remove-Item Env:GODOT_BIN -ErrorAction SilentlyContinue
    Remove-Item Env:SCLK_OFFLINE -ErrorAction SilentlyContinue
    $managedStatus = Invoke-Sclk @('engine', 'status')
    Assert-True (Same-Path ([string]$managedStatus.Data.path) $godot) `
        "managed engine status selected $($managedStatus.Data.path), expected $godot"
    $offlineStatus = Invoke-Sclk @('--offline', 'engine', 'status')
    Assert-True (Same-Path ([string]$offlineStatus.Data.path) $godot) `
        "--offline engine status selected $($offlineStatus.Data.path), expected $godot"
    $offlineInstall = Invoke-Sclk @('--offline', 'engine', 'install')
    Assert-True (Same-Path ([string]$offlineInstall.Data.path) $godot) `
        "--offline engine install selected $($offlineInstall.Data.path), expected $godot"
    $offlineEval = Invoke-Sclk @('--offline', 'eval', $cold, 'return 42')
    Assert-True ([int]$offlineEval.Data.value -eq 42) "--offline eval returned $($offlineEval.Data.value)"
    $env:SCLK_OFFLINE = '1'
    $envStatus = Invoke-Sclk @('engine', 'status')
    Assert-True (Same-Path ([string]$envStatus.Data.path) $godot) `
        "SCLK_OFFLINE engine status selected $($envStatus.Data.path), expected $godot"
    $envInstall = Invoke-Sclk @('engine', 'install')
    Assert-True (Same-Path ([string]$envInstall.Data.path) $godot) `
        "SCLK_OFFLINE engine install selected $($envInstall.Data.path), expected $godot"
    $envEval = Invoke-Sclk @('eval', $cold, 'return 42')
    Assert-True ([int]$envEval.Data.value -eq 42) "SCLK_OFFLINE eval returned $($envEval.Data.value)"
    Remove-Item Env:SCLK_OFFLINE -ErrorAction SilentlyContinue
    $env:PATH = $cleanPath

    Write-Host "windows: selecting the editor and discovering it on PATH"
    $env:GODOT_BIN = $godot
    $status = Invoke-Sclk @('engine', 'status')
    Assert-True (Same-Path ([string]$status.Data.path) $godot) "engine status selected $($status.Data.path), expected $godot"

    $blank = Join-Path $work 'blank'
    $init = Invoke-Sclk @('init', $blank)
    Assert-True ($init.Data.ok -eq $true) 'init did not succeed'
    Assert-True (Test-Path -LiteralPath (Join-Path $blank 'project.godot') -PathType Leaf) 'init did not create project.godot'
    $initAgain = Invoke-Sclk @('init', $blank) -AllowFailure
    Assert-True ($initAgain.Data.error -match 'empty') "init accepted a non-empty project: $($initAgain.Data.error)"

    $pathBin = Join-Path $work 'path-bin'
    New-Item -ItemType Directory -Path $pathBin | Out-Null
    $pathGodot = Join-Path $pathBin 'godot.exe'
    try {
        New-Item -ItemType HardLink -Path $pathGodot -Target $godot | Out-Null
    } catch {
        Copy-Item -LiteralPath $godot -Destination $pathGodot
    }
    $pathCache = Join-Path $work 'path-cache'
    $env:XDG_CACHE_HOME = $pathCache
    $env:GODOT_BIN = ''
    $env:PATH = "$pathBin;$noTools"
    $pathStatus = Invoke-Sclk @('engine', 'status')
    Assert-True (Same-Path ([string]$pathStatus.Data.path) $pathGodot) `
        "PATH engine status selected $($pathStatus.Data.path), expected $pathGodot"
    $pathEval = Invoke-Sclk @('--offline', 'eval', $blank, 'return Engine.get_version_info().get("string", "")')
    Assert-True ([string]$pathEval.Data.value -match '^4\.8') "PATH-discovered Godot returned $($pathEval.Data.value)"
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $pathCache 'scenelark'))) `
        'PATH discovery created or used managed cache'
    $env:GODOT_BIN = $godot
    $env:PATH = $cleanPath
    $env:XDG_CACHE_HOME = $cacheDir

    Write-Host "windows: creating a real game, importing, evaluating and inspecting it"
    $game = Join-Path $work 'game space'
    New-Item -ItemType Directory -Path $game | Out-Null
    $createExample = Invoke-Process -FilePath $Binary -Arguments @('example', 'create') -WorkingDirectory $work
    Assert-True ($createExample.ExitCode -eq 0) "sclk example create failed: $($createExample.StdErr)"
    $createScript = Join-Path $scripts 'create.gd'
    Write-Utf8File $createScript $createExample.StdOut
    $created = Invoke-Sclk @('run', $game, $createScript)
    Assert-True ($created.Data.ok -eq $true) 'create.gd did not succeed'
    Assert-True ($created.Data.player_node -eq 'Main/Player') "unexpected create player_node: $($created.Data.player_node)"
    foreach ($name in @('project.godot', 'main.tscn', 'player.gd')) {
        Assert-True (Test-Path -LiteralPath (Join-Path $game $name) -PathType Leaf) "create.gd did not write $name"
    }

    $import = Invoke-Sclk @('import', $game) -TimeoutMs 120000
    Assert-True ($import.Data.ok -eq $true) 'import did not succeed'
    Assert-True (Test-Path -LiteralPath (Join-Path $game '.godot') -PathType Container) 'import did not create .godot'
    Assert-True (Test-Path -LiteralPath (Join-Path $game 'player.gd.uid') -PathType Leaf) 'import did not create player.gd.uid'

    $eval = Invoke-Sclk @('eval', $game, 'return {"engine": Engine.get_version_info().get("string", ""), "main": ProjectSettings.get_setting("application/run/main_scene", "")}')
    Assert-True ([string]$eval.Data.value.engine -match '^4\.8') "eval engine version: $($eval.Data.value.engine)"
    Assert-True ($eval.Data.value.main -eq 'res://main.tscn') "eval main scene: $($eval.Data.value.main)"
    $sdkEval = Invoke-Sclk @('eval', $game, 'var scene = sdk.load_scene("res://main.tscn").instantiate(); var player = sdk.find_node(scene, "Player") as Node2D; var pos = [player.position.x, player.position.y]; scene.free(); return {"pos": pos}')
    Assert-True ([double]$sdkEval.Data.value.pos[0] -eq 100) "SDK eval player x: $($sdkEval.Data.value.pos[0])"
    Assert-True ([double]$sdkEval.Data.value.pos[1] -eq 180) "SDK eval player y: $($sdkEval.Data.value.pos[1])"
    $evalError = Invoke-Sclk @('eval', $game, 'push_error("windows probe error"); return 1') -AllowFailure
    Assert-True ($evalError.Data.error -match 'engine error') "eval did not report engine error: $($evalError.Data.error)"
    Assert-True ($evalError.Data.error -match 'windows probe error') "eval error lost diagnostic header: $($evalError.Data.error)"
    Assert-True ($evalError.Process.StdErr -match 'windows probe error') 'engine error diagnostic was not forwarded to stderr'

    $inspect = Invoke-Sclk @('inspect', $game)
    $nodes = @($inspect.Data.nodes)
    $playerNodes = @($nodes | Where-Object { $_.path -eq 'Player' })
    Assert-True ($playerNodes.Count -eq 1) "inspect did not return exactly one Player node (found $($playerNodes.Count))"
    Assert-True ($playerNodes[0].type -eq 'Node2D') "inspect Player type: $($playerNodes[0].type)"
    Assert-True ($playerNodes[0].script -eq 'res://player.gd') "inspect Player script: $($playerNodes[0].script)"
    $playerInspect = Invoke-Sclk @('inspect', $game, '--node', 'Player')
    Assert-True ($playerInspect.Data.properties.position -eq '(100.0, 180.0)') `
        "inspect Player position: $($playerInspect.Data.properties.position)"

    Write-Host "windows: snapshot, edit, restore and non-destructive checks"
    Write-Utf8File (Join-Path $game '.hidden') "untracked`n"
    $gitDir = Join-Path $game '.git'
    New-Item -ItemType Directory -Path $gitDir | Out-Null
    Write-Utf8File (Join-Path $gitDir 'config') "ignored`n"
    $mainBefore = (Get-FileHash -LiteralPath (Join-Path $game 'main.tscn') -Algorithm SHA256).Hash
    $backup = Join-Path $work 'backup copy'
    $snapshot = Invoke-Sclk @('snapshot', $game, $backup)
    Assert-True (Test-Path -LiteralPath ([string]$snapshot.Data.output) -PathType Container) "snapshot output missing: $($snapshot.Data.output)"
    Assert-True ((Split-Path -Leaf ([string]$snapshot.Data.output)) -eq 'backup copy') "snapshot output: $($snapshot.Data.output)"
    Assert-True (Test-Path -LiteralPath (Join-Path $backup '.hidden') -PathType Leaf) 'snapshot lost a hidden file'
    Assert-True (Test-Path -LiteralPath (Join-Path $backup 'player.gd.uid') -PathType Leaf) 'snapshot lost a UID sidecar'
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $backup '.git'))) 'snapshot copied .git'
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $backup '.godot'))) 'snapshot copied .godot'
    $mainBackup = (Get-FileHash -LiteralPath (Join-Path $backup 'main.tscn') -Algorithm SHA256).Hash
    Assert-True ($mainBackup -eq $mainBefore) 'snapshot changed main.tscn bytes'

    $nested = Invoke-Sclk @('snapshot', $game, (Join-Path $game 'copy')) -AllowFailure
    Assert-True ($nested.Data.error -match 'outside') "nested snapshot error: $($nested.Data.error)"
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $game 'copy'))) 'nested snapshot created output inside the project'

    $editExample = Invoke-Process -FilePath $Binary -Arguments @('example', 'edit') -WorkingDirectory $work
    Assert-True ($editExample.ExitCode -eq 0) "sclk example edit failed: $($editExample.StdErr)"
    $editScript = Join-Path $scripts 'edit.gd'
    Write-Utf8File $editScript $editExample.StdOut
    $edited = Invoke-Sclk @('run', $game, $editScript)
    Assert-True ($edited.Data.node -eq 'Player') "edit node: $($edited.Data.node)"
    Assert-True ([double]$edited.Data.position[0] -eq 137) "edit x: $($edited.Data.position[0])"
    Assert-True ([double]$edited.Data.position[1] -eq 180) "edit y: $($edited.Data.position[1])"
    $editedInspect = Invoke-Sclk @('inspect', $game, '--node', 'Player')
    Assert-True ($editedInspect.Data.properties.position -eq '(137.0, 180.0)') `
        "edited Player position: $($editedInspect.Data.properties.position)"

    $restoreExisting = Invoke-Sclk @('restore', $backup, $game) -AllowFailure
    Assert-True ($restoreExisting.Data.error -match 'exists') "restore overwrite error: $($restoreExisting.Data.error)"
    $stillEdited = Invoke-Sclk @('inspect', $game, '--node', 'Player')
    Assert-True ($stillEdited.Data.properties.position -eq '(137.0, 180.0)') 'failed restore changed the working project'
    $restored = Join-Path $work 'restored game'
    $restore = Invoke-Sclk @('restore', $backup, $restored)
    Assert-True (Test-Path -LiteralPath ([string]$restore.Data.output) -PathType Container) "restore output missing: $($restore.Data.output)"
    Assert-True ((Split-Path -Leaf ([string]$restore.Data.output)) -eq 'restored game') "restore output: $($restore.Data.output)"
    $restoredInspect = Invoke-Sclk @('inspect', $restored, '--node', 'Player')
    Assert-True ($restoredInspect.Data.properties.position -eq '(100.0, 180.0)') `
        "restored Player position: $($restoredInspect.Data.properties.position)"
    Assert-True (Test-Path -LiteralPath (Join-Path $restored '.hidden') -PathType Leaf) 'restore lost a hidden file'
    $restoredMain = (Get-FileHash -LiteralPath (Join-Path $restored 'main.tscn') -Algorithm SHA256).Hash
    Assert-True ($restoredMain -eq $mainBefore) 'restore changed main.tscn bytes'
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $restored '.git'))) 'restore copied .git'
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $restored '.godot'))) 'restore copied .godot'

    Write-Host "windows: downloading the original archive only for the console wrapper used by Scoop"
    $godotZip = Join-Path $work 'godot.zip'
    $godotDir = Join-Path $work 'godot'
    New-Item -ItemType Directory -Path $godotDir | Out-Null
    $curl = Get-Command curl.exe -ErrorAction SilentlyContinue
    if ($null -ne $curl) {
        & $curl.Path -fsSL --retry 3 --max-time 300 -o $godotZip $godotUrl
        if ($LASTEXITCODE -ne 0) {
            throw "curl failed to download Godot 4.8 (exit $LASTEXITCODE)"
        }
    } else {
        Invoke-WebRequest -Uri $godotUrl -OutFile $godotZip -UseBasicParsing
    }
    $archiveActual = (Get-FileHash -LiteralPath $godotZip -Algorithm SHA256).Hash.ToLowerInvariant()
    Assert-True ($archiveActual -eq $archiveHash) "Godot archive SHA-256 mismatch: $archiveActual"
    Expand-Archive -LiteralPath $godotZip -DestinationPath $godotDir -Force
    $archiveGodot = Join-Path $godotDir 'Godot_v4.8-stable_win64.exe'
    $console = Join-Path $godotDir 'Godot_v4.8-stable_win64_console.exe'
    Assert-True (Test-Path -LiteralPath $archiveGodot -PathType Leaf) 'Godot editor executable missing from archive'
    Assert-True (Test-Path -LiteralPath $console -PathType Leaf) 'Godot console wrapper missing from archive'
    $editorActual = (Get-FileHash -LiteralPath $archiveGodot -Algorithm SHA256).Hash.ToLowerInvariant()
    Assert-True ($editorActual -eq $editorHash) "Godot editor SHA-256 mismatch: $editorActual"
    $consoleActual = (Get-FileHash -LiteralPath $console -Algorithm SHA256).Hash.ToLowerInvariant()
    Assert-True ($consoleActual -eq $consoleHash) "Godot console wrapper SHA-256 mismatch: $consoleActual"
    $godotVersion = Invoke-Process -FilePath $archiveGodot -Arguments @('--version') -WorkingDirectory $work -TimeoutMs 60000
    Assert-True ($godotVersion.ExitCode -eq 0) "Godot --version failed: $($godotVersion.StdErr)"
    Assert-True (($godotVersion.StdOut + $godotVersion.StdErr) -match '4\.8\.stable\.official') `
        "unexpected Godot version: $($godotVersion.StdOut.Trim()) $($godotVersion.StdErr.Trim())"
    $env:GODOT_BIN = $console
    $consoleEval = Invoke-Sclk @('eval', $restored, 'return Engine.get_version_info().get("string", "")')
    Assert-True ([string]$consoleEval.Data.value -match '^4\.8') "console wrapper eval returned $($consoleEval.Data.value)"
    $env:GODOT_BIN = $godot

    Write-Host "windows: checking cross-process project locking"
    $lockMarker = Join-Path $work 'lock.marker'
    $lockMarkerGodot = $lockMarker.Replace('\', '/').Replace('"', '\"')
    $lockScript = Join-Path $scripts 'lock.gd'
    $lockText = @'
extends SceneTree

func _initialize() -> void:
    var file := FileAccess.open("__MARKER__", FileAccess.WRITE)
    if file == null:
        printerr("cannot write lock marker")
        quit(1)
        return
    file.store_string("locked")
    file.close()
    OS.delay_msec(5000)
    var sdk = load(OS.get_environment("SCLK_SDK"))
    sdk.succeed(self, {"waited": true})
'@.Replace('__MARKER__', $lockMarkerGodot)
    Write-Utf8File $lockScript $lockText
    $lockHandle = Start-CapturedProcess -FilePath $Binary -Arguments @('run', $game, $lockScript) -WorkingDirectory $work
    $deadline = [DateTime]::UtcNow.AddSeconds(30)
    while (-not (Test-Path -LiteralPath $lockMarker)) {
        if ($lockHandle.Process.HasExited) {
            $early = Wait-CapturedProcess -Handle $lockHandle -TimeoutMs 5000
            throw "lock holder exited before writing its marker (exit $($early.ExitCode)): $($early.StdOut) $($early.StdErr)"
        }
        if ([DateTime]::UtcNow -gt $deadline) {
            try {
                $lockHandle.Process.Kill()
            } catch {
            }
            throw 'timed out waiting for the lock holder marker'
        }
        Start-Sleep -Milliseconds 100
    }
    $blocked = Invoke-Sclk @('eval', $game, 'return 1') -AllowFailure
    Assert-True ($blocked.Data.error -match 'locked') "competing command was not blocked: $($blocked.Data.error)"
    $lockResult = Wait-CapturedProcess -Handle $lockHandle -TimeoutMs 30000
    Assert-True ($lockResult.ExitCode -eq 0) "lock holder failed: $($lockResult.StdOut) $($lockResult.StdErr)"
    $lockData = $lockResult.StdOut.Trim() | ConvertFrom-Json
    Assert-True ($lockData.ok -eq $true) 'lock holder did not report ok:true'
    Assert-True ($lockData.waited -eq $true) 'lock holder did not report its wait'
    $released = Invoke-Sclk @('eval', $game, 'return 2')
    Assert-True ($released.Data.value -eq 2) "lock was not released after completion: $($released.Data.value)"

    Write-Host "windows: checking timeout cleanup and descendant job containment"
    $slowScript = Join-Path $scripts 'slow.gd'
    $slowText = @'
extends SceneTree

func _initialize() -> void:
    OS.delay_msec(10000)
    var sdk = load(OS.get_environment("SCLK_SDK"))
    sdk.succeed(self, {"late": true})
'@
    Write-Utf8File $slowScript $slowText
    $timeoutStart = Get-Date
    $timedOut = Invoke-Sclk @('run', $game, $slowScript, '--timeout', '0.5') -AllowFailure -TimeoutMs 30000
    $timeoutElapsed = ((Get-Date) - $timeoutStart).TotalSeconds
    Assert-True ($timedOut.Data.error -match 'timed out') "timeout error missing: $($timedOut.Data.error)"
    Assert-True ($timeoutElapsed -lt 10) "timeout took $timeoutElapsed seconds"

    $aliveMarker = Join-Path $work 'child-alive.txt'
    $lateMarker = Join-Path $work 'child-late.txt'
    $aliveGodot = $aliveMarker.Replace('\', '/').Replace('"', '\"')
    $lateGodot = $lateMarker.Replace('\', '/').Replace('"', '\"')
    $childScript = Join-Path $scripts 'child.gd'
    $childGodot = $childScript.Replace('\', '/').Replace('"', '\"')
    $childText = @'
extends SceneTree

func _initialize() -> void:
    var alive := FileAccess.open("__ALIVE__", FileAccess.WRITE)
    if alive != null:
        alive.store_string("alive")
        alive.close()
    OS.delay_msec(3000)
    var late := FileAccess.open("__LATE__", FileAccess.WRITE)
    if late != null:
        late.store_string("late")
        late.close()
    quit(0)
'@.Replace('__ALIVE__', $aliveGodot).Replace('__LATE__', $lateGodot)
    Write-Utf8File $childScript $childText
    $spawnScript = Join-Path $scripts 'spawn.gd'
    $spawnText = @'
extends SceneTree

func _initialize() -> void:
    var sdk = load(OS.get_environment("SCLK_SDK"))
    var child := OS.execute_with_pipe(OS.get_executable_path(), PackedStringArray([
        "--headless", "--quiet", "--path", ".", "--script", "__CHILD__"
    ]), false)
    var pid := int(child.get("pid", -1))
    if pid <= 0:
        sdk.fail(self, "cannot start child Godot")
        return
    var deadline := Time.get_ticks_msec() + 10000
    while not FileAccess.file_exists("__ALIVE__") and Time.get_ticks_msec() < deadline:
        OS.delay_msec(50)
    if not FileAccess.file_exists("__ALIVE__"):
        sdk.fail(self, "child Godot did not start")
        return
    sdk.succeed(self, {"child_pid": pid})
'@.Replace('__CHILD__', $childGodot).Replace('__ALIVE__', $aliveGodot)
    Write-Utf8File $spawnScript $spawnText
    $spawned = Invoke-Sclk @('run', $game, $spawnScript)
    Assert-True ([int]$spawned.Data.child_pid -gt 0) 'child Godot pid missing'
    Assert-True (Test-Path -LiteralPath $aliveMarker -PathType Leaf) 'child Godot never started'
    Start-Sleep -Seconds 4
    Assert-True (-not (Test-Path -LiteralPath $lateMarker)) 'descendant Godot survived job cleanup'

    $leftover = @(Get-ChildItem -LiteralPath $tempDir -Filter 'sclk-result-*' -Force -ErrorAction SilentlyContinue)
    if ($leftover.Count -ne 0) {
        $names = ($leftover | ForEach-Object { $_.Name }) -join ', '
        throw "scratch directories were left behind: $names"
    }

    $success = $true
    Write-Host "windows: OK: real Godot 4.8 workflows passed with $Binary"
} catch {
    Write-Host "windows: FAILED: $($_.Exception.Message)"
    throw
} finally {
    Restore-EnvironmentVariable -Name 'GODOT_BIN' -Value $oldGodotBin
    Restore-EnvironmentVariable -Name 'PATH' -Value $oldPath
    Restore-EnvironmentVariable -Name 'TEMP' -Value $oldTemp
    Restore-EnvironmentVariable -Name 'TMP' -Value $oldTmp
    Restore-EnvironmentVariable -Name 'XDG_CACHE_HOME' -Value $oldXdgCache
    Restore-EnvironmentVariable -Name 'SCLK_OFFLINE' -Value $oldOffline
    if ($success) {
        Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    } else {
        Write-Host "windows: kept work directory for inspection: $work"
    }
}
