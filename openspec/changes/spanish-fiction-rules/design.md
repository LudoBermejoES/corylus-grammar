# Design

## 1. Categories
`CORYLUS_DIALOGUE`, `CORYLUS_REDUNDANCY` and `CORYLUS_PRONOUNS`. Corylus shows the first as errors, the second as style, and hides the third until the writer asks for it. The engine sends all of them and knows nothing about the switches.

## 2. Precision before coverage
A rule enters only with a pattern that is wrong nearly always. For pronouns, the indirect object must be certain from the sentence, as in "la dije que". Leísmo for one man ("a Pedro le vieron") is accepted by the Academy and is not flagged.

## 3. A hidden alert must not hide a visible one
The engine keeps one of two overlapping alerts. The writer can hide `CORYLUS_PRONOUNS` and `CORYLUS_REDUNDANCY`, so an alert of these never removes an alert of another category: "Nosotros salió afuera" gives the agreement alert, not the redundancy. The protection is in the program, not in the data, so both ship together, from version 0.2.0.

## 4. Measurement
Spanish public-domain prose, at least 50,000 words from three or more books, kept out of git. The change records counts per rule and the share of false alerts in a hand-read sample of up to 30 per rule. A rule with more than 1 false alert in 10 is narrowed or removed. A rule for a mistake that published prose almost never has, as `DOS_VERBOS_SEGUIDOS`, is measured by false alerts per 100,000 words instead: at most one. For `CORYLUS_PRONOUNS` old books are a hard test: laísmo is frequent in them, so real cases count as right.

## 5. What each rule flags
- A redundancy covers the verb and the adverb, "Subió arriba" → "Subió". An empty correction for "arriba" alone would leave two spaces.
- A pronoun covers only the pronoun. For the plural direct object the correction is "los" or "las": the sentence rarely says which.
- The capital in the verb of speech is also flagged after "?", "!" and "...", but not after a line break, which starts the line of another speaker.
- `GUION_LARGO` does not flag a hyphen with a space after it. The own rule for the space after the dash corrects both mistakes in one step: "—Hola - dijo Ana".
- "- Hola - dijo Ana." is dialogue only if a comment of the narrator follows in the line: a dash and a verb of speech, not before "que" or "si". A form that is also an order or a noun counts only before a name or "él", "ella". Without the comment the text is the item of a list, "- pan" or "- Comprar pan - pide factura", and has no alert of these rules for a space. "¿" and "¡" are no evidence: "- ¿Quién lo mató?" is also a note.
- That text does reach the engine. Corylus sends one paragraph at a time. It turns "- " into a list when it is typed or read from a file, and the hyphen is not in the text; but text pasted with "- " stays a paragraph and is saved as "\- ", and "– " is never a list. Items of a pasted list arrive in the same way.
- "les" is flagged only in the narrator's words. In what is said aloud it can always be "ustedes": after the dash, or between quotation marks. In narration it is not flagged with "ustedes" or with a vocative such as "señoras," in the sentence.

- The dashes around the comment of the narrator are read in Rust, `dialogue.rs`, over the whole line: a pattern sees one sentence, and ". —" ends it. The norm is the "raya" entry of the Diccionario panhispánico de dudas, 2nd edition, sections 2.1, 2.3 and 3. Its examples are test cases.
- That entry writes the dash as "―", the horizontal bar. The engine reads it as "—", and its corrections give "—".
- "— expresiva," is the item of a list, as in section 3.2; "— La entonación es clara." looks like dialogue with a space and is flagged.

- `DOS_VERBOS_SEGUIDOS` flags two finite verbs of the same person in a row. `DOS_VERBOS` of LanguageTool, off by default, cannot reach "Todo se fue iba" or "Ella vino llegó": it allows no pronoun between the start of the sentence and the verbs. It gives no correction, because the sentence does not say which verb is left over.
- Between the last sign, or the start of the sentence, and the two verbs there can be no word that opens a clause: in "el que vino llegó" and "cuando llegó vio" the two verbs are right.

## 6. Left out for precision
- Two verbs in a row after "que", "cuando", "si" and the like: "Dijo que ella vino llegó tarde".
- Two verbs in a row when the first is "haber", which LanguageTool corrects better in "han encontraron"; can drop its "que" ("creo recuerda", "dice viene"); has a capital, because it can be a name ("Leo"); or comes after "y", "o" or "ni".
- Adjectives and nouns that LanguageTool reads as verbs: "despierta estaba la niña", "preciso era", "muy corta tenía la falda". They are a list of words in `build/es-fiction.xml`.
- Two verbs with a pronoun between them, "Ella vio se fue": "Nada más llegó se sentó" is right.
- Two verbs in a row after a sign that does not close the clause: "Cuando el viejo capitán, cansado, llegó vio la casa".
- Two verbs in a row of "nosotros", "tú" or "vosotros".
- "salir fuera": it also means to leave town.
- "volver a repetirlo", with the pronoun attached: correct when something is said for the third time.
- "lo dije que" and "lo pregunté si": "lo" is often what was said or asked. Loísmo is flagged in "los dije que", "los pregunté si", "lo dio un golpe", "lo duele".
- "las ordenes que", "la suplica que", "la replica que": nouns without their accent, not verbs.
- "que les mataron", "que les encontraron": "les" can be the person who lost something.
- "les" with a verb in first or second person, or after "ustedes": it can be the polite form, which the Academy accepts.

## 7. Known false alerts
- "La contraseña la dijo: «luna»": "la" is a thing, not a person.
- "Comprar pan - pide factura", the item of a real list: its hyphen does not reach the engine, and "- pide" looks like "- pide Ana".
- "—¿Vienes?" and "—Contesté ayer." on two lines of a file without an empty line between them: Corylus joins them with a space, and "Contesté" looks like the verb of the narrator.

- "—Creo —dijo Ana— Leo vendrá.": "Leo" is also a verb, so it looks like a new sentence.
- Words written as a character says them, "me da monea", and a saying used as a noun without quotation marks: "el refrán de el buen paño en el arca se vende era verdad".
- Two lines of verse without a sign between them, "El viento vino" and "llegó la noche": a pattern does not see the line break.

## 8. Known mistakes that are not flagged
- "—Es tarde —dijo Ana. —Vámonos.": it can be the line of another speaker.
- "—Venga dijo Ana.", without the dash of the comment: "—Eso dijo Ana." is correct.
- "—Es tarde —sonrió Ana.": many writers use it as a verb of speech.
- "—Es tarde —entregó el paquete.": the verbs of action are a short list.
- "- Hola", "- ¿Vienes?", without a comment of the narrator.
- The hyphen of "- Hola - dijo Ana." when Corylus made a list of it, typed or read from a file: only "- dijo" is flagged.
- "—A los niños les vieron ayer.": leísmo in what is said aloud.
- "En una carta —que ella rasgó— la juraba": without a dash that opens speech, "—la" is not flagged.

The numbers are in [measurement.md](measurement.md).
