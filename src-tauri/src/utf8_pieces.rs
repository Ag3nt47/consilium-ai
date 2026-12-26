//! Text that arrives in pieces, decoded without damaging a letter that two of them share.

/// One stream. Bytes that are not text at all become the usual replacement sign.
#[derive(Default)]
pub(crate) struct Decoder {
    /// The start of a letter whose other bytes have not arrived; three bytes at most.
    held: Vec<u8>,
}

impl Decoder {
    pub fn decode(&mut self, piece: &[u8]) -> String {
        let mut bytes = std::mem::take(&mut self.held);
        bytes.extend_from_slice(piece);
        let mut text = String::with_capacity(bytes.len());
        let mut parts = bytes.utf8_chunks().peekable();
        while let Some(part) = parts.next() {
            text.push_str(part.valid());
            if part.invalid().is_empty() {
                continue;
            }
            let unfinished = std::str::from_utf8(part.invalid()).is_err_and(|error| error.error_len().is_none());
            if unfinished && parts.peek().is_none() {
                self.held = part.invalid().to_vec();
            } else {
                text.push(char::REPLACEMENT_CHARACTER);
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::Decoder;

    #[test]
    fn a_letter_cut_anywhere_is_whole_again() {
        let whole = "rm -r \"Größe 🙂\"\n";
        for cut in 0..=whole.len() {
            let mut decoder = Decoder::default();
            let (first, second) = whole.as_bytes().split_at(cut);
            assert_eq!(decoder.decode(first) + &decoder.decode(second), whole, "cut at {cut}");
        }
        let mut decoder = Decoder::default();
        assert_eq!(whole.as_bytes().iter().map(|byte| decoder.decode(&[*byte])).collect::<String>(), whole);
    }

    #[test]
    fn bytes_that_are_no_text_are_marked_and_nothing_is_held_back_for_them() {
        let mut decoder = Decoder::default();
        assert_eq!(decoder.decode(b"a\xffb\xe2\x82"), "a\u{fffd}b");
        assert_eq!(decoder.decode(b"c"), "\u{fffd}c");
        assert_eq!(decoder.decode(b"d"), "d");
    }
}
