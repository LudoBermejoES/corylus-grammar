# Spec Delta

## Purpose

Defines the engine's own Spanish rules for fiction, beyond LanguageTool's, and the precision they must have.

## ADDED Requirements

### Requirement: Dialogue punctuation
The engine SHALL flag, in Spanish, a hyphen or short dash used as a dialogue dash, a space after an opening dash, and a capital letter in the verb of speech that follows, on the same line, words without closing punctuation or with "?", "!" or "...". It SHALL offer the correction.

#### Scenario: Hyphen for a dash
- **WHEN** the text is "-Hola -dijo Ana."
- **THEN** both hyphens are flagged with "—"

#### Scenario: Capital in the verb of speech
- **WHEN** the text is "—Hola —Dijo Ana."
- **THEN** "Dijo" is flagged with "dijo"

#### Scenario: Capital after a closing sign
- **WHEN** the text is "—¿Vienes? —Preguntó Leo."
- **THEN** "Preguntó" is flagged with "preguntó"

#### Scenario: Line that starts with a small letter
- **WHEN** the text is "—¿vienes conmigo? —preguntó Leo."
- **THEN** "vienes" is flagged with "Vienes", and "preguntó" is not flagged

#### Scenario: Line of another speaker
- **WHEN** the text is "—¿Vienes?", a line break and "—Contesté ayer."
- **THEN** no alert of these rules is given

#### Scenario: Hyphen with a space in dialogue
- **WHEN** the text is "- Hola - dijo Ana."
- **THEN** "- Hola" is flagged with "—Hola", and "- dijo" with "—dijo"

#### Scenario: Item of a list
- **WHEN** the text is "- pan", "- 2 huevos" or "- Comprar pan - urgente"
- **THEN** no alert of these rules is given

#### Scenario: Closing dash
- **WHEN** the text is "—Hola —dijo Ana. — Es tarde."
- **THEN** no alert of these rules is given

#### Scenario: Correct dialogue
- **WHEN** the text is "—¿Vienes? —dijo Ana—. Es tarde."
- **THEN** no alert of these rules is given

### Requirement: Dashes around the narrator's comment
In a Spanish line that opens with a dash, the engine SHALL flag, with a correction, what goes against the norm around the comment of the narrator:
- a comment with a verb of speech after a full stop or a comma, or without the space before its dash;
- a comment without a verb of speech that starts in lower case, when what is said ends there;
- after the comment, punctuation that is missing or stands before the closing dash;
- a closing dash with a space before it, glued to the next word, or with no more speech after it.

#### Scenario: Full stop before a verb of speech
- **WHEN** the text is "—Es tarde. —dijo Ana."
- **THEN** the correction gives "—Es tarde —dijo Ana."

#### Scenario: Comment that tells an action
- **WHEN** the text is "—Es tarde —cerró la puerta."
- **THEN** the correction gives "—Es tarde. —Cerró la puerta."

#### Scenario: No punctuation after the comment
- **WHEN** the text is "—Es tarde. —Y luego, más bajo—¿Vienes?"
- **THEN** the closing dash is flagged with "—. " and "—: "

#### Scenario: Useless closing dash
- **WHEN** the text is "—Es tarde —dijo Ana—."
- **THEN** the correction gives "—Es tarde —dijo Ana."

#### Scenario: Comment of the one who speaks
- **WHEN** the text is "—Vendrá Emilio —un gran amigo—."
- **THEN** no alert of these rules is given

#### Scenario: Horizontal bar
- **WHEN** the dashes of a text are "―"
- **THEN** it has the same alerts as with "—"

#### Scenario: Comment inside a sentence
- **WHEN** the text is "—El problema —dijo Ana— es el dinero."
- **THEN** no alert of these rules is given

### Requirement: Neuter article before "que"
The engine SHALL flag "los que" after "nada", "todo", "algo", "eso", "esto" or "aquello" and a singular form of "ser" or "parecer", with "lo".

#### Scenario: Plural for neuter
- **WHEN** the text is "Todo era los que esperaba."
- **THEN** "los" is flagged with "lo"

#### Scenario: Plural subject
- **WHEN** the text is "Ellos eran los que esperaba."
- **THEN** no alert of these rules is given

### Requirement: Redundancies
The engine SHALL flag redundancies such as "subir arriba", "bajar abajo", "entrar adentro", "salir afuera" and "volver a repetir" in every tense, with a correction where removing words is enough.

#### Scenario: Redundant adverb
- **WHEN** the text is "Subió arriba para buscar el abrigo."
- **THEN** "arriba" is flagged as redundant

#### Scenario: Adverb with its own meaning
- **WHEN** the text is "Subió arriba del todo."
- **THEN** no alert of these rules is given

### Requirement: Pronoun usage
The engine SHALL flag laísmo and loísmo where the sentence makes the indirect object certain, and leísmo for a plural direct object in the narrator's words, where "les" cannot be "ustedes". These alerts SHALL have their own category.

#### Scenario: Laísmo
- **WHEN** the text is "La dije que viniera pronto."
- **THEN** "La" is flagged with "Le", in the category of pronoun usage

#### Scenario: Direct object
- **WHEN** the text is "La verdad la dije yo."
- **THEN** no alert of these rules is given

#### Scenario: Polite plural
- **WHEN** the text is "—Señoras, nadie les ve."
- **THEN** no alert of these rules is given

#### Scenario: Leísmo in narration
- **WHEN** the text is "Cuando llegaron, nadie les conocía."
- **THEN** "les" is flagged with "los" and "las"

#### Scenario: Accepted leísmo
- **WHEN** the text is "A Pedro le vieron ayer."
- **THEN** no alert of these rules is given

### Requirement: Two finite verbs in a row
The engine SHALL flag, in Spanish, two finite verbs of the same person in a row that an unfinished edit left, where no word that opens a clause comes before them. It SHALL give no correction.

#### Scenario: Verb left over
- **WHEN** the text is "Todo se fue iba al infierno." or "Ella vino llegó tarde."
- **THEN** "fue iba" and "vino llegó" are flagged

#### Scenario: Noun with the form of a verb
- **WHEN** the text is "El vino llegó tarde."
- **THEN** no alert of this rule is given

#### Scenario: Verb of another clause
- **WHEN** the text is "El que vino llegó tarde.", "Lo que dijo era verdad." or "Cuando llegó vio la casa."
- **THEN** no alert of this rule is given

#### Scenario: Verb without its "que"
- **WHEN** the text is "Creo recuerda la casa." or "Dice viene mañana."
- **THEN** no alert of this rule is given

### Requirement: Own rules do not disturb the others
With the own categories removed and `GUION_LARGO` excepted, the alerts for the parity sentences SHALL be the same as before this change. An alert of pronoun usage or of redundancy SHALL NOT remove an alert of another category.

#### Scenario: Same alerts as before
- **WHEN** the Spanish parity sentences are checked before and after
- **THEN** the only differences are alerts of the own categories and of `GUION_LARGO`, or alerts of LanguageTool that overlap an alert of the dialogue category, each listed

#### Scenario: Redundancy on another error
- **WHEN** the text is "Nosotros salió afuera."
- **THEN** the alert is the one of agreement

### Requirement: Measured precision
Each own rule SHALL give at most one false alert in ten on Spanish public-domain prose, with the counts recorded in the change. A rule for a mistake that published prose almost never has SHALL instead give at most one false alert per 100,000 words.

#### Scenario: A rule fails
- **WHEN** a rule gives more false alerts than that
- **THEN** it is narrowed or left out of the data file
