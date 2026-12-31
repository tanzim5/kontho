//! The text box Kontho types into, through the system's accessibility interface: what stands around the cursor, and whether the
//! user corrected what was typed. Only that one box is read, only in memory, and never a password box.
use std::sync::atomic::{AtomicU64, Ordering::*};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
#[cfg(not(target_os = "macos"))] #[path = "field_win.rs"] mod os;
#[cfg(target_os = "macos")] #[path = "field_mac.rs"] mod os;
use os::{around, focused, text, Ui};

const MAX: i32 = 20_000;
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Around { pub before: String, pub after: String }

enum Job { Around(Sender<Option<Around>>), Watch(String, Box<dyn FnOnce(String, String) + Send>) }
static Q: OnceLock<Sender<Job>> = OnceLock::new();
/// Goes up with every dictation, which ends watching the previous one.
static TURN: AtomicU64 = AtomicU64::new(0);

fn queue() -> &'static Sender<Job> {
    Q.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        std::thread::spawn(move || {
            let Some(ui) = os::open() else { return };
            for j in rx {
                match j {
                    Job::Around(tx) => { let _ = tx.send(focused(&ui).and_then(|f| around(&f))); }
                    Job::Watch(typed, f) => if let Some((a, b)) = watch(&ui, &typed) { f(a, b) },
                }
            }
        });
        tx
    })
}
/// Look at the focused text box. The answer arrives on the channel, or never if the app does not cooperate.
pub fn look() -> Receiver<Option<Around>> {
    TURN.fetch_add(1, SeqCst);
    let (tx, rx) = channel();
    if crate::win::dry().is_some() { let _ = tx.send(std::env::var("KONTHO_BEFORE").ok().map(|before| Around { before, after: String::new() })); } else { let _ = queue().send(Job::Around(tx)); }
    rx
}
/// See whether the user corrects `typed` in the next half minute; `f` gets the box's text before and after.
pub fn learn_from(typed: String, f: impl FnOnce(String, String) + Send + 'static) { if crate::win::dry().is_none() { let _ = queue().send(Job::Watch(typed, Box::new(f))); } }

fn watch(ui: &Ui, typed: &str) -> Option<(String, String)> {
    let turn = TURN.load(SeqCst);
    let el = focused(ui)?;
    std::thread::sleep(Duration::from_millis(250));
    let first = text(&el)?;
    if !squash(&first).contains(&squash(typed)) { return None; } // some apps do not show their text; nothing to learn there
    let (t0, mut last) = (Instant::now(), first.clone());
    while t0.elapsed() < Duration::from_secs(30) {
        for _ in 0..10 { if TURN.load(SeqCst) != turn { break } std::thread::sleep(Duration::from_millis(120)); }
        if TURN.load(SeqCst) != turn { break }
        match text(&el) { Some(t) if !t.trim().is_empty() => last = t, _ => break } // sent or closed: the last state is what counts
    }
    (last != first).then_some((first, last))
}
fn squash(s: &str) -> String { s.split_whitespace().collect::<Vec<_>>().join(" ") }
