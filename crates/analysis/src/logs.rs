//! A program's terminal output as lines with times, for lining it up with
//! the requests it made.

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::run::LogChunk;

/// One line of output: when it began, its text without escape codes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LogLine {
    pub time: DateTime<Utc>,
    pub text: String,
}

/// Removes ANSI escape sequences (CSI, OSC, and two-byte escapes).
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('[') => {
                // CSI: parameters and intermediates, then a final byte @..~
                for d in it.by_ref() {
                    if ('@'..='~').contains(&d) {
                        break;
                    }
                }
            }
            Some(']') => {
                // OSC: until BEL or ESC \
                while let Some(d) = it.next() {
                    if d == '\u{7}' {
                        break;
                    }
                    if d == '\u{1b}' && it.peek() == Some(&'\\') {
                        it.next();
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Splits output chunks into lines. A line's time is when its first
/// character arrived; a carriage return without a newline starts the line
/// over (progress bars keep their last state); empty lines are dropped.
pub fn lines(chunks: &[LogChunk]) -> Vec<LogLine> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut started: Option<DateTime<Utc>> = None;
    let mut push = |text: &mut String, started: &mut Option<DateTime<Utc>>| {
        let t = strip_ansi(text);
        let t = t.trim_end();
        if let (false, Some(time)) = (t.trim().is_empty(), *started) {
            out.push(LogLine {
                time,
                text: t.to_string(),
            });
        }
        text.clear();
        *started = None;
    };
    for chunk in chunks {
        let mut rest = chunk.text.as_str();
        while !rest.is_empty() {
            match rest.find(['\n', '\r']) {
                Some(i) => {
                    if i > 0 && started.is_none() {
                        started = Some(chunk.time);
                    }
                    current.push_str(&rest[..i]);
                    let sep = rest.as_bytes()[i];
                    let crlf = sep == b'\r' && rest.as_bytes().get(i + 1) == Some(&b'\n');
                    if sep == b'\n' || crlf {
                        push(&mut current, &mut started);
                        rest = &rest[i + if crlf { 2 } else { 1 }..];
                    } else {
                        // a lone CR: the line is drawn again from its start
                        current.clear();
                        rest = &rest[i + 1..];
                    }
                }
                None => {
                    if started.is_none() {
                        started = Some(chunk.time);
                    }
                    current.push_str(rest);
                    rest = "";
                }
            }
        }
    }
    push(&mut current, &mut started);
    out
}

/// Decodes UTF-8 arriving in pieces: a character split across two reads
/// waits for its end.
#[derive(Default)]
pub struct Utf8Stream {
    pending: Vec<u8>,
}

impl Utf8Stream {
    pub fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        let mut out = String::new();
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(s) => {
                    out.push_str(s);
                    self.pending.clear();
                    return out;
                }
                Err(e) => {
                    let good = e.valid_up_to();
                    out.push_str(std::str::from_utf8(&self.pending[..good]).expect("valid prefix"));
                    match e.error_len() {
                        // an incomplete character at the end: keep it for the next read
                        None => {
                            self.pending.drain(..good);
                            return out;
                        }
                        Some(bad) => {
                            out.push('\u{fffd}');
                            self.pending.drain(..good + bad);
                        }
                    }
                }
            }
        }
    }
}

/// Of a program's output, kept from its start and to its end: past both,
/// the middle is left out and said.
const HEAD: usize = 1 << 20;
const TAIL: usize = 1 << 20;

/// A program's output into its run as it comes, by the line, what reads
/// like a secret masked first ([`reqlog::secrets`]).
pub struct Keeper {
    writer: std::sync::Arc<crate::run::RunWriter>,
    /// Its pipes, each decoded and masked by itself.
    from: Vec<From>,
    head: usize,
    tail: std::collections::VecDeque<LogChunk>,
    held: usize,
    left_out: usize,
}

#[derive(Default)]
struct From {
    text: Utf8Stream,
    lines: reqlog::secrets::Stream,
    /// When what is held for its line's end began to come.
    since: Option<DateTime<Utc>>,
}

impl Keeper {
    /// Of a program heard through `pipes` pipes.
    pub fn new(writer: std::sync::Arc<crate::run::RunWriter>, pipes: usize) -> Self {
        Keeper {
            writer,
            from: (0..pipes).map(|_| From::default()).collect(),
            head: 0,
            tail: Default::default(),
            held: 0,
            left_out: 0,
        }
    }

    pub fn hears(&mut self, pipe: usize, bytes: &[u8]) {
        let text = self.from[pipe].text.push(bytes);
        self.reads(pipe, &text);
    }

    /// [`Keeper::hears`] of text decoded already.
    pub fn reads(&mut self, pipe: usize, text: &str) {
        if text.is_empty() {
            return;
        }
        let from = &mut self.from[pipe];
        let time = *from.since.get_or_insert_with(Utc::now);
        let whole = from.lines.push(text);
        if !whole.is_empty() {
            from.since = (!text.ends_with(['\n', '\r'])).then(Utc::now);
            self.keep(LogChunk { time, text: whole });
        }
    }

    fn keep(&mut self, c: LogChunk) {
        if self.head < HEAD {
            self.head += c.text.len();
            self.writer.write_chunk(c);
            return;
        }
        self.held += c.text.len();
        self.tail.push_back(c);
        while self.held > TAIL
            && let Some(old) = self.tail.pop_front()
        {
            self.held -= old.text.len();
            self.left_out += old.text.len();
        }
    }

    /// What was held, written: the program's output is over.
    pub fn end(&mut self) {
        for i in 0..self.from.len() {
            let last = self.from[i].lines.end();
            if !last.is_empty() {
                let time = self.from[i].since.take().unwrap_or_else(Utc::now);
                self.keep(LogChunk { time, text: last });
            }
        }
        if self.left_out > 0
            && let Some(next) = self.tail.front()
        {
            let text = format!(
                "sonde: {} of output left out here\n",
                sonde_fmt::bytes(self.left_out as u64)
            );
            self.writer.write_chunk(LogChunk {
                time: next.time,
                text,
            });
            self.left_out = 0;
        }
        for c in std::mem::take(&mut self.tail) {
            self.writer.write_chunk(c);
        }
        self.held = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(ms: i64, text: &str) -> LogChunk {
        LogChunk {
            time: DateTime::from_timestamp_millis(1_700_000_000_000 + ms).unwrap(),
            text: text.into(),
        }
    }

    #[test]
    fn splits_strips_and_times() {
        let ls = lines(&[
            chunk(0, "\u{1b}[32mwriting\u{1b}[0m batch 1\r\nwrit"),
            chunk(10, "ing batch 2\r\n"),
            chunk(20, "progress 10%\rprogress 100%\n\n"),
            chunk(30, "\u{1b}]0;title\u{7}done"),
        ]);
        let texts: Vec<&str> = ls.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "writing batch 1",
                "writing batch 2",
                "progress 100%",
                "done"
            ]
        );
        assert_eq!(
            ls[1].time,
            chunk(0, "").time,
            "a line starts when its first character came"
        );
        assert_eq!(ls[2].time, chunk(20, "").time);
        assert_eq!(ls[3].time, chunk(30, "").time);
    }
}
