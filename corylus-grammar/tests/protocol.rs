//! Runs the program `corylus-grammar` with the data files of storage/.

use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{Command, Output, Stdio},
};

const STORAGE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../storage");

fn program() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_corylus-grammar"));
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    command
}

/// The output for `input` with the data file of `lang`, if it is built.
fn session(lang: &str, input: String) -> Option<Output> {
    let path = format!("{}/{}.cgd", STORAGE, lang);
    if !std::path::Path::new(&path).exists() {
        eprintln!("SKIPPED: no {}", path);
        return None;
    }
    let mut child = program().arg("--data").arg(path).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    // from a thread, because the program answers while it reads
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = child.wait_with_output().unwrap();
    writer.join().unwrap().unwrap();
    Some(output)
}

fn lines(output: &Output) -> Vec<Value> {
    let out = std::str::from_utf8(&output.stdout).unwrap();
    out.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn request(id: usize, lang: &str, text: &str) -> String {
    json!({"id": id.to_string(), "lang": lang, "text": text, "timeLimitMs": 3000}).to_string() + "\n"
}

#[test]
fn the_example_session_runs_as_written() {
    let design = include_str!("../../openspec/changes/first-engine/design.md");
    let example = design.split("### Example session").nth(1).unwrap();
    let example: Vec<_> = example.split("\n## ").next().unwrap().lines().collect();
    let side = |mark: &str| -> String {
        let lines = example.iter().filter_map(|line| line.strip_prefix(mark));
        lines.filter(|line| !line.starts_with('(')).map(|line| format!("{}\n", line)).collect()
    };
    let expected = side("    < ");
    assert_eq!(expected.lines().count(), 4);
    if let Some(output) = session("es", side("    > ")) {
        assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
        assert!(output.stderr.is_empty());
        assert_eq!(output.status.code(), Some(0));
    }
}

#[test]
fn the_arguments_are_a_data_file_or_the_version() {
    let run = |args: &[&str]| program().args(args).output().unwrap();
    let version = run(&["--version"]);
    assert_eq!(version.stdout, b"corylus-grammar 0.2.5 protocol 1 format 1\n");
    assert_eq!(version.status.code(), Some(0));

    for args in [&[][..], &["--data"], &["--data", "a", "b"], &["--version", "x"], &["es.cgd"]] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{:?}", args);
        assert!(output.stdout.is_empty() && output.stderr.starts_with(b"usage: "), "{:?}", args);
    }

    let not_data = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    for (path, code) in [("none.cgd", "no_data"), (not_data, "bad_data")] {
        let output = run(&["--data", path]);
        let answers = lines(&output);
        assert_eq!(answers.len(), 1);
        assert_eq!((&answers[0]["id"], &answers[0]["code"]), (&Value::Null, &json!(code)));
        assert_eq!(output.status.code(), Some(2));
    }
}

#[test]
fn a_match_moves_with_what_is_before_it() {
    for (lang, text) in [("es", "Vino dado a que era tarde."), ("en", "She was not been here since Monday.")] {
        let before = ["", "😀 ", "e\u{301} ", "👨‍👩‍👧 "];
        let input = before.iter().enumerate().map(|(i, x)| request(i, lang, &format!("{}{}", x, text)));
        let answers = match session(lang, input.collect()) {
            Some(output) => lines(&output),
            None => continue,
        };
        // the same words, whatever another rule says of the signs before
        let spans = |answer: &Value, rule: &Value| -> Vec<(u64, u64)> {
            let matches = answer["matches"].as_array().unwrap().iter().filter(|m| m["rule"] == *rule);
            matches.map(|m| (m["start"].as_u64().unwrap(), m["end"].as_u64().unwrap())).collect()
        };
        let rule = &answers[1]["matches"][0]["rule"];
        let (start, end) = spans(&answers[1], rule)[0];
        for (answer, before) in answers[1..].iter().zip(&before) {
            let moved = before.encode_utf16().count() as u64;
            assert_eq!(spans(answer, rule), [(start + moved, end + moved)], "{} {:?}", lang, before);
        }
    }
}

#[test]
fn unusual_texts_get_a_result_and_two_runs_the_same_bytes() {
    let long = |unit: &str| unit.repeat(20_000 / unit.len());
    let texts = [
        String::new(),
        " ".into(),
        "\n\n\n".into(),
        "\0".into(),
        "a\0b".into(),
        "😀".into(),
        "😀😀 👨‍👩‍👧 🇪🇸".into(),
        "\u{301}\u{301}".into(),
        "e\u{301}l e\u{301}l".into(),
        "Uno.\r\nDos.\r\n\r\nTres.".into(),
        "مرحبا بالعالم. كيف حالك؟".into(),
        "你好,世界。今天天气很好。".into(),
        "\u{202e}atrás\u{202c}".into(),
        "\u{feff}Hola.".into(),
        "\u{a0}\u{2028}\u{2029}\u{200b}".into(),
        "...".into(),
        "¿?¡!".into(),
        "\"«“”»'’".into(),
        "((((".into(),
        "İstanbul ŉ ß ǆ".into(),
        "\u{10ffff}\u{fffd}".into(),
        "99999999999999999999/99/99999".into(),
        long("a"),
        long("(a "),
    ];
    for lang in ["es", "en"] {
        let input: String = texts.iter().enumerate().map(|(i, text)| request(i, lang, text)).collect();
        let output = match session(lang, input.clone()) {
            Some(output) => output,
            None => continue,
        };
        let answers = lines(&output);
        assert_eq!(answers.len(), texts.len() + 1);
        for (i, answer) in answers[1..].iter().enumerate() {
            assert_eq!((&answer["type"], &answer["id"]), (&json!("result"), &json!(i.to_string())), "{}", answer);
        }
        assert_eq!(answers[1]["matches"], json!([]));
        assert_eq!(output.status.code(), Some(0));

        // the last text can be cut by the time limit
        let short: String = input.lines().take(texts.len() - 1).map(|line| format!("{}\n", line)).collect();
        let (one, two) = (session(lang, short.clone()).unwrap(), session(lang, short).unwrap());
        assert_eq!(one.stdout, two.stdout);
    }
}

#[test]
fn the_text_is_not_in_the_log() {
    let secret = "Xylofonte secreto dado a que era tarde (";
    let bad = format!("{}\n{{\"id\":\"1\",\"text\":\"{}\n", secret, secret);
    if let Some(output) = session("es", bad + &request(1, "es", secret) + &request(2, secret, secret)) {
        assert_eq!(lines(&output).len(), 5);
        assert!(output.stderr.is_empty());
        let answers = String::from_utf8(output.stdout).unwrap();
        assert!(!answers.contains("Xylofonte"));
    }
}

/// Sentences with one mistake each, in [[ ]]. LanguageTool 6.6 without spelling finds the same number.
#[test]
fn common_mistakes_are_found() {
    let files = [("es", include_str!("errors/es.txt"), 22), ("en", include_str!("errors/en.txt"), 23)];
    for (lang, sentences, expected) in files {
        let plain = |line: &str| line.replace("[[", "").replace("]]", "");
        let input = sentences.lines().enumerate().map(|(i, line)| request(i, lang, &plain(line)));
        let answers = match session(lang, input.collect()) {
            Some(output) => lines(&output),
            None => continue,
        };
        let missed: Vec<_> = sentences
            .lines()
            .zip(&answers[1..])
            .filter(|(line, answer)| {
                let units = |text: &str| text.encode_utf16().count() as u64;
                let (before, after) = line.split_once("[[").unwrap();
                let from = units(before);
                let to = from + units(after.split("]]").next().unwrap());
                let found = answer["matches"].as_array().unwrap();
                !found.iter().any(|m| m["start"].as_u64() < Some(to) && Some(from) < m["end"].as_u64())
            })
            .map(|(line, _)| line)
            .collect();
        assert_eq!((sentences.lines().count(), 30 - missed.len()), (30, expected), "{}: {:#?}", lang, missed);
    }
}

#[test]
fn an_output_that_closes_ends_the_program() {
    let path = format!("{}/en.cgd", STORAGE);
    if !std::path::Path::new(&path).exists() {
        eprintln!("SKIPPED: no {}", path);
        return;
    }
    let mut child = program().arg("--data").arg(path).spawn().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    stdout.read_line(&mut String::new()).unwrap();
    drop(stdout);
    let mut stdin = child.stdin.take().unwrap();
    // on macOS a program that another test starts at that moment can keep the closed end open for a while
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        let _ = stdin.write_all(request(1, "en", "Hi.").as_bytes());
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert_eq!(status.code(), Some(1));
    let mut log = String::new();
    child.stderr.take().unwrap().read_to_string(&mut log).unwrap();
    assert!(log.is_empty(), "{}", log);
}

/// The scenarios of openspec/changes/spanish-fiction-rules, with the position of the words given
/// as the words themselves: only the alerts of the own rules and of the dialogue dash.
#[test]
fn spanish_fiction_rules_flag_what_the_spec_says() {
    let (dash, dialogue) = ("ACCURATE_TYPOGRAPHY", "CORYLUS_DIALOGUE");
    let (redundancy, pronouns) = ("CORYLUS_REDUNDANCY", "CORYLUS_PRONOUNS");
    // text, then category, start, flagged words and corrections of each alert
    let cases: &[(&str, &[(&str, u64, &str, &[&str])])] = &[
        ("-Hola -dijo Ana.", &[(dash, 0, "-", &["—"]), (dash, 6, "-", &["—"])]),
        ("–Hola –dijo Ana.", &[(dash, 0, "–", &["—"]), (dash, 6, "–", &["—"])]),
        ("— Hola —dijo Ana.", &[(dialogue, 0, "— Hola", &["—Hola"])]),
        ("—Hola - dijo Ana.", &[(dialogue, 6, "- dijo", &["—dijo"])]),
        ("—Hola —Dijo Ana.", &[(dialogue, 7, "Dijo", &["dijo"])]),
        ("—¿Vienes? —Preguntó Leo.", &[(dialogue, 11, "Preguntó", &["preguntó"])]),
        ("—¡Vete! —Gritó Ana.", &[(dialogue, 9, "Gritó", &["gritó"])]),
        ("—Es tarde... —Murmuró Leo.", &[(dialogue, 14, "Murmuró", &["murmuró"])]),
        // the line of another speaker, or a sentence that is over
        ("—¿Vienes?\n—Contesté ayer.", &[]),
        ("—¿Vienes? —Preguntó Leo.\n—No sé.", &[(dialogue, 11, "Preguntó", &["preguntó"])]),
        ("—No sé\n—Contesté ayer.", &[]),
        ("—Es tarde...\n—Contesté ayer.", &[]),
        ("—Me voy. —Contesté ayer.", &[]),
        ("—¿Vienes? —dijo Ana—. Es tarde.", &[]),
        ("-Leche", &[(dash, 0, "-", &["—"])]),
        // a hyphen with a space: dialogue only with the narrator's comment, else a list
        ("- Hola - dijo Ana.", &[(dialogue, 0, "- Hola", &["—Hola"]), (dialogue, 7, "- dijo", &["—dijo"])]),
        ("– Hola – dijo Ana.", &[(dialogue, 0, "– Hola", &["—Hola"]), (dialogue, 7, "– dijo", &["—dijo"])]),
        ("- Hola -dijo Ana.", &[(dialogue, 0, "- Hola", &["—Hola"]), (dash, 7, "-", &["—"])]),
        ("- No sé. Mañana - dijo Ana.", &[(dialogue, 0, "- No", &["—No"]), (dialogue, 16, "- dijo", &["—dijo"])]),
        ("- Es tarde. - dijo Ana.", &[(dialogue, 0, "- Es", &["—Es"])]),
        ("- ¿Vienes? - pregunta Leo.", &[(dialogue, 0, "- ¿", &["—¿"]), (dialogue, 11, "- pregunta", &["—pregunta"])]),
        ("- Hola", &[]),
        ("- pan", &[]),
        ("- 2 huevos", &[]),
        ("- Comprar pan - urgente", &[]),
        ("- Comprar pan - pide factura", &[]),
        ("- Ana - dijo que no viene", &[]),
        ("- Contesté el correo", &[]),
        ("- ¿Quién lo mató?", &[]),
        ("- pan\n- Hola - dijo Ana.", &[]),
        ("—Hola —dijo Ana. — Es tarde.", &[]),
        ("Subió arriba para buscar el abrigo.", &[(redundancy, 0, "Subió arriba", &["Subió"])]),
        ("Bajarán abajo.", &[(redundancy, 0, "Bajarán abajo", &["Bajarán"])]),
        ("Que entren adentro.", &[(redundancy, 4, "entren adentro", &["entren"])]),
        ("Había salido afuera.", &[(redundancy, 6, "salido afuera", &["salido"])]),
        ("Volvió a repetir la misma historia.", &[(redundancy, 0, "Volvió a repetir", &["Repitió"])]),
        ("Subió arriba del todo.", &[]),
        ("La dije que viniera pronto.", &[(pronouns, 0, "La", &["Le"])]),
        ("Los dije que cerraran.", &[(pronouns, 0, "Los", &["Les"])]),
        ("Lo preguntaré si hace falta.", &[]),
        ("Las ordenes que tenía eran claras.", &[]),
        ("LA SUPLICA que hizo no sirvió.", &[]),
        ("A los niños les vieron ayer.", &[(pronouns, 12, "les", &["los", "las"])]),
        ("Lloraban al hijo que les mataron.", &[]),
        // "les" can be "ustedes": in all that is said aloud, and with a vocative
        ("—Señoras, nadie les ve.", &[]),
        ("—Pasen, que nadie les ve.", &[]),
        ("—Pasen. Aquí nadie les conoce.", &[]),
        ("—Hola —dijo Ana—. Nadie les ve.", &[]),
        ("—Adelante. —Señoras, nadie les ve.", &[]),
        ("—No se preocupen. —Ana cerró la puerta—. Nadie les ve.", &[]),
        ("—Pasen. —Ana abrió la puerta—, que nadie les ve.", &[]),
        ("»Aquí nadie les ve.", &[]),
        ("Ana dijo: «Calma. Nadie les ve».", &[]),
        ("Damas y caballeros, nadie les ve.", &[]),
        ("Nadie les ve, amigos.", &[]),
        ("A ustedes nadie les ve.", &[]),
        ("Cuando llegaron, nadie les conocía.", &[(pronouns, 23, "les", &["los", "las"])]),
        ("—Vámonos —dijo Ana, y nadie les vio.", &[(pronouns, 28, "les", &["los", "las"])]),
        ("Las señoras, cansadas, vieron que nadie les veía.", &[(pronouns, 40, "les", &["los", "las"])]),
        ("—¿Y mamá? —la preguntó su hermano.", &[(pronouns, 11, "la", &["le"])]),
        ("La carta —la contestó ayer— seguía allí.", &[]),
        ("La verdad la dije yo.", &[]),
        ("A Pedro le vieron ayer.", &[]),
    ];
    let input = cases.iter().enumerate().map(|(i, (text, _))| request(i, "es", text)).collect();
    let answers = match session("es", input) {
        Some(output) => lines(&output),
        None => return,
    };
    for ((text, expected), answer) in cases.iter().zip(&answers[1..]) {
        let own = answer["matches"].as_array().unwrap().iter().filter(|m| {
            let rule = m["rule"].as_str().unwrap();
            rule.starts_with("CORYLUS_") || rule.contains("/GUION_LARGO/")
        });
        let found: Vec<_> = own.map(|m| json!([m["category"], m["start"], m["end"], m["replacements"]])).collect();
        let expected: Vec<_> = expected
            .iter()
            .map(|(category, start, words, to)| json!([category, start, start + words.encode_utf16().count() as u64, to]))
            .collect();
        assert_eq!(found, expected, "{}", text);
    }
}

#[test]
fn a_line_of_dialogue_starts_with_a_capital() {
    // text, then the flagged word and its correction
    let cases: &[(&str, &str, &str)] = &[
        ("—mañana vuelvo", "mañana", "Mañana"),
        ("—¿vienes conmigo? —preguntó Leo.", "vienes", "Vienes"),
        ("—¡corre!", "corre", "Corre"),
        ("-mañana vuelvo", "mañana", "Mañana"),
        ("—Es tarde.\n—mañana vuelvo.", "mañana", "Mañana"),
        ("—Mañana vuelvo —dijo Ana.", "", ""),
        ("—¿Vienes? —preguntó Leo.", "", ""),
        ("—... y no volvió.", "", ""),
        ("- pan y leche", "", ""),
        ("—iv—", "", ""),
        ("—a casa.", "a", "A"),
    ];
    let input = cases.iter().enumerate().map(|(i, (text, ..))| request(i, "es", text)).collect();
    let answers = match session("es", input) {
        Some(output) => lines(&output),
        None => return,
    };
    for ((text, word, to), answer) in cases.iter().zip(&answers[1..]) {
        let found: Vec<_> = answer["matches"].as_array().unwrap().iter()
            .filter(|m| m["rule"] == "UPPERCASE_SENTENCE_START")
            .map(|m| json!([m["start"], m["replacements"]]))
            .collect();
        let expected: Vec<_> = text.find(word).filter(|_| !word.is_empty())
            .map(|at| json!([text[..at].encode_utf16().count(), [to]]))
            .into_iter().collect();
        assert_eq!(found, expected, "{}", text);
    }
}

/// The text once every alert of the dialogue rules is corrected with its first correction.
#[test]
fn the_dashes_of_dialogue_follow_the_norm() {
    let cases = [
        // the narrator's comment, with a verb of speech and without it
        ("—Es tarde. —dijo Ana.", "—Es tarde —dijo Ana."),
        ("—Es tarde, —le dijo Ana.", "—Es tarde —le dijo Ana."),
        ("—Es tarde—dijo Ana.", "—Es tarde —dijo Ana."),
        ("—Es tarde— dijo Ana.", "—Es tarde —dijo Ana."),
        ("—Es tarde —cerró la puerta.", "—Es tarde. —Cerró la puerta."),
        ("—Es tarde. —cerró la puerta.", "—Es tarde. —Cerró la puerta."),
        ("—¡Es tarde! —se levantó y salió.", "—¡Es tarde! —Se levantó y salió."),
        ("—Me voy ya —se puso en pie—. Es tarde.", "—Me voy ya. —Se puso en pie—. Es tarde."),
        ("―Es tarde. ―dijo Ana―.", "―Es tarde —dijo Ana."),
        ("―Es tarde ―Dijo Ana.", "―Es tarde ―dijo Ana."),
        ("—Es tarde —y le dio el abrigo.", "—Es tarde. —Y le dio el abrigo."),
        ("—Es tarde —y luego, más bajo—. ¿Vienes?", "—Es tarde. —Y luego, más bajo—. ¿Vienes?"),
        // what follows the comment
        ("—Es tarde. —Y luego, más bajo—¿Vienes?", "—Es tarde. —Y luego, más bajo—. ¿Vienes?"),
        ("—Es tarde —dijo Ana— Vámonos.", "—Es tarde —dijo Ana—. Vámonos."),
        ("—Es tarde —dijo Ana.— Vámonos.", "—Es tarde —dijo Ana—. Vámonos."),
        ("—Es tarde —dijo Ana,— vámonos.", "—Es tarde —dijo Ana—, vámonos."),
        ("—¡Bravo! —dijo Ana— ¡bravo!", "—¡Bravo! —dijo Ana—, ¡bravo!"),
        ("—El coche —dijo Ana—es de Leo.", "—El coche —dijo Ana— es de Leo."),
        ("—Es tarde —dijo Ana —. Vámonos.", "—Es tarde —dijo Ana—. Vámonos."),
        ("—Es tarde —dijo Ana — Vámonos.", "—Es tarde —dijo Ana—. Vámonos."),
        ("—Es tarde —dijo Ana—.", "—Es tarde —dijo Ana."),
        ("—Es tarde —dijo Ana—", "—Es tarde —dijo Ana"),
        ("—😀 Es tarde —dijo Ana—.\n—No.", "—😀 Es tarde —dijo Ana.\n—No."),
    ];
    let correct = [
        // examples of the "raya" entry of the Diccionario panhispánico de dudas
        "Esperaba a Emilio ―un gran amigo―. Lamentablemente, no vino.",
        "―Espero que todo salga bien ―dijo Azucena con gesto ilusionado.",
        "―Lo principal es sentirse viva ―añadió Pilar―. Afortunada o desafortunada, pero viva.",
        "―¡Qué le vamos a hacer! ―exclamó resignada doña Patro.",
        "―Está bien ―dijo Carlos―; lo haré, pero que sea la última vez que me lo pides.",
        "―No se moleste. ―Cerró la puerta y salió de mala gana.",
        "―Me voy ya. ―Se puso en pie con gesto decidido―. No hace falta que me acompañe. Conozco el camino.",
        "―¡Esto que has hecho ―gritó― es una auténtica locura!",
        "―Solo nos queda esto ―le enseñó unos pocos billetes― para el resto del viaje.",
        "―Anoche estuve en una fiesta ―me confesó, y añadió―: Conocí a personas muy interesantes.",
        "― no refugiarse debajo de un árbol;",
        "—Vendrá Emilio —un gran amigo—.",
        "—Es tarde. —Y luego, más bajo—: ¿Vienes?",
        "—Si quieres, ven —dijo sonriendo.",
        "—Bueno —dijo apoyándose en la puerta—, si no te molesta…",
        "—¡Claro que no! —La tomó de la mano y tiró de ella—. Tú nunca molestas.",
        "—Hace años que no voy… —Ana hizo una pausa—. Tú sí, ¿no?",
        "—Está bien —dijo Leo; y añadió—: Lo haré.",
        "—¿Vienes —dijo Ana— o te quedas?",
        "—El problema —dijo Ana— es el dinero.",
        "—Mi hermano —y luego el tuyo— vino.",
        "—Trajo pan, vino, etc. —dijo Ana.",
        "—Es de EE. UU. —dijo Ana.",
        "—Este es —dijo Ana— El Quijote.",
        "—Creo —dijo Ana— Pedro vendrá.",
        "—Creo —dijo Ana— Zorbanda vendrá.",
        "—Es tarde —dijo Ana. —Vámonos.",
        "—Es tarde —contestó Ana, la mayor —la que vivía en Soria— y se fue.",
        "El coche —dijo Ana— Es de Leo.",
    ];
    let all: Vec<_> = cases.iter().copied().chain(correct.iter().map(|text| (*text, *text))).collect();
    let input = all.iter().enumerate().map(|(i, (text, _))| request(i, "es", text)).collect();
    let answers = match session("es", input) {
        Some(output) => lines(&output),
        None => return,
    };
    for ((text, expected), answer) in all.iter().zip(&answers[1..]) {
        let mut units: Vec<u16> = text.encode_utf16().collect();
        for m in answer["matches"].as_array().unwrap().iter().rev() {
            if m["category"] == "CORYLUS_DIALOGUE" {
                let range = m["start"].as_u64().unwrap() as usize..m["end"].as_u64().unwrap() as usize;
                units.splice(range, m["replacements"][0].as_str().unwrap().encode_utf16());
            }
        }
        assert_eq!(&String::from_utf16(&units).unwrap(), expected, "{}", text);
    }
}

#[test]
fn an_alert_that_corylus_can_hide_gives_way_to_another() {
    // each text has a redundancy or a pronoun on the words of another alert
    let cases = [
        ("Nosotros salió afuera.", "AGREEMENT_VERBS", 9, 14),
        ("La la dije que viniera pronto.", "SPANISH_WORD_REPEAT_RULE", 0, 5),
    ];
    let input = cases.iter().enumerate().map(|(i, case)| request(i, "es", case.0)).collect();
    let answers = match session("es", input) {
        Some(output) => lines(&output),
        None => return,
    };
    for ((text, category, start, end), answer) in cases.iter().zip(&answers[1..]) {
        let matches = answer["matches"].as_array().unwrap().iter();
        let found: Vec<_> = matches.map(|m| json!([m["category"], m["start"], m["end"]])).collect();
        assert_eq!(found, [json!([category, start, end])], "{}", text);
    }
}
