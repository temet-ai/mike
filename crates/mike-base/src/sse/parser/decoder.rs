//! Reads server-sent events out of the bytes of a stream, as the HTML standard's
//! "event stream interpretation" says: <https://html.spec.whatwg.org/multipage/server-sent-events.html>.

const BYTE_ORDER_MARK: &[u8] = b"\xEF\xBB\xBF";

#[derive(Debug, PartialEq, Eq)]
pub struct SseEvent {
    pub event: String,
    pub data: String,
}

/// Takes a stream's bytes in chunks cut anywhere, also inside a character or a line end.
/// An event that has no blank line after it when the stream ends is dropped.
#[derive(Default)]
pub struct SseDecoder {
    /// The part of the current line that has arrived.
    line: Vec<u8>,
    first_line_read: bool,
    /// The last chunk ended in a carriage return, so a line feed that comes next belongs to it.
    after_carriage_return: bool,
    event: String,
    data: String,
}

impl SseDecoder {
    /// The events that `chunk` completes, in order.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        let mut events = Vec::new();
        if chunk.is_empty() {
            return events;
        }
        let mut rest = chunk;
        if std::mem::take(&mut self.after_carriage_return) {
            rest = rest.strip_prefix(b"\n").unwrap_or(rest);
        }
        while let Some(end) = rest.iter().position(|byte| matches!(byte, b'\n' | b'\r')) {
            let (line, ending) = rest.split_at(end);
            self.line.extend_from_slice(line);
            events.extend(self.end_line());
            rest = if ending == b"\r" {
                self.after_carriage_return = true;
                &[]
            } else {
                ending.strip_prefix(b"\r\n").unwrap_or(&ending[1..])
            };
        }
        self.line.extend_from_slice(rest);
        events
    }

    fn end_line(&mut self) -> Option<SseEvent> {
        let mut bytes = std::mem::take(&mut self.line);
        let mut line = bytes.as_slice();
        if !std::mem::replace(&mut self.first_line_read, true) {
            line = line.strip_prefix(BYTE_ORDER_MARK).unwrap_or(line);
        }
        let event = if line.is_empty() {
            self.dispatch()
        } else {
            self.read_field(&String::from_utf8_lossy(line));
            None
        };
        // Keep the buffer for the next line.
        bytes.clear();
        self.line = bytes;
        event
    }

    /// `id` and `retry` serve reconnecting, which mike never does; a comment's name is empty.
    fn read_field(&mut self, line: &str) {
        let (name, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match name {
            "event" => value.clone_into(&mut self.event),
            "data" => {
                self.data.push_str(value);
                self.data.push('\n');
            }
            _ => {}
        }
    }

    fn dispatch(&mut self) -> Option<SseEvent> {
        let mut event = std::mem::take(&mut self.event);
        let mut data = std::mem::take(&mut self.data);
        // Every data line ends in a line feed, and the last one is not part of the data.
        data.pop()?;
        if event.is_empty() {
            "message".clone_into(&mut event);
        }
        Some(SseEvent { event, data })
    }
}

#[cfg(test)]
#[path = "decoder_tests.rs"]
mod tests;
