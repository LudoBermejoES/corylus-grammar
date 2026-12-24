//! What a Spanish line of dialogue says about its words: whether they are said aloud.

/// The dashes that open a line of dialogue. All but the first are mistakes for it.
pub(crate) const DASHES: [char; 5] = ['—', '–', '-', '−', '‒'];

/// A line read up to some point.
#[derive(Clone, Debug)]
pub(crate) struct Line {
    /// Nothing but spaces was read.
    pub at_start: bool,
    /// A dash opened speech in it.
    pub dialogue: bool,
    said: bool,
    quoted: bool,
    last: char,
    spaced: bool,
}

impl Default for Line {
    fn default() -> Self {
        Line { at_start: true, dialogue: false, said: false, quoted: false, last: ' ', spaced: false }
    }
}

impl Line {
    pub fn read(&mut self, text: &str) {
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\n' || c == '\r' {
                *self = Line::default();
                continue;
            }
            if c.is_whitespace() {
                self.spaced = true;
                continue;
            }
            let next = chars.peek().copied().unwrap_or(' ');
            match c {
                '«' | '“' => self.quoted = true,
                // at the start of a paragraph it goes on with the speech of the one before
                '»' | '”' => self.quoted = self.at_start,
                '"' => self.quoted = !self.quoted,
                // "ex-marido", "--"
                '-' if !self.spaced && self.last.is_alphanumeric() && next.is_alphanumeric() => {}
                _ if !DASHES.contains(&c) || DASHES.contains(&self.last) => {}
                _ if self.at_start || self.last == ':' => {
                    self.dialogue = true;
                    self.said = true;
                }
                // "—Pasen. —Ana cerró la puerta—. Nadie": glued only to the word before, it closes
                // the comment, also one that starts with a capital
                _ if self.dialogue && !self.spaced && !(next.is_alphanumeric() || "¿¡«".contains(next)) => {
                    self.said = true
                }
                // a dash goes from speech to narrator and back, but " —Señoras" is another speaker
                _ if self.dialogue => {
                    let speaker = self.spaced && (next.is_uppercase() || next == '¿' || next == '¡');
                    self.said = !self.said || speaker;
                }
                _ => {}
            }
            self.at_start = false;
            self.last = c;
            self.spaced = false;
        }
    }

    /// Whether the next words are said by someone, and not by the narrator.
    pub fn is_speech(&self) -> bool {
        self.said || self.quoted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_speech_from_narrator() {
        // the words after "|"
        for (text, speech) in [
            ("|Nadie", false),
            ("—|Nadie", true),
            ("- |Nadie", true),
            ("—Vámonos —dijo Ana, y |nadie", false),
            ("—Vámonos —dijo Ana—. |Nadie", true),
            ("—Adelante. —Señoras, |nadie", true),
            ("—Pasen. —Ana cerró la puerta—. |Nadie", true),
            ("—Pasen. —Ana cerró la puerta—, que |nadie", true),
            ("»Aquí |nadie", true),
            ("—Mi ex-marido y |nadie", true),
            ("Ana gritó: —|Nadie", true),
            ("Los niños —|nadie", false),
            ("Ana dijo: «Señoras, |nadie", true),
            ("«Calma», dijo Ana, y |nadie", false),
            ("—Vámonos.\n|Nadie", false),
        ] {
            let mut line = Line::default();
            line.read(text.split('|').next().unwrap());
            assert_eq!(line.is_speech(), speech, "{}", text);
        }
    }
}
