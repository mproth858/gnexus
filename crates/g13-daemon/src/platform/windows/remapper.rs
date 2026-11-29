//! Windows-wide ordinary-key remapping, enabled only during a G915 session.
//! No HID handle is opened here. Hook callbacks only decide suppression and
//! enqueue work; macro playback and SendInput run on a separate thread.
use crate::remap::{Observed, Observer};
use crate::{
    keycode::{KeyCode, WinKey},
    platform::InputInjector,
    remap::{Assignments, Gate, KeyOwnership, Player, Route},
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MAPVK_VSC_TO_VK_EX, MapVirtualKeyW,
};
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, WPARAM},
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetMessageW, KBDLLHOOKSTRUCT, MSG, PM_NOREMOVE,
        PeekMessageW, PostThreadMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx,
        WH_KEYBOARD_LL, WM_APP, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
    },
};

const WAKE: u32 = WM_APP + 37;
enum Run {
    Configure(Assignments, Observer, Sender<Result<(), String>>),
    Key(KeyCode, bool),
    Release,
    Emergency,
    Stop,
}
enum Command {
    Configure(Assignments, Observer, bool, Sender<Result<(), String>>),
    NagaKey(KeyCode, bool, u32),
    Stop,
}

struct Context {
    gate: Gate,
    configured: BTreeSet<KeyCode>,
    output: Sender<Run>,
    active: Arc<AtomicBool>,
    recording: bool,
    reserved: bool,
    ownership: Arc<KeyOwnership>,
    raw_naga: bool,
    raw_gate: Gate,
    naga_delivery: NagaDelivery,
}
struct Edge {
    key: KeyCode,
    down: bool,
    time: u32,
    legacy: bool,
    seen: Instant,
}
#[derive(Default)]
struct NagaDelivery {
    held: [BTreeSet<KeyCode>; 2],
    recent: VecDeque<Edge>,
    last: BTreeMap<KeyCode, (u32, Instant)>,
}
impl NagaDelivery {
    fn accept(&mut self, key: KeyCode, down: bool, time: u32, legacy: bool) -> bool {
        if !(KeyCode::F13..=KeyCode::F24).contains(&key) {
            return false;
        }
        let held = &mut self.held[usize::from(legacy)];
        if down {
            if !held.insert(key) {
                return false;
            }
        } else {
            held.remove(&key);
        }
        self.recent
            .retain(|e| e.seen.elapsed() < Duration::from_secs(60));
        // Hook timestamps and GetMessageTime use the same Windows input clock.
        // Pair both copies even when one queue delivers down+up before the other.
        if let Some(index) = self
            .recent
            .iter()
            .position(|e| e.key == key && e.down == down && e.time == time && e.legacy != legacy)
        {
            self.recent.remove(index);
            return false;
        }
        if self.last.get(&key).is_some_and(|(previous, seen)| {
            seen.elapsed() < Duration::from_secs(60) && (time.wrapping_sub(*previous) as i32) < 0
        }) {
            return false;
        }
        let seen = Instant::now();
        self.last.insert(key, (time, seen));
        self.recent.push_back(Edge {
            key,
            down,
            time,
            legacy,
            seen,
        });
        if self.recent.len() > 128 {
            self.recent.pop_front();
        }
        // A release from either route must release the action if the other
        // route disappeared mid-hold. Ignore its later typematic downs until up.
        if !down {
            for held in &mut self.held {
                held.remove(&key);
            }
        }
        true
    }
    fn reconfigure(&mut self) {
        self.recent.clear();
        self.last.clear();
    }
}
impl Context {
    fn naga_key(&mut self, key: KeyCode, down: bool, recording: bool, time: u32, legacy: bool) {
        if !self.raw_naga {
            return;
        }
        if !self.naga_delivery.accept(key, down, time, legacy) {
            return;
        }
        if recording != self.recording {
            self.recording = recording;
            self.raw_gate.configure(self.configured.clone().into_iter());
            self.gate.configure(self.configured.clone().into_iter());
            if recording {
                let _ = self.output.send(Run::Release);
            }
        }
        if self.raw_gate.event(key, down) == Route::Map
            && !recording
            && self.active.load(Ordering::Acquire)
        {
            let _ = self.output.send(Run::Key(key, down));
        }
    }
}

thread_local! { static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) }; }
#[cfg(test)]
static F14_HOOKS: [std::sync::atomic::AtomicUsize; 2] = [
    std::sync::atomic::AtomicUsize::new(0),
    std::sync::atomic::AtomicUsize::new(0),
];

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let event = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        if event.dwExtraInfo != super::injector::INJECT_TAG
            && let Some(key) = super::recorder::key_of(event)
            && let Some(down) = match wparam as u32 {
                WM_KEYDOWN | WM_SYSKEYDOWN => Some(true),
                WM_KEYUP | WM_SYSKEYUP => Some(false),
                _ => None,
            }
        {
            let suppress = CONTEXT.with(|context| {
                let mut context = context.borrow_mut();
                let Some(context) = context.as_mut() else {
                    return false;
                };
                #[cfg(test)]
                if key == KeyCode::F14 {
                    F14_HOOKS[usize::from(context.raw_naga)].fetch_add(1, Ordering::SeqCst);
                }
                let recording = super::recorder::is_recording();
                if recording != context.recording {
                    context.recording = recording;
                    context.gate.configure(
                        if recording && !context.reserved {
                            BTreeSet::new()
                        } else {
                            context.configured.clone()
                        }
                        .into_iter(),
                    );
                    context
                        .raw_gate
                        .configure(context.configured.clone().into_iter());
                    if recording {
                        let _ = context.output.send(Run::Release);
                    }
                }
                // Always available, even if Pause itself has an assignment.
                if down
                    && key == KeyCode::Pause
                    && (context.gate.held(KeyCode::LeftCtrl)
                        || context.gate.held(KeyCode::RightCtrl))
                    && (context.gate.held(KeyCode::LeftAlt) || context.gate.held(KeyCode::RightAlt))
                {
                    if !context.reserved {
                        context.configured.clear();
                        context.gate.configure(std::iter::empty());
                    }
                    context.active.store(false, Ordering::Release);
                    let _ = context.output.send(Run::Emergency);
                    return false;
                }
                if context.raw_naga {
                    context.naga_key(key, down, recording, event.time, true);
                }
                match context.gate.event(key, down) {
                    Route::Pass => {
                        context.ownership.physical(key, down);
                        // A held assignment still owns this modifier/output. Its
                        // eventual release will send the key-up when the user is no longer holding it.
                        !down && context.ownership.output_held(key)
                    }
                    Route::Suppress => true,
                    Route::Map => {
                        // Reserved device triggers never leak into a recording or
                        // another app while the owner restores firmware mappings.
                        if context.reserved
                            && (recording || !context.active.load(Ordering::Acquire))
                        {
                            return true;
                        }
                        // Naga events were merged with Raw Input above before
                        // suppressing legacy delivery to other applications.
                        if context.raw_naga {
                            return true;
                        }
                        if context.output.send(Run::Key(key, down)).is_err() {
                            context.active.store(false, Ordering::Release);
                            context.configured.clear();
                            context.gate.configure(std::iter::empty());
                        }
                        true
                    }
                }
            });
            if suppress {
                return 1;
            }
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

pub struct Remapper {
    commands: Sender<Command>,
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
    active: Arc<AtomicBool>,
}

impl Remapper {
    pub fn start(injector: Arc<dyn InputInjector>) -> Result<Self, String> {
        let active = Arc::new(AtomicBool::new(false));
        let thread_active = active.clone();
        let (commands, rx) = mpsc::channel();
        let (ready, start) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("regular-key-hook".into())
            .spawn(move || {
                let (output, events) = mpsc::channel();
                let ownership = Arc::new(KeyOwnership::default());
                let player_ownership = ownership.clone();
                let player = match thread::Builder::new()
                    .name("regular-key-actions".into())
                    .spawn(move || run(events, injector, player_ownership))
                {
                    Ok(thread) => thread,
                    Err(e) => {
                        let _ = ready.send(Err(e.to_string()));
                        return;
                    }
                };
                CONTEXT.with(|c| {
                    *c.borrow_mut() = Some(Context {
                        gate: Gate::default(),
                        configured: BTreeSet::new(),
                        output: output.clone(),
                        active: thread_active.clone(),
                        recording: false,
                        reserved: false,
                        ownership: ownership.clone(),
                        raw_naga: false,
                        raw_gate: Gate::default(),
                        naga_delivery: NagaDelivery::default(),
                    })
                });
                unsafe {
                    // Seed keys already held before the first assignment is enabled.
                    for key in KeyCode::ALL {
                        let vk = match key.win() {
                            WinKey::Vk(vk) => u32::from(vk),
                            WinKey::Scan { code, extended } => MapVirtualKeyW(
                                u32::from(code) | if extended { 0xE000 } else { 0 },
                                MAPVK_VSC_TO_VK_EX,
                            ),
                        };
                        if vk != 0 && GetAsyncKeyState(vk as i32) < 0 {
                            CONTEXT.with(|c| {
                                if let Some(c) = c.borrow_mut().as_mut() {
                                    c.gate.event(*key, true);
                                }
                            });
                            ownership.physical(*key, true);
                        }
                    }
                    let mut message: MSG = std::mem::zeroed();
                    PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
                    let handle = SetWindowsHookExW(
                        WH_KEYBOARD_LL,
                        Some(hook),
                        GetModuleHandleW(std::ptr::null()),
                        0,
                    );
                    if handle.is_null() {
                        let _ = ready.send(Err(format!(
                            "Could not start regular-key remapping: {}",
                            std::io::Error::last_os_error()
                        )));
                    } else {
                        let _ = ready.send(Ok(GetCurrentThreadId()));
                        'messages: while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                            while let Ok(command) = rx.try_recv() {
                                match command {
                                    Command::Stop => break 'messages,
                                    Command::Configure(assignments, observer, raw_naga, ack) => {
                                        CONTEXT.with(|c| {
                                            if let Some(c) = c.borrow_mut().as_mut() {
                                                c.reserved = observer.is_some();
                                                c.raw_naga = raw_naga;
                                                c.configured =
                                                    assignments.keys().copied().collect();
                                                c.gate.configure(c.configured.clone().into_iter());
                                                c.raw_gate
                                                    .configure(c.configured.clone().into_iter());
                                                c.naga_delivery.reconfigure();
                                                c.recording = false;
                                            }
                                        });
                                        thread_active
                                            .store(!assignments.is_empty(), Ordering::Release);
                                        let _ =
                                            output.send(Run::Configure(assignments, observer, ack));
                                    }
                                    Command::NagaKey(key, down, time) => {
                                        CONTEXT.with(|c| {
                                            let mut c = c.borrow_mut();
                                            let Some(c) = c.as_mut() else { return };
                                            c.naga_key(
                                                key,
                                                down,
                                                super::recorder::is_recording(),
                                                time,
                                                false,
                                            );
                                        });
                                    }
                                }
                            }
                            TranslateMessage(&message);
                            DispatchMessageW(&message);
                        }
                        UnhookWindowsHookEx(handle);
                    }
                }
                thread_active.store(false, Ordering::Release);
                CONTEXT.with(|c| *c.borrow_mut() = None);
                let _ = output.send(Run::Stop);
                let _ = player.join();
            })
            .map_err(|e| e.to_string())?;
        match start.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(thread_id)) => Ok(Self {
                commands,
                thread_id,
                thread: Some(thread),
                active,
            }),
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(error)
            }
            Err(error) => Err(format!("Regular-key remapper startup: {error}")),
        }
    }

    pub fn configure(&self, assignments: Assignments) -> Result<(), String> {
        self.configure_observed(assignments, None)
    }
    pub(crate) fn configure_observed(
        &self,
        assignments: Assignments,
        observer: Observer,
    ) -> Result<(), String> {
        self.configure_source(assignments, observer, false)
    }
    pub(crate) fn configure_source(
        &self,
        assignments: Assignments,
        observer: Observer,
        raw_naga: bool,
    ) -> Result<(), String> {
        let (ack, ready) = mpsc::channel();
        self.commands
            .send(Command::Configure(assignments, observer, raw_naga, ack))
            .map_err(|e| e.to_string())?;
        if unsafe { PostThreadMessageW(self.thread_id, WAKE, 0, 0) } == 0 {
            return Err("Could not update regular-key remapping".into());
        }
        ready
            .recv_timeout(Duration::from_secs(3))
            .map_err(|e| format!("Regular-key update: {e}"))?
    }
    pub(crate) fn naga_input(&self, key: KeyCode, down: bool, time: u32) {
        if self
            .commands
            .send(Command::NagaKey(key, down, time))
            .is_ok()
        {
            unsafe {
                PostThreadMessageW(self.thread_id, WAKE, 0, 0);
            }
        }
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }
}

fn run(events: Receiver<Run>, injector: Arc<dyn InputInjector>, ownership: Arc<KeyOwnership>) {
    let mut player = Player::with_ownership(injector, ownership);
    let mut observer: Observer = None;
    while let Ok(event) = events.recv() {
        match event {
            Run::Configure(assignments, next, ack) => {
                player.configure(assignments);
                if let Some(tx) = &observer {
                    let _ = tx.send(Observed::Reset);
                }
                observer = next;
                let _ = ack.send(Ok(()));
            }
            Run::Key(key, down) => {
                player.event(key, down);
                if let Some(tx) = &observer {
                    let _ = tx.send(Observed::Key(key, down));
                }
            }
            Run::Release => {
                player.release();
                if let Some(tx) = &observer {
                    let _ = tx.send(Observed::Reset);
                }
            }
            Run::Emergency => {
                player.release();
                if let Some(tx) = &observer {
                    let _ = tx.send(Observed::Pause);
                }
            }
            Run::Stop => break,
        }
    }
    player.release();
    if let Some(tx) = observer {
        let _ = tx.send(Observed::Reset);
    }
}

impl Drop for Remapper {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
        unsafe {
            PostThreadMessageW(self.thread_id, WAKE, 0, 0);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raw_listener_delivers_reserved_edges_without_polling_the_usb_worker() {
        let injector = Arc::new(crate::platform::mock::RecordingInjector::new());
        let mut remapper = crate::remap::Service::naga(injector.clone());
        let deliver = remapper.naga_input();
        let (tx, rx) = mpsc::channel();
        remapper
            .configure_observed(
                [(KeyCode::F14, crate::engine::action::Action::None)].into(),
                Some(tx),
            )
            .unwrap();
        std::thread::spawn(move || {
            deliver(KeyCode::F14, true, 1000);
            deliver(KeyCode::F14, false, 2000);
        }).join().unwrap();
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(2)),
            Ok(Observed::Key(KeyCode::F14, true))
        ));
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(2)),
            Ok(Observed::Key(KeyCode::F14, false))
        ));
        assert!(injector.take().is_empty());
    }
    #[test]
    #[ignore = "Requires one controlled F14 press/release from the native UI test driver"]
    fn native_two_hook_clients_deliver_reserved_key_to_its_owner() {
        for count in &F14_HOOKS {
            count.store(0, Ordering::SeqCst);
        }
        let injector = Arc::new(crate::platform::mock::RecordingInjector::new());
        let first = Remapper::start(injector.clone()).unwrap();
        let (tx, rx) = mpsc::channel();
        first
            .configure_source(
                [(KeyCode::F14, crate::engine::action::Action::None)].into(),
                Some(tx),
                true,
            )
            .unwrap();
        let second = Remapper::start(injector.clone()).unwrap();
        second
            .configure([(KeyCode::F23, crate::engine::action::Action::None)].into())
            .unwrap();
        println!(
            "READY: two hook clients; send one F14 press/release within 30 seconds. Output is recorded only."
        );
        let first_event = rx.recv_timeout(Duration::from_secs(30));
        println!(
            "F14 callbacks ordinary={} naga={} observer={first_event:?}",
            F14_HOOKS[0].load(Ordering::SeqCst),
            F14_HOOKS[1].load(Ordering::SeqCst)
        );
        assert!(matches!(first_event, Ok(Observed::Key(KeyCode::F14, true))));
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(2)),
            Ok(Observed::Key(KeyCode::F14, false))
        ));
        assert!(injector.take().is_empty());
        drop(second);
        drop(first);
    }
    fn context() -> (Context, Receiver<Run>) {
        let (output, rx) = mpsc::channel();
        let configured = BTreeSet::from([KeyCode::F13]);
        let mut raw_gate = Gate::default();
        raw_gate.configure(configured.clone().into_iter());
        (
            Context {
                gate: Gate::default(),
                configured,
                output,
                active: Arc::new(AtomicBool::new(true)),
                recording: false,
                reserved: true,
                ownership: Arc::new(KeyOwnership::default()),
                raw_naga: true,
                raw_gate,
                naga_delivery: NagaDelivery::default(),
            },
            rx,
        )
    }
    #[test]
    fn naga_raw_press_release_reaches_actions_independently_of_legacy_hook() {
        let (mut c, rx) = context();
        c.naga_key(KeyCode::F13, true, false, 0, false);
        c.naga_key(KeyCode::F13, false, false, 0, false);
        assert!(matches!(rx.try_recv(), Ok(Run::Key(KeyCode::F13, true))));
        assert!(matches!(rx.try_recv(), Ok(Run::Key(KeyCode::F13, false))));
        c.naga_key(KeyCode::F14, true, false, 0, false);
        assert!(rx.try_recv().is_err());
        c.raw_naga = false;
        c.naga_key(KeyCode::F13, true, false, 0, false);
        assert!(
            rx.try_recv().is_err(),
            "G915 routing must ignore the Naga input path"
        );
    }
    #[test]
    fn naga_raw_holds_do_not_restart_after_profile_recording_or_emergency_changes() {
        let (mut c, rx) = context();
        c.naga_key(KeyCode::F13, true, false, 0, false);
        rx.try_recv().unwrap();
        c.raw_gate.configure(c.configured.clone().into_iter());
        c.naga_key(KeyCode::F13, true, false, 0, false);
        c.naga_key(KeyCode::F13, false, false, 0, false);
        assert!(rx.try_recv().is_err());
        c.naga_key(KeyCode::F13, true, true, 0, false);
        assert!(matches!(rx.try_recv(), Ok(Run::Release)));
        c.naga_key(KeyCode::F13, true, false, 0, false);
        c.naga_key(KeyCode::F13, false, false, 0, false);
        assert!(rx.try_recv().is_err());
        c.naga_key(KeyCode::F13, true, false, 0, false);
        rx.try_recv().unwrap();
        c.active.store(false, Ordering::Release);
        c.naga_key(KeyCode::F13, false, false, 0, false);
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn legacy_naga_f14_is_delivered_even_without_any_raw_copy() {
        let (mut c, rx) = context();
        c.configured.insert(KeyCode::F14);
        c.raw_gate.configure(c.configured.clone().into_iter());
        c.naga_key(KeyCode::F14, true, false, 1000, true);
        c.naga_key(KeyCode::F14, false, false, 2000, true);
        assert!(matches!(rx.try_recv(), Ok(Run::Key(KeyCode::F14, true))));
        assert!(matches!(rx.try_recv(), Ok(Run::Key(KeyCode::F14, false))));
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn both_input_routes_execute_one_press_even_when_their_queues_reorder() {
        for edges in [
            [
                (true, 100, true),
                (false, 200, true),
                (true, 100, false),
                (false, 200, false),
            ],
            [
                (true, 100, false),
                (false, 200, false),
                (true, 100, true),
                (false, 200, true),
            ],
            [
                (true, 100, true),
                (true, 100, false),
                (false, 200, false),
                (false, 200, true),
            ],
            [
                (true, 100, false),
                (true, 100, true),
                (false, 200, true),
                (false, 200, false),
            ],
        ] {
            let (mut c, rx) = context();
            for (down, time, legacy) in edges {
                c.naga_key(KeyCode::F13, down, false, time, legacy);
            }
            assert!(matches!(rx.try_recv(), Ok(Run::Key(KeyCode::F13, true))));
            assert!(matches!(rx.try_recv(), Ok(Run::Key(KeyCode::F13, false))));
            assert!(
                rx.try_recv().is_err(),
                "One physical tap must not execute twice"
            );
        }
    }
    #[test]
    fn delayed_duplicates_repeats_and_clock_wrap_do_not_create_extra_taps() {
        let (mut c, rx) = context();
        let edges = [
            (true, u32::MAX - 20, true),
            (true, u32::MAX - 10, true),
            (false, 5, true),
            (true, u32::MAX - 19, false),
            (false, 6, false), // slightly delayed second route
            (true, 100, true),
            (false, 200, true),
            (true, 300, true),
            (false, 400, true),
            (true, 100, false),
            (false, 200, false),
            (true, 300, false),
            (false, 400, false),
        ];
        for (down, time, legacy) in edges {
            c.naga_key(KeyCode::F13, down, false, time, legacy);
        }
        assert_eq!(
            rx.try_iter().count(),
            6,
            "Three physical taps, including wraparound"
        );
    }
    #[test]
    fn release_from_other_route_recovers_if_the_press_route_disappears() {
        let (mut c, rx) = context();
        c.naga_key(KeyCode::F13, true, false, 100, true);
        c.naga_key(KeyCode::F13, false, false, 3000, false);
        c.naga_key(KeyCode::F13, true, false, 5000, true);
        c.naga_key(KeyCode::F13, false, false, 6000, true);
        assert_eq!(
            rx.try_iter().count(),
            4,
            "A missing legacy key-up must not leave shift held"
        );
    }
}
