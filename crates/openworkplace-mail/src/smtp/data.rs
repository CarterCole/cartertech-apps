//! The body of `DATA`. Only `<CRLF>.<CRLF>` ends it; a bare CR or LF never ends a line,
//! and makes the whole message refused once the real end has been read (`mail.md` D13,
//! SMTP smuggling).

use zeroize::Zeroizing;

/// The longest line tolerated, without its CRLF.
const MAX_LINE: usize = 65_536;

/// Why a complete message is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    BareNewline,
    Nul,
    LineTooLong,
    TooLarge,
}

/// Reads dot-stuffed lines into a message.
pub(crate) struct Decoder {
    max: usize,
    message: Zeroizing<Vec<u8>>,
    line: Zeroizing<Vec<u8>>,
    /// The current line passed the limit and is being dropped.
    overlong: bool,
    /// The previous octet was a CR.
    cr: bool,
    fault: Option<Fault>,
}

impl Decoder {
    pub fn new(max: usize) -> Self {
        Decoder {
            max,
            message: Zeroizing::new(Vec::new()),
            line: Zeroizing::new(Vec::new()),
            overlong: false,
            cr: false,
            fault: None,
        }
    }

    fn fail(&mut self, fault: Fault) {
        // A bare newline closes the connection, so it outranks every other fault.
        if self.fault.is_none() || fault == Fault::BareNewline {
            self.fault = Some(fault);
        }
        self.message = Zeroizing::new(Vec::new());
    }

    /// Append without leaving unwiped copies behind when the buffer grows.
    fn grow(buffer: &mut Zeroizing<Vec<u8>>, data: &[u8]) {
        let needed = buffer.len() + data.len();
        if needed > buffer.capacity() {
            let mut bigger = Zeroizing::new(Vec::with_capacity(needed.max(buffer.capacity() * 2)));
            bigger.extend_from_slice(buffer);
            *buffer = bigger;
        }
        buffer.extend_from_slice(data);
    }

    /// A line has ended with CRLF. True if it was the terminator.
    fn end_line(&mut self) -> bool {
        let overlong = std::mem::take(&mut self.overlong);
        let line = std::mem::take(&mut self.line);
        if overlong {
            return false;
        }
        if line.as_slice() == b"." {
            return true;
        }
        let content = line.strip_prefix(b".").unwrap_or(&line);
        if self.fault.is_none() {
            if self.message.len() + content.len() + 2 > self.max {
                self.fail(Fault::TooLarge);
            } else {
                Self::grow(&mut self.message, content);
                Self::grow(&mut self.message, b"\r\n");
            }
        }
        self.line = line;
        self.line.clear();
        false
    }

    /// Take input. Returns how much of it belonged to the message if the terminator was
    /// in it, else `None` after consuming all of it.
    pub fn push(&mut self, input: &[u8]) -> Option<usize> {
        for (i, &b) in input.iter().enumerate() {
            if self.cr {
                self.cr = false;
                if b == b'\n' {
                    if self.end_line() {
                        return Some(i + 1);
                    }
                    continue;
                }
                self.fail(Fault::BareNewline);
                self.keep(b'\r');
            }
            match b {
                b'\r' => self.cr = true,
                b'\n' => {
                    self.fail(Fault::BareNewline);
                    self.keep(b);
                }
                0 => {
                    self.fail(Fault::Nul);
                    self.keep(b);
                }
                _ => self.keep(b),
            }
        }
        None
    }

    fn keep(&mut self, b: u8) {
        if self.overlong {
            return;
        }
        if self.line.len() >= MAX_LINE {
            self.overlong = true;
            self.line.clear();
            self.fail(Fault::LineTooLong);
        } else if self.line.len() == self.line.capacity() {
            Self::grow(&mut self.line, &[b]);
        } else {
            self.line.push(b);
        }
    }

    pub fn finish(self) -> Result<Zeroizing<Vec<u8>>, Fault> {
        match self.fault {
            Some(fault) => Err(fault),
            None => Ok(self.message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feed `input` in pieces of `step`; the result and the octets left over.
    fn decode(input: &[u8], max: usize, step: usize) -> Option<(Result<Vec<u8>, Fault>, usize)> {
        let mut d = Decoder::new(max);
        let mut at = 0;
        for piece in input.chunks(step) {
            if let Some(used) = d.push(piece) {
                return Some((d.finish().map(|m| m.to_vec()), input.len() - at - used));
            }
            at += piece.len();
        }
        None
    }

    #[test]
    fn unstuffs_and_stops_at_the_terminator_however_it_is_split() {
        let input = b"A: b\r\n\r\n..dot\r\n.x\r\ntext\r\n.\r\nQUIT\r\n";
        for step in 1..=input.len() {
            let (got, left) = decode(input, 1000, step).unwrap();
            assert_eq!(got.unwrap(), b"A: b\r\n\r\n.dot\r\nx\r\ntext\r\n");
            assert_eq!(left, 6, "step {step}");
        }
        assert_eq!(decode(b".\r\n", 10, 1).unwrap().0.unwrap(), b"");
    }

    #[test]
    fn smuggling_sequences_do_not_end_the_message() {
        for fake in [
            &b"\n.\n"[..],
            b"\n.\r\n",
            b"\r\n.\n",
            b"\r.\r",
            b"\r\n.\r",
            b"\r.\r\n",
            b"\r\n\0.\r\n",
            b"\n.\r",
        ] {
            let input = [&b"A: b\r\n\r\nx"[..], fake, b"MAIL FROM:<e@x.example>\r\n"].concat();
            for step in [1, 3, input.len()] {
                assert_eq!(decode(&input, 1000, step), None, "{fake:?}");
                let ended = [&input[..], b"\r\n.\r\n"].concat();
                let (got, left) = decode(&ended, 1000, step).unwrap();
                assert!(
                    matches!(got, Err(Fault::BareNewline | Fault::Nul)),
                    "{fake:?}"
                );
                assert_eq!(left, 0);
            }
        }
    }

    #[test]
    fn limits_are_applied_at_the_end() {
        let input = b"0123456789\r\n0123456789\r\n.\r\n";
        assert_eq!(decode(input, 23, 4).unwrap().0, Err(Fault::TooLarge));
        assert!(decode(input, 24, 4).unwrap().0.is_ok());
        let long = [&vec![b'a'; MAX_LINE + 1][..], b"\r\n.\r\n"].concat();
        assert_eq!(
            decode(&long, 1 << 20, 4096).unwrap().0,
            Err(Fault::LineTooLong)
        );
        let fits = [&vec![b'a'; MAX_LINE][..], b"\r\n.\r\n"].concat();
        assert!(decode(&fits, 1 << 20, 4096).unwrap().0.is_ok());
        // A dropped overlong line that ends in "." is not the terminator.
        let mut sly = vec![b'a'; MAX_LINE + 10];
        sly.extend_from_slice(b".\r\n");
        assert_eq!(decode(&sly, 1 << 20, 7), None);
    }
}
