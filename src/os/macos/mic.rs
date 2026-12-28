//! The microphone, through an Audio Queue, which gives the sound as the model wants it.
use super::cf::{Cf, Ref};
use crate::ear::{PIECE, RATE};
use std::ffi::c_void;
use std::sync::mpsc::{channel, Receiver, Sender};

#[repr(C)]
struct Format {
    rate: f64,
    id: u32,
    flags: u32,
    packet_bytes: u32,
    packet_frames: u32,
    frame_bytes: u32,
    channels: u32,
    bits: u32,
    zero: u32,
}

#[repr(C)]
struct Buffer {
    room: u32,
    data: *const c_void,
    size: u32,
    // More follows that is not used here.
}

type Heard = extern "C" fn(*mut c_void, Ref, *mut Buffer, *const c_void, u32, *const c_void);

#[repr(C)]
struct Address(u32, u32, u32);

#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn AudioQueueNewInput(f: *const Format, heard: Heard, user: *mut c_void, run_loop: Ref, mode: Ref, flags: u32, to: *mut Ref) -> i32;
    fn AudioQueueAllocateBuffer(q: Ref, size: u32, to: *mut *mut Buffer) -> i32;
    fn AudioQueueEnqueueBuffer(q: Ref, b: *mut Buffer, n: u32, packets: *const c_void) -> i32;
    fn AudioQueueSetProperty(q: Ref, what: u32, v: *const c_void, size: u32) -> i32;
    fn AudioQueueStart(q: Ref, when: *const c_void) -> i32;
    fn AudioQueueDispose(q: Ref, now: u8) -> i32;
}
#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioObjectGetPropertyDataSize(o: u32, what: *const Address, n: u32, about: *const c_void, size: *mut u32) -> i32;
    fn AudioObjectGetPropertyData(o: u32, what: *const Address, n: u32, about: *const c_void, size: *mut u32, to: *mut c_void) -> i32;
}

const fn four(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

const SYSTEM: u32 = 1;
const ANY: u32 = four(b"glob");

pub struct Real {
    queue: Ref,
    sound: Receiver<Vec<f32>>,
    /// For the callback, until the queue is gone.
    to: *mut Sender<Vec<f32>>,
}

extern "C" fn heard(user: *mut c_void, q: Ref, b: *mut Buffer, _: *const c_void, _: u32, _: *const c_void) {
    unsafe {
        let samples = std::slice::from_raw_parts((*b).data as *const i16, (*b).size as usize / 2);
        let _ = (*(user as *const Sender<Vec<f32>>)).send(samples.iter().map(|s| *s as f32 / 32768.0).collect());
        AudioQueueEnqueueBuffer(q, b, 0, std::ptr::null());
    }
}

impl Real {
    /// `which`: its place in the list of `names`, or none for the one that the user has set.
    pub fn open(which: Option<usize>) -> Result<Real, String> {
        let bad = |r: i32| if r == 0 { Ok(()) } else { Err(format!("I can't use the microphone. Check that one is connected, and that System Settings, Privacy & Security, Microphone lets Meow use it ({r}).")) };
        // Whole numbers with a sign, packed.
        let f = Format { rate: RATE as f64, id: four(b"lpcm"), flags: 4 | 8, packet_bytes: 2, packet_frames: 1, frame_bytes: 2, channels: 1, bits: 16, zero: 0 };
        let (tx, sound) = channel();
        let to = Box::into_raw(Box::new(tx));
        let mut m = Real { queue: std::ptr::null(), sound, to };
        unsafe {
            bad(AudioQueueNewInput(&f, heard, to as *mut c_void, std::ptr::null(), std::ptr::null(), 0, &mut m.queue))?;
            if let Some(id) = which.and_then(|i| microphones().get(i).copied()).and_then(|d| text(d, b"uid ")) {
                let id = Cf::string(&id);
                let raw = id.raw();
                bad(AudioQueueSetProperty(m.queue, four(b"aqcd"), &raw as *const Ref as *const c_void, size_of::<Ref>() as u32))?;
            }
            for _ in 0..6 {
                let mut b = std::ptr::null_mut();
                bad(AudioQueueAllocateBuffer(m.queue, PIECE as u32 * 2, &mut b))?;
                bad(AudioQueueEnqueueBuffer(m.queue, b, 0, std::ptr::null()))?;
            }
            bad(AudioQueueStart(m.queue, std::ptr::null()))?;
        }
        Ok(m)
    }

    /// The next 20 ms, once they are there.
    pub fn piece(&mut self) -> Option<Vec<f32>> {
        self.sound.try_recv().ok().filter(|p| !p.is_empty())
    }
}

impl Drop for Real {
    fn drop(&mut self) {
        unsafe {
            if !self.queue.is_null() {
                AudioQueueDispose(self.queue, 1);
            }
            drop(Box::from_raw(self.to));
        }
    }
}

fn numbers(of: u32, what: &[u8; 4], side: u32) -> Vec<u32> {
    let (a, mut size) = (Address(four(what), side, 0), 0u32);
    unsafe {
        if AudioObjectGetPropertyDataSize(of, &a, 0, std::ptr::null(), &mut size) != 0 {
            return vec![];
        }
        let mut v = vec![0u32; size as usize / 4];
        let r = AudioObjectGetPropertyData(of, &a, 0, std::ptr::null(), &mut size, v.as_mut_ptr() as *mut c_void);
        v.truncate(if r == 0 { size as usize / 4 } else { 0 });
        v
    }
}

fn text(of: u32, what: &[u8; 4]) -> Option<String> {
    let (a, mut size, mut s) = (Address(four(what), ANY, 0), size_of::<Ref>() as u32, std::ptr::null());
    let r = unsafe { AudioObjectGetPropertyData(of, &a, 0, std::ptr::null(), &mut size, &mut s as *mut Ref as *mut c_void) };
    Cf::own(s).filter(|_| r == 0)?.text()
}

/// Everything that takes sound in, the one that the user has set first.
fn microphones() -> Vec<u32> {
    let main = numbers(SYSTEM, b"dIn ", ANY).first().copied().unwrap_or(0);
    let mut all: Vec<u32> = numbers(SYSTEM, b"dev#", ANY).into_iter().filter(|d| !numbers(*d, b"stm#", four(b"inpt")).is_empty()).collect();
    all.sort_by_key(|d| *d != main);
    all
}

pub fn names() -> Vec<String> {
    microphones().into_iter().map(|d| text(d, b"lnam").unwrap_or("a microphone".into())).collect()
}

#[cfg(test)]
mod tests {
    /// Prints the microphones, and how much one second of sound there is.
    #[test]
    #[ignore]
    fn hears() {
        println!("{:?}", super::names());
        let mut m = super::Real::open(None).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(1));
        let all: Vec<f32> = std::iter::from_fn(|| m.piece()).flatten().collect();
        println!("{} samples, the loudest {}", all.len(), all.iter().fold(0f32, |a, b| a.max(b.abs())));
        assert!(all.len() > 12000);
    }
}
