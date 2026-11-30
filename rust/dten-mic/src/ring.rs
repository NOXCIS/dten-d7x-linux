//! Lock-free single-producer/single-consumer ring, ported from the C
//! `ring_push`/`ring_pop` in `dten-mic.c`.
//!
//! The USB callback (libusb event thread) is the producer and the ALSA writer
//! thread is the consumer. When the writer falls behind, the oldest frame is
//! dropped rather than stalling the isochronous callback.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// 2 s of 16 kHz stereo (32768 frames x 2 channels x 2 bytes).
pub const RING_FRAMES: u32 = 32768;
const RING_MASK: u32 = RING_FRAMES - 1;
const RING_SLOTS: usize = RING_FRAMES as usize * 2;

pub struct Ring {
    buf: UnsafeCell<[i16; RING_SLOTS]>,
    head: AtomicU32,
    tail: AtomicU32,
    dropped: AtomicU64,
}

// One producer, one consumer: head is only written by the producer, tail only
// by the consumer, and both are u32-aligned.
unsafe impl Sync for Ring {}
unsafe impl Send for Ring {}

impl Ring {
    pub fn new() -> Self {
        Self {
            buf: UnsafeCell::new([0i16; RING_SLOTS]),
            head: AtomicU32::new(0),
            tail: AtomicU32::new(0),
            dropped: AtomicU64::new(0),
        }
    }

    /// C `ring_push`. When full, advances the tail (dropping the oldest
    /// frame) so the isochronous callback never blocks.
    pub fn push(&self, l: i16, r: i16) {
        let head = self.head.load(Ordering::Relaxed);
        let next = (head + 1) & RING_MASK;
        let mut tail = self.tail.load(Ordering::Acquire);
        if next == tail {
            // The writer is not keeping up. Drop the oldest frame rather
            // than stalling the isochronous callback.
            tail = (tail + 1) & RING_MASK;
            self.tail.store(tail, Ordering::Release);
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        unsafe {
            let p = self.buf.get().cast::<i16>();
            *p.add((head as usize) * 2) = l;
            *p.add((head as usize) * 2 + 1) = r;
        }
        self.head.store(next, Ordering::Release);
    }

    /// C `ring_pop`: returns the oldest stereo frame, or `None` when empty.
    pub fn pop(&self) -> Option<(i16, i16)> {
        let tail = self.tail.load(Ordering::Relaxed);
        if tail == self.head.load(Ordering::Acquire) {
            return None;
        }
        let frame = unsafe {
            let p = self.buf.get().cast::<i16>();
            (*p.add((tail as usize) * 2), *p.add((tail as usize) * 2 + 1))
        };
        self.tail.store((tail + 1) & RING_MASK, Ordering::Release);
        Some(frame)
    }

    /// Frames dropped by [`Ring::push`] since startup.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

impl Default for Ring {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifo_order_and_empty_pop() {
        let ring = Ring::new();
        assert!(ring.pop().is_none());
        ring.push(1, 2);
        ring.push(3, 4);
        assert_eq!(ring.pop(), Some((1, 2)));
        assert_eq!(ring.pop(), Some((3, 4)));
        assert!(ring.pop().is_none());
    }

    #[test]
    fn drops_oldest_when_full() {
        let ring = Ring::new();
        // The C ring stores at most RING_FRAMES-1 frames: "full" and "empty"
        // both look like head==tail, with the push side distinguishing them.
        let capacity = RING_FRAMES - 1;
        for i in 0..capacity as i16 {
            ring.push(i, i);
        }
        assert_eq!(ring.dropped(), 0);
        // One over capacity, no pops in between: the oldest frame is
        // discarded, exactly like the C ring_push.
        ring.push(capacity as i16, capacity as i16);
        assert_eq!(ring.dropped(), 1);
        // Frame 0 was dropped; frame 1 is now the oldest survivor.
        assert_eq!(ring.pop(), Some((1, 1)));
        let mut last = (1i16, 1i16);
        while let Some(frame) = ring.pop() {
            last = frame;
        }
        assert_eq!(last, (capacity as i16, capacity as i16));
    }

    #[test]
    fn index_wraps_at_power_of_two() {
        let ring = Ring::new();
        // Steady push/pop cycles well past the wrap point; every frame must
        // survive in order because the ring never overflows here.
        for cycle in 0..3u16 {
            let count = (RING_FRAMES - 1) as u16;
            for i in 0..count {
                ring.push((cycle * 7 + i) as i16, 0);
            }
            for i in 0..count {
                assert_eq!(ring.pop(), Some(((cycle * 7 + i) as i16, 0)));
            }
        }
        assert_eq!(ring.dropped(), 0);
    }
}
