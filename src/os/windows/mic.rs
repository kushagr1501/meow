//! The microphone.
use crate::ear::{PIECE, RATE};
use windows::Win32::Media::Audio::*;

const SIZE: u32 = std::mem::size_of::<WAVEHDR>() as u32;

pub struct Real {
    h: HWAVEIN,
    heads: Vec<WAVEHDR>,
    _sound: Vec<Vec<i16>>,
    next: usize,
}

impl Real {
    pub fn open(which: Option<usize>) -> Result<Real, String> {
        let format = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: 1, nSamplesPerSec: RATE as u32, nAvgBytesPerSec: RATE as u32 * 2, nBlockAlign: 2, wBitsPerSample: 16, cbSize: 0 };
        unsafe {
            let mut h = HWAVEIN::default();
            if waveInOpen(Some(&mut h), which.map_or(WAVE_MAPPER, |i| i as u32), &format, 0, 0, CALLBACK_NULL) != 0 {
                return Err("I can't use the microphone. Check that one is connected, and that Windows Settings > Privacy > Microphone allows desktop apps.".into());
            }
            let mut sound: Vec<Vec<i16>> = (0..16).map(|_| vec![0; PIECE]).collect();
            let mut heads: Vec<WAVEHDR> = sound.iter_mut().map(|s| WAVEHDR { lpData: windows::core::PSTR(s.as_mut_ptr() as *mut u8), dwBufferLength: PIECE as u32 * 2, ..Default::default() }).collect();
            for d in heads.iter_mut() {
                waveInPrepareHeader(h, d, SIZE);
                waveInAddBuffer(h, d, SIZE);
            }
            waveInStart(h);
            Ok(Real { h, heads, _sound: sound, next: 0 })
        }
    }

    /// The next 20 ms, once they are there.
    pub fn piece(&mut self) -> Option<Vec<f32>> {
        unsafe {
            let d: *mut WAVEHDR = &mut self.heads[self.next];
            if std::ptr::read_volatile(std::ptr::addr_of!((*d).dwFlags)) & WHDR_DONE == 0 {
                return None;
            }
            let n = (*d).dwBytesRecorded as usize / 2;
            let out = std::slice::from_raw_parts((*d).lpData.0 as *const i16, n).iter().map(|&v| v as f32 / 32768.0).collect();
            waveInAddBuffer(self.h, d, SIZE);
            self.next = (self.next + 1) % self.heads.len();
            Some(out)
        }
    }
}

impl Drop for Real {
    fn drop(&mut self) {
        unsafe {
            waveInReset(self.h);
            for d in self.heads.iter_mut() {
                waveInUnprepareHeader(self.h, d, SIZE);
            }
            waveInClose(self.h);
        }
    }
}

/// The microphones, the preferred one first.
pub fn names() -> Vec<String> {
    unsafe {
        (0..waveInGetNumDevs())
            .map(|i| {
                let mut c = WAVEINCAPSW::default();
                waveInGetDevCapsW(i as usize, &mut c, std::mem::size_of::<WAVEINCAPSW>() as u32);
                let name = c.szPname; // It is packed, so it has to be copied first.
                let name = String::from_utf16_lossy(&name).trim_end_matches('\0').trim().to_string();
                // Windows cuts long names in the middle of the bracket.
                if name.ends_with(')') { name } else { name.split(" (").next().unwrap_or("").to_string() }
            })
            .collect()
    }
}
