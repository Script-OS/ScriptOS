//! Per-round echo benchmark samples. Frame bytes, not virtqueue slots, establish identity.

/// A bounded set of send-call to matching receive-call samples for one echo round.
pub struct EchoSamples<const N: usize> {
    sent_at: [Option<u64>; N],
    received: [bool; N],
    total_ticks: u64,
    count: usize,
}

impl<const N: usize> EchoSamples<N> {
    pub const fn new() -> Self {
        Self {
            sent_at: [None; N],
            received: [false; N],
            total_ticks: 0,
            count: 0,
        }
    }

    /// Record the instant immediately before submitting this frame to the service.
    pub fn sent(&mut self, frame: usize, now: u64) {
        self.sent_at[frame] = Some(now);
    }

    /// Accept exactly one matching, previously sent frame. Unknown or duplicate RX has no sample.
    pub fn received(&mut self, frame: &[u8], expected: &[&[u8]; N], now: u64) -> Option<usize> {
        let mut match_index = None;
        for (index, bytes) in expected.iter().enumerate() {
            if *bytes == frame {
                if match_index.is_some() {
                    return None;
                }
                match_index = Some(index);
            }
        }
        let index = match_index?;
        let sent = self.sent_at[index]?;
        if self.received[index] || now < sent {
            return None;
        }
        self.received[index] = true;
        self.total_ticks = self.total_ticks.saturating_add(now - sent);
        self.count += 1;
        Some(index)
    }

    pub fn count(&self) -> usize {
        self.count
    }

    /// None means no associated sample; a measured zero remains Some(0).
    pub fn avg_ticks(&self) -> Option<u64> {
        (self.count != 0).then(|| self.total_ticks / self.count as u64)
    }
}

impl<const N: usize> Default for EchoSamples<N> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::channel::Channel;
    use crate::simulated::{SimulatedChannel, SIM_FRAME_MAX, SIM_QUEUE_CAP};
    use crate::virtio::{VirtioChannel, NET_HDR_LEN, RX_BUFS_OFF, USED_RX_OFF, USED_TX_OFF};
    use core::sync::atomic::{AtomicU64, Ordering};

    static NOW: AtomicU64 = AtomicU64::new(0);

    fn now() -> u64 {
        NOW.load(Ordering::Relaxed)
    }

    #[test]
    fn reordered_echoes_use_frame_identity_and_zero_is_valid_time() {
        let mut samples = EchoSamples::<2>::new();
        assert_eq!(samples.avg_ticks(), None);
        samples.sent(0, 0);
        samples.sent(1, 100);
        let expected: [&[u8]; 2] = [b"first", b"second"];
        assert_eq!(samples.received(b"second", &expected, 160), Some(1));
        assert_eq!(samples.received(b"first", &expected, 200), Some(0));
        assert_eq!(samples.count(), 2);
        assert_eq!(samples.avg_ticks(), Some(130));
    }

    #[test]
    fn unknown_duplicate_and_unsent_frames_cannot_create_samples() {
        let mut samples = EchoSamples::<2>::new();
        let expected: [&[u8]; 2] = [b"first", b"second"];
        samples.sent(0, 10);
        assert_eq!(samples.received(b"noise", &expected, 20), None);
        assert_eq!(samples.received(b"second", &expected, 20), None);
        assert_eq!(samples.received(b"first", &expected, 30), Some(0));
        assert_eq!(samples.received(b"first", &expected, 40), None);
        assert_eq!(samples.count(), 1);
        assert_eq!(samples.avg_ticks(), Some(20));

        // Reused transport slots cannot associate a new round with an old timestamp.
        let mut next = EchoSamples::<2>::new();
        assert_eq!(next.received(b"first", &expected, 50), None);
        next.sent(0, 60);
        assert_eq!(next.received(b"first", &expected, 70), Some(0));
    }

    #[test]
    fn identical_expected_bytes_are_ambiguous() {
        let mut samples = EchoSamples::<2>::new();
        samples.sent(0, 10);
        samples.sent(1, 20);
        let expected: [&[u8]; 2] = [b"same", b"same"];
        assert_eq!(samples.received(b"same", &expected, 30), None);
        assert_eq!(samples.avg_ticks(), None);
    }

    #[test]
    fn simulated_channel_produces_associated_echo_sample() {
        let mut backing = std::vec![0u8; SIM_QUEUE_CAP * SIM_FRAME_MAX];
        let mut channel = SimulatedChannel::new(backing.as_mut_ptr() as usize, now);
        channel.set_limits(10_000_000, 0);
        let expected: [&[u8]; 1] = [b"sim-echo"];
        let mut samples = EchoSamples::<1>::new();
        NOW.store(100, Ordering::Relaxed);
        samples.sent(0, now());
        channel.send(expected[0]).unwrap();
        NOW.store(200, Ordering::Relaxed);
        let mut received = [0u8; 32];
        let len = channel.recv(&mut received).unwrap();
        assert_eq!(
            samples.received(&received[..len], &expected, now()),
            Some(0)
        );
        assert_eq!(samples.avg_ticks(), Some(100));
    }

    #[test]
    fn virtio_primitives_do_not_make_rx_descriptor_an_echo_identity() {
        let mut backing = std::vec![0u8; 2 * 1024 * 1024];
        let va = backing.as_mut_ptr() as usize;
        let mut channel = VirtioChannel::new(0, va, 0x8560_0000, now);
        // Production reaches recv only after init has published RX descriptors. Set up
        // a modeled legacy MMIO window so this primitive test exercises that precondition.
        let mut mmio = std::vec![
            0u32;
            crate::virtio::VIRTIO_MMIO_SLOTS * crate::virtio::VIRTIO_MMIO_SLOT_STRIDE / 4
        ];
        mmio[0] = crate::virtio::MAGIC_VIRTIO;
        mmio[1] = crate::virtio::VERSION_LEGACY;
        mmio[2] = crate::virtio::DEVICE_ID_NET;
        mmio[0x034 / 4] = crate::virtio::QUEUE_CAP as u32;
        channel.mmio = mmio.as_mut_ptr() as usize;
        channel.init().unwrap();
        let expected: [&[u8]; 1] = [b"virtio-echo"];
        let mut samples = EchoSamples::<1>::new();
        samples.sent(0, 100);
        channel.tx_enqueue(expected[0]).unwrap(); // TX descriptor 0
                                                  // Model the device's TX used completion and RX into independent descriptor 3.
        unsafe {
            core::ptr::write_volatile((va + USED_TX_OFF + 2) as *mut u16, 1);
            core::ptr::write_volatile((va + USED_TX_OFF + 4) as *mut u32, 0);
        }
        channel.tx_reap().unwrap();
        let rx = va + RX_BUFS_OFF + 3 * 2048;
        unsafe {
            core::ptr::copy_nonoverlapping(
                expected[0].as_ptr(),
                (rx + NET_HDR_LEN) as *mut u8,
                expected[0].len(),
            );
            core::ptr::write_volatile((va + USED_RX_OFF + 2) as *mut u16, 1);
            core::ptr::write_volatile((va + USED_RX_OFF + 4) as *mut u32, 3);
            core::ptr::write_volatile(
                (va + USED_RX_OFF + 8) as *mut u32,
                (NET_HDR_LEN + expected[0].len()) as u32,
            );
        }
        let mut received = [0u8; 32];
        let len = channel.rx_reap(200, &mut received).unwrap().unwrap();
        assert_eq!(samples.received(&received[..len], &expected, 200), Some(0));
        assert_eq!(samples.avg_ticks(), Some(100));
        assert_eq!(channel.metrics().rx_frames, 1);
    }
}
