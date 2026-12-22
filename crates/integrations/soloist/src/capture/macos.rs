//! Core Audio process tap (macOS 14.2+) on the Soloist process.
//!
//! The first tap leaves Soloist audible. Only when sound really arrives through it
//! (the user allowed "System Audio Recording") is Soloist silenced and its audio
//! handed to our output. Nothing is lost while the permission is missing: Soloist is
//! simply heard directly.
#![allow(unsafe_code)]
// Names as in Apple's headers.
#![allow(non_upper_case_globals)]

use super::Pid;
use crate::rate::RateMatcher;
use duckify_domain::ports::{AudioCapture, CaptureState};
use duckify_domain::AudioFormat;
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{msg_send, sel};
use objc2_core_audio::*;
use objc2_core_audio_types::{
    kAudioFormatFlagIsBigEndian, kAudioFormatFlagIsFloat, kAudioFormatFlagIsNonInterleaved,
    kAudioFormatLinearPCM, AudioBufferList, AudioStreamBasicDescription, AudioTimeStamp,
};
use objc2_core_foundation::CFDictionary;
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSUUID};
use std::ffi::{c_void, CStr};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(20);
const CHECK_DEVICE: Duration = Duration::from_millis(500);
/// Pause after a tap that could not be opened or broke.
const RETRY: Duration = Duration::from_secs(5);

const UNMUTED: isize = 0;
const MUTED_WHEN_TAPPED: isize = 2;

const DIRECT: u8 = 0;
const ROUTED: u8 = 1;
const FAILED: u8 = 2;

type OSStatus = i32;

fn check(what: &str, status: OSStatus) -> Result<(), String> {
    if status == 0 {
        Ok(())
    } else {
        Err(format!("{what}: error {status}"))
    }
}

/// The two functions came with macOS 14.2. Linking them directly would stop the
/// whole app from starting on an older system.
#[derive(Clone, Copy)]
struct TapApi {
    create: unsafe extern "C-unwind" fn(*mut AnyObject, *mut AudioObjectID) -> OSStatus,
    destroy: unsafe extern "C-unwind" fn(AudioObjectID) -> OSStatus,
    description: &'static AnyClass,
}

impl TapApi {
    fn find() -> Option<Self> {
        let description = AnyClass::get(c"CATapDescription")?;
        // SAFETY: names are NUL-terminated; the types are those of
        // AudioHardwareTapping.h.
        unsafe {
            let create = libc::dlsym(
                libc::RTLD_DEFAULT,
                c"AudioHardwareCreateProcessTap".as_ptr(),
            );
            let destroy = libc::dlsym(
                libc::RTLD_DEFAULT,
                c"AudioHardwareDestroyProcessTap".as_ptr(),
            );
            if create.is_null() || destroy.is_null() {
                return None;
            }
            Some(Self {
                create: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C-unwind" fn(*mut AnyObject, *mut AudioObjectID) -> OSStatus,
                >(create),
                destroy: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C-unwind" fn(AudioObjectID) -> OSStatus,
                >(destroy),
                description,
            })
        }
    }
}

/// Audio of one tap: stereo, interleaved.
struct Feed {
    samples: rtrb::Consumer<f32>,
    rate: u32,
}

#[derive(Default)]
struct Link {
    state: AtomicU8,
    release: AtomicBool,
    stop: AtomicBool,
}

struct TapCapture {
    link: Arc<Link>,
    feeds: Receiver<Feed>,
    feed: Option<Feed>,
    matcher: Option<RateMatcher>,
    stereo: Vec<f32>,
    thread: Option<std::thread::JoinHandle<()>>,
}

pub(super) fn available() -> bool {
    TapApi::find().is_some()
}

pub(super) fn open(pid: Pid) -> Option<Box<dyn AudioCapture>> {
    let Some(api) = TapApi::find() else {
        tracing::info!("this macOS cannot capture Soloist's audio (needs 14.2)");
        return None;
    };
    let link = Arc::new(Link::default());
    let (feed_tx, feeds) = std::sync::mpsc::channel();
    let thread = {
        let link = link.clone();
        std::thread::Builder::new()
            .name("duckify-soloist-tap".into())
            .spawn(move || run(api, &pid, &link, &feed_tx))
            .inspect_err(|e| tracing::warn!(error = %e, "no audio capture"))
            .ok()?
    };
    Some(Box::new(TapCapture {
        link,
        feeds,
        feed: None,
        matcher: None,
        stereo: Vec::new(),
        thread: Some(thread),
    }))
}

impl TapCapture {
    fn newest_feed(&mut self) {
        while let Ok(feed) = self.feeds.try_recv() {
            self.feed = Some(feed);
            self.matcher = None;
        }
    }
}

impl AudioCapture for TapCapture {
    fn state(&self) -> CaptureState {
        match self.link.state.load(Ordering::Acquire) {
            ROUTED => CaptureState::Routed,
            FAILED => CaptureState::Failed,
            _ => CaptureState::Direct,
        }
    }

    fn read(&mut self, format: AudioFormat, fill: f32, out: &mut Vec<f32>) {
        self.newest_feed();
        let Some(feed) = &mut self.feed else { return };
        let to = format.sample_rate.0;
        if !self
            .matcher
            .as_ref()
            .is_some_and(|m| m.matches(feed.rate, to))
        {
            self.matcher = RateMatcher::new(feed.rate, to)
                .inspect_err(|error| tracing::warn!(%error, "no rate conversion"))
                .ok();
        }
        let Some(matcher) = &mut self.matcher else {
            return;
        };
        matcher.steer(fill);
        self.stereo.clear();
        // Whole frames only; the writer adds them that way too.
        for _ in 0..feed.samples.slots() / 2 {
            if let (Ok(l), Ok(r)) = (feed.samples.pop(), feed.samples.pop()) {
                matcher.push(l, r, &mut self.stereo);
            }
        }
        match usize::from(format.channels.get()) {
            2 => out.extend_from_slice(&self.stereo),
            1 => out.extend(self.stereo.chunks_exact(2).map(|f| (f[0] + f[1]) * 0.5)),
            n => {
                for f in self.stereo.chunks_exact(2) {
                    out.extend_from_slice(f);
                    out.extend(std::iter::repeat(0.0).take(n.saturating_sub(2)));
                }
            }
        }
    }

    fn discard(&mut self) {
        self.newest_feed();
        if let Some(feed) = &mut self.feed {
            let n = feed.samples.slots();
            if let Ok(chunk) = feed.samples.read_chunk(n - n % 2) {
                chunk.commit_all();
            }
        }
        if let Some(m) = &mut self.matcher {
            m.reset();
        }
    }

    fn release(&mut self) {
        self.link.release.store(true, Ordering::Release);
    }
}

impl Drop for TapCapture {
    fn drop(&mut self) {
        self.link.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Owns the tap and follows Soloist's process and the default output.
fn run(api: TapApi, pid: &Pid, link: &Link, feeds: &Sender<Feed>) {
    let mut route: Option<Route> = None;
    // Whether the permission is known to be there. Later taps then start silenced,
    // so a new device or a restarted Soloist is never heard twice or at full level.
    let mut allowed = false;
    let mut retry_at = Instant::now();
    let mut next_check = Instant::now();
    while !link.stop.load(Ordering::Acquire) {
        std::thread::sleep(POLL);
        autoreleasepool(|_| {
            let now = Instant::now();
            let state = link.state.load(Ordering::Acquire);
            let running = pid.get();
            if route.as_ref().is_some_and(|r| Some(r.pid) != running) {
                route = None;
                link.state.store(DIRECT, Ordering::Release);
                return;
            }
            if state == FAILED {
                if link.release.swap(false, Ordering::AcqRel) || route.is_none() {
                    route = None;
                    allowed = false;
                    link.state.store(DIRECT, Ordering::Release);
                    retry_at = now + RETRY;
                }
                return;
            }
            let Some(running) = running else { return };
            let changed = match &route {
                None => now >= retry_at,
                Some(r) if now >= next_check => {
                    next_check = now + CHECK_DEVICE;
                    !r.current()
                }
                Some(_) => false,
            };
            if changed {
                // The old tap goes only after the new one is there.
                match Route::open(api, running, allowed) {
                    Ok(Some((new, feed))) => {
                        tracing::info!(rate = feed.rate, silenced = allowed, "tapping Soloist");
                        let _ = feeds.send(feed);
                        route = Some(new);
                        if allowed {
                            link.state.store(ROUTED, Ordering::Release);
                        }
                    }
                    // Soloist has not opened its output yet.
                    Ok(None) => retry_at = now + Duration::from_millis(100),
                    Err(error) => {
                        tracing::warn!(%error, "cannot tap Soloist");
                        retry_at = now + RETRY;
                        if state == ROUTED {
                            link.release.store(false, Ordering::Release);
                            link.state.store(FAILED, Ordering::Release);
                        } else {
                            route = None;
                        }
                    }
                }
                return;
            }
            if state == DIRECT {
                if let Some(r) = route.as_mut().filter(|r| r.heard()) {
                    match r.silence_source() {
                        Ok(()) => {
                            allowed = true;
                            link.state.store(ROUTED, Ordering::Release);
                        }
                        Err(error) => {
                            tracing::warn!(%error, "cannot silence Soloist");
                            route = None;
                            retry_at = now + RETRY;
                        }
                    }
                }
            }
        });
    }
}

/// What the audio callback works with.
struct Callback {
    samples: rtrb::Producer<f32>,
    channels: usize,
    pair: (usize, usize),
    /// Sound arrived: the permission is there and something plays.
    heard: AtomicBool,
    /// Hand audio on; off while Soloist is still heard directly.
    flowing: AtomicBool,
}

struct Route {
    api: TapApi,
    pid: u32,
    output: AudioObjectID,
    layout: Layout,
    rate: f64,
    description: Retained<AnyObject>,
    tap: AudioObjectID,
    device: AudioObjectID,
    io: AudioDeviceIOProcID,
    /// Freed only after the callback is destroyed.
    callback: *mut Callback,
}

impl Route {
    fn open(api: TapApi, pid: u32, silenced: bool) -> Result<Option<(Self, Feed)>, String> {
        let Some(process) = process_object(pid) else {
            return Ok(None);
        };
        let output = default_output()?;
        let layout = Layout::of(output);
        let mute = if silenced { MUTED_WHEN_TAPPED } else { UNMUTED };
        let description = describe(api, process, output, layout, mute)?;
        let mut route = Self {
            api,
            pid,
            output,
            layout,
            rate: 0.0,
            description,
            tap: 0,
            device: 0,
            io: None,
            callback: std::ptr::null_mut(),
        };
        // SAFETY: a valid description and a place for the ID. From here `Drop`
        // takes back whatever was made.
        let status = unsafe {
            (api.create)(
                Retained::as_ptr(&route.description).cast_mut(),
                &mut route.tap,
            )
        };
        check("create tap", status)?;
        let format: AudioStreamBasicDescription = get(route.tap, kAudioTapPropertyFormat)?;
        let channels = format.mChannelsPerFrame as usize;
        let (left, right) = layout.pair();
        let usable = format.mFormatID == kAudioFormatLinearPCM
            && format.mFormatFlags & kAudioFormatFlagIsFloat != 0
            && format.mFormatFlags
                & (kAudioFormatFlagIsNonInterleaved | kAudioFormatFlagIsBigEndian)
                == 0
            && format.mBitsPerChannel == 32
            && channels > left.max(right)
            && (8_000.0..=192_000.0).contains(&format.mSampleRate);
        if !usable {
            return Err("unsupported tap format".into());
        }
        route.rate = format.mSampleRate;
        let rate = format.mSampleRate as u32;
        // Half a second, stereo.
        let (producer, consumer) = rtrb::RingBuffer::new(rate as usize);
        route.callback = Box::into_raw(Box::new(Callback {
            samples: producer,
            channels,
            pair: (left, right),
            heard: AtomicBool::new(false),
            flowing: AtomicBool::new(silenced),
        }));
        route.start()?;
        Ok(Some((
            route,
            Feed {
                samples: consumer,
                rate,
            },
        )))
    }

    /// A private device with the tap as its only input, and a callback on it.
    fn start(&mut self) -> Result<(), String> {
        // SAFETY: `UUID` is a non-null property of CATapDescription.
        let uuid: Retained<NSUUID> = unsafe { msg_send![&*self.description, UUID] };
        let yes = NSNumber::new_bool(true);
        let tap = dictionary(&[
            (kAudioSubTapUIDKey, &uuid.UUIDString()),
            (kAudioSubTapDriftCompensationKey, &yes),
        ]);
        let settings = dictionary(&[
            (
                kAudioAggregateDeviceNameKey,
                &NSString::from_str("Duckify Soloist"),
            ),
            (kAudioAggregateDeviceUIDKey, &NSUUID::new().UUIDString()),
            (kAudioAggregateDeviceIsPrivateKey, &yes),
            (kAudioAggregateDeviceTapAutoStartKey, &yes),
            (
                kAudioAggregateDeviceTapListKey,
                &NSArray::from_slice(&[&*tap]),
            ),
        ]);
        // SAFETY: NSDictionary and CFDictionary are the same object; the pointers
        // are valid for the calls, and `callback` outlives the registration.
        unsafe {
            let settings = &*(Retained::as_ptr(&settings).cast::<CFDictionary>());
            check(
                "create device",
                AudioHardwareCreateAggregateDevice(settings, NonNull::from(&mut self.device)),
            )?;
            check(
                "add callback",
                AudioDeviceCreateIOProcID(
                    self.device,
                    Some(captured),
                    self.callback.cast(),
                    NonNull::from(&mut self.io),
                ),
            )?;
            check("start", AudioDeviceStart(self.device, self.io))
        }
    }

    fn callback(&self) -> &Callback {
        // SAFETY: set in `open`, freed in `drop`. Only the atomics are used here.
        unsafe { &*self.callback }
    }

    fn heard(&self) -> bool {
        self.callback().heard.load(Ordering::Acquire)
    }

    fn silence_source(&mut self) -> Result<(), String> {
        let address = global(kAudioTapPropertyDescription);
        let value: *const AnyObject = Retained::as_ptr(&self.description);
        // SAFETY: the property takes a pointer to a CATapDescription.
        let status = unsafe {
            let _: () = msg_send![&*self.description, setMuteBehavior: MUTED_WHEN_TAPPED];
            AudioObjectSetPropertyData(
                self.tap,
                NonNull::from(&address),
                0,
                std::ptr::null(),
                std::mem::size_of_val(&value) as u32,
                NonNull::from(&value).cast(),
            )
        };
        check("silence", status)?;
        self.callback().flowing.store(true, Ordering::Release);
        Ok(())
    }

    /// Whether the default output and the tap are still what this was made for.
    fn current(&self) -> bool {
        let format = get::<AudioStreamBasicDescription>(self.tap, kAudioTapPropertyFormat);
        default_output() == Ok(self.output)
            && Layout::of(self.output) == self.layout
            && format.is_ok_and(|f| f.mSampleRate == self.rate)
    }
}

impl Drop for Route {
    fn drop(&mut self) {
        // SAFETY: only what was made is taken back, in reverse order; destroying the
        // callback waits for a running one, so its data can be freed after.
        unsafe {
            if self.io.is_some() {
                AudioDeviceStop(self.device, self.io);
                AudioDeviceDestroyIOProcID(self.device, self.io);
            }
            if self.device != 0 {
                AudioHardwareDestroyAggregateDevice(self.device);
            }
            if self.tap != 0 {
                (self.api.destroy)(self.tap);
            }
            if !self.callback.is_null() {
                drop(Box::from_raw(self.callback));
            }
        }
    }
}

/// Runs on Core Audio's realtime thread: no locks, no allocation.
unsafe extern "C-unwind" fn captured(
    _: AudioObjectID,
    _: NonNull<AudioTimeStamp>,
    input: NonNull<AudioBufferList>,
    _: NonNull<AudioTimeStamp>,
    _: NonNull<AudioBufferList>,
    _: NonNull<AudioTimeStamp>,
    context: *mut c_void,
) -> OSStatus {
    let context = context.cast::<Callback>();
    // SAFETY: only this callback touches `samples`, and calls do not overlap. The
    // other fields are read through shared references elsewhere, so no `&mut` to the
    // whole structure is made. The buffer holds `mDataByteSize` bytes of f32.
    unsafe {
        let list = input.as_ref();
        let buffer = &list.mBuffers[0];
        let channels = (*context).channels;
        if list.mNumberBuffers != 1
            || buffer.mNumberChannels as usize != channels
            || buffer.mData.is_null()
        {
            return 0;
        }
        let count = buffer.mDataByteSize as usize / std::mem::size_of::<f32>();
        let data = std::slice::from_raw_parts(buffer.mData.cast::<f32>(), count);
        if !(*context).flowing.load(Ordering::Acquire) {
            if data.iter().any(|s| *s != 0.0) {
                (*context).heard.store(true, Ordering::Release);
            }
            return 0;
        }
        let (left, right) = (*context).pair;
        let samples = &mut *std::ptr::addr_of_mut!((*context).samples);
        // Full while paused: nobody reads, and the newest audio is dropped.
        let frames = (samples.slots() / 2).min(count / channels);
        if let Ok(chunk) = samples.write_chunk_uninit(frames * 2) {
            let pairs = data.chunks_exact(channels).take(frames);
            chunk.fill_from_iter(pairs.flat_map(|f| [f[left], f[right]]));
        }
    }
    0
}

/// Where the output plays stereo. A stereo mixdown of an output with many channels
/// is quiet, so there the tap takes the stream with the preferred pair.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Layout {
    Mixdown,
    Stream {
        index: usize,
        left: usize,
        right: usize,
    },
}

impl Layout {
    fn pair(self) -> (usize, usize) {
        match self {
            Self::Mixdown => (0, 1),
            Self::Stream { left, right, .. } => (left, right),
        }
    }

    fn of(output: AudioObjectID) -> Self {
        let scope = kAudioObjectPropertyScopeOutput;
        let pair = get_in::<[u32; 2]>(
            output,
            kAudioDevicePropertyPreferredChannelsForStereo,
            scope,
        )
        .unwrap_or([1, 2]);
        Self::choose(pair, &stream_channels(output))
    }

    /// Channels are numbered from 1 across all streams.
    fn choose(pair: [u32; 2], streams: &[u32]) -> Self {
        if streams.iter().sum::<u32>() <= 2 || pair[0] == pair[1] {
            return Self::Mixdown;
        }
        let mut first = 1;
        for (index, count) in streams.iter().enumerate() {
            if pair.iter().all(|c| (first..first + count).contains(c)) {
                return Self::Stream {
                    index,
                    left: (pair[0] - first) as usize,
                    right: (pair[1] - first) as usize,
                };
            }
            first += count;
        }
        Self::Mixdown
    }
}

fn describe(
    api: TapApi,
    process: AudioObjectID,
    output: AudioObjectID,
    layout: Layout,
    mute: isize,
) -> Result<Retained<AnyObject>, String> {
    let processes = NSArray::from_retained_slice(&[NSNumber::new_u32(process)]);
    // SAFETY: initializers and properties as declared in CATapDescription.h.
    unsafe {
        let new: objc2::rc::Allocated<AnyObject> = msg_send![api.description, alloc];
        let description: Option<Retained<AnyObject>> = match layout {
            Layout::Mixdown => msg_send![new, initStereoMixdownOfProcesses: &*processes],
            Layout::Stream { index, .. } => {
                let uid: *mut NSString = get(output, kAudioDevicePropertyDeviceUID)?;
                // The property gives a reference we own.
                let uid = Retained::from_raw(uid).ok_or("output has no UID")?;
                msg_send![
                    new,
                    initWithProcesses: &*processes,
                    andDeviceUID: &*uid,
                    withStream: index as isize
                ]
            }
        };
        let description = description.ok_or("no tap description")?;
        let _: () = msg_send![&*description, setName: &*NSString::from_str("Duckify Soloist")];
        // The setter's name differs between SDK versions.
        let short: Bool = msg_send![&*description, respondsToSelector: sel!(setPrivate:)];
        if short.as_bool() {
            let _: () = msg_send![&*description, setPrivate: Bool::YES];
        } else {
            let _: () = msg_send![&*description, setPrivateTap: Bool::YES];
        }
        let _: () = msg_send![&*description, setMuteBehavior: mute];
        Ok(description)
    }
}

fn dictionary(entries: &[(&CStr, &AnyObject)]) -> Retained<NSDictionary<NSString, AnyObject>> {
    let keys: Vec<_> = entries
        .iter()
        .map(|(k, _)| NSString::from_str(&k.to_string_lossy()))
        .collect();
    let keys: Vec<&NSString> = keys.iter().map(|k| &**k).collect();
    let values: Vec<&AnyObject> = entries.iter().map(|(_, v)| *v).collect();
    NSDictionary::from_slices(&keys, &values)
}

fn global(selector: AudioObjectPropertySelector) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain,
    }
}

/// Values Core Audio writes as plain bytes.
trait Plain: Copy {}
impl Plain for u32 {}
impl Plain for [u32; 2] {}
impl Plain for *mut NSString {}
impl Plain for AudioStreamBasicDescription {}

fn get<T: Plain>(
    object: AudioObjectID,
    selector: AudioObjectPropertySelector,
) -> Result<T, String> {
    get_in(object, selector, kAudioObjectPropertyScopeGlobal)
}

fn get_in<T: Plain>(
    object: AudioObjectID,
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> Result<T, String> {
    let mut address = global(selector);
    address.mScope = scope;
    let mut size = std::mem::size_of::<T>() as u32;
    // SAFETY: all-zero is valid for every `Plain` type, and at most `size` bytes are
    // written into it.
    unsafe {
        let mut value: T = std::mem::zeroed();
        let status = AudioObjectGetPropertyData(
            object,
            NonNull::from(&address),
            0,
            std::ptr::null(),
            NonNull::from(&mut size),
            NonNull::from(&mut value).cast(),
        );
        check("read property", status)?;
        Ok(value)
    }
}

fn default_output() -> Result<AudioObjectID, String> {
    get(
        kAudioObjectSystemObject as AudioObjectID,
        kAudioHardwarePropertyDefaultOutputDevice,
    )
}

/// `None` until the process has used audio.
fn process_object(pid: u32) -> Option<AudioObjectID> {
    let address = global(kAudioHardwarePropertyTranslatePIDToProcessObject);
    let pid = pid as libc::pid_t;
    let mut object: AudioObjectID = 0;
    let mut size = std::mem::size_of_val(&object) as u32;
    // SAFETY: the qualifier is a pid_t and the value an AudioObjectID.
    let status = unsafe {
        AudioObjectGetPropertyData(
            kAudioObjectSystemObject as AudioObjectID,
            NonNull::from(&address),
            std::mem::size_of_val(&pid) as u32,
            std::ptr::from_ref(&pid).cast(),
            NonNull::from(&mut size),
            NonNull::from(&mut object).cast(),
        )
    };
    (status == 0 && object != 0).then_some(object)
}

/// Channels of every output stream of the device.
fn stream_channels(output: AudioObjectID) -> Vec<u32> {
    let mut address = global(kAudioDevicePropertyStreamConfiguration);
    address.mScope = kAudioObjectPropertyScopeOutput;
    let mut size = 0u32;
    // SAFETY: the list has a variable length, so it is read into aligned storage of
    // the size Core Audio gave, and only the buffers it says are there are read.
    unsafe {
        let status = AudioObjectGetPropertyDataSize(
            output,
            NonNull::from(&address),
            0,
            std::ptr::null(),
            NonNull::from(&mut size),
        );
        if status != 0 || (size as usize) < std::mem::size_of::<AudioBufferList>() {
            return Vec::new();
        }
        let mut storage = vec![0u64; (size as usize).div_ceil(8)];
        let status = AudioObjectGetPropertyData(
            output,
            NonNull::from(&address),
            0,
            std::ptr::null(),
            NonNull::from(&mut size),
            NonNull::from(&mut storage[..]).cast(),
        );
        if status != 0 {
            return Vec::new();
        }
        let list = storage.as_ptr().cast::<AudioBufferList>();
        let count = (*list).mNumberBuffers as usize;
        let buffers =
            std::ptr::addr_of!((*list).mBuffers).cast::<objc2_core_audio_types::AudioBuffer>();
        let room = (size as usize - std::mem::offset_of!(AudioBufferList, mBuffers))
            / std::mem::size_of::<objc2_core_audio_types::AudioBuffer>();
        (0..count.min(room))
            .map(|i| (*buffers.add(i)).mNumberChannels)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_output_uses_the_mixdown_and_a_large_one_its_pair() {
        assert_eq!(Layout::choose([1, 2], &[2]), Layout::Mixdown);
        assert_eq!(
            Layout::choose([3, 4], &[8]),
            Layout::Stream {
                index: 0,
                left: 2,
                right: 3
            }
        );
        assert_eq!(
            Layout::choose([3, 4], &[2, 2]),
            Layout::Stream {
                index: 1,
                left: 0,
                right: 1
            }
        );
        assert_eq!(Layout::choose([2, 3], &[2, 2]), Layout::Mixdown);
    }
}
