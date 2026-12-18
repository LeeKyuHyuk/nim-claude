use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub const LOG_BUFFER_CAPACITY: usize = 1000;

/// Per-line character cap so the buffer's worst-case memory stays bounded
/// (1000 lines × 4 000 chars ≈ 4 MB even with pathological log messages).
pub const MAX_LOG_LINE_CHARS: usize = 4_000;

/// Bounded in-memory ring of formatted log lines shared with the GUI.
pub struct LogBuffer {
    lines: Mutex<VecDeque<String>>,
    capacity: usize,
    dropped: AtomicU64,
}

impl LogBuffer {
    pub fn new(capacity: usize) -> Self {
        Self {
            lines: Mutex::new(VecDeque::with_capacity(capacity)),
            capacity,
            dropped: AtomicU64::new(0),
        }
    }

    pub fn push(&self, line: String) {
        let line = truncate_line(line);
        let mut lines = match self.lines.lock() {
            Ok(lines) => lines,
            Err(poisoned) => poisoned.into_inner(),
        };
        while lines.len() >= self.capacity {
            lines.pop_front();
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        lines.push_back(line);
    }

    /// Snapshot of the newest `max` lines, oldest first.
    pub fn snapshot(&self, max: usize) -> Vec<String> {
        let lines = match self.lines.lock() {
            Ok(lines) => lines,
            Err(poisoned) => poisoned.into_inner(),
        };
        let start = lines.len().saturating_sub(max);
        lines.iter().skip(start).cloned().collect()
    }

    pub fn dropped_count(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

/// Cap a log line's length so one huge record cannot inflate memory.
fn truncate_line(line: String) -> String {
    if line.chars().count() <= MAX_LOG_LINE_CHARS {
        return line;
    }
    let mut truncated: String = line.chars().take(MAX_LOG_LINE_CHARS).collect();
    truncated.push_str(" …(truncated)");
    truncated
}

/// `log` implementation that forwards every record into a shared [`LogBuffer`].
struct BufferLogger {
    buffer: Arc<LogBuffer>,
}

impl log::Log for BufferLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!(
            "{} [{:<5}] {}: {}",
            timestamp(),
            record.level(),
            record.target(),
            record.args(),
        );
        eprintln!("{line}");
        self.buffer.push(line);
    }

    fn flush(&self) {}
}

fn timestamp() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let seconds = now.as_secs();
    let millis = now.subsec_millis();
    // Simple UTC clock formatting without pulling a time crate.
    let days = seconds / 86_400;
    let time = seconds % 86_400;
    let (year, month, day) = civil_from_days(days as i64);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}.{millis:03}",
        time / 3600,
        (time % 3600) / 60,
        time % 60,
    )
}

/// Howard Hinnant's `civil_from_days` algorithm: days since the Unix epoch to
/// a proleptic Gregorian (year, month, day).
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if month <= 2 { year + 1 } else { year };
    (year, month, day)
}

/// Install the buffer logger as the process-wide `log` implementation.
pub fn init(buffer: Arc<LogBuffer>) -> Result<(), log::SetLoggerError> {
    log::set_boxed_logger(Box::new(BufferLogger { buffer }))?;
    log::set_max_level(log::LevelFilter::Info);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_returns_newest_lines_oldest_first() {
        let buffer = LogBuffer::new(3);
        buffer.push("one".to_string());
        buffer.push("two".to_string());
        buffer.push("three".to_string());
        buffer.push("four".to_string());

        assert_eq!(buffer.snapshot(10), vec!["two", "three", "four"]);
        assert_eq!(buffer.snapshot(2), vec!["three", "four"]);
        assert_eq!(buffer.dropped_count(), 1);
    }

    #[test]
    fn empty_buffer_snapshots_to_nothing() {
        let buffer = LogBuffer::new(4);
        assert!(buffer.snapshot(10).is_empty());
    }

    #[test]
    fn long_lines_are_truncated_to_the_cap() {
        let buffer = LogBuffer::new(2);
        let long = "x".repeat(MAX_LOG_LINE_CHARS + 500);
        buffer.push(long);

        let lines = buffer.snapshot(2);
        assert_eq!(lines.len(), 1);
        assert_eq!(
            lines[0].chars().count(),
            MAX_LOG_LINE_CHARS + " …(truncated)".chars().count()
        );
        assert!(lines[0].ends_with("…(truncated)"));
    }

    #[test]
    fn short_lines_pass_through_untouched() {
        let buffer = LogBuffer::new(2);
        buffer.push("short".to_string());

        assert_eq!(buffer.snapshot(2), vec!["short"]);
    }

    #[test]
    fn civil_from_days_maps_known_epoch_days() {
        // 1970-01-01 is day 0.
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        // 2000-03-01 is day 11017 (leap-year boundary sanity check).
        assert_eq!(civil_from_days(11_017), (2000, 3, 1));
        // 2024-02-29 leap day.
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
    }
}
