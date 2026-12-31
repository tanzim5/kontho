//! The sound of a Mac: what the speakers play (for meetings), who is using the microphone, muting, and the short blips.
use crate::store::Res;
use objc2::rc::{autoreleasepool, Retained};
use objc2::AnyThread;
use objc2_app_kit::NSSound;
use objc2_core_audio::*;
use objc2_core_audio_types::*;
use objc2_core_foundation::{CFBoolean, CFDictionary, CFString, CFType};
use objc2_foundation::{NSArray, NSData, NSString};
use std::cell::RefCell;
use std::ffi::{c_void, CStr};
use std::ptr::{null, NonNull};

const SYSTEM: u32 = kAudioObjectSystemObject as u32;
fn at(what: u32, scope: u32) -> AudioObjectPropertyAddress { AudioObjectPropertyAddress { mSelector: what, mScope: scope, mElement: kAudioObjectPropertyElementMain } }
fn get<T: Copy>(id: u32, what: u32, scope: u32, mut v: T) -> Option<T> {
    let (a, mut n) = (at(what, scope), size_of::<T>() as u32);
    (unsafe { AudioObjectGetPropertyData(id, NonNull::from(&a), 0, null(), NonNull::from(&mut n), NonNull::from(&mut v).cast()) } == 0).then_some(v)
}
fn put(id: u32, what: u32, scope: u32, mut v: u32) -> bool {
    let a = at(what, scope);
    unsafe { AudioObjectSetPropertyData(id, NonNull::from(&a), 0, null(), 4, NonNull::from(&mut v).cast()) == 0 }
}
fn list(id: u32, what: u32) -> Vec<u32> {
    let (a, mut n) = (at(what, kAudioObjectPropertyScopeGlobal), 0u32);
    unsafe {
        if AudioObjectGetPropertyDataSize(id, NonNull::from(&a), 0, null(), NonNull::from(&mut n)) != 0 { return vec![] }
        let mut v = vec![0u32; n as usize / 4 + 8]; // a few more: programs come and go
        n = v.len() as u32 * 4;
        if AudioObjectGetPropertyData(id, NonNull::from(&a), 0, null(), NonNull::from(&mut n), NonNull::from(&mut v[0]).cast()) != 0 { return vec![] }
        v.truncate(n as usize / 4);
        v
    }
}
fn speakers() -> Option<u32> { get(SYSTEM, kAudioHardwarePropertyDefaultOutputDevice, kAudioObjectPropertyScopeGlobal, 0u32).filter(|d| *d != 0) }

/// Mutes the speakers; `true` if this call changed anything (so we only undo our own mute).
pub fn set_mute(on: bool) -> bool {
    let (Some(d), out) = (speakers(), kAudioObjectPropertyScopeOutput) else { return false };
    match get(d, kAudioDevicePropertyMute, out, 0u32) { Some(now) if (now != 0) != on => put(d, kAudioDevicePropertyMute, out, on as u32), _ => false } // some screens and interfaces cannot be muted
}

/// Plays a small WAV file from memory. Asked again, it starts from the beginning.
pub fn play(wav: &'static [u8]) {
    thread_local! { static KEPT: RefCell<Vec<(*const u8, Retained<NSSound>)>> = const { RefCell::new(vec![]) }; }
    dispatch2::DispatchQueue::main().exec_async(move || KEPT.with_borrow_mut(|k| {
        if !k.iter().any(|x| x.0 == wav.as_ptr()) { if let Some(s) = NSSound::initWithData(NSSound::alloc(), &NSData::with_bytes(wav)) { k.push((wav.as_ptr(), s)) } }
        if let Some((_, s)) = k.iter().find(|x| x.0 == wav.as_ptr()) { s.stop(); s.play(); }
    }));
}

/// The app that a process belongs to, like "google chrome": the outermost ".app" in its path, because browsers use helpers.
fn owner(pid: i32) -> String {
    unsafe extern "C" { fn proc_pidpath(pid: i32, buf: *mut c_void, size: u32) -> i32; }
    let mut b = [0u8; 4096];
    let n = unsafe { proc_pidpath(pid, b.as_mut_ptr() as _, b.len() as u32) }.max(0) as usize;
    owner_of(&String::from_utf8_lossy(&b[..n]))
}
fn owner_of(path: &str) -> String {
    if path.contains("WebKit.framework") { return "safari".into() } // Safari's pages live in a process of the system
    path.split('/').find_map(|p| p.strip_suffix(".app")).or(path.rsplit('/').next()).unwrap_or("").to_lowercase()
}
/// Programs that are recording from any microphone right now
pub fn microphone_users() -> Vec<String> {
    let any = kAudioObjectPropertyScopeGlobal;
    let mut v: Vec<String> = list(SYSTEM, kAudioHardwarePropertyProcessObjectList).into_iter()
        .filter(|p| get(*p, kAudioProcessPropertyIsRunningInput, any, 0u32).is_some_and(|r| r != 0))
        .filter_map(|p| get(p, kAudioProcessPropertyPID, any, 0i32)).filter(|p| *p != std::process::id() as i32)
        .map(owner).filter(|n| !n.is_empty()).collect();
    v.sort(); v.dedup();
    v
}

// ---- what the speakers play
type Feed = Box<dyn FnMut(&[f32], usize) + Send>;
/// Listens to everything the Mac plays, in stereo, whatever the speakers or headphones are. The sound itself is not touched.
pub struct Tap { tap: u32, device: u32, io: AudioDeviceIOProcID, feed: *mut Feed }
impl Drop for Tap {
    fn drop(&mut self) {
        unsafe {
            if self.io.is_some() { AudioDeviceStop(self.device, self.io); AudioDeviceDestroyIOProcID(self.device, self.io); }
            if self.device != 0 { AudioHardwareDestroyAggregateDevice(self.device); }
            if self.tap != 0 { AudioHardwareDestroyProcessTap(self.tap); }
            drop(Box::from_raw(self.feed)); // only now: nobody calls it any more
        }
    }
}
unsafe extern "C-unwind" fn heard(_: u32, _: NonNull<AudioTimeStamp>, input: NonNull<AudioBufferList>, _: NonNull<AudioTimeStamp>, _: NonNull<AudioBufferList>, _: NonNull<AudioTimeStamp>, user: *mut c_void) -> i32 {
    let l = input.as_ref();
    if l.mNumberBuffers == 0 { return 0 }
    let bufs = std::slice::from_raw_parts(l.mBuffers.as_ptr(), l.mNumberBuffers as usize);
    let feed = &mut *(user as *mut Feed);
    if let Some(b) = bufs.iter().find(|b| !b.mData.is_null() && b.mNumberChannels > 0) { feed(std::slice::from_raw_parts(b.mData as *const f32, b.mDataByteSize as usize / 4), b.mNumberChannels as usize) }
    0
}
fn key(k: &CStr) -> objc2_core_foundation::CFRetained<CFString> { CFString::from_str(&k.to_string_lossy()) }
impl Tap {
    /// `make` gets the sample rate and returns what is called with every piece of sound and its number of channels.
    pub fn open(make: impl FnOnce(u32) -> Feed) -> Res<Tap> {
        const NO: &str = "Kontho could not listen to the sound of your Mac. Allow it under System Settings → Privacy & Security → Screen & System Audio Recording.";
        autoreleasepool(|_| unsafe {
            let d = CATapDescription::initStereoGlobalTapButExcludeProcesses(CATapDescription::alloc(), &NSArray::new());
            d.setName(&NSString::from_str("Kontho meeting notes"));
            d.setPrivate(true);
            let mut t = Tap { tap: 0, device: 0, io: None, feed: Box::into_raw(Box::new(Box::new(|_: &[f32], _: usize| {}) as Feed)) };
            if AudioHardwareCreateProcessTap(Some(&d), &mut t.tap) != 0 || t.tap == 0 { return Err(NO.into()) }
            let none = std::mem::zeroed::<AudioStreamBasicDescription>();
            let f = get(t.tap, kAudioTapPropertyFormat, kAudioObjectPropertyScopeGlobal, none).filter(|f| f.mSampleRate > 0.0).ok_or(NO)?;
            *t.feed = make(f.mSampleRate as u32);
            // A tap is read through a device of its own, which nobody else sees.
            let yes: &CFType = CFBoolean::new(true).as_ref();
            let uid = CFString::from_str(&d.UUID().UUIDString().to_string());
            let sub = CFDictionary::<CFString, CFType>::from_slices(&[&key(kAudioSubTapUIDKey), &key(kAudioSubTapDriftCompensationKey)], &[uid.as_ref(), yes]);
            let taps = objc2_core_foundation::CFArray::from_retained_objects(&[sub]);
            let (name, own) = (CFString::from_static_str("Kontho meeting notes"), CFString::from_str(&format!("app.kontho.desktop.tap.{}", uuid::Uuid::new_v4())));
            let all = CFDictionary::<CFString, CFType>::from_slices(
                &[&key(kAudioAggregateDeviceNameKey), &key(kAudioAggregateDeviceUIDKey), &key(kAudioAggregateDeviceTapListKey), &key(kAudioAggregateDeviceTapAutoStartKey), &key(kAudioAggregateDeviceIsPrivateKey)],
                &[name.as_ref(), own.as_ref(), taps.as_ref(), yes, yes]);
            if AudioHardwareCreateAggregateDevice(all.as_opaque(), NonNull::from(&mut t.device)) != 0 { return Err(NO.into()) }
            if AudioDeviceCreateIOProcID(t.device, Some(heard), t.feed as _, NonNull::from(&mut t.io)) != 0 || AudioDeviceStart(t.device, t.io) != 0 { return Err(NO.into()) }
            Ok(t)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn helpers_belong_to_their_app() {
        assert_eq!(owner_of("/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Versions/1/Helpers/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper"), "google chrome");
        assert_eq!(owner_of("/System/Library/Frameworks/WebKit.framework/Versions/A/XPCServices/com.apple.WebKit.GPU.xpc/Contents/MacOS/com.apple.WebKit.GPU"), "safari");
        assert_eq!(owner_of("/usr/libexec/avconferenced"), "avconferenced");
        assert_eq!(owner(std::process::id() as i32).is_empty(), false);
        microphone_users();
    }
}
