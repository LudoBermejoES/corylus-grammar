# Design

## 1. Categories
`CORYLUS_DIALOGUE`, `CORYLUS_REDUNDANCY` and `CORYLUS_PRONOUNS`. Corylus shows the first as errors, the second as style, and hides the third until the writer asks for it. The engine sends all of them and knows nothing about the switches.

## 2. Precision before coverage
A rule enters only with a pattern that is wrong nearly always. For pronouns, the indirect object must be certain from the sentence, as in "la dije que". Leísmo for one man ("a Pedro le vieron") is accepted by the Academy and is not flagged.

## 3. A hidden alert must not hide a visible one
The engine keeps one of two overlapping alerts. Alerts of `CORYLUS_PRONOUNS` never remove an alert of another category.

## 4. Measurement
Spanish public-domain prose, at least 50,000 words from three or more books, kept out of git. The change records counts per rule and the share of false alerts in a hand-read sample of up to 30 per rule. A rule with more than 1 false alert in 10 is narrowed or removed. For `CORYLUS_PRONOUNS` old books are a hard test: laísmo is frequent in them, so real cases count as right.
