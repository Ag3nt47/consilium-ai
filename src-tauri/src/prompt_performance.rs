//! The same five prompt builds already used for the latency measurement.
//! Buffer capacity measures memory held by the result, independently of other
//! tasks running in this process. It excludes temporary allocations.

use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

type Prompt = (String, String);
const TRIALS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Performance {
    pub median_us: u64,
    pub builds_per_second: Option<f64>,
    pub buffer_bytes: usize,
}

fn summarize(mut times: [Duration; TRIALS], buffer_bytes: usize) -> Performance {
    times.sort_unstable();
    let seconds = times.iter().sum::<Duration>().as_secs_f64();
    Performance {
        median_us: times[TRIALS / 2].as_micros() as u64,
        builds_per_second: (seconds > 0.0).then_some(TRIALS as f64 / seconds),
        buffer_bytes,
    }
}

pub(super) fn sample(mut build: impl FnMut() -> Prompt) -> (Prompt, Performance) {
    let mut times = [Duration::ZERO; TRIALS];
    let mut prompt = Prompt::default();
    let mut bytes = 0;
    for elapsed in &mut times {
        let started = Instant::now();
        prompt = build();
        *elapsed = started.elapsed();
        bytes = bytes.max(prompt.0.capacity() + prompt.1.capacity());
    }
    (prompt, summarize(times, bytes))
}

impl Performance {
    pub(super) fn changes(self, previous: Self) -> Vec<String> {
        let mut warnings = Vec::new();
        // A single interrupted trial can hurt the rate. Require both signals
        // before warning, with an absolute floor for very short timings.
        if let (Some(now), Some(was)) = (self.builds_per_second, previous.builds_per_second) {
            if self.median_us.saturating_sub(previous.median_us) > 250
                && self.median_us as f64 > previous.median_us as f64 * 1.25
                && now < was * 0.8
            {
                warnings.push(format!(
                    "The 600-message prompt took {} µs instead of {} µs ({now:.1} builds/s, previously {was:.1}). Try again when the computer is quiet.",
                    self.median_us, previous.median_us
                ));
            }
        }
        if self.buffer_bytes.saturating_sub(previous.buffer_bytes) > 1024
            && self.buffer_bytes as f64 > previous.buffer_bytes as f64 * 1.10
        {
            warnings.push(format!(
                "The 600-message prompt buffers reserved {} bytes, previously {}.",
                self.buffer_bytes, previous.buffer_bytes
            ));
        }
        warnings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timings_include_all_five_builds_and_handle_a_clock_with_no_progress() {
        let result = summarize([5, 1, 1, 1, 2].map(Duration::from_millis), 42);
        assert_eq!(result.median_us, 1_000);
        assert_eq!(result.builds_per_second, Some(500.0));
        assert_eq!(summarize([Duration::ZERO; TRIALS], 42).builds_per_second, None);
    }

    #[test]
    fn peak_reservation_includes_unused_space_and_both_strings() {
        let mut attempts = 0;
        let (last, result) = sample(|| {
            attempts += 1;
            let mut instructions = String::with_capacity(if attempts == 2 { 256 } else { 10 });
            instructions.push_str("hello");
            (instructions, String::with_capacity(40))
        });
        assert_eq!(attempts, 5);
        assert_eq!(last.0, "hello");
        assert_eq!(result.buffer_bytes, 296);
    }

    #[test]
    fn only_sustained_slowdowns_and_material_memory_growth_raise_warnings() {
        let base = summarize([Duration::from_millis(4); TRIALS], 20_000);
        let interrupted = summarize([4, 4, 40, 4, 4].map(Duration::from_millis), 22_000);
        assert!(interrupted.changes(base).is_empty());
        assert!(summarize([Duration::from_millis(5); TRIALS], 20_000).changes(base).is_empty());
        let slow = summarize([Duration::from_millis(6); TRIALS], 24_000);
        assert_eq!(slow.changes(base).len(), 2);
        assert!(base.changes(slow).is_empty());
    }
}
