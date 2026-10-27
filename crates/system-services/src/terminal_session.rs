//! The existing Terminal owner keeps the single detached session and its seat epochs.
use shared::terminal_service::{Request, Status};
use zeroize::Zeroize;

pub const INTERRUPT_REQUESTED: u64 = 1;

#[derive(Clone, Copy)]
struct Session {
    id: u64,
    epoch: u64,
    admission: u64,
    attached: bool,
    foreground: u64,
    events: u64,
    event_foreground: u64,
}

pub struct Seat {
    epoch: u64,
    pending: Option<u64>,
    session: Option<Session>,
    input: [u8; shared::terminal_service::MAX_IO_BYTES as usize],
    head: usize,
    length: usize,
}

impl Seat {
    pub const fn new() -> Self {
        Self {
            epoch: 0,
            pending: None,
            session: None,
            input: [0; shared::terminal_service::MAX_IO_BYTES as usize],
            head: 0,
            length: 0,
        }
    }
    pub fn pending_admission(&mut self, key: u64) -> Result<(), Status> {
        if key == 0 || self.session.is_some() || self.pending.is_some() {
            return Err(Status::Denied);
        }
        self.pending = Some(key);
        self.scrub();
        Ok(())
    }
    pub fn is_idle(&self) -> bool {
        self.pending.is_none() && self.session.is_none()
    }
    pub fn attached(&self) -> bool {
        self.session.is_some_and(|s| s.attached)
    }
    pub fn input_credit(&self) -> usize {
        self.input.len() - self.length
    }
    pub fn input_epoch(&self) -> u64 {
        self.epoch
    }

    pub fn control(&mut self, request: Request) -> Result<[u64; 2], Status> {
        if let Request::PrepareDetached { admission_sequence } = request {
            if let Some(s) = self.session {
                return if s.admission == admission_sequence {
                    Ok([s.id, s.epoch])
                } else {
                    Err(Status::Denied)
                };
            }
            if self.pending != Some(admission_sequence) {
                return Err(Status::Denied);
            }
            self.epoch = self.epoch.checked_add(1).ok_or(Status::Closed)?;
            self.scrub();
            self.session = Some(Session {
                id: self.epoch,
                epoch: self.epoch,
                admission: admission_sequence,
                attached: false,
                foreground: 0,
                events: 0,
                event_foreground: 0,
            });
            return Ok([self.epoch, self.epoch]);
        }
        let (id, epoch) = match request {
            Request::Attach {
                session_id,
                session_epoch,
                ..
            }
            | Request::PollControl {
                session_id,
                session_epoch,
            }
            | Request::Close {
                session_id,
                session_epoch,
            } => (session_id, session_epoch),
            _ => return Err(Status::Denied),
        };
        let session = self
            .session
            .as_mut()
            .filter(|s| (s.id, s.epoch) == (id, epoch))
            .ok_or(Status::StaleSession)?;
        match request {
            Request::Attach { foreground_epoch, .. } => {
                if foreground_epoch < session.foreground {
                    return Err(Status::Denied);
                }
                if !session.attached {
                    if foreground_epoch != 0 { return Err(Status::Denied); }
                    self.scrub();
                    let session = self.session.as_mut().unwrap();
                    session.attached = true;
                    session.foreground = foreground_epoch;
                } else if foreground_epoch > session.foreground {
                    let session = self.session.as_mut().unwrap();
                    session.foreground = foreground_epoch;
                }
                Ok([0; 2])
            }
            Request::PollControl { .. } => {
                let words = [if session.events == 0 { session.foreground } else { session.event_foreground }, session.events];
                session.events = 0;
                session.event_foreground = 0;
                Ok(words)
            }
            Request::Close { .. } => {
                self.reset();
                Ok([0; 2])
            }
            _ => unreachable!(),
        }
    }
    pub fn check_attached(&self, id: u64, epoch: u64) -> Result<(), Status> {
        let s = self
            .session
            .filter(|s| (s.id, s.epoch) == (id, epoch))
            .ok_or(Status::StaleSession)?;
        if s.attached {
            Ok(())
        } else {
            Err(Status::NotAttached)
        }
    }
    /// The caller stamps bytes when collecting them at the current seat boundary. Bytes from
    /// a previous transition are always erased, including when they arrive after Attach.
    pub fn collect(&mut self, epoch: u64, bytes: &mut [u8]) -> usize {
        let mut accepted = 0;
        if epoch == self.epoch && self.attached() {
            for &byte in bytes.iter() {
                if byte == 3 {
                    self.scrub();
                    let session = self.session.as_mut().unwrap();
                    session.events |= INTERRUPT_REQUESTED;
                    session.event_foreground = session.foreground;
                    accepted += 1;
                } else if self.length < self.input.len() {
                    let index = (self.head + self.length) % self.input.len();
                    self.input[index] = byte;
                    self.length += 1;
                    accepted += 1;
                } else {
                    break;
                }
            }
        }
        bytes.zeroize();
        accepted
    }
    pub fn read(&mut self, id: u64, epoch: u64, out: &mut [u8]) -> Result<usize, Status> {
        self.check_attached(id, epoch)?;
        if self.length == 0 {
            return Err(Status::WouldBlock);
        }
        let count = out.len().min(self.length);
        for byte in &mut out[..count] {
            *byte = self.input[self.head];
            self.input[self.head] = 0;
            self.head = (self.head + 1) % self.input.len();
            self.length -= 1;
        }
        Ok(count)
    }
    pub fn reset(&mut self) {
        self.scrub();
        self.pending = None;
        self.session = None;
    }
    fn scrub(&mut self) {
        self.input.zeroize();
        self.head = 0;
        self.length = 0;
    }
}
impl Drop for Seat {
    fn drop(&mut self) {
        self.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detached_ready_handoff_stale_input_interrupt_and_logout_use_one_seat() {
        let mut seat = Seat::new();
        assert_eq!(
            seat.control(Request::PrepareDetached {
                admission_sequence: 4
            }),
            Err(Status::Denied)
        );
        seat.pending_admission(4).unwrap();
        let [id, epoch] = seat
            .control(Request::PrepareDetached {
                admission_sequence: 4,
            })
            .unwrap();
        assert_eq!(
            seat.control(Request::PrepareDetached {
                admission_sequence: 4
            }),
            Ok([id, epoch])
        );
        let mut secret = *b"old";
        assert_eq!(seat.collect(epoch, &mut secret), 0);
        assert_eq!(secret, [0; 3]);
        let mut out = [0; 256];
        assert_eq!(seat.read(id, epoch, &mut out), Err(Status::NotAttached));
        seat.control(Request::Attach {
            session_id: id,
            session_epoch: epoch,
            foreground_epoch: 0,
        })
        .unwrap();
        seat.control(Request::Attach { session_id:id, session_epoch:epoch, foreground_epoch:1 }).unwrap();
        assert_eq!(seat.control(Request::Attach { session_id:id, session_epoch:epoch, foreground_epoch:0 }), Err(Status::Denied));
        let mut stale = *b"old";
        assert_eq!(seat.collect(epoch - 1, &mut stale), 0);
        let mut fresh = *b"abc";
        assert_eq!(seat.collect(epoch, &mut fresh), 3);
        let mut interrupt = [3];
        seat.collect(epoch, &mut interrupt);
        assert_eq!(seat.read(id, epoch, &mut out), Err(Status::WouldBlock));
        seat.control(Request::Attach { session_id:id, session_epoch:epoch, foreground_epoch:2 }).unwrap();
        assert_eq!(
            seat.control(Request::PollControl {
                session_id: id,
                session_epoch: epoch
            }),
            Ok([1, INTERRUPT_REQUESTED])
        );
        seat.control(Request::Close {
            session_id: id,
            session_epoch: epoch,
        })
        .unwrap();
        assert!(seat.is_idle());
        assert!(seat.input.iter().all(|b| *b == 0));
        seat.pending_admission(5).unwrap();
        let next = seat
            .control(Request::PrepareDetached {
                admission_sequence: 5,
            })
            .unwrap();
        assert_ne!(next, [id, epoch]);
        assert_eq!(
            seat.control(Request::Attach {
                session_id: id,
                session_epoch: epoch,
                foreground_epoch: 0,
            }),
            Err(Status::StaleSession)
        );
    }
}
