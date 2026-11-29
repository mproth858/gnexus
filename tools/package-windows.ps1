param(
    [string]$TargetDir = (Join-Path $env:LOCALAPPDATA 'GnexusNagaBuild'),
    [string]$OutputDir,
    [string]$ToolchainBin,
    [switch]$IncludeSettings,
    [switch]$SignUpdate
)
$ErrorActionPreference = 'Stop'
$taskRoot = Split-Path $PSScriptRoot -Parent
if ($SignUpdate -and $IncludeSettings) { throw 'Build public updates without personal settings.' }
if (!$OutputDir) { $OutputDir = Join-Path $taskRoot 'dist\windows' }
$TargetDir = [IO.Path]::GetFullPath($TargetDir)
$OutputDir = [IO.Path]::GetFullPath($OutputDir)
$env:PATH = "$(Join-Path $env:USERPROFILE '.cargo\bin');$env:PATH"
if ($ToolchainBin) { $env:PATH = "$ToolchainBin;$env:PATH" }
$env:CARGO_TARGET_DIR = $TargetDir
$taskCliRoot = Join-Path $taskRoot 'target\windows-packaging'
$taskCli = Join-Path $taskCliRoot 'node_modules\@tauri-apps\cli\tauri.js'
if (!(Test-Path -LiteralPath $taskCli)) {
    & npm.cmd install --prefix $taskCliRoot --no-audit --no-fund '@tauri-apps/cli@2.12.6'
    if ($LASTEXITCODE -ne 0) { throw 'Could not install the Tauri packaging CLI' }
}
$taskDeckSource = Join-Path $taskRoot 'deploy\streamdeck'
& npm.cmd ci --prefix $taskDeckSource --no-audit --no-fund
if ($LASTEXITCODE -ne 0) { throw 'Could not install the Stream Deck build tools' }
foreach ($taskScript in @('build', 'pack')) {
    & npm.cmd --prefix $taskDeckSource run $taskScript
    if ($LASTEXITCODE -ne 0) { throw "Stream Deck $taskScript failed" }
}
$taskDeckName = 'org.gnexus.lighting.streamDeckPlugin'
$taskDeckFile = Join-Path $taskRoot "target\streamdeck\$taskDeckName"
$taskResources = @{ bundle = @{resources = @{"../../target/streamdeck/$taskDeckName" = "StreamDeck/$taskDeckName"}} }
$taskResourceConfig = Join-Path $taskCliRoot 'streamdeck-resources.json'
[IO.File]::WriteAllText($taskResourceConfig, ($taskResources | ConvertTo-Json -Depth 5), [Text.UTF8Encoding]::new($false))
$taskConfig = Get-Content -LiteralPath (Join-Path $taskRoot 'crates\g13-gui\tauri.conf.json') -Raw | ConvertFrom-Json
$taskVersion = $taskConfig.version
if ($SignUpdate) {
    $taskKeyArgs = @()
    if (!$env:TAURI_SIGNING_PRIVATE_KEY) {
        $taskKey = if ($env:TAURI_SIGNING_PRIVATE_KEY_PATH) { $env:TAURI_SIGNING_PRIVATE_KEY_PATH } else { Join-Path $env:USERPROFILE '.tauri\gnexus-release\windows-updater.key' }
        if (!(Test-Path -LiteralPath $taskKey -PathType Leaf)) { throw 'Supply the existing G Nexus updater signing key to sign a public release.' }
        $taskKeyArgs = @('--private-key-path', $taskKey)
    }
}
$taskRelease = Join-Path $TargetDir 'release'
New-Item -ItemType Directory -Path $taskRelease -Force | Out-Null
# GNU builds need this DLL beside the binary before the NSIS bundler runs.
$taskLock = Get-Content -LiteralPath (Join-Path $taskRoot 'Cargo.lock') -Raw
$taskLoaderVersion = [regex]::Match($taskLock, 'name = "webview2-com-sys"\r?\nversion = "([^"]+)"').Groups[1].Value
$taskCargoCache = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$taskLoaderPattern = Join-Path $taskCargoCache "registry\src\*\webview2-com-sys-$taskLoaderVersion\x64\WebView2Loader.dll"
$taskLoader = Get-ChildItem -Path $taskLoaderPattern -ErrorAction SilentlyContinue | Select-Object -First 1
if (!$taskLoader) {
    & cargo fetch --locked --manifest-path (Join-Path $taskRoot 'Cargo.toml')
    if ($LASTEXITCODE) { throw 'Could not fetch the locked dependencies for this build' }
    $taskLoader = Get-ChildItem -Path $taskLoaderPattern -ErrorAction SilentlyContinue | Select-Object -First 1
}
if (!$taskLoader) { throw 'WebView2Loader.dll is missing from the Cargo dependency cache' }
Copy-Item -LiteralPath $taskLoader.FullName -Destination (Join-Path $taskRelease 'WebView2Loader.dll') -Force
$taskBuildStart = [DateTime]::UtcNow
Push-Location (Join-Path $taskRoot 'crates\g13-gui')
try {
    & node $taskCli build --bundles nsis --config $taskResourceConfig -- --locked
    if ($LASTEXITCODE -ne 0) { throw 'Windows installer build failed' }
} finally { Pop-Location }
$taskInstaller = Get-ChildItem -LiteralPath (Join-Path $taskRelease 'bundle\nsis') -File -Filter '*setup.exe' |
    Where-Object { $_.LastWriteTimeUtc -ge $taskBuildStart.AddSeconds(-2) } | Sort-Object LastWriteTimeUtc -Descending | Select-Object -First 1
if (!$taskInstaller) { throw 'The bundler did not produce a new installer' }
New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null
$taskInstallerName = "G-Nexus-$taskVersion-windows-x64-setup.exe"
$taskInstallerCopy = Join-Path $OutputDir $taskInstallerName
Copy-Item -LiteralPath $taskInstaller.FullName -Destination $taskInstallerCopy -Force
if ($SignUpdate) {
    & node $taskCli signer sign @taskKeyArgs --app-version $taskVersion $taskInstallerCopy
    if ($LASTEXITCODE -ne 0) { throw 'Could not sign the Windows update.' }
    $taskSignature = [IO.File]::ReadAllText("$taskInstallerCopy.sig").Trim()
    $taskFeed = [ordered]@{
        version = $taskVersion
        pub_date = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ')
        platforms = @{ 'windows-x86_64' = @{
            url = "https://github.com/mproth858/gnexus/releases/download/v$taskVersion/$taskInstallerName"
            signature = $taskSignature
        } }
    }
    [IO.File]::WriteAllText((Join-Path $OutputDir 'latest.json'), ($taskFeed | ConvertTo-Json -Depth 5), [Text.UTF8Encoding]::new($false))
}
Copy-Item -LiteralPath $taskDeckFile -Destination (Join-Path $OutputDir $taskDeckName) -Force
$taskStage = Join-Path $taskRoot ('target\windows-packaging\transfer-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Path $taskStage -Force | Out-Null
Copy-Item -LiteralPath $taskInstallerCopy -Destination (Join-Path $taskStage $taskInstallerName)
Copy-Item -LiteralPath $taskDeckFile -Destination (Join-Path $taskStage $taskDeckName)
$taskAddonStage = Join-Path $taskStage 'SignalRGB'
New-Item -ItemType Directory -Path $taskAddonStage -Force | Out-Null
foreach ($taskAddon in Get-ChildItem -LiteralPath (Join-Path $taskRoot 'deploy\signalrgb') -File) {
    Copy-Item -LiteralPath $taskAddon.FullName -Destination (Join-Path $taskAddonStage $taskAddon.Name)
}
$taskBackupName = $null
if ($IncludeSettings) {
    $taskConfigRoot = Join-Path $env:APPDATA 'g13d\config'
    $taskProfiles = [ordered]@{}
    foreach ($taskProfile in Get-ChildItem -LiteralPath (Join-Path $taskConfigRoot 'profiles') -Filter '*.toml' -File) {
        if ($taskProfile.BaseName -notmatch '^[A-Za-z0-9_-]{1,64}$') { throw "Invalid profile ID: $($taskProfile.BaseName)" }
        $taskProfiles[$taskProfile.BaseName] = [IO.File]::ReadAllText($taskProfile.FullName)
    }
    # Same whitelist as backup::EXTRA_FILES. Hardware recovery journals never move between PCs.
    $taskFiles = [ordered]@{}
    foreach ($taskName in @('mouse-profiles.json','headset-eq.json','macros.json','g915.json','microphone.json','lighting.json','razer.json','app-profiles.json','game-commands.json')) {
        $taskPath = Join-Path $taskConfigRoot $taskName
        if (Test-Path -LiteralPath $taskPath) {
            $taskText = [IO.File]::ReadAllText($taskPath)
            $null = $taskText | ConvertFrom-Json
            $taskFiles[$taskName] = $taskText
        }
    }
    $taskSettings = Get-Content -LiteralPath (Join-Path $taskConfigRoot 'studio.json') -Raw | ConvertFrom-Json
    $taskRun = Get-ItemProperty -LiteralPath 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue
    $taskAutostart = !!$taskRun.'G Nexus'
    $taskApproval = Get-ItemProperty -LiteralPath 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run' -ErrorAction SilentlyContinue
    if ($taskApproval.'G Nexus') { $taskAutostart = $taskAutostart -and ([BitConverter]::ToUInt32([byte[]]$taskApproval.'G Nexus',0) -eq 2) }
    $taskLocalTime = [TimeZoneInfo]::ConvertTimeFromUtc([DateTime]::UtcNow,[TimeZoneInfo]::FindSystemTimeZoneById('Pacific Standard Time'))
    $taskBackup = [ordered]@{format='g13studio-backup';version=1;created=$taskLocalTime.ToString('yyyy-MM-dd HH:mm');settings=$taskSettings;autostart=$taskAutostart;profiles=$taskProfiles;files=$taskFiles}
    $taskBackupName = 'G-Nexus-HAL-settings.g13backup'
    [IO.File]::WriteAllText((Join-Path $taskStage $taskBackupName),($taskBackup | ConvertTo-Json -Depth 100),[Text.UTF8Encoding]::new($false))
}
$taskInstructions = @"
G Nexus $taskVersion - Windows x64

Updating an existing installation:
Choose Quit from the G Nexus tray menu before running Setup, then install over
the existing version. Your profiles and settings are kept; no backup import is
needed for an update. Open G Nexus again from the Start menu after Setup.

1. Copy this folder or transfer ZIP to the other Windows computer and extract it.
2. Run $taskInstallerName. No Rust, Node.js or developer tools are required.
   Setup installs Microsoft WebView2 if needed; that download requires internet.
   This personal build is unsigned, so Windows can show an unknown publisher.
3. Open G Nexus from the Start menu. Only connected supported devices are shown.
4. To move your profiles and imported game-action library, open Settings > General,
   scroll to Configuration, click IMPORT and choose G-Nexus-HAL-settings.g13backup.
   Quit G Nexus from its tray menu and reopen it after importing device settings.
   The backup is included only when this package was built with -IncludeSettings.
5. Keep Logitech Gaming Software/G HUB and Razer Synapse closed while G Nexus
   controls their devices. Enable Start with Windows in Settings if wanted.
6. Before moving the Naga to another computer, quit G Nexus from its tray menu
   on the original computer. This restores the mouse's original button mappings.

Optional SignalRGB bridge:
Copy SignalRGB\GNexus.js and GNexus.qml to your SignalRGB user Plugins folder,
restart SignalRGB, disable its original USB plugins for the devices managed by
G Nexus, then enable the bridge in G Nexus > Settings > Lighting.

Stream Deck (Windows, Stream Deck 7.1 or later):
In G Nexus > Settings > Lighting, click Install Stream Deck action. In Stream
Deck, drag G Nexus > Toggle Lighting onto a key. Keep G Nexus running and the
bridge enabled. You can also double-click $taskDeckName from this ZIP.

Naga game actions: Naga V2 Pro > Game profiles > choose a game > Create Naga
profile. Choose a side button's named game action, then Use this profile.
For automatic game switching, check Switch profiles for the foreground app and
save controls. Check Applications if a game's executable differs on the new PC.
"@
[IO.File]::WriteAllText((Join-Path $taskStage 'READ-ME-FIRST.txt'),$taskInstructions,[Text.UTF8Encoding]::new($false))
$taskZip = Join-Path $OutputDir "G-Nexus-$taskVersion-windows-x64-transfer.zip"
Compress-Archive -Path (Join-Path $taskStage '*') -DestinationPath $taskZip -Force
$taskHashLines = foreach ($taskArtifact in @($taskInstallerCopy,$taskZip,$taskDeckFile)) { $taskHash = Get-FileHash -LiteralPath $taskArtifact -Algorithm SHA256; "$($taskHash.Hash)  $([IO.Path]::GetFileName($taskArtifact))" }
[IO.File]::WriteAllLines((Join-Path $OutputDir 'SHA256SUMS.txt'),$taskHashLines,[Text.UTF8Encoding]::new($false))
$taskReport = [ordered]@{Version=$taskVersion;Installer=$taskInstallerCopy;TransferZIP=$taskZip;SettingsIncluded=[bool]$IncludeSettings;Stage=$taskStage;SignatureStatus=[string](Get-AuthenticodeSignature -LiteralPath $taskInstallerCopy).Status}
$taskReport | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $OutputDir 'package-report.json') -Encoding UTF8
$taskReport | ConvertTo-Json
