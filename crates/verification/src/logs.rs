//! Batching live output so a noisy build cannot flood the UI.
//!
//! Chunks are merged per check and stream and handed out in batches (the
//! caller flushes on a timer, or early when a batch grows large). Each
//! check streams at most a fixed number of bytes live; past that, one
//! marker line says so and the rest is dropped from the live view. The
//! check's retained output, saved when it finishes, is unaffected.

use std::collections::HashMap;

use uuid::Uuid;
use verity_process_runner::Stream;

/// Live bytes per check before streaming pauses.
pub const DEFAULT_LIVE_LIMIT: usize = 2 * 1024 * 1024;
/// A batch this large is worth flushing before the timer.
pub const DEFAULT_BATCH_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogChunk {
    pub check_id: Uuid,
    pub stream: Stream,
    pub text: String,
}

#[derive(Debug)]
pub struct LogBatcher {
    pending: Vec<LogChunk>,
    pending_bytes: usize,
    sent: HashMap<Uuid, usize>,
    live_limit: usize,
    batch_bytes: usize,
}

impl Default for LogBatcher {
    fn default() -> Self {
        Self::new(DEFAULT_LIVE_LIMIT, DEFAULT_BATCH_BYTES)
    }
}

impl LogBatcher {
    pub fn new(live_limit: usize, batch_bytes: usize) -> Self {
        Self {
            pending: Vec::new(),
            pending_bytes: 0,
            sent: HashMap::new(),
            live_limit,
            batch_bytes,
        }
    }

    /// Add a chunk. Returns `true` when the batch should be flushed now.
    pub fn push(&mut self, check_id: Uuid, stream: Stream, text: &str) -> bool {
        let sent = self.sent.entry(check_id).or_default();
        if *sent >= self.live_limit {
            return false;
        }
        let room = self.live_limit - *sent;
        let mut text = text;
        let mut paused = false;
        if text.len() > room {
            let mut cut = room;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text = &text[..cut];
            paused = true;
        }
        *sent += text.len();
        self.append(check_id, stream, text);
        if paused {
            *self.sent.get_mut(&check_id).expect("entry exists") = self.live_limit;
            let marker = format!(
                "\n[live output paused after {} KiB; the saved output appears when the check finishes]\n",
                self.live_limit / 1024
            );
            self.append(check_id, stream, &marker);
        }
        self.pending_bytes >= self.batch_bytes
    }

    fn append(&mut self, check_id: Uuid, stream: Stream, text: &str) {
        if text.is_empty() {
            return;
        }
        self.pending_bytes += text.len();
        match self.pending.last_mut() {
            Some(last) if last.check_id == check_id && last.stream == stream => {
                last.text.push_str(text);
            }
            _ => self.pending.push(LogChunk {
                check_id,
                stream,
                text: text.to_owned(),
            }),
        }
    }

    /// Everything pending, in arrival order.
    pub fn take(&mut self) -> Vec<LogChunk> {
        self.pending_bytes = 0;
        std::mem::take(&mut self.pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consecutive_chunks_merge_per_check_and_stream() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let mut l = LogBatcher::default();
        l.push(a, Stream::Stdout, "one ");
        l.push(a, Stream::Stdout, "two");
        l.push(a, Stream::Stderr, "err");
        l.push(b, Stream::Stdout, "b");
        let batch = l.take();
        assert_eq!(batch.len(), 3);
        assert_eq!(batch[0].text, "one two");
        assert_eq!(batch[1].stream, Stream::Stderr);
        assert!(l.take().is_empty());
    }

    #[test]
    fn a_large_batch_asks_to_be_flushed() {
        let id = Uuid::new_v4();
        let mut l = LogBatcher::new(1_000_000, 10);
        assert!(!l.push(id, Stream::Stdout, "12345"));
        assert!(l.push(id, Stream::Stdout, "67890"));
        l.take();
        assert!(!l.push(id, Stream::Stdout, "x"), "counter resets on take");
    }

    #[test]
    fn a_noisy_check_is_capped_with_one_marker() {
        let (noisy, quiet) = (Uuid::new_v4(), Uuid::new_v4());
        let mut l = LogBatcher::new(10, 1_000_000);
        l.push(noisy, Stream::Stdout, "aaaaaaaé"); // 9 bytes
        l.push(noisy, Stream::Stdout, "bbbbbbbbbbbb");
        l.push(noisy, Stream::Stdout, "cccc");
        l.push(quiet, Stream::Stdout, "quiet");
        let batch = l.take();
        let noisy_text: String = batch
            .iter()
            .filter(|c| c.check_id == noisy)
            .map(|c| c.text.as_str())
            .collect();
        assert!(noisy_text.starts_with("aaaaaaaéb\n[live output paused"));
        assert_eq!(noisy_text.matches("paused").count(), 1);
        assert!(!noisy_text.contains("cccc"));
        assert!(
            batch
                .iter()
                .any(|c| c.check_id == quiet && c.text == "quiet")
        );
    }

    #[test]
    fn the_cap_never_splits_a_character() {
        let id = Uuid::new_v4();
        let mut l = LogBatcher::new(2, 1_000_000);
        l.push(id, Stream::Stdout, "aé"); // 'é' straddles the limit
        let text = &l.take()[0].text;
        assert!(text.starts_with("a\n[live output paused"), "{text:?}");
    }
}
