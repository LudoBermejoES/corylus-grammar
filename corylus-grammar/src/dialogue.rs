//! Spanish lines of dialogue: which words are said aloud, and the punctuation around the dashes.

use crate::types::{Sentence, Span, Suggestion, Token};
use std::collections::HashMap;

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

/// Verbs that introduce what is said, or that can.
const SPEECH: &[&str] = &[
    "aceptar", "aclarar", "acusar", "admitir", "advertir", "afirmar", "agradecer", "agregar", "amenazar", "anunciar",
    "animar", "apremiar", "apuntar", "articular", "asegurar", "asentir", "avisar", "añadir", "balbucear", "balbucir",
    "bramar", "bromear", "bufar", "burlar", "canturrear", "cantar", "chillar", "comentar", "conceder", "concluir",
    "confesar", "consolar", "contar", "contestar", "continuar", "corregir", "cortar", "decidir", "decir", "declarar",
    "despedir", "dictar", "disculpar", "dudar", "exclamar", "exigir", "explicar", "expresar", "extrañar", "farfullar",
    "felicitar", "gemir", "gritar", "gruñir", "hablar", "indagar", "indicar", "informar", "inquirir", "insinuar",
    "insistir", "interesar", "interrogar", "interrumpir", "intervenir", "invitar", "ironizar", "jadear", "jurar",
    "lamentar", "leer", "llamar", "llorar", "maldecir", "mandar", "manifestar", "mascullar", "matizar", "meditar",
    "mentir", "murmurar", "musitar", "negar", "objetar", "observar", "opinar", "ordenar", "pedir", "pensar",
    "precisar", "preguntar", "preocupar", "proferir", "prometer", "pronunciar", "proponer", "proseguir", "protestar",
    "puntualizar", "quejar", "razonar", "recitar", "recomendar", "reconocer", "recordar", "reflexionar",
    "refunfuñar", "regañar", "repetir", "replicar", "reponer", "reprender", "reprochar", "resoplar",
    "responder", "resumir", "rezar", "rezongar", "rogar", "rugir", "reír", "saludar", "sentenciar", "señalar",
    "sisear", "sollozar", "soltar", "sonreír", "sorprender", "sostener", "sugerir", "suplicar", "suspirar",
    "susurrar", "tartamudear", "terciar", "titubear", "traducir", "tranquilizar", "urgir", "vacilar", "espetar",
];

/// Verbs that never introduce what is said.
const ACTIONS: &[&str] = &[
    "abrir", "acercar", "alejar", "apagar", "apartar", "asomar", "beber", "bajar", "caminar", "cerrar", "coger",
    "correr", "cruzar", "encender", "encoger", "entrar", "girar", "guardar", "levantar", "mirar", "sacar", "salir",
    "sentar", "subir", "abrazar", "agarrar", "alzar", "arrojar", "besar", "detener", "empujar", "entregar", "inclinar",
    "parar", "poner", "quitar", "tender", "tirar",
];

const ABBREVIATIONS: &[&str] = &["etc", "ud", "uds", "vd", "vds", "uu", "sr", "sra", "srta", "dr", "dra", "jr", "cía", "no", "núm"];

/// A Spanish text, its characters and its words by where they start.
struct Reader<'a> {
    text: &'a str,
    chars: Vec<(usize, char)>,
    words: HashMap<usize, &'a Token<'a>>,
    out: Vec<Suggestion>,
}

/// Mistakes in the punctuation around the dashes of a line of dialogue, which cross sentences.
/// The narrator's comment follows the speech without a full stop and in lower case only if it has a
/// verb of speech, and what goes on after the comment has its punctuation after the closing dash.
pub(crate) fn mistakes<'a>(text: &'a str, sentences: &'a [Sentence<'a>]) -> Vec<Suggestion> {
    let words = sentences.iter().flat_map(|s| s.iter()).map(|t| (t.span().start().byte, t)).collect();
    let mut reader = Reader { text, chars: text.char_indices().collect(), words, out: Vec::new() };
    let mut start = 0;
    for i in 0..=reader.chars.len() {
        if i == reader.chars.len() || matches!(reader.chars[i].1, '\n' | '\r') {
            reader.line(start, i);
            start = i + 1;
        }
    }
    reader.out
}

impl<'a> Reader<'a> {
    fn at(&self, i: usize) -> char {
        self.chars.get(i).map_or('\n', |c| c.1)
    }

    fn byte(&self, i: usize) -> usize {
        self.chars.get(i).map_or(self.text.len(), |c| c.0)
    }

    fn add(&mut self, rule: &str, message: &str, from: usize, to: usize, corrections: &[&str]) {
        self.out.push(Suggestion::new(
            format!("CORYLUS_DIALOGUE/{}/0", rule),
            message.to_string(),
            Span::new(self.byte(from)..self.byte(to), from..to),
            corrections.iter().map(|c| c.to_string()).collect(),
        ));
    }

    /// Whether the word at `i` has a tag that `test` takes, given its lemma and part of speech.
    fn word_is(&self, i: usize, test: impl Fn(&str, &str) -> bool) -> bool {
        self.words.get(&self.byte(i)).map_or(false, |t| {
            t.word().tags().iter().any(|d| test(d.lemma().as_str(), d.pos().as_str()))
        })
    }

    /// Whether the comment at `i` starts with one of `verbs`, with its pronouns before: "se lo dijo".
    fn starts_with(&self, mut i: usize, verbs: &[&str]) -> bool {
        loop {
            let end = self.word_end(i);
            let word: String = self.chars[i..end].iter().flat_map(|c| c.1.to_lowercase()).collect();
            if !matches!(word.as_str(), "me" | "te" | "se" | "le" | "les" | "lo" | "la" | "los" | "las" | "nos" | "os") {
                return self.word_is(i, |lemma, pos| is_narrated(pos) && verbs.contains(&lemma));
            }
            if self.at(end) != ' ' {
                return false;
            }
            i = end + 1;
        }
    }

    fn word_end(&self, i: usize) -> usize {
        (i..self.chars.len()).find(|&k| !self.at(k).is_alphanumeric()).unwrap_or(self.chars.len())
    }

    /// Whether the full stop at `i` belongs to an abbreviation or to "...".
    fn is_no_full_stop(&self, i: usize) -> bool {
        let start = (0..i).rev().find(|&k| !self.at(k).is_alphanumeric()).map_or(0, |k| k + 1);
        let word: String = self.chars[start..i].iter().flat_map(|c| c.1.to_lowercase()).collect();
        self.at(i.wrapping_sub(1)) == '.'
            || (start > 0 && self.at(start - 1) == '.')
            || word.chars().count() == 1
            || ABBREVIATIONS.contains(&word.as_str())
    }

    /// Whether a sentence starts at `i`. A name, or a word that is not known, can be in the middle of one.
    fn starts_sentence(&self, i: usize) -> bool {
        let c = self.at(i);
        c == '¿' || c == '¡' || (c.is_uppercase()
                && self.word_is(i, |_, pos| pos.starts_with(|c| "ACDINPRSV".contains(c)))
                && !self.word_is(i, |_, pos| pos.starts_with("NP")))
    }

    /// Whether what is said before the dash at `i` waits for a name or a title: "Este es —dijo Ana— El Quijote".
    fn announces_a_name(&self, i: usize) -> bool {
        let start = (0..i).rev().find(|&k| self.at(k).is_alphanumeric()).map_or(0, |last| {
            (0..last).rev().find(|&k| !self.at(k).is_alphanumeric()).map_or(0, |k| k + 1)
        });
        self.word_is(start, |lemma, _| matches!(lemma, "ser" | "llamar" | "titular" | "intitular"))
    }

    fn line(&mut self, from: usize, to: usize) {
        const FIRST: &str = "—–";
        let start = match (from..to).find(|&i| !self.at(i).is_whitespace()) {
            Some(i) if FIRST.contains(self.at(i)) => i,
            _ => return,
        };
        let end = (start..to).rev().find(|&i| !self.at(i).is_whitespace()).unwrap_or(start) + 1;
        let dashes: Vec<usize> = (start + 2..end)
            .filter(|&i| FIRST.contains(self.at(i)) && !FIRST.contains(self.at(i - 1)) && !FIRST.contains(self.at(i + 1)))
            .collect();
        let mut comment = false;
        let mut opened = start;
        for (k, &dash) in dashes.iter().enumerate() {
            let spaced = self.at(dash - 1).is_whitespace();
            let next = (dash + 1..end).find(|&i| !self.at(i).is_whitespace());
            if !comment {
                if let Some(next) = next {
                    self.comment_opens(dash, next, dashes.get(k + 1).copied(), end);
                }
                comment = true;
                opened = dash;
            } else if !spaced {
                self.comment_closes(opened, dash, next, end);
                comment = false;
            } else {
                comment = self.spaced_dash_in_comment(dash, next, end);
            }
        }
    }

    fn comment_opens(&mut self, dash: usize, next: usize, closing: Option<usize>, end: usize) {
        let spaced = self.at(dash - 1).is_whitespace();
        let speech = self.at(next).is_lowercase() && self.starts_with(next, SPEECH);
        if !spaced {
            if speech {
                let message = "La raya que abre el inciso del narrador lleva un espacio antes y va pegada a lo que sigue.";
                self.add("DIALOGO_ESPACIO_ANTES_DE_RAYA", message, dash, next, &[" —"]);
            }
            return;
        }
        let before = match (0..dash).rev().find(|&i| !self.at(i).is_whitespace()) {
            Some(i) => i,
            None => return,
        };
        let mark = self.at(before);
        // the first word of the comment, with a capital
        let word_end = self.word_end(next);
        let capital = |reader: &Self| {
            crate::builtins::uppercase_first_char(&reader.text[reader.byte(next)..reader.byte(word_end)])
        };
        if mark == '.' && !self.is_no_full_stop(before) && self.at(next).is_lowercase() {
            if speech {
                let message = "Antes de un inciso con verbo de habla no va punto: si hace falta, va detrás del inciso.";
                self.add("DIALOGO_PUNTO_ANTES_DE_INCISO", message, before, dash + 1, &[" —"]);
            } else {
                let message = "Si lo dicho termina en punto, el inciso del narrador empieza con mayúscula.";
                let to = capital(self);
                self.add("DIALOGO_INCISO_SIN_VERBO_DE_HABLA", message, next, word_end, &[&to]);
            }
        } else if mark == ',' && speech {
            let message = "La coma va detrás del inciso del narrador, no antes: «—Sí —dijo Ana—, mañana».";
            self.add("DIALOGO_PUNTO_ANTES_DE_INCISO", message, before, dash + 1, &[" —"]);
        } else if self.at(next).is_lowercase() && dash + 1 == next && self.is_action(next, closing, end) {
            let message = "Este inciso no tiene verbo de habla: lo dicho se cierra antes y el inciso empieza con mayúscula.";
            let ended = matches!(mark, '.' | '?' | '!' | '…');
            if ended || mark.is_alphanumeric() {
                let to = format!("{} —{}", if ended { "" } else { "." }, capital(self));
                self.add("DIALOGO_INCISO_SIN_VERBO_DE_HABLA", message, before + 1, word_end, &[&to]);
            }
        }
    }

    /// Whether the comment that starts at `from` tells an action and stands on its own: a sentence
    /// comes after it, or nothing. "Mi hermano —y después el tuyo— vino" goes on.
    fn is_action(&self, from: usize, closing: Option<usize>, end: usize) -> bool {
        let to = closing.unwrap_or(end);
        let verb = |test: &dyn Fn(&str) -> bool| {
            (from..to).any(|i| self.word_is(i, |lemma, pos| is_narrated(pos) && test(lemma)))
        };
        if verb(&|lemma| SPEECH.contains(&lemma)) {
            return false;
        }
        let word = &self.text[self.byte(from)..self.byte(self.word_end(from))];
        let joined = matches!(word, "y" | "pero" | "entonces" | "luego" | "después");
        if !joined && !self.starts_with(from, ACTIONS) {
            return false;
        }
        match closing {
            None => verb(&|_| true),
            Some(closing) => (closing + 1..end)
                .find(|&i| !self.at(i).is_whitespace() && !".,;:".contains(self.at(i)))
                .map_or(true, |i| self.starts_sentence(i)),
        }
    }

    fn comment_closes(&mut self, opened: usize, dash: usize, next: Option<usize>, end: usize) {
        const USELESS: &str = "Si nadie habla después del inciso, no se cierra con raya.";
        const MARK: &str = "La puntuación de lo dicho va justo detrás de la raya que cierra el inciso.";
        let before = self.at(dash - 1);
        // "—Vendrá Emilio —un gran amigo—.": the comment is of who speaks, and keeps its dash
        let narrator = self.at(opened + 1).is_uppercase()
            || (opened..dash).any(|i| self.word_is(i, |_, pos| is_narrated(pos)));
        let next = match next {
            Some(next) => next,
            None if narrator => return self.add("DIALOGO_RAYA_DE_CIERRE", USELESS, dash, dash + 1, &[""]),
            None => return,
        };
        let after = self.at(next);
        if after == '.' && next + 1 == end {
            if !narrator {
                return;
            }
            return self.add("DIALOGO_RAYA_DE_CIERRE", USELESS, dash, end, &[if before == '.' { "" } else { "." }]);
        }
        let glued = next == dash + 1;
        let space = if glued { " " } else { "" };
        if ".,;:".contains(before) && !(before == '.' && self.is_no_full_stop(dash - 1)) {
            // "para usted.—¿Y de qué son?", in old books, is the next speaker
            if (after.is_alphanumeric() || "¿¡".contains(after)) && (narrator || !glued) {
                let to = format!("—{}{}", before, space);
                self.add("DIALOGO_PUNTUACION_TRAS_INCISO", MARK, dash - 1, dash + 1, &[&to]);
            }
        } else if glued && "?!)»".contains(before) {
            // the same, "te llama!—¡A ver!"
        } else if self.starts_sentence(next) && (glued || !self.announces_a_name(opened)) {
            // "—¡Bravo! —dijo—, ¡bravo!"
            let goes_on = "¿¡".contains(after) && self.at(next + 1).is_lowercase();
            let marks = if goes_on { [',', ':'] } else { ['.', ':'] };
            let to: Vec<String> = marks.iter().map(|mark| format!("—{}{}", mark, space)).collect();
            let to: Vec<&str> = to.iter().map(String::as_str).collect();
            self.add("DIALOGO_PUNTUACION_TRAS_INCISO", "Falta la puntuación detrás de la raya que cierra el inciso.", dash, dash + 1, &to);
        } else if glued && after.is_alphanumeric() {
            self.add("DIALOGO_RAYA_DE_CIERRE", "Falta un espacio detrás de la raya que cierra el inciso.", dash, dash + 1, &["— "]);
        }
    }

    /// Reads a dash with a space before it inside a comment, and says whether the comment goes on.
    fn spaced_dash_in_comment(&mut self, dash: usize, next: Option<usize>, end: usize) -> bool {
        const GLUED: &str = "La raya que cierra el inciso va pegada a la palabra anterior.";
        let before = (0..dash).rev().find(|&i| !self.at(i).is_whitespace()).unwrap_or(0) + 1;
        let next = match next {
            Some(next) => next,
            None => return false,
        };
        let after = self.at(next);
        if next == dash + 1 && ".,;:".contains(after) {
            let useless = after == '.' && next + 1 == end;
            let (to, correction) = if useless { (end, ".") } else { (dash + 1, "—") };
            self.add("DIALOGO_RAYA_DE_CIERRE", GLUED, before, to, &[correction]);
            return false;
        }
        if next > dash + 1 && self.at(before - 1).is_alphanumeric() {
            let correction = if self.starts_sentence(next) { "—." } else { "—" };
            self.add("DIALOGO_RAYA_DE_CIERRE", GLUED, before, dash + 1, &[correction]);
            return false;
        }
        // "dijo Ana. —Es tarde" can be the line of another speaker, and "Ana —la mayor— rio" goes on
        !(after.is_uppercase() || after == '¿' || after == '¡')
    }
}

/// A verb in the indicative, in the first or the third person.
fn is_narrated(pos: &str) -> bool {
    let pos = pos.as_bytes();
    pos.len() > 4 && pos[0] == b'V' && pos[2] == b'I' && b"SIP".contains(&pos[3]) && b"13".contains(&pos[4])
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
