# Design

## 1. Categories
`CORYLUS_DIALOGUE`, `CORYLUS_REDUNDANCY` and `CORYLUS_PRONOUNS`. Corylus shows the first as errors, the second as style, and hides the third until the writer asks for it. The engine sends all of them and knows nothing about the switches.

## 2. Precision before coverage
A rule enters only with a pattern that is wrong nearly always. For pronouns, the indirect object must be certain from the sentence, as in "la dije que". Leísmo for one man ("a Pedro le vieron") is accepted by the Academy and is not flagged.

## 3. A hidden alert must not hide a visible one
The engine keeps one of two overlapping alerts. Alerts of `CORYLUS_PRONOUNS` never remove an alert of another category.

## 4. Measurement
Spanish public-domain prose, at least 50,000 words from three or more books, kept out of git. The change records counts per rule and the share of false alerts in a hand-read sample of up to 30 per rule. A rule with more than 1 false alert in 10 is narrowed or removed. For `CORYLUS_PRONOUNS` old books are a hard test: laísmo is frequent in them, so real cases count as right.

## 5. What each rule flags
- A redundancy covers the verb and the adverb, "Subió arriba" → "Subió". An empty correction for "arriba" alone would leave two spaces.
- A pronoun covers only the pronoun. For the plural direct object the correction is "los" or "las": the sentence rarely says which.
- `GUION_LARGO` does not see a hyphen with a space on both sides ("—Hola - dijo Ana"). The own rule for the space after the dash corrects both in one step.

## 6. Left out for precision
- "salir fuera": it also means to leave town.
- "volver a repetirlo", with the pronoun attached: correct when something is said for the third time.
- "lo dije que": "lo" is often what was said. Loísmo is flagged in "los dije que", "lo pregunté si", "lo dio un golpe", "lo duele".
- "les" with a verb in first or second person, or after "ustedes": it can be the polite form, which the Academy accepts.

## 7. Known false alerts
- "—No sé" and "—Contesté ayer" on two lines with a single line break: the engine reads one sentence and flags "Contesté". With an empty line between them it does not.
- "—Hola —dijo Ana. — Es tarde.": the dash closes, but the alert joins it to "Es".
- "- Leche" as a text of its own: `GUION_LARGO` takes the list marker for a dash. Pending, owner Ludo: check in `cor-1yt.3` whether Corylus sends list markers to the engine.

The numbers are in [measurement.md](measurement.md).
