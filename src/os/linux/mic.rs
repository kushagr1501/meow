//! The microphone, through the sound tools every desktop has.
use crate::ear::{PIECE, RATE};
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::Duration;

pub struct Real {
    child: Child,
    sound: Receiver<Vec<f32>>,
}

impl Real {
    /// Only the one that the user has set can be asked for.
    pub fn open(_: Option<usize>) -> Result<Real, String> {
        let rate = RATE.to_string();
        let ways: [(&str, Vec<&str>); 2] = [
            ("parec", vec!["--raw", "--format=s16le", "--channels=1", "--rate", &rate, "--latency-msec=20"]),
            ("arecord", vec!["-q", "-t", "raw", "-f", "S16_LE", "-c", "1", "-r", &rate]),
        ];
        for (program, args) in ways {
            let Ok(mut child) = Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { continue };
            let Some(mut from) = child.stdout.take() else { continue };
            let (tx, sound) = channel();
            std::thread::spawn(move || {
                let mut b = [0u8; PIECE * 2];
                while from.read_exact(&mut b).is_ok() {
                    if tx.send(b.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect()).is_err() {
                        break;
                    }
                }
            });
            // One that can't record ends at once.
            std::thread::sleep(Duration::from_millis(120));
            if matches!(child.try_wait(), Ok(None)) {
                return Ok(Real { child, sound });
            }
        }
        Err("I can't use the microphone. Check that one is connected, and that parec (pulseaudio-utils) or arecord (alsa-utils) is installed.".into())
    }

    /// The next 20 ms, once they are there.
    pub fn piece(&mut self) -> Option<Vec<f32>> {
        match self.sound.try_recv() {
            Ok(p) => Some(p),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                std::thread::sleep(Duration::from_millis(20)); // It was unplugged: silence, at the pace of sound.
                Some(vec![0.0; PIECE])
            }
        }
    }
}

impl Drop for Real {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn names() -> Vec<String> {
    vec!["the one set in your sound settings".into()]
}
