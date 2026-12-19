# Razer Naga V2 Pro

## Invalid original stage selection (1.1.5, 2026-11-22)

After closing G Nexus, HAL returned three valid hardware DPI stages with an
out-of-range fourth-stage selection. Both current/stored reads showed the same
table. Version 1.1.5 preserves those stage values and repairs only the invalid
selection during volatile restoration, matching the independently captured DPI
when possible. The captured sensor DPI is restored separately. This unblocks
recovery without replacing the original table with the G Nexus profile's table.
Malformed table data still blocks writes. It includes the earlier scroll-mode
and stale driver-mode fixes.

The 1.1.5 release was installed and launched on HAL. Its live log confirmed the
stale selection repair, verified return to normal mode with previous sensitivity
restored, restoration of pending original assignments, and successful application
of Default at 6400 DPI on the 12-button plate. The daemon suite passed 175 tests
(5 ignored), all-target daemon Clippy passed with warnings denied, and native
startup/package checksum checks passed. A fresh Save controls and physical
wheel-click confirmation remain the user's final check.

## Stale driver mode (1.1.4, 2026-11-22)

On HAL, the user reported **Close Synapse before restoring Naga buttons** even
with Synapse closed. A read-only check with both applications closed confirmed
mode 3, firmware 2.50, the 12-button plate and 3200-DPI feature readback. One
original wheel-click assignment remained in the recovery journal.

Version 1.1.4 distinguishes stale driver mode from the application's competing
Synapse-process check. With Synapse absent, it returns known mode 3 to normal
mode, verifies the transition and preserves the captured DPI/stage table before
restoring originals and applying the selected profile. Failed recovery keeps
the originals and reports the failed operation. Recovery records must not be
deleted to bypass this error. The change also handles an empty journal followed
by the first controls snapshot, and includes the 1.1.3 scroll-mode protection.

## Scroll-mode compatibility fix (1.1.3, 2026-11-22)

The scroll-mode button is kept on **Original**; remapping it is unavailable in
this preview. The earlier editor allowed disabling slot 106 (`0x6a`), which the
user's wired Naga rejected with `02/8c`, preventing all other button mappings
from applying. Returning it to Original in Default and WOW restored the mappings;
lighting remained functional throughout and the recovery journal was empty.

Version 1.1.3 automatically ignores that slot's old profile override on load or
import. Other button mappings, DPI, profiles and macros are preserved. The editor
cannot assign it again, and the hardware plan excludes the slot even if a profile
is constructed without loading it. Existing recovery originals are not deleted.
This fix has automated regression coverage; installation of the updated build
on the work computer remains to be verified.

RZ01-0440: USB `1532:00a7`, wireless receiver `1532:00a8`. Use the **Naga V2 Pro** page for saved logo/side-panel
colors and brightness, then select **Naga V2 Pro** in **Settings → Lighting**
to include it in SignalRGB manual and automatic switching.

Quit Razer Synapse and disable both native Naga transports in SignalRGB. Use
the **G Nexus · Naga V2 Pro** virtual device from add-on version 1.1.0. Other
SignalRGB hardware remains independent. The separate **Mouse controls** section
adds Windows PC profiles, DPI, button assignments and macros. Lighting switching
does not select mouse profiles or change DPI. Advanced controls are off by
default, including when migrating an existing lighting-only `razer.json`.

The wired transport wins when both are attached. The worker retries discovery
after disconnect/sleep. Receiver behavior, side-panel changes and reconnect
must be physically validated. Bluetooth and shared multi-device receivers are
outside this initial implementation.

Turning off G Nexus lighting or cleanly exiting restores the effects and
brightness captured before taking control. Stream loss falls back to saved
colors after two seconds. Force-killing the app cannot run restoration.

## PC controls preview — hardware validation in progress

Implemented on 2026-11-06 at the user's request to build everything before
testing. The earlier lighting results below do **not** validate these controls.
Advanced-control reports were first tested on HAL on 2026-11-06, after the
user requested launching the preview and beginning DPI tests.

The Windows preview is at `target/windows-naga-controls/g13-studio.exe`, with
`WebView2Loader.dll` beside it. It was built without replacing or launching over
the existing lighting-tested preview. Exit the old G Nexus instance before
opening the controls preview for the test session. Existing colors and the
ten-minute bridge timeout remain saved; mouse controls will initially be off.

Automated checks: full workspace tests passed (4 ignored), followed by the final
daemon regression suite (130 passed, 4 ignored). Workspace Clippy has only the
two existing root CLI warnings; the final daemon Clippy check is clean. Naga
controls/lighting UI, G915 editor, and five-controller SignalRGB add-on checks
pass. The GNU linker still emits the existing duplicate-resource-manifest warning.
Direct DPI saves, native cycling/readback, held shift, the four DPI button actions,
and basic macro playback/emergency pause are physically validated below. The
remaining controls and recovery checks are pending.

### Game profiles and named actions (2026-11-13)

The Naga uses the shared Logitech game-action library, including stock game
commands and imported personal commands. Recording a custom macro is not required
to assign an existing action such as Hot Bar Slot 1 or Pet Attack.

1. On **Naga V2 Pro**, click **Game profiles** and choose a game/source.
2. Click **Create Naga profile**. This prepares a draft with your current edited
   profile's sensitivity settings and the game's executable names, when provided.
   Button functions start at Original; keyboard button positions are not copied.
3. Click a button's **Choose action…**. The linked game's **GAME COMMANDS** list
   opens directly. Choose a named action; supported recorded sequences are copied
   automatically, with their timing.
4. Click **Save controls**. Use **Use this profile** to select it manually, or
   enable **Switch profiles for the foreground app** for its application rules.

Creating a game profile does not immediately write settings or change active
controls. Reopening the same game reuses its profile and preserves assignments.
The saved game-library reference survives restart; it does not require either
Logitech application to run. Missing game entries remain explicit and permit
choosing another source. Window-title conditions are not copied into the Naga's
executable-only matcher; those cases need manual selection or application setup.
Unsupported catalog commands stay unavailable instead of being partially played.

Automated checks pass for native named chords without custom macros, old-settings
compatibility, saved labels/library references, executable normalization, draft
isolation, automatic sequence copies, profile reuse/limits and missing sources.
The daemon suite passes **163 tests** (5 ignored), all-target daemon Clippy is
clean with warnings denied, and the shared game-command, Naga controls and Naga
lighting browser checks pass. The release build and installed loader smoke check
also pass. The updated executable is deployed to the stable HAL installation at
`%LOCALAPPDATA%\Programs\G Nexus\g13-studio.exe`. Physical validation of the new
game-library workflow remains pending.

### Initial DPI test on HAL (2026-11-06)

The preview launched and detected wired USB and the 12-button side plate.
The first 800-DPI save was acknowledged but live readback then showed 6400 DPI:
the final normal-mode transition reloaded sensitivity. Controls were disabled,
the transaction/restoration order was corrected, and the app was rebuilt.
DPI-only edits now skip mode cycling; button edits finish mode transitions before
writing DPI/stages/polling and verify bindings after the final transition. Lighting
is reapplied after control transactions in case firmware reset its volatile state.
All 21 Naga tests and daemon Clippy passed, including two regressions covering
mode-reset ordering and DPI-only operation. The Windows build succeeded.

With the corrected preview, the default profile was enabled at 800 DPI, keeping
the original polling rate and all original button assignments. Live device
readback confirmed **800 DPI**, and the user confirmed that the pointer was
slower and working normally. The next save selected **1600 DPI**; live device
readback confirmed 1600. The user confirmed that 1600 DPI was faster and working
normally compared with 800 DPI. Both direct DPI saves are physically validated.
Pressing the physical DPI-cycle button made the pointer feel faster to the user,
but repeated live readback remained at 1600 DPI. At this point the mismatch was
unresolved; see the notification fix and retest below. At the user's request, the next direct
save selected **6400 DPI**, and live device readback confirmed 6400. The user
confirmed that the pointer was faster and working normally. Direct saves at
800, 1600 and 6400 DPI are now physically validated. The saved default remains
6400. After one more physical DPI-cycle press, the user confirmed the pointer
became much slower, consistent with the expected wrap to 400 DPI. Two fresh UI
reads still showed `Active: Default · 6400 DPI · 12-button plate`. Physical button
presses changed sensitivity, but that build's readback did not track those changes;
the actual post-cycle DPI value was unverified. No settings were changed
during this readback check.
Held DPI shift has not been tested yet.
The normal close-to-tray preference was restored after restarting.

### Native DPI readback fix (2026-11-06)

The rebuilt preview now listens to the Naga's `05 02` sensor-DPI notifications
on its separate Windows status collections. The last software-set feature value
cannot overwrite an observed native change. Notification handles are matched to
the selected transport and physical device; pointer/keyboard input collections
are left alone. Held shift retains the observed base sensitivity for restoration.
Protocol details were checked against the [Neuron HID event documentation](https://github.com/worflor/neuron/blob/main/crates/neuron-app/src/hidwatch.rs).

All 23 Naga unit tests pass, including native-cycle/stale-readback and malformed
notification regressions. Daemon Clippy passes with warnings denied. The Windows
build succeeds with the existing linker manifest warning. The rebuilt preview
was restarted on HAL at its saved **6400 DPI** default, with close-to-tray restored.
During the retest, the user clarified they had cycled back to 6400 before cycling
to the slow stage again. A refreshed app view then showed **400 DPI**, matching
the user's slow-pointer confirmation, and a subsequent read remained at 400.
The native wraparound readback now passes. One further physical press made the
pointer a little faster, as confirmed by the user. The active readback changed to
**800 DPI** and remained at 800 on a subsequent refresh. The wired physical-button
sequence **6400 → 400 → 800** now passes with matching pointer behavior and stable
readback. Current sensitivity is 800 DPI; the saved default remains 6400.

`naga_probe --events` is a read-only Windows notification diagnostic. It opens
only Naga status collections, reports their descriptor/container match and DPI
events for two minutes, and sends no feature commands or settings writes. HAL's
wired status collections open successfully and match the control device.

### Held DPI-shift setup (2026-11-06)

For the next test, the default was changed to 1600 DPI and Side 1 (firmware
button `0x40`) assigned to held DPI shift at 400 DPI. The first save failed
binding readback after its final mode reset, and controls rolled back. Mode
cycling was moved entirely before binding writes in both apply and restoration.
A regression reproduced the failure before the fix and passed afterward.
The final daemon suite passes (135 passed, 4 ignored), all-target daemon Clippy
is clean, and the Windows build succeeds with the existing manifest warning.
The Naga page also gained bounded scrolling so its lower controls are reachable;
Naga controls and lighting UI checks pass, including a wheel-scroll regression.
The corrected preview now runs on HAL with **Side 1 = DPI shift (hold)**,
**1600 DPI** as the normal/default speed, and **400 DPI** while held. Binding
verification succeeds and active readback shows 1600 without errors. Close-to-tray
is restored. One initial blank-window startup cleared after a clean relaunch.
The first physical trial produced **no change while held**, according to the
user. The filtered stock-1/F-key capture did not contain a usable event.

The next fix switches bindings to live store **1**, following the OpenRazer
hardware findings; store-zero acknowledgement did not establish live output.
Because this table persists, original assignments are saved durably by mouse
identity before writes and recovered on startup/reconnect. Mode cycling now
follows the binding write, before DPI/stages, to release old reports and verify
the live assignment. All 29 Naga tests pass; the daemon suite passes 140 tests
(4 ignored), and all-target daemon Clippy is clean. The Windows preview was
rebuilt and launched successfully on HAL. It confirms **1600 DPI**, **Side 1 =
DPI shift (hold)**, and no control error; close-to-tray is restored.
The physical retest again produced **no change while held**. The subsequent
filtered global-key capture returned no events and did not distinguish a missing
signal from a capture that ended before the press. Shift remains unvalidated.

On 2026-11-07, a fresh read found controls paused by a HID feature-write timeout.
Saving the same controls cleared the error and restored active 1600-DPI status.
A read-only descriptor query confirmed both Naga keyboard interfaces support
usage values through 255, including F13. A new diagnostic uses Windows Raw Input
to observe only Naga V2 Pro keyboard collections; it found four collections
across USB and receiver. It sends no device writes, does not suppress input, and
ignores other keyboards. Unlike the earlier timed observer, it waits for an
explicit stop file. The next physical test captured Side 1 as **F13** on the USB
boot collection (`VK 7c`, scan `64`), with repeated downs while held and a final
up. This confirms live store-one output and the Side 1 firmware ID. The separate
diagnostic was explicitly stopped afterward.

Naga software actions now enter through per-device Windows Raw Input instead
of relying on the low-level keyboard hook for delivery. The hook retains legacy
trigger suppression; the action player accepts each Naga input only through the
new source, avoiding duplicate execution. Keyboard collection paths are matched
to the selected transport and nonzero physical container ID, preserving the
instance/collection while normalizing the different HID/keyboard class GUIDs.
HAL's four keyboard collections all pass the HIDAPI/Raw Input path comparison.
Repeated downs are coalesced; profile changes, recording and emergency pauses
keep held inputs from starting a new action. Failure of the input reader pauses
host actions and releases outputs. Queued input from a binding transaction is
discarded before a new profile starts accepting presses.

The daemon suite passes **144 tests** (4 ignored), including the captured F13
decode, source isolation and Raw Input action/release regressions. Daemon Clippy
is clean; the Windows app build succeeds with the existing manifest warning.
The preview was cleanly restarted on HAL and shows **Active: Default · 1600 DPI ·
12-button plate**, with Side 1 assigned to held shift, no control error and
close-to-tray restored. The separate observer is stopped; original button 0x40
remains protected in the recovery journal. With the new routing, the user
confirmed **slower while held; normal on release**. Wired Side 1 held shift
**1600 → 400 → 1600 DPI** is physically validated. Two fresh post-release UI
reads show stable **1600 DPI** without a control error. The user then pressed
the original DPI-cycle button once and confirmed that held shift again slows
the pointer only while held, returning to the faster sensitivity on release.
Two fresh post-release UI reads show stable **3200 DPI** without a control error.
The combined native-cycle/shift test **1600 → 3200 → 400 while held → 3200**
passes. Shift restores the current native-selected stage rather than the saved
default. Current sensitivity remains **3200 DPI**; the saved startup default is
still **1600 DPI**, with Side 1 assigned to 400-DPI hold.

### DPI action buttons (2026-11-07)

At the user's request, the running preview was configured through its controls
page with Side 1 kept as held shift, **Side 2 = DPI up**, **Side 3 = DPI down**,
**Side 4 = Cycle DPI**, and **Side 5 = Default DPI**. Saving succeeded and two
fresh views show active **1600 DPI**, the correct five assignments and no control
error. Stages remain 400/800/1600/3200/6400 with a 1600-DPI saved default; polling
keeps its original value. Originals for firmware buttons 0x40–0x44 are present
in the durable recovery journal. No rebuild was needed.

Physical validation of these four actions is pending. First requested check:
press Side 2 once, compare pointer speed, and leave it at the expected **3200
DPI** for readback. Then check down, cycle including wraparound, and return to
default. These setup confirmations do not count as physical action passes.

The first Side 2 press produced **no change**, according to the user. A fresh
app view showed controls paused on `HidD_SetFeature` error `0x79` (timeout), so
DPI up is not validated. The old error omitted the failing Razer command and
could not distinguish a profile-apply failure from the button action itself.
The preview now includes command class/ID and send/receive/reply phase in errors.
It retries a timeout/busy failure **once** after 60 ms only for reads or the
idempotent volatile DPI/stage setters. Persistent button writes, mode changes,
polling/lighting writes and macro commands are not replayed. Windows timeout
classification uses the numeric error rather than the localized error sentence
([Microsoft error codes](https://learn.microsoft.com/windows/win32/debug/system-error-codes--0-499-)).
DPI actions additionally verify the requested DPI by readback before succeeding;
an exhausted retry or a mismatched value pauses and rolls back controls.

The UI now shows **Applying controls to mouse…** after the file-save acknowledgement
until the device transaction completes. It hides the previous Active/DPI state
and disables editing during this interval. The revised daemon suite passes
**149 tests** (4 ignored), all-target daemon Clippy is clean, both Naga UI checks
pass, and the Windows build succeeds with the existing manifest warning.
The old preview exited cleanly and its recovery journal had zero pending
originals after restoration. The revised preview was launched successfully;
close-to-tray was restored. Two fresh views show all five intended assignments
and stable active **1600 DPI**, with no Applying state or control error. The
journal again protects five original bindings. The second Side 2 test again
produced **no change**, according to the user. This time two fresh UI views show
active **1600 DPI** with no command/transport error. The timeout handling did
not resolve this action. On 2026-11-08, the user's three-second Side 2 capture
produced no Raw Input events while the observer remained running. It was then
explicitly stopped. Source review found a delivery gap: the legacy hook's Naga
branch suppressed the key without forwarding it, relying entirely on Raw Input.

Naga delivery now accepts the reserved trigger through **either** the legacy
hook or its device-scoped Raw Input reader. Both routes share the same hold gate.
Source-edge tracking and Windows input timestamps reject duplicate copies,
including when one queue receives a whole tap before the other queue, and
ignore stale/out-of-order input and typematic downs. A release from either route
clears a held action if the other route disappears. Hook input remains limited
to the globally reserved F13–F24 pool; avoid using these keys on other keyboards.
The new **Last button** status reports mapped presses/releases independently
of DPI readback. It resets when applying a profile.

The revised daemon suite passes **153 tests** (4 ignored), all-target Clippy is
clean, both Naga browser checks pass, and the Windows build succeeds with the
existing manifest warning. The DPI-up physical retest remains pending;
DPI up/down/cycle/default are not yet validated.

#### Manual DPI-action validation (2026-11-08)

After the user requested testing without computer control, all button presses
and app readings were performed/reported by the user. The first manual down
result was 400 DPI with `DPI down released`; its starting sensitivity was not
known, so it did not establish the step size. Subsequent controlled checks passed:

| Physical button | User-reported DPI readings | Last button |
| --- | --- | --- |
| Side 2 — up | 400 → 800 | DPI up released |
| Side 3 — down | 800 → 400 | DPI down released |
| Side 4 — cycle, five separate taps | 400 → 800 → 1600 → 3200 → 6400 → 400 | Cycle DPI released |
| Side 5 — default | 400 → 6400 | Default DPI released |
| Side 2 — upper clamp | 6400 → 6400 | DPI up released |
| Side 3 — five down taps, including lower clamp | 6400 → 3200 → 1600 → 800 → 400 → 400 | DPI down released |

A read-only check of `razer.json` confirms the saved default stage is now index
4, **6400 DPI**; Side 5's result is therefore correct. The earlier 1600-DPI
expectation was outdated. All four basic physical actions now pass, including
cycle wraparound and upper/lower clamping. After the final limit check left
sensitivity at 400 DPI, the user pressed Side 5 and confirmed **6400 DPI** with
`Default DPI released`. The test suite and cleanup are complete; current/reported
sensitivity and the saved default are both **6400 DPI**. No settings were changed
during this verification.

Additional automated checks passed before the manual test: all twelve reserved
function keys decode with both zero and hardware scan codes; the native Naga
message queue delivers press/release events; and a controlled native test with
two hook clients routed F14 to its owner. The current default daemon suite is
**155 passed, 5 ignored**; that interactive hook test was also run explicitly
and passed. Clippy remains clean. A controlled Windows F14 trigger produced
live 3200-DPI readback and `DPI up released`; this was kept separate from the
subsequent physical button passes. The separate observers are stopped.

```powershell
cargo run -p g13-daemon --bin naga_probe -- --descriptors
cargo run -p g13-daemon --bin naga_probe -- --raw-buttons C:/path/to/stop-file
```

Choose a stop-file path that does not exist. Create it after the test to stop
the diagnostic; remove that test marker before reusing the same path. The probe
prints only the transport/interface category and Naga key press/release codes;
it does not print device paths or serials. `--raw-buttons` is diagnostic-only
and does not change the application's routing.

- Create, duplicate, rename and delete up to 32 PC profiles. Select a manual
  profile, or match foreground executable names (case-insensitive). The first
  matching profile wins; unmatched apps use the chosen default. G Nexus's own
  window preserves the preceding application's selection.
- Configure 1–5 DPI stages (100–30000, symmetric X/Y), choose the initial stage,
  set a held DPI-shift value, and optionally select 125/500/1000 Hz polling.
  Assign DPI up/down/cycle/default/shift to a button. Windows native DPI changes
  are tracked through device notifications; shift captures the current sensitivity
  and restores it on release.
- Edit top buttons, wheel directions/tilts, DPI/scroll-mode buttons and the
  2/6/12-button side plates. Primary left click is protected. Missing overrides
  retain the captured assignment; **Disabled** explicitly disables a button.
  Select a plate manually if detection is unavailable. The 2-button plate
  shares firmware IDs with positions 11/12 of the 12-button bank.
- Assign keys/chords, mouse buttons, wheel/media actions, lighting actions,
  macros, and next/previous PC profile. A profile-cycle binding selects manual
  mode; re-enable automatic switching in the page when wanted.
- Record/edit macros with delays, once/repeat-while-held/toggle playback,
  shared-library import, and automatic reference updates on rename/delete.
  Recording is cancelled on navigation, including a pending capture request.
- Save drafts while disconnected or while controls are disabled. Controls and
  lighting have separate save acknowledgements, so editing one preserves the
  other. Full profiles/macros are included in the existing configuration backup.

Simple one-key chords and mouse buttons use the firmware's live button table.
Other actions use up to twelve reserved F13–F24 keys per active side plate,
received through the keyboard hook with device-scoped Raw Input as an additional
delivery route, and played by the existing macro engine. Events from the two
routes are merged to avoid executing the same press twice. The hook suppresses
their legacy keyboard delivery to other applications. These
keys are reserved globally while assigned; avoid using them for G915 mappings
or other physical keyboards. Mouse-button interception without reserved keys
and full onboard macro/profile programming are not implemented. Bluetooth, Hypershift
layers, scroll tension/acceleration, power/sleep settings and Synapse parity
are outside this PC-controls preview.

The worker snapshots original DPI/stages, every overridden button and polling
when changed. DPI/stages use storage zero; button bindings use live store **1**,
which persists on the mouse. Before changing a binding, G Nexus durably saves its
original in `naga-button-recovery.json`, keyed by the mouse's serial identity.
Unchanged bindings are not rewritten. A missing identity or unreadable recovery
file blocks controls with a visible error. No full onboard macro/profile uploads
are made. Normal operating mode is restored after briefly cycling driver mode
before and after rebinding to clear firmware-held reports. Each
assignment and initial DPI is read back. Failed application stops macros and
attempts rollback; errors remain visible until retry. Original snapshots survive
HID rediscovery after partial restoration, so a temporary mapping cannot become
the recorded original. Pending button originals are restored for the matching
mouse at startup/reconnect before profiles apply, and removed only after verified
restoration. Disable/clean exit restores captured controls; unplug
releases software outputs and attempts restoration if the device still responds.
Force-kill and physical disconnection cannot restore immediately; the durable
button originals allow recovery when that same mouse next connects to G Nexus.
Do not delete the recovery file while custom bindings are active.
Ctrl+Alt+Pause releases software actions and pauses controls until **Save controls**
or disable/re-enable. Focus changes do not resume an emergency pause.

### Manual macro validation on HAL (2026-11-08)

The user performed these checks without computer control, using Side 6 on the
wired 12-button plate and the recorded `NAGA TEST` macro in an empty Notepad
document. Read-only configuration inspection confirmed balanced T/E/S/T key
presses/releases, Side 6's macro assignment, and the final 500-ms pause used for
the repeat and toggle checks. The user confirmed:

| Check | Physical result |
| --- | --- |
| Once per press, one tap | `test` appeared exactly once; Last button showed `Mapped button released`. |
| Once per press, held for three seconds | `test` appeared once with no repetition while held. |
| Repeat while the key is held | Text repeated while held and stopped on release. |
| On / off at each press | Text kept repeating after the first tap/release and stopped after the second. |
| Ctrl+Alt+Pause during toggle playback | Text stopped immediately; another Side 6 tap did not restart it. |
| Explicit resume and recorded Ctrl+A shortcut | After saving controls, Side 6 selected `abcdef`; normal typing replaced it with only `ok`, confirming Ctrl release. |
| Clean exit and preview restart, with no edits or save afterward | Side 6 still selected `abcdef`, and normal typing again left only `ok`. |
| Interrupted Shift release during a 5000-ms wait | After the saved repeat-while-held macro was verified as `down LeftShift`, `wait 5000`, `up LeftShift`, the user completed the hold/type/release/type sequence within the wait and reported `Xx`. |

All three playback modes and emergency-pause persistence across another button
press pass, as do explicit resume, normal and interrupted modifier release, and
saved macro/binding persistence across restart. The preview was launched for the
user after the clean exit. Read-only inspection of the shortcut at that stage
confirmed once-per-press playback and balanced Ctrl/A presses/releases. A first
Shift check used a 97-ms wait and was not counted as long-wait cancellation; the
corrected 5000-ms retest above passes. Simultaneous actions and profile/disconnect
cancellation remain to be physically checked. No source changes or automated
application-settings edits were needed for these passes.

### Manual profile validation on HAL (2026-11-08)

The user duplicated Default, selected the copy's 1600-DPI default stage, and
applied it with **Use this profile**. The user confirmed the expected slower
pointer and successful activation, then selected Default with the same command
and confirmed the expected return to 6400 DPI and faster movement. These were
manual tests without computer control.

Read-only configuration inspection confirms the saved names are **Default**
(default stage index 4, 6400 DPI) and **Default copy** (index 2, 1600 DPI), with
manual mode selected and Default active. Both profiles retain the copied button
assignments and Shift test macro. Profile duplication and manual switching in
both directions pass.

The user then confirmed automatic selection for Notepad and default fallback
after focusing File Explorer, including the requested return to G Nexus for
status inspection. These checks pass without desktop automation. Follow-up
read-only inspection confirms automatic mode is enabled, Default remains the
fallback, and Default copy matches `notepad.exe`. Default copy's saved default
stage is now index 0 (400 DPI), rather than the 1600 DPI used during the earlier
manual test; Default remains 6400 DPI. The user confirmed the automatic checks
with short success replies, rather than quoting exact DPI readings. Subsequent
tests therefore used the saved 400/6400-DPI expectations.

The user assigned **Side 7 → Next profile** and **Side 8 → Previous profile** in
both profiles. The first Side 7 tap selected Default copy at 400 DPI. The next
three separate taps passed: Side 7 wrapped to Default at 6400, Side 8 wrapped
back to Default copy at 400, and Side 8 returned to Default at 6400. The user
explicitly reported **6400, 400, then 6400** for that sequence. Read-only saved
settings confirm both assignments in both profiles, automatic mode disabled by
the profile action, and Default selected afterward. Both profile-cycle actions
and wraparound pass. Rename persistence and cancellation during profile changes
remain pending.

### Hardware test order

1. Keep Synapse closed. Enable controls on wired USB with the correct side plate,
   default assignments, and a moderate DPI. Verify DPI stages and readback.
2. Verify polling, DPI up/down/cycle/default, and held shift/release, including
   using the mouse's original DPI button before a shift.
3. Confirm physical side-button numbering, a simple key/chord, mouse action,
   disabled button and restoration to Original on each available plate.
4. Test once/repeat/toggle macros, simultaneous held actions, macro recording,
   profile changes while held, and Ctrl+Alt+Pause followed by explicit resume.
5. Test manual/default/application profiles, profile-cycle bindings and leaving
   G Nexus focused while switching profiles for a game.
6. Test receiver transport, sleep/wake, unplug/reconnect, plate swaps, failed
   writes, disabling control and clean app exit. Confirm original settings return.
7. Repeat SignalRGB manual/idle/stream-loss lighting tests while controls run.

Protocol facts were independently implemented from primary references:
[OpenRazer Naga button work, PR 2962](https://github.com/openrazer/openrazer/pull/2962),
[OpenRazer command definitions](https://github.com/openrazer/openrazer/blob/master/driver/razerchromacommon.c),
and [Neuron Naga V2 Pro device configuration](https://github.com/worflor/neuron/blob/main/crates/neuron-core/devices/razer-naga-v2-pro.toml).
The button work is unmerged and needs validation against this mouse's firmware.
No upstream driver/source code was incorporated or executed.

## HAL validation

On 2026-12-19, the user reproduced a lingering Ctrl in WoW on 1.5.2.
Tapping left Ctrl restored plain 2 on the G915. Pressing and releasing
Naga Side 2 made the next G915 2 act as Ctrl+2 again. The G915 had no
regular-key overrides. The WoW profile used twelve native Ctrl shortcuts.
The post-restart log also showed intermittent side-plate USB timeouts.

The Windows 1.5.3-1 preview routes these twelve shortcuts through unmodified
F13–F24 triggers. HAL confirmed the WoW profile at 6400 DPI on the wired
12-button plate. After tapping and releasing Side 2, the user confirmed
Ctrl+2 from the Naga, plain 2 from the G915 and G13 G2, and the in-game
menu on Esc. All twelve press/release sequences and cleanup during a profile
change also passed simulated tests. A subsequent switch back into WoW timed
out reading a button (`02/8c`) and automatically recovered at 6400 DPI eight
seconds after the failed retry. The original pre-restart log was unavailable,
so the cause of the initial USB interruption remains open.

In the 1.5.3-2 Windows preview, compatible switches reuse the verified
buttons on the same connection. The original number row on the 12-button
plate can be played through the same temporary triggers as the Ctrl shortcuts.
The simulated wired mouse completed 40 alternating switches at 6400 and
8000 DPI after initial setup. Each switch issued three sensor reports, zero
button reports and zero mode changes. A simulated stage-write timeout kept
the new plain 2 assignment active during retry. A nonstandard original still
required hardware restoration. Startup and reconnect still need USB access
to establish the verified table.

HAL's wired test on 2026-12-19 confirmed the first WoW activation at
6400 DPI and reuse of the verified buttons in both directions between
WoW and Default (8000 DPI). The user confirmed the bindings and Num Lock.
Windows reported Num Lock off before the first return to Default and on
afterward. Earlier lighting errors on both the keyboard and mouse occurred
on a shared USB hub. The profile test does not establish the cause of those
errors.

On 2026-12-08, HAL reported a wired button-control timeout in 1.5.0. Its log
showed a second runtime trying to bind the lighting command port while the
installed instance owned it. USB reads of a button assignment (`02/8c`) and
the DPI-stage table (`04/86`) also timed out. Starting with 1.5.2, a second
GUI launch forwards to the existing window before logging or device startup.
Two concurrent launches of the 1.5.2 executable on HAL exited successfully
while the original process and its existing log contents were preserved.

HAL showed a Windows USB timeout receiving the reply to lighting command
`0f/02` while SignalRGB was selected. The user saw lighting freeze or go dark
while the button mappings kept working. In 1.5.1, one missing reply prompts a
readback of the affected zone. When a retry is needed, G Nexus uses the newest
colors and preserves confirmed writes to the other zone. A persistent timeout
appears on the lighting page and the underlying USB error is logged. Behavior
under this interruption is covered by simulated USB tests.

On 2026-11-05, read-only queries succeeded over wired USB using transaction
`0x1f`. Firmware returned bytes `2,50`. Zones 4 and 5 returned effect 3 and
brightness 84/255. Zone 1 did not respond as a supported lighting zone; the
generic three-position SignalRGB layout is therefore not used here.
The receiver was present but did not answer the firmware query while wired USB
was active. The native Windows preview launched successfully. With Synapse
closed, applying green (`#00ff00`) to both zones at 100% brightness succeeded;
the worker confirmed color readback and saved `razer.json`. The user confirmed
both the logo and side panel were green. Both native Razer entries in SignalRGB
are disabled, the virtual Naga is on the canvas at 100% device/layout brightness,
and G Nexus receives its stream. The user confirmed both zones animate with
SignalRGB's Chase effect and that Use G Nexus restores solid green on both.
The one-minute Automatic test also passed: the user confirmed both zones
animated after idle and returned to saved green on mouse movement. The normal
ten-minute timeout was restored, with Automatic mode left enabled.
Stream-loss fallback also passed: after SignalRGB fully exited, the user
confirmed that the Naga and the other three selected devices returned to their
saved colors. A transient Naga feature-report timeout cleared without restarting
G Nexus. SignalRGB was reopened and bridge streams resumed; Automatic mode and
the ten-minute timeout remain enabled.

The lighting-only Windows preview built successfully. Its workspace tests: 151 passed, 4 ignored.
Clippy passes with the two existing legacy CLI warnings. The GNU linker also
reports duplicate resource manifests; the resulting preview launched on HAL.
The five-controller add-on test and Naga, bridge and Yeti browser checks pass.
The Naga checks cover saved colors, pending edits, Synapse gating and bridge
participation. The app header wraps at narrow widths to fit the new device tab.

Read-only diagnostic (no configuration files, serials, or input capture):

```powershell
cargo run -p g13-daemon --bin naga_probe
```

Protocol references: [OpenRazer report definitions](https://github.com/openrazer/openrazer/blob/master/driver/razercommon.h)
and [lighting command definitions](https://github.com/openrazer/openrazer/blob/master/driver/razerchromacommon.c).
Protocol facts were cross-checked against the installed SignalRGB Razer plugin
and HAL replies; no OpenRazer driver or service is required.
