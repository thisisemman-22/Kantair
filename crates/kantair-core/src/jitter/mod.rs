//! Fixed-capacity, self-healing per-channel jitter buffer for real-time UDP audio frames.

/// Length of the rolling packet-outcome window (400 frames × 5 ms = 2.0 s).
const RECENT_WINDOW_LEN: usize = 400;

/// Runtime telemetry reported by a channel's jitter buffer.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct JitterStats {
    pub buffered_frames: usize,
    pub target_frames: usize,
    pub dropped_late: u64,
    pub concealed_missing: u64,
    pub delivered_frames: u64,
    pub resync_count: u64,
    /// Rolling loss percentage (0.0–100.0) over the most recent ~2 seconds of audio frames.
    pub recent_loss_pct: f32,
}

/// Fixed-slot ring jitter buffer keyed by wrapping 24-bit `seq_num`.
///
/// Automatically re-syncs if the sender clock drifts ahead/behind or pauses temporarily
/// so packet loss never wedges into a permanent "all frames dropped" state.
#[derive(Debug, Clone)]
pub struct JitterBuffer {
    slots: Vec<Option<Vec<f32>>>,
    slot_seqs: Vec<Option<u32>>,
    frame_samples: usize,
    target_frames: usize,
    next_seq: Option<u32>,
    primed: bool,
    consecutive_late: u32,
    consecutive_missing: u32,
    recent_outcomes: Vec<u8>,
    recent_pos: usize,
    recent_count: usize,
    recent_lost: usize,
    stats: JitterStats,
}

impl JitterBuffer {
    pub fn new(capacity_frames: usize, frame_samples: usize, target_frames: usize) -> Self {
        let cap = capacity_frames.max(8);
        let target = target_frames.clamp(1, cap - 2);
        Self {
            slots: vec![None; cap],
            slot_seqs: vec![None; cap],
            frame_samples,
            target_frames: target,
            next_seq: None,
            primed: false,
            consecutive_late: 0,
            consecutive_missing: 0,
            recent_outcomes: vec![0; RECENT_WINDOW_LEN],
            recent_pos: 0,
            recent_count: 0,
            recent_lost: 0,
            stats: JitterStats {
                target_frames: target,
                ..Default::default()
            },
        }
    }

    fn record_outcome(&mut self, missed: bool) {
        let val = if missed { 1u8 } else { 0u8 };
        if self.recent_count == RECENT_WINDOW_LEN {
            self.recent_lost -= self.recent_outcomes[self.recent_pos] as usize;
        } else {
            self.recent_count += 1;
        }
        self.recent_outcomes[self.recent_pos] = val;
        self.recent_lost += val as usize;
        self.recent_pos = (self.recent_pos + 1) % RECENT_WINDOW_LEN;
        self.stats.recent_loss_pct = if self.recent_count > 0 {
            (self.recent_lost as f32 / self.recent_count as f32) * 100.0
        } else {
            0.0
        };
    }

    /// Push a decoded frame ordered by its 24-bit sequence number.
    pub fn push(&mut self, seq_num: u32, samples: &[f32]) {
        let seq = seq_num & kantair_protocol::MAX_SEQ_NUM;
        if let Some(expected) = self.next_seq {
            let delta = seq_diff(seq, expected);
            if delta < 0 {
                // While priming before playback begins, accept earlier frames within window.
                if !self.primed && (-delta) < self.slots.len() as i32 {
                    self.next_seq = Some(seq);
                    self.consecutive_late = 0;
                } else {
                    self.consecutive_late += 1;
                    if self.consecutive_late >= 4 {
                        // Self-heal when receiver clock drifted ahead of sender sequence numbers.
                        self.clear_slots();
                        self.next_seq = Some(seq);
                        self.primed = false;
                        self.consecutive_late = 0;
                        self.consecutive_missing = 0;
                        self.stats.resync_count += 1;
                    } else {
                        self.stats.dropped_late += 1;
                        self.record_outcome(true);
                        return;
                    }
                }
            } else if delta >= self.slots.len() as i32 {
                // Large jump (reconnect or severe burst): reset gracefully around latest packet.
                self.clear_slots();
                self.next_seq = Some(seq);
                self.primed = false;
                self.consecutive_late = 0;
                self.consecutive_missing = 0;
                self.stats.resync_count += 1;
            } else {
                self.consecutive_late = 0;
            }
        } else {
            self.next_seq = Some(seq);
            self.consecutive_late = 0;
        }

        let idx = (seq as usize) % self.slots.len();
        let mut frame = self.slots[idx]
            .take()
            .unwrap_or_else(|| vec![0.0; self.frame_samples]);
        let copy_len = samples.len().min(self.frame_samples);
        frame[..copy_len].copy_from_slice(&samples[..copy_len]);
        if copy_len < self.frame_samples {
            frame[copy_len..].fill(0.0);
        }
        self.slots[idx] = Some(frame);
        self.slot_seqs[idx] = Some(seq);

        self.refresh_buffered_count();

        // Tight drift guard: keep excess queued frames <= 2 frames (10 ms) above target.
        let max_queued = (self.target_frames + 2).min(self.slots.len() - 1);
        while self.stats.buffered_frames > max_queued {
            if let Some(exp) = self.next_seq {
                let exp_idx = (exp as usize) % self.slots.len();
                self.slot_seqs[exp_idx] = None;
                self.next_seq = Some(exp.wrapping_add(1) & kantair_protocol::MAX_SEQ_NUM);
                self.refresh_buffered_count();
            } else {
                break;
            }
        }

        if !self.primed && self.stats.buffered_frames >= self.target_frames {
            self.primed = true;
        }
    }

    /// Pop the next ordered frame into `out`. Returns `true` if real audio was delivered,
    /// or `false` when still priming / concealing a missing packet (silenced `out`).
    pub fn pop(&mut self, out: &mut [f32]) -> bool {
        let len = out.len().min(self.frame_samples);
        if !self.primed {
            out.fill(0.0);
            return false;
        }

        let seq = match self.next_seq {
            Some(s) => s,
            None => {
                out.fill(0.0);
                return false;
            }
        };

        let idx = (seq as usize) % self.slots.len();
        if self.slot_seqs[idx] == Some(seq) {
            self.slot_seqs[idx] = None;
            self.next_seq = Some(seq.wrapping_add(1) & kantair_protocol::MAX_SEQ_NUM);
            if let Some(frame) = self.slots[idx].as_ref() {
                out[..len].copy_from_slice(&frame[..len]);
                if len < out.len() {
                    out[len..].fill(0.0);
                }
                self.consecutive_missing = 0;
                self.stats.delivered_frames += 1;
                self.record_outcome(false);
                self.refresh_buffered_count();
                return true;
            }
        }

        // Missing packet: check whether a newer packet is already waiting (true drop/gap).
        let has_newer = self
            .slot_seqs
            .iter()
            .flatten()
            .any(|&s| seq_diff(s, seq) > 0);

        out.fill(0.0);
        self.stats.concealed_missing += 1;
        self.record_outcome(true);
        self.consecutive_missing += 1;

        if has_newer {
            // A newer frame is already buffered -> skip the missing slot right away.
            self.next_seq = Some(seq.wrapping_add(1) & kantair_protocol::MAX_SEQ_NUM);
            self.refresh_buffered_count();
        } else if self.consecutive_missing >= 5 {
            // Sender paused or drifted severely: stop advancing and snap to next incoming packet.
            self.clear_slots();
            self.primed = false;
            self.next_seq = None;
            self.consecutive_missing = 0;
            self.stats.resync_count += 1;
        } else if self.consecutive_missing >= 3 {
            self.next_seq = Some(seq.wrapping_add(1) & kantair_protocol::MAX_SEQ_NUM);
            self.refresh_buffered_count();
        }
        // Otherwise hold `next_seq` at `seq` for up to 2 ticks so delayed bursts play cleanly.
        false
    }

    pub fn stats(&self) -> JitterStats {
        self.stats
    }

    /// Dynamically adjust target buffering depth in frames (clamped to buffer capacity).
    pub fn set_target_frames(&mut self, target_frames: usize) {
        let clamped = target_frames.clamp(1, self.slots.len() - 2);
        self.target_frames = clamped;
        self.stats.target_frames = clamped;
        if !self.primed && self.stats.buffered_frames >= self.target_frames {
            self.primed = true;
        }
    }

    fn clear_slots(&mut self) {
        for slot in &mut self.slot_seqs {
            *slot = None;
        }
        self.stats.buffered_frames = 0;
    }

    fn refresh_buffered_count(&mut self) {
        self.stats.buffered_frames = self.slot_seqs.iter().filter(|s| s.is_some()).count();
    }
}

/// Signed modular difference `a - b` in 24-bit sequence space.
#[inline]
fn seq_diff(a: u32, b: u32) -> i32 {
    let raw = a.wrapping_sub(b) & kantair_protocol::MAX_SEQ_NUM;
    if raw >= (1 << 23) {
        raw as i32 - (1 << 24)
    } else {
        raw as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reorders_out_of_order_frames_and_conceals_gap() {
        let mut jb = JitterBuffer::new(8, 4, 2);
        jb.push(11, &[1.0, 1.0, 1.0, 1.0]);
        jb.push(10, &[0.5, 0.5, 0.5, 0.5]);

        let mut out = [0.0f32; 4];
        assert!(jb.pop(&mut out));
        assert_eq!(out, [0.5, 0.5, 0.5, 0.5]);
        assert!(jb.pop(&mut out));
        assert_eq!(out, [1.0, 1.0, 1.0, 1.0]);

        // Frame 12 missing -> concealed
        assert!(!jb.pop(&mut out));
        assert_eq!(out, [0.0, 0.0, 0.0, 0.0]);
        assert_eq!(jb.stats().concealed_missing, 1);

        // Single late frame 9 is dropped
        jb.push(9, &[0.2; 4]);
        assert_eq!(jb.stats().dropped_late, 1);

        // Live target preset update
        jb.set_target_frames(4);
        assert_eq!(jb.stats().target_frames, 4);
    }

    #[test]
    fn handles_android_bursts_without_false_late_drops() {
        let mut jb = JitterBuffer::new(16, 4, 2);
        let mut out = [0.0f32; 4];
        let mut seq = 0u32;

        // Deliver 40 ticks of 2-4 frame bursts with occasional 1-tick arrival delay.
        for tick in 0..40 {
            let burst_due = match tick {
                0 => true,
                4 | 8 | 13 | 17 | 21 | 26 | 30 | 34 | 38 => true,
                _ => false,
            };
            if burst_due {
                for _ in 0..4 {
                    jb.push(seq, &[0.5; 4]);
                    seq += 1;
                }
            }
            let _ = jb.pop(&mut out);
        }

        let stats = jb.stats();
        assert_eq!(stats.dropped_late, 0, "burst jitter should not cause false late drops");
        assert!(
            stats.recent_loss_pct < 10.0,
            "expected low recent loss %, got {}",
            stats.recent_loss_pct
        );
    }

    #[test]
    fn self_heals_after_clock_drift_and_sender_pause() {
        let mut jb = JitterBuffer::new(16, 4, 2);
        let mut out = [0.0f32; 4];

        // Prime and play 100..101
        jb.push(100, &[0.1; 4]);
        jb.push(101, &[0.2; 4]);
        assert!(jb.pop(&mut out));
        assert!(jb.pop(&mut out));

        // Simulate receiver clock running ahead by draining 5 missing ticks (sender paused)
        for _ in 0..5 {
            assert!(!jb.pop(&mut out));
        }
        assert!(jb.stats().resync_count >= 1);

        // Sender resumes at older seq 50 -> buffer snaps cleanly back and delivers
        jb.push(50, &[0.7; 4]);
        jb.push(51, &[0.8; 4]);
        assert!(jb.pop(&mut out));
        assert_eq!(out, [0.7; 4]);
        assert!(jb.pop(&mut out));
        assert_eq!(out, [0.8; 4]);

        // Simulate repeated late frames (clock drifted ahead of sender sequence)
        jb.push(60, &[0.9; 4]);
        assert!(!jb.pop(&mut out)); // sees newer frame 60, advances past 52
        jb.push(40, &[0.3; 4]);
        jb.push(41, &[0.4; 4]);
        jb.push(42, &[0.5; 4]);
        jb.push(43, &[0.6; 4]); // 4th consecutive late triggers self-heal resync
        jb.push(44, &[0.95; 4]);
        assert!(jb.pop(&mut out));
        assert_eq!(out, [0.6; 4]);
    }
}
