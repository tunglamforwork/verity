//! Decoding streamed output and keeping a bounded copy of it.

use std::collections::VecDeque;

/// Decodes a byte stream as UTF-8 chunk by chunk. A character split across
/// two reads is held back until it is complete; invalid bytes become U+FFFD.
#[derive(Debug, Default)]
pub(crate) struct Utf8Stream {
    pending: Vec<u8>,
}

impl Utf8Stream {
    pub(crate) fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        let mut out = String::new();
        let mut rest: &[u8] = &self.pending;
        loop {
            match std::str::from_utf8(rest) {
                Ok(text) => {
                    out.push_str(text);
                    rest = &[];
                    break;
                }
                Err(err) => {
                    let (valid, after) = rest.split_at(err.valid_up_to());
                    // `valid_up_to` marks a valid prefix by definition.
                    out.push_str(std::str::from_utf8(valid).unwrap_or_default());
                    match err.error_len() {
                        Some(bad) => {
                            out.push(char::REPLACEMENT_CHARACTER);
                            rest = &after[bad..];
                        }
                        // An incomplete character at the end: wait for more.
                        None => {
                            rest = after;
                            break;
                        }
                    }
                }
            }
        }
        self.pending = rest.to_vec();
        out
    }

    /// Whatever is still held back, at end of stream.
    pub(crate) fn finish(&mut self) -> String {
        let text = String::from_utf8_lossy(&self.pending).into_owned();
        self.pending.clear();
        text
    }
}

/// The output Verity keeps from one stream: the first and last bytes, up to
/// a limit, with everything in between counted but dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetainedOutput {
    /// Lossy UTF-8. When `truncated`, a marker line stands where bytes were
    /// dropped.
    pub text: String,
    /// Every byte the stream produced, kept or not.
    pub total_bytes: u64,
    pub truncated: bool,
}

#[derive(Debug)]
pub(crate) struct Retainer {
    head: Vec<u8>,
    tail: VecDeque<u8>,
    head_cap: usize,
    tail_cap: usize,
    total: u64,
}

impl Retainer {
    pub(crate) fn new(limit: usize) -> Self {
        let head_cap = limit / 2;
        Self {
            head: Vec::new(),
            tail: VecDeque::new(),
            head_cap,
            tail_cap: limit - head_cap,
            total: 0,
        }
    }

    pub(crate) fn push(&mut self, mut bytes: &[u8]) {
        self.total += bytes.len() as u64;
        let room = self.head_cap - self.head.len();
        if room > 0 {
            let take = room.min(bytes.len());
            self.head.extend_from_slice(&bytes[..take]);
            bytes = &bytes[take..];
        }
        if self.tail_cap == 0 || bytes.is_empty() {
            return;
        }
        if bytes.len() >= self.tail_cap {
            self.tail.clear();
            self.tail.extend(&bytes[bytes.len() - self.tail_cap..]);
            return;
        }
        let overflow = (self.tail.len() + bytes.len()).saturating_sub(self.tail_cap);
        self.tail.drain(..overflow);
        self.tail.extend(bytes);
    }

    pub(crate) fn finish(self) -> RetainedOutput {
        let kept = (self.head.len() + self.tail.len()) as u64;
        let dropped = self.total - kept;
        let mut text = String::from_utf8_lossy(&self.head).into_owned();
        if dropped > 0 {
            if !text.ends_with('\n') && !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&format!(
                "[… {dropped} bytes of output omitted by Verity …]\n"
            ));
        }
        let tail: Vec<u8> = self.tail.into_iter().collect();
        text.push_str(&String::from_utf8_lossy(&tail));
        RetainedOutput {
            text,
            total_bytes: self.total,
            truncated: dropped > 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_characters_are_joined_and_bad_bytes_replaced() {
        let mut s = Utf8Stream::default();
        let e = "é".as_bytes();
        assert_eq!(s.push(&[b'a', e[0]]), "a");
        assert_eq!(s.push(&[e[1], b'b']), "éb");
        assert_eq!(s.push(b"\xff\xfeok"), "\u{FFFD}\u{FFFD}ok");
        assert_eq!(s.push(&e[..1]), "");
        assert_eq!(s.finish(), "\u{FFFD}");
    }

    #[test]
    fn small_output_is_kept_whole() {
        let mut r = Retainer::new(100);
        r.push(b"hello ");
        r.push(b"world");
        let out = r.finish();
        assert_eq!(out.text, "hello world");
        assert_eq!(out.total_bytes, 11);
        assert!(!out.truncated);
    }

    #[test]
    fn large_output_keeps_head_and_tail_with_a_marker() {
        let mut r = Retainer::new(10);
        for chunk in [&b"abc"[..], b"defgh", b"ijklmnop", b"qrstuvwxyz"] {
            r.push(chunk);
        }
        let out = r.finish();
        assert!(out.truncated);
        assert_eq!(out.total_bytes, 26);
        assert!(out.text.starts_with("abcde\n"), "{}", out.text);
        assert!(out.text.contains("16 bytes of output omitted"));
        assert!(out.text.ends_with("vwxyz"), "{}", out.text);
    }

    #[test]
    fn one_huge_chunk_is_bounded() {
        let mut r = Retainer::new(8);
        r.push(&vec![b'x'; 1_000_000]);
        let out = r.finish();
        assert!(out.text.len() < 100);
        assert_eq!(out.total_bytes, 1_000_000);
    }
}
