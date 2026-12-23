//! The lines that `corylus-grammar` and its client exchange. Their form and limits are in
//! openspec/changes/first-engine/design.md, "Protocol".
//!
//! The texts are unpublished work: no message to people carries a part of one.

use crate::{
    data_file::{self, DataError, DataFile},
    rules::{Checked, Variant},
    types::Suggestion,
};
use serde::Serialize;
use serde_json::Value;
use std::{
    io::{self, BufRead, Write},
    panic::{catch_unwind, AssertUnwindSafe},
    path::Path,
    time::{Duration, Instant},
};

/// The version of the protocol.
pub const PROTOCOL: u64 = 1;
/// Longest request line, without its line feed.
const MAX_LINE: usize = 1_048_576;

/// How a session ended. The value is the exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// The input ended.
    Input = 0,
    /// The output can not be written.
    Output = 1,
    /// The data file can not be used.
    Data = 2,
    /// A check panicked.
    Internal = 3,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Message<'a> {
    Hello {
        protocol: u64,
        engine: &'a str,
        format: u64,
        lang: &'a str,
        rules: &'a str,
    },
    Result {
        id: &'a str,
        complete: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<&'a str>,
        matches: Vec<Match<'a>>,
    },
    Error {
        id: Option<&'a str>,
        code: &'a str,
        message: &'a str,
    },
}

#[derive(Serialize)]
struct Match<'a> {
    rule: &'a str,
    category: &'a str,
    message: &'a str,
    start: usize,
    end: usize,
    replacements: &'a [String],
}

struct Request {
    id: String,
    lang: String,
    text: String,
    time_limit: Duration,
    variant: Option<Variant>,
}

/// The id, if it could be read, and what is wrong.
type Refusal = (Option<String>, &'static str);

fn parse(line: &[u8]) -> Result<Request, Refusal> {
    // the error of serde_json is left out because it can quote the line
    let fields = match serde_json::from_slice(line) {
        Ok(Value::Object(fields)) => fields,
        _ => return Err((None, "not a JSON object")),
    };
    let string = |name: &str| fields.get(name).and_then(Value::as_str);

    let id = string("id")
        .filter(|id| (1..=64).contains(&id.len()))
        .ok_or((None, "id must be a string of 1 to 64 bytes"))?
        .to_string();
    let refuse = |message| (Some(id.clone()), message);

    let lang = string("lang").ok_or_else(|| refuse("lang must be a string"))?.to_string();
    let text = string("text").ok_or_else(|| refuse("text must be a string"))?.to_string();
    let time_limit = fields
        .get("timeLimitMs")
        .and_then(Value::as_u64)
        .filter(|limit| (100..=30_000).contains(limit))
        .map(Duration::from_millis)
        .ok_or_else(|| refuse("timeLimitMs must be an integer from 100 to 30000"))?;
    let variant = match fields.get("variant").map(Value::as_str) {
        None => None,
        Some(Some("en-US")) if lang == "en" => Some(Variant::American),
        Some(Some("en-GB")) if lang == "en" => Some(Variant::British),
        _ => return Err(refuse("variant must be en-US or en-GB, with lang en")),
    };
    Ok(Request { id, lang, text, time_limit, variant })
}

/// The matches with their positions in UTF-16 code units, in the order of the protocol.
fn matches<'a>(text: &str, suggestions: &'a [Suggestion]) -> Vec<Match<'a>> {
    let mut length = 0;
    let mut utf16 = vec![0];
    utf16.extend(text.chars().map(|c| {
        length += c.len_utf16();
        length
    }));
    let mut matches: Vec<_> = suggestions
        .iter()
        .map(|suggestion| {
            let rule = suggestion.source();
            let span = suggestion.span().char();
            Match {
                rule,
                category: rule.split('/').next().unwrap_or(rule),
                message: suggestion.message(),
                start: utf16[span.start],
                end: utf16[span.end],
                replacements: suggestion.replacements(),
            }
        })
        .collect();
    matches.sort_by_key(|m| (m.start, m.end, m.rule));
    matches
}

enum Line {
    /// Without its line feed.
    Whole,
    TooLong,
    End,
}

/// Reads up to the next line feed. A longer line than the limit is not kept, and one that
/// the end of the input cuts is no line.
fn read_line(input: &mut impl BufRead, line: &mut Vec<u8>) -> Line {
    line.clear();
    let mut length = 0;
    loop {
        let bytes = match input.fill_buf() {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Line::End,
        };
        if bytes.is_empty() {
            return Line::End;
        }
        let feed = bytes.iter().position(|byte| *byte == b'\n');
        let part = &bytes[..feed.unwrap_or(bytes.len())];
        length += part.len();
        if length <= MAX_LINE {
            line.extend_from_slice(part);
        }
        let read = part.len() + usize::from(feed.is_some());
        input.consume(read);
        if feed.is_some() {
            return if length <= MAX_LINE { Line::Whole } else { Line::TooLong };
        }
    }
}

fn send(output: &mut impl Write, message: &Message) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    output.write_all(&line)?;
    output.flush()
}

/// Opens the data file at `path`, says hello and answers requests until the input ends.
pub fn run(path: &Path, input: impl BufRead, mut output: impl Write) -> End {
    let data = match data_file::open(path) {
        Ok(data) => data,
        Err(error) => {
            let code = match error {
                DataError::NoData(_) => "no_data",
                DataError::BadData(_) => "bad_data",
            };
            let message = Message::Error { id: None, code, message: &error.to_string() };
            return if send(&mut output, &message).is_ok() { End::Data } else { End::Output };
        }
    };
    let DataFile { lang, version, rules, tokenizer } = &data;
    let hello = Message::Hello {
        protocol: PROTOCOL,
        engine: env!("CARGO_PKG_VERSION"),
        format: data_file::FORMAT,
        lang,
        rules: version,
    };
    if send(&mut output, &hello).is_err() {
        return End::Output;
    }
    let check = |text: &str, variant, deadline| rules.check(text, tokenizer, variant, Some(deadline));
    serve(lang, check, input, output).unwrap_or(End::Output)
}

fn serve(
    loaded: &str,
    check: impl Fn(&str, Option<Variant>, Instant) -> Checked,
    mut input: impl BufRead,
    mut output: impl Write,
) -> io::Result<End> {
    let mut line = Vec::new();
    loop {
        match read_line(&mut input, &mut line) {
            Line::End => return Ok(End::Input),
            Line::TooLong => {
                let message = "request line longer than 1048576 bytes";
                send(&mut output, &Message::Error { id: None, code: "too_large", message })?;
                continue;
            }
            Line::Whole => {}
        }
        let start = Instant::now();
        let line = line.strip_suffix(b"\r").unwrap_or(&line);
        if line.is_empty() {
            continue;
        }
        let request = match parse(line) {
            Ok(request) => request,
            Err((id, message)) => {
                send(&mut output, &Message::Error { id: id.as_deref(), code: "bad_request", message })?;
                continue;
            }
        };
        let id = &request.id;
        if request.lang != loaded {
            // a client can put the text here by mistake
            let is_code = request.lang.len() <= 8 && request.lang.is_ascii();
            let asked = if is_code { &request.lang } else { "another language" };
            let message = format!("engine loaded {}, request asked {}", loaded, asked);
            send(&mut output, &Message::Error { id: Some(id), code: "wrong_language", message: &message })?;
            continue;
        }

        // After a panic the process ends, so nothing it left half done is used again. This
        // does not catch a stack overflow or a fault in a C library: those end the process
        // without an answer.
        let answer = catch_unwind(AssertUnwindSafe(|| {
            let text = &request.text;
            let checked = check(text, request.variant, start + request.time_limit);
            send(
                &mut output,
                &Message::Result {
                    id,
                    complete: checked.complete,
                    reason: if checked.complete { None } else { Some("time_limit") },
                    matches: matches(text, &checked.suggestions),
                },
            )
        }));
        match answer {
            Ok(sent) => sent?,
            Err(_) => {
                let message = "the check failed";
                send(&mut output, &Message::Error { id: Some(id), code: "internal", message })?;
                return Ok(End::Internal);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Position, Span};

    /// Flags every "x". Panics on "panic".
    fn check(text: &str, _: Option<Variant>, deadline: Instant) -> Checked {
        assert!(text != "panic");
        let found = |(char, (byte, _)): (usize, (usize, char))| {
            let at = |plus| Position { byte: byte + plus, char: char + plus };
            let span = Span::from_positions(at(0), at(1));
            Suggestion::new("GRAMMAR/X/0".into(), "No x.".into(), span, vec!["y".into()])
        };
        let found = text.char_indices().enumerate().filter(|(_, (_, c))| *c == 'x').map(found);
        Checked { suggestions: found.collect(), complete: deadline > Instant::now() && text != "slow" }
    }

    fn session(input: &[u8]) -> (Vec<String>, End) {
        let mut output = Vec::new();
        // a small buffer, so that lines come in pieces
        let end = serve("en", check, io::BufReader::with_capacity(7, input), &mut output).unwrap();
        (String::from_utf8(output).unwrap().lines().map(String::from).collect(), end)
    }

    fn answers(input: &[u8]) -> Vec<String> {
        let (answers, end) = session(input);
        assert_eq!(end, End::Input);
        answers
    }

    fn request(id: &str, text: &str) -> String {
        let text = serde_json::to_string(text).unwrap();
        format!(r#"{{"id":"{}","lang":"en","text":{},"timeLimitMs":3000}}"#, id, text) + "\n"
    }

    fn error(id: &str, code: &str, message: &str) -> String {
        format!(r#"{{"type":"error","id":{},"code":"{}","message":"{}"}}"#, id, code, message)
    }

    fn found(id: &str, spans: &[(usize, usize)]) -> String {
        let spans: Vec<_> = spans
            .iter()
            .map(|(start, end)| {
                format!(
                    r#"{{"rule":"GRAMMAR/X/0","category":"GRAMMAR","message":"No x.","start":{},"end":{},"replacements":["y"]}}"#,
                    start, end
                )
            })
            .collect();
        format!(r#"{{"type":"result","id":"{}","complete":true,"matches":[{}]}}"#, id, spans.join(","))
    }

    #[test]
    fn positions_count_utf16_units() {
        for (text, start) in [("x", 0), ("😀 x", 3), ("e\u{301} x", 3), ("👨‍👩‍👧x", 8), ("ñ中\r\n\0x", 5)] {
            assert_eq!(answers(request("1", text).as_bytes()), [found("1", &[(start, start + 1)])], "{:?}", text);
        }
    }

    #[test]
    fn a_bad_line_gets_an_error_and_the_next_request_its_answer() {
        let id = "id must be a string of 1 to 64 bytes";
        let limit = "timeLimitMs must be an integer from 100 to 30000";
        let variant = "variant must be en-US or en-GB, with lang en";
        let not_json = "not a JSON object";
        let long_id = format!(r#"{{"id":"{}","lang":"en","text":"","timeLimitMs":3000}}"#, "i".repeat(65));
        let deep = "[".repeat(100_000);
        let cases: &[(&[u8], &str, &str, &str)] = &[
            (b"this is not json", "null", "bad_request", not_json),
            (b"[1]", "null", "bad_request", not_json),
            (deep.as_bytes(), "null", "bad_request", not_json),
            (b"{\"id\":\"1\",\"text\":\"\xff\"}", "null", "bad_request", not_json),
            (br#"{"id":"1","lang":"en","text":"\ud83d","timeLimitMs":3000}"#, "null", "bad_request", not_json),
            (br#"{"lang":"en","text":"","timeLimitMs":3000}"#, "null", "bad_request", id),
            (br#"{"id":1,"lang":"en","text":"","timeLimitMs":3000}"#, "null", "bad_request", id),
            (br#"{"id":"","lang":"en","text":"","timeLimitMs":3000}"#, "null", "bad_request", id),
            (long_id.as_bytes(), "null", "bad_request", id),
            (br#"{"id":"1","text":"","timeLimitMs":3000}"#, "\"1\"", "bad_request", "lang must be a string"),
            (br#"{"id":"1","lang":"en","timeLimitMs":3000}"#, "\"1\"", "bad_request", "text must be a string"),
            (br#"{"id":"1","lang":"en","text":""}"#, "\"1\"", "bad_request", limit),
            (br#"{"id":"1","lang":"en","text":"","timeLimitMs":50}"#, "\"1\"", "bad_request", limit),
            (br#"{"id":"1","lang":"en","text":"","timeLimitMs":30001}"#, "\"1\"", "bad_request", limit),
            (br#"{"id":"1","lang":"en","text":"","timeLimitMs":"3000"}"#, "\"1\"", "bad_request", limit),
            (br#"{"id":"1","lang":"en","text":"","timeLimitMs":3000,"variant":"en-AU"}"#, "\"1\"", "bad_request", variant),
            (br#"{"id":"1","lang":"en","text":"","timeLimitMs":3000,"variant":null}"#, "\"1\"", "bad_request", variant),
            (br#"{"id":"1","lang":"es","text":"","timeLimitMs":3000,"variant":"en-US"}"#, "\"1\"", "bad_request", variant),
            (br#"{"id":"1","lang":"es","text":"","timeLimitMs":3000}"#, "\"1\"", "wrong_language", "engine loaded en, request asked es"),
            (br#"{"id":"1","lang":"A secret phrase.","text":"","timeLimitMs":3000}"#, "\"1\"", "wrong_language", "engine loaded en, request asked another language"),
        ];
        for (line, id, code, message) in cases {
            let input = [*line, b"\n", request("2", "x").as_bytes()].concat();
            let line = String::from_utf8_lossy(line);
            assert_eq!(answers(&input), [error(id, code, message), found("2", &[(0, 1)])], "{:.80}", line);
        }
    }

    #[test]
    fn a_line_over_the_limit_is_dropped() {
        // the longest line that is read
        let empty = request("1", "").len() - 1;
        let longest = request("1", &" ".repeat(MAX_LINE - empty));
        assert_eq!(longest.len(), MAX_LINE + 1);
        assert_eq!(answers(longest.as_bytes()), [found("1", &[])]);

        let too_large = error("null", "too_large", "request line longer than 1048576 bytes");
        for size in [MAX_LINE + 1, 2 * MAX_LINE] {
            let input = "a".repeat(size) + "\n" + &request("2", "x");
            assert_eq!(answers(input.as_bytes()), [too_large.clone(), found("2", &[(0, 1)])]);
        }
        // the answer waits for the end of the line
        assert!(answers("a".repeat(2 * MAX_LINE).as_bytes()).is_empty());
    }

    #[test]
    fn empty_and_cut_lines_get_no_answer() {
        let crlf = request("1", "x").replace('\n', "\r\n");
        let cut = request("2", "x").replace('\n', "");
        assert_eq!(answers(format!("\n\r\n{}{}", crlf, cut).as_bytes()), [found("1", &[(0, 1)])]);
        assert!(answers(b"").is_empty());
    }

    #[test]
    fn unknown_fields_are_ignored_and_a_slow_check_says_so() {
        let input = request("1", "slow").replace("{", r#"{"Text":1,"type":"check","#);
        assert_eq!(
            answers(input.as_bytes()),
            [r#"{"type":"result","id":"1","complete":false,"reason":"time_limit","matches":[]}"#]
        );
    }

    #[test]
    fn a_panic_gets_an_answer_and_ends_the_session() {
        let input = request("1", "panic") + &request("2", "x");
        assert_eq!(session(input.as_bytes()), (vec![error("\"1\"", "internal", "the check failed")], End::Internal));
    }

    #[test]
    fn an_output_that_fails_ends_the_session() {
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        assert!(serve("en", check, request("1", "x").as_bytes(), Closed).is_err());
    }
}
