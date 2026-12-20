# SignalRGB idle lighting preview (Windows)

This preview lets SignalRGB supply colors while G Nexus continues to handle
USB devices, keys, profiles, the G13 LCD, and microphone controls. SignalRGB's
native USB plugins must be disabled for these same devices: there must be one
hardware controller, otherwise the applications can overwrite each other.
SignalRGB continues controlling your other PC lighting normally.

The add-on and Windows build have automated coverage. On HAL on 2026-11-04,
incoming streams were verified and the user confirmed physical bridge output
on the G13, the Yeti GX ring (a red test on zone ID 0), and the G915 after raising
SignalRGB's layout brightness from 10% to 100%. The ring also passed a direct
G Nexus blue test. After clearing the temporary red overrides, the user confirmed
all three devices animate through the bridge and that selecting Use G Nexus
restores all three devices' saved colors. A one-minute Automatic test also passed:
all three animated after idle and restored their saved colors on mouse activity.
The normal ten-minute timeout was restored afterward.

On 2026-11-05, the user also confirmed stream-loss fallback on all four selected
devices (G13, G915, Yeti GX and Naga V2 Pro): after selecting Use SignalRGB and
fully exiting SignalRGB, all four returned to their saved G Nexus colors.
Transient G915 write and Naga feature-report timeout warnings appeared during
the transition and subsequently cleared. SignalRGB was reopened, its original
minimize-to-tray preference restored, and bridge streams resumed. Its pending
update applied on restart (2.5.84 to 2.5.86). G Nexus was left in Automatic mode
with the normal ten-minute timeout.

## G915 idle recovery in the Windows 1.5.4-1 preview

If the wired keyboard is present but its lighting and macro channel has
stopped responding, the G915 page shows “Retrying controls” until the
connection is usable again. The app retries automatically. After a failed
animation frame it sends the current colors again and checks for activity
before retrying. Returning to G Nexus takes priority over old frames.

For diagnosis, check the current and previous session logs in
`%APPDATA%\g13d\config`. Look for the G915 connection type, LED count,
lighting source, interrupted writes and recovery. If both the G915 and
Naga time out together on one external hub, testing one device on a direct
USB port can help isolate the cause.

## One-time setup on HAL

1. Extract the complete preview ZIP. Keep `WebView2Loader.dll` beside the app.
2. Quit the old G Nexus through its system-tray menu and open this build.
3. In SignalRGB, disable the original physical G915, G13, G502 X PLUS,
   Yeti GX and Naga V2 Pro devices that G Nexus will manage (both wired and
   receiver entries for the Naga). Do not disable unrelated PC devices.
   Whitelist G Nexus in SignalRGB's conflicting-program settings if it appears.
4. Copy `SignalRGB/GNexus.js` and `SignalRGB/GNexus.qml` from the preview into
   your SignalRGB user plugin directory, normally
   `%USERPROFILE%\Documents\WhirlwindFX\Plugins` (or its OneDrive Documents
   equivalent). This is the directory for persistent custom plugins, not
   SignalRGB's versioned installation directory. Restart SignalRGB.
5. Look under Third Party Services for **G Nexus Lighting Bridge**. Put the
   `G Nexus · …` virtual devices on your SignalRGB layout. Only the virtual
   devices should send their canvas colors to G Nexus. A recent SignalRGB
   release with UDP network module support is required.
6. In G Nexus, open **Settings → Lighting**, enable the bridge, choose which
   devices participate and save. The default timeout is **10 minutes**.
7. Choose **Use SignalRGB** for a quick test; verify the stream names appear
   and the colors animate. Choose **Use G Nexus** and verify your saved colors
   return. Finally choose **Automatic** to enable idle switching.

SignalRGB Pro is available on your HAL setup. This bridge uses the supported
network-plugin transport rather than undocumented per-device REST endpoints;
it does not need your account credentials or change SignalRGB's global canvas.

## Behavior

- **Automatic:** after the configured idle time (1–240 minutes), connected
  streams supply colors for the selected devices. Mouse movement, a click or
  keyboard input restores G Nexus colors, normally within a few tenths of a
  second plus the device's USB update time. Idle detection is Windows-only.
- **Use SignalRGB:** manually selects the incoming stream until another mode
  is chosen, including while you use the keyboard or mouse.
- **Use G Nexus:** manually keeps G Nexus colors until another mode is chosen.
- A stream missing for **2 seconds** falls back to the G Nexus colors for that
  device. Manual SignalRGB mode resumes its stream if it returns; Automatic
  mode resumes it only while idle. Idle detection failure keeps Automatic on
  G Nexus. No incoming frames means your current colors stay in place.
- Settings and device choices are saved in `lighting.json` and included in
  configuration backups. Manual mode is temporary; startup returns to Automatic.
- Lighting source changes do not replace mappings, change DPI, switch profile
  banks, record audio, change mic gain/mute, or write onboard flash.

## Key assignments and Stream Deck

In a G13/G915 G-key or G915 regular-key assignment, open **MACROS**, then select
**Use SignalRGB lighting**, **Use G Nexus lighting**, or **Automatic lighting**.
These are one-shot lighting actions; they do not synthesize a shortcut.
The Naga PC-controls preview offers the same actions in its button picker.
Naga profiles, macros and DPI remain independent of the lighting source; see
[RAZER_NAGA.md](RAZER_NAGA.md) for the pending controls test checklist.

The **Lighting** switch at the top of the main window applies to all devices
selected in **Settings → Lighting**. Choose **G Nexus** for saved colors,
**SignalRGB** for the incoming stream, or **Auto** to resume your idle timer.

To assign one Stream Deck key on Windows (Stream Deck 7.1 or later):

1. In G Nexus, open **Settings → Lighting** and click **Install Stream Deck action**.
   Accept the installation in Stream Deck. The transfer ZIP also contains the
   same `org.gnexus.lighting.streamDeckPlugin` file for direct installation.
2. In Stream Deck, find **G Nexus → Toggle Lighting** and drag it onto a key.
3. With the bridge enabled and G Nexus running, press the key to switch sources.
   Press it again to switch back. In Auto, the first press selects the opposite
   of the current source. Select **Auto** in G Nexus to resume idle switching.

The key displays the selection, including changes made inside the app. It
indicates when the bridge is off, G Nexus is offline, or SignalRGB is selected
and waiting for a stream.

Shortcuts and scripts can also run the installed `"G Nexus.exe" --lighting toggle`.
The options `nexus`, `signalrgb`, and `auto` select a specific mode. The app
must already be running. The command exits after receiving the app's reply.

## Device limits

| Device | SignalRGB input |
| --- | --- |
| G915 original full size | Individual key/media/G-key/logo colors using the existing physical layout; firmware ignores absent LED positions. ANSI layout is used for the preview, with the ISO extra key included. |
| G13 | One backlight color; its LCD stays under G Nexus control. |
| G502 X PLUS | Eight individual LEDs in firmware order; fine orientation on the SignalRGB canvas needs physical validation. |
| Yeti GX | Two numbered zones, filtered to those supporting static color. Zone ID 0 is the ring, physically confirmed through the bridge on HAL. Zone ID 1 has no static effect and its physical mapping remains unverified. |
| Razer Naga V2 Pro (RZ01-0440) | Logo (ID 4) and side panel (ID 5), wired USB or original receiver. Add-on 1.1.0; direct saved green, SignalRGB animation, manual return to saved green and one-minute Automatic idle/activity switching confirmed on both wired zones. Normal ten-minute timeout restored. Quit Synapse and disable both native SignalRGB transports. See [RAZER_NAGA.md](RAZER_NAGA.md). |
| PRO X Wireless | No controllable RGB lighting; audio controls continue normally. |

The first preview updates hardware at up to roughly 10 frames per second,
bounded by USB round trips. It prioritizes keeping device input responsive.
Bluetooth/receiver capabilities remain subject to the device's HID++ support.
Virtual devices appear in SignalRGB even if their hardware is unplugged; only
selected, connected hardware receives colors.

## Troubleshooting

If no stream names appear in Settings → Lighting, check the add-on is loaded
and its virtual devices are enabled in SignalRGB. Review SignalRGB's plugin
console for network-module errors. The receiver binds only to `127.0.0.1:19738`
(UDP); there is no LAN/cloud access. Local commands use TCP `127.0.0.1:19739`.
Port conflicts are reported in Settings or the G Nexus log. No firewall opening
to the LAN is needed. Stop an unrecognized color sender before enabling the
bridge: loopback color packets are local, unauthenticated color data.

For flickering, ensure SignalRGB's original physical device plugin is disabled,
G HUB is closed, and Windows Dynamic Lighting is not also managing the device.
Turning the bridge off restores the G Nexus source; the normal lighting settings
are never replaced by streamed frames.

If streams are present but lighting looks off or very dim, check SignalRGB's
**Layout Brightness** as well as each virtual device's **Device Brightness**.
On HAL, layout brightness was 10% while device brightness was 100%; captured
frames peaked at only 25/255 per channel. Raising layout brightness to 100%
made the G915 visibly work. Temporary LED Painting overrides should be erased
after solid-color tests so those LEDs follow the live canvas again.

## Sources and development

- [SignalRGB network communication API](https://docs.signalrgb.com/developer/plugins/advanced-communication/)
- [Persistent user plugin directory](https://docs.signalrgb.com/developer/plugins/how-is-a-plugin-loaded/)
- [SignalRGB plugin lifecycle](https://docs.signalrgb.com/developer/plugins/)
- [SignalRGB REST lighting semantics](https://docs.signalrgb.com/developer/signalrgb-api/lighting/)
- [OpenRGB Bridge author implementation](https://github.com/Fefedu973/SignalRGB-To-OpenRGB-Bridge)
  was consulted for network discovery/controller registration patterns; no
  OpenRGB installation, service, code, or protocol is used by this bridge.

Regenerate the add-on's physical keyboard metadata with
`node tools/build-signalrgb-layout.cjs`. Tests:
`node tools/signalrgb_addon_smoke.cjs`, `node tools/lighting_ui_smoke.cjs`
(UI server/Playwright required), and the Rust workspace tests.
