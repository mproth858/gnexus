# Windows installer and settings transfer

## Continue development on another Windows PC

```powershell
git clone --branch codex/g915-support https://github.com/mproth858/gnexus.git
cd gnexus
```

Install Git, Node.js 24 and the Rust Windows x64 toolchain. For the GNU build,
install MinGW-w64 (GCC, linker and windres) and set
`$env:RUSTUP_TOOLCHAIN = 'stable-x86_64-pc-windows-gnu'`.
The command below accepts the path to that toolchain's `bin` directory.
The checkout includes the device code, app, plug-ins, build scripts, tests and
dependency lockfiles. HAL profiles can be transferred separately through
**Settings → General → Configuration → Export**.

Run `tools/package-windows.ps1` from PowerShell on a Windows development machine
with Rust, a working Windows linker, Node.js 24 and npm installed. The script uses
the local Tauri CLI under ignored `target/windows-packaging`, builds the GUI in
release mode, and creates a per-user, English-language NSIS installer.

```powershell
.\tools\package-windows.ps1 -IncludeSettings -ToolchainBin '<mingw64\bin>'
```

`-ToolchainBin` is optional if the linker is already on PATH. `-TargetDir`
defaults to `%LOCALAPPDATA%\GnexusNagaBuild`; `-OutputDir` defaults to
`dist\windows`. The GNU build copies the matching Cargo dependency's x64
`WebView2Loader.dll` beside the EXE before bundling so the installer carries it.
The WebView2 runtime is downloaded by Setup if it is absent on the target PC;
no developer tools are needed there. These personal installers are unsigned.

Outputs include the setup EXE, a transfer ZIP, SHA-256 checksums and a package
report. The ZIP includes the installer, SignalRGB add-on, Stream Deck action
and install instructions. The packaging script builds the action using its npm
lockfile and packages it with Elgato's CLI before bundling the GUI. Setup
includes the action for installation from **Settings → Lighting**. A standalone
`org.gnexus.lighting.streamDeckPlugin` is also written beside the installer.
With `-IncludeSettings`, it also contains `G-Nexus-HAL-settings.g13backup` in the
app's existing version-1 backup format: G13 profiles, preferences, autostart
preference and the `backup::EXTRA_FILES` whitelist, including Naga profiles and
the imported game-action library. Hardware recovery journals are excluded.
The generic installer does not contain this personal configuration. Both
`dist` and the staging files under `target` are ignored by Git.

## Publish a signed Windows update

1. Keep the GUI package version in `Cargo.toml`, `Cargo.lock` and
   `crates/g13-gui/tauri.conf.json` in sync. Commit and push the release source.
2. Run `.\tools\package-windows.ps1 -SignUpdate` (add `-ToolchainBin` when
   needed). HAL's key is at `%USERPROFILE%\.tauri\gnexus-release\windows-updater.key`.
   Another release machine can set `TAURI_SIGNING_PRIVATE_KEY_PATH` to a
   securely transferred copy of the same key and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`
   if applicable. Ordinary builds need only the checked-in public key.
   Keep a protected backup of the private key outside Git. Existing
   installations trust its matching public key.
3. In GitHub Releases, create a draft with tag `v<version>` pointing to that
   exact commit. Attach `G-Nexus-<version>-windows-x64-setup.exe` and
   `latest.json` from the same signed build. The feed includes the signature.
   The standalone signature and public transfer ZIP can also be attached.
   Publish the complete draft as the latest release. Releases marked latest
   must carry a Windows feed; mark releases for other platforms as non-latest
   if they have no Windows update.
4. To verify the published feed from the matching source checkout:

   ```powershell
   $env:GNEXUS_UPDATE_INSTALLER = (Resolve-Path 'dist/windows/G-Nexus-1.5.0-windows-x64-setup.exe').Path
   $env:PATH = "$env:LOCALAPPDATA\GnexusNagaBuild\release;$env:PATH"
   cargo test --locked -p g13-gui --bin g13-studio verify_windows_release -- --ignored
   ```

   Substitute the release's actual version. The test downloads through Tauri,
   verifies the exact local installer bytes and signed version, and checks that
   a client at the same version stays current. It never launches an installer.

For the initial upgrade from 1.4.0 or earlier, use the Windows installer once.
From 1.5.0 onward, the Windows app checks GitHub when the main window opens
and every six hours while visible. **Settings → About → Check for updates**
checks on demand. **Install and restart** downloads the selected release and
closes G Nexus after signature verification. The updater signature is separate
from Windows Authenticode publisher signing.

On the target PC, extract the ZIP and run Setup. To restore the optional backup,
open **Settings > General > Configuration > IMPORT**, then quit through the
tray menu and reopen G Nexus so all device workers reload their settings.
Check application paths used by game profiles on the new PC. Keep other device
controllers closed while G Nexus owns the same hardware; the SignalRGB add-on
can supply colors through the bridge as documented in [SIGNALRGB.md](SIGNALRGB.md).

To update an existing installation, quit G Nexus through its tray menu before
running the newer installer. Install over the existing version, then launch it
from the Start menu. The update preserves the existing profiles and preferences;
do not import another computer's backup just to apply an update. Version 1.1.3
contains the Naga scroll-mode compatibility fix documented in [RAZER_NAGA.md](RAZER_NAGA.md).

Before moving a Naga between PCs, quit G Nexus through the original PC's tray
menu while the mouse is connected. This restores its persistent original button
assignments. Its recovery journal belongs to that PC and is not a transferable
profile.

The 2026-11-18 HAL build produced the installer successfully. Its generated NSIS
script includes the GUI EXE and WebView2 loader; the release binary passed the
non-hardware invalid-lighting-command startup check. Installation on a second
computer remains a separate validation step.

The 2026-11-22 version 1.1.3 installer was rebuilt on HAL with the scroll-mode
fix. The daemon suite passed 165 tests (5 ignored), all-target daemon Clippy
passed with warnings denied, and the controls, game-command, lighting and
connected-device UI checks passed. The release startup check, generated NSIS
payload and package checksums were verified. This update package excludes
personal configuration backups and is intended to retain the work PC's settings.

Version 1.1.4 adds Naga stale driver-mode recovery and includes the scroll-mode
fix. On 2026-11-22, 171 daemon tests passed (5 ignored), all-target daemon Clippy
passed with warnings denied, and the release startup and package checks passed.
The stable HAL executable was updated from 1.1.2 to 1.1.4 after a clean tray exit;
the old executable, loader and deployment manifest were retained under `previous`.

Version 1.1.5 repairs stale hardware DPI-stage selections while preserving the
original records and separately captured DPI. On 2026-11-22, 175 daemon tests
passed (5 ignored), all-target daemon Clippy passed with warnings denied, and
the installer/startup checks passed. HAL's live log confirmed successful mode
and button recovery followed by Default at 6400 DPI. The update installer is
`G-Nexus-1.1.5-windows-x64-setup.exe`; installation on the work PC remains separate.
