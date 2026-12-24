# Design

## 1. Categories
`CORYLUS_DIALOGUE`, `CORYLUS_REDUNDANCY` and `CORYLUS_PRONOUNS`. Corylus shows the first as errors, the second as style, and hides the third until the writer asks for it. The engine sends all of them and knows nothing about the switches.

## 2. Precision before coverage
A rule enters only with a pattern that is wrong nearly always. For pronouns, the indirect object must be certain from the sentence, as in "la dije que". Leísmo for one man ("a Pedro le vieron") is accepted by the Academy and is not flagged.

## 3. A hidden alert must not hide a visible one
The engine keeps one of two overlapping alerts. The writer can hide `CORYLUS_PRONOUNS` and `CORYLUS_REDUNDANCY`, so an alert of these never removes an alert of another category: "Nosotros salió afuera" gives the agreement alert, not the redundancy. The protection is in the program, not in the data, so both ship together as version 0.2.0.

## 4. Measurement
Spanish public-domain prose, at least 50,000 words from three or more books, kept out of git. The change records counts per rule and the share of false alerts in a hand-read sample of up to 30 per rule. A rule with more than 1 false alert in 10 is narrowed or removed. For `CORYLUS_PRONOUNS` old books are a hard test: laísmo is frequent in them, so real cases count as right.

## 5. What each rule flags
- A redundancy covers the verb and the adverb, "Subió arriba" → "Subió". An empty correction for "arriba" alone would leave two spaces.
- A pronoun covers only the pronoun. For the plural direct object the correction is "los" or "las": the sentence rarely says which.
- The capital in the verb of speech is also flagged after "?", "!" and "...", but not after a line break, which starts the line of another speaker.
- `GUION_LARGO` does not flag a hyphen that opens the text and has a space after it: it is the mark of a list. It also does not see a hyphen with a space on both sides ("—Hola - dijo Ana"). The own rule for the space after the dash corrects both in one step.

## 6. Left out for precision
- "salir fuera": it also means to leave town.
- "volver a repetirlo", with the pronoun attached: correct when something is said for the third time.
- "lo dije que" and "lo pregunté si": "lo" is often what was said or asked. Loísmo is flagged in "los dije que", "los pregunté si", "lo dio un golpe", "lo duele".
- "las ordenes que", "la suplica que", "la replica que": nouns without their accent, not verbs.
- "que les mataron", "que les encontraron": "les" can be the person who lost something.
- "les" with a verb in first or second person, or after "ustedes": it can be the polite form, which the Academy accepts.

## 7. Known false alerts
- "—Señoras, nadie les ve.": the polite plural, when "ustedes" is not next to "les".
- "La carta —la contestó ayer— seguía", "La contraseña la dijo: «luna»": "la" is a thing, not a person.
- "—Hola —dijo Ana. — Es tarde.": the dash closes, but the alert joins it to "Es".

The numbers are in [measurement.md](measurement.md).
