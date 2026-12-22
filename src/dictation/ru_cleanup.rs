//! Deterministic Level 1 cleanup for Russian (Cyrillic) dictations.
//!
//! Runs locally with zero network calls or extra dependencies, inside
//! `Clean up what I say` (`cleanup::stage`) whenever Russian is selected or
//! detected. Five passes run in order:
//!
//! 1. Hesitations and obvious phrase-boundary filler interjections
//!    (preserving meaningful words).
//! 2. Consecutive word and short-phrase stutter collapsing (preserving casing
//!    and punctuation).
//! 3. Basic Russian ITN for spoken numbers, decimals, and percentages (leaving
//!    idiomatic phrases untouched).
//! 4. Context-aware email and URL assembly (`собака` → `@`, `точка` → `.`,
//!    `слэш` → `/`, `дефис`/`тире` → `-`, `нижнее подчёркивание` → `_`) only
//!    in email/domain/URL contexts.
//! 5. Final typography hygiene (double spaces, dangling commas, sentence-start
//!    capitalization).

/// Profile name recorded in `ProcessingObservation` when Level 1 runs.
pub(crate) const PROFILE: &str = "Clean up what I say (ru)";

/// Whether `language` explicitly names Russian (`"ru"`, `"ru-RU"`, `"ru_RU"`).
pub(crate) fn applies_to(language: &str) -> bool {
    let primary = language.trim().split(['-', '_']).next().unwrap_or_default();
    primary.eq_ignore_ascii_case("ru")
}

/// Whether `text` contains at least one Cyrillic letter.
pub(crate) fn has_cyrillic(text: &str) -> bool {
    text.chars().any(is_cyrillic_letter)
}

/// Whether Level 1 Russian cleanup applies to this dictation:
/// - explicitly Russian (`ru`, `ru-RU`, …),
/// - `"auto"` where the speech model reported Russian (`heard = Some("ru*")`),
/// - `"auto"` where the model didn't report a language (`heard = None`) and
///   the transcript contains Cyrillic letters.
pub(crate) fn applies_to_dictation(language: &str, heard: Option<&str>, text: &str) -> bool {
    if applies_to(language) {
        return true;
    }
    let is_auto = language
        .trim()
        .eq_ignore_ascii_case(crate::transcription::models::AUTO_LANGUAGE);
    if !is_auto {
        return false;
    }
    match heard {
        Some(h) => applies_to(h),
        None => has_cyrillic(text),
    }
}

/// Runs all deterministic Level 1 Russian cleanup passes on `transcript`.
pub(crate) fn apply(transcript: &str) -> String {
    if transcript.trim().is_empty() {
        return transcript.to_owned();
    }
    let step1 = remove_fillers(transcript);
    let step2 = collapse_repeats(&step1);
    let step3 = collapse_self_corrections(&step2);
    let step4 = normalize_numbers(&step3);
    let step5 = format_emails_and_urls(&step4);
    tidy_text(&step5)
}

fn is_cyrillic_letter(c: char) -> bool {
    matches!(c, '\u{0400}'..='\u{04FF}') && c.is_alphabetic()
}

fn is_space(c: char) -> bool {
    c.is_whitespace() && c != '\n'
}

fn joins_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '\'' | '’' | '_')
}

// ---------------------------------------------------------------------------
// Pass 1: Hesitations and phrase-boundary filler interjections
// ---------------------------------------------------------------------------

fn remove_fillers(text: &str) -> String {
    let without_hesitations = super::filler_words::apply_matching(text, is_russian_hesitation);
    remove_boundary_fillers(&without_hesitations)
}

/// Matches Russian hesitation sounds, lowercase or capitalized (never ALL CAPS):
/// `э+`, `эм+`, `хм+`, `гм+`, `а{2,}`, `м{3,}` (and hyphenated `э-э`, `м-м`, `а-а`, `гм-гм`).
/// Leaves `"а"` (conjunction) and `"мм"` (millimetres) untouched.
fn is_russian_hesitation(word: &[char]) -> bool {
    let parts: Vec<&[char]> = word.split(|&c| c == '-').collect();
    if parts.iter().any(|p| p.is_empty()) {
        return false;
    }
    let hyphenated = parts.len() > 1;
    let letters: Vec<char> = parts.concat();
    let Some(runs) = letter_runs(&letters) else {
        return false;
    };
    let shape: String = runs.iter().map(|(c, _)| *c).collect();
    match shape.as_str() {
        "э" | "эм" | "хм" | "гм" => true,
        "гмгм" | "хмхм" => hyphenated,
        "а" => runs[0].1 >= 2,
        "м" => runs[0].1 >= 3 || (hyphenated && runs[0].1 >= 2),
        _ => false,
    }
}

fn letter_runs(word: &[char]) -> Option<Vec<(char, usize)>> {
    let (&first, rest) = word.split_first()?;
    if rest.iter().any(|c| !c.is_lowercase()) {
        return None;
    }
    let mut runs: Vec<(char, usize)> = Vec::new();
    for c in std::iter::once(first)
        .flat_map(char::to_lowercase)
        .chain(rest.iter().copied())
    {
        match runs.last_mut() {
            Some((last, count)) if *last == c => *count += 1,
            _ => runs.push((c, 1)),
        }
    }
    Some(runs)
}

/// Sentence-initial parenthetical fillers and "water" openings followed by `,`
/// or `...` (only when more words follow in the sentence, so standalone "Ну." stays).
const INITIAL_BOUNDARY_FILLERS: &[&[&str]] = &[
    &["как", "бы", "сказать"],
    &["по", "сути", "дела"],
    &["на", "самом", "деле"],
    &["короче", "говоря"],
    &["честно", "говоря"],
    &["так", "сказать"],
    &["так", "скажем"],
    &["скажем", "так"],
    &["в", "общем-то"],
    &["в", "принципе"],
    &["в", "общем"],
    &["по", "сути"],
    &["ну", "смотри"],
    &["ну", "вот"],
    &["как", "бы"],
    &["короче"],
    &["типа"],
    &["блин"],
    &["ну"],
];

/// Mid-sentence parenthetical fillers enclosed in commas on BOTH sides
/// (`, типа,`, `, короче,`, `, в принципе,`, `, на самом деле,`, etc.).
const MEDIAL_BOUNDARY_FILLERS: &[&[&str]] = &[
    &["как", "бы", "сказать"],
    &["по", "сути", "дела"],
    &["на", "самом", "деле"],
    &["короче", "говоря"],
    &["честно", "говоря"],
    &["так", "сказать"],
    &["так", "скажем"],
    &["скажем", "так"],
    &["в", "общем-то"],
    &["в", "принципе"],
    &["по", "сути"],
    &["как", "бы"],
    &["короче"],
    &["типа"],
    &["блин"],
];

#[derive(Clone, Debug)]
struct Token {
    is_word: bool,
    text: String,
}

fn tokenize(text: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut current_word: Option<bool> = None;
    for (idx, c) in text.char_indices() {
        let w = joins_word(c);
        if current_word.is_some_and(|cw| cw != w) {
            out.push(Token {
                is_word: current_word.unwrap_or(false),
                text: text[start..idx].to_owned(),
            });
            start = idx;
        }
        current_word = Some(w);
    }
    if let Some(w) = current_word {
        out.push(Token {
            is_word: w,
            text: text[start..].to_owned(),
        });
    }
    out
}

fn join_tokens(tokens: &[Token]) -> String {
    let mut out = String::new();
    for t in tokens {
        out.push_str(&t.text);
    }
    out
}

fn is_single_space(gap: &str) -> bool {
    !gap.is_empty() && gap.chars().all(is_space)
}

fn is_comma_or_ellipsis_gap(gap: &str) -> bool {
    let trimmed = gap.trim_matches(is_space);
    matches!(trimmed, "," | "..." | "…")
}

fn is_comma_gap(gap: &str) -> bool {
    gap.trim_matches(is_space) == ","
}

fn is_sentence_boundary_gap(gap: &str) -> bool {
    let trimmed = gap.trim_matches(is_space);
    trimmed.contains('\n')
        || trimmed.ends_with('.')
        || trimmed.ends_with('!')
        || trimmed.ends_with('?')
}

fn match_phrase_at(tokens: &[Token], start: usize, phrase: &[&str]) -> Option<usize> {
    let mut idx = start;
    for (i, &expected) in phrase.iter().enumerate() {
        let tok = tokens.get(idx)?;
        if !tok.is_word || tok.text.to_lowercase() != expected {
            return None;
        }
        // Never strip ALL CAPS acronyms/emphasis.
        if tok.text.chars().count() > 1 && tok.text.chars().all(|c| !c.is_lowercase()) {
            return None;
        }
        idx += 1;
        if i + 1 < phrase.len() {
            let gap = tokens.get(idx)?;
            if gap.is_word || !is_single_space(&gap.text) {
                return None;
            }
            idx += 1;
        }
    }
    Some(idx)
}

fn has_following_word_in_sentence(tokens: &[Token], from: usize) -> bool {
    for tok in &tokens[from..] {
        if tok.is_word {
            return true;
        }
        if is_sentence_boundary_gap(&tok.text) {
            return false;
        }
    }
    false
}

fn capitalize_first_char(s: &str) -> String {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(s.len());
    out.extend(first.to_uppercase());
    out.push_str(chars.as_str());
    out
}

fn remove_boundary_fillers(text: &str) -> String {
    let tokens = tokenize(text);
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len());
    let mut i = 0;
    let mut pending_cap = false;

    while i < tokens.len() {
        let at_sentence_start = out.is_empty()
            || out
                .last()
                .is_some_and(|t| !t.is_word && is_sentence_boundary_gap(&t.text));

        // 1. Sentence-initial boundary filler: "Ну, я думаю..." -> "Я думаю..."
        if at_sentence_start && tokens[i].is_word {
            let matched = INITIAL_BOUNDARY_FILLERS
                .iter()
                .find_map(|phrase| match_phrase_at(&tokens, i, phrase));
            if let Some(end) = matched
                && let Some(after) = tokens.get(end)
                && !after.is_word
                && is_comma_or_ellipsis_gap(&after.text)
                && has_following_word_in_sentence(&tokens, end + 1)
            {
                let was_capitalized = tokens[i]
                    .text
                    .chars()
                    .next()
                    .is_some_and(char::is_uppercase);
                pending_cap = pending_cap || was_capitalized;
                i = end + 1;
                continue;
            }
        }

        // 2. Medial comma-enclosed filler: "мы, типа, пошли" -> "мы пошли"
        if !at_sentence_start
            && tokens[i].is_word
            && let Some(prev) = out.last()
            && !prev.is_word
            && is_comma_gap(&prev.text)
        {
            let matched = MEDIAL_BOUNDARY_FILLERS
                .iter()
                .find_map(|phrase| match_phrase_at(&tokens, i, phrase));
            if let Some(end) = matched
                && let Some(after) = tokens.get(end)
                && !after.is_word
                && is_comma_gap(&after.text)
            {
                // Avoid stripping comparative "короче, чем".
                let next_is_chem = tokens
                    .get(end + 1)
                    .is_some_and(|t| t.is_word && t.text.to_lowercase() == "чем");
                if !next_is_chem {
                    out.pop();
                    out.push(Token {
                        is_word: false,
                        text: " ".to_owned(),
                    });
                    i = end + 1;
                    continue;
                }
            }
        }

        if pending_cap && tokens[i].is_word {
            out.push(Token {
                is_word: true,
                text: capitalize_first_char(&tokens[i].text),
            });
            pending_cap = false;
        } else {
            out.push(tokens[i].clone());
        }
        i += 1;
    }

    join_tokens(&out)
}

// ---------------------------------------------------------------------------
// Pass 2: Collapse consecutive word and short-phrase repeats (stutters)
// ---------------------------------------------------------------------------

/// Words that legitimately repeat in Russian without being a stutter.
const PROTECTED_REPEATS: &[&str] = &["чуть", "еле", "едва", "давным", "точь", "очень"];

fn is_stutter_gap(gap: &str) -> Option<bool> {
    if is_single_space(gap) {
        return Some(false);
    }
    let trimmed = gap.trim_start_matches(is_space);
    let rest = trimmed
        .strip_prefix("...")
        .or_else(|| trimmed.strip_prefix('…'))?;
    (!rest.is_empty() && rest.chars().all(is_space)).then_some(true)
}

fn is_numeric_word(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

fn is_capitalized_proper_mid(word: &str) -> bool {
    let mut chars = word.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_uppercase() && chars.any(char::is_lowercase)
}

fn collapse_repeats(text: &str) -> String {
    let tokens = tokenize(text);
    // First collapse 2-word and 3-word phrase repeats, then single-word stutters.
    let tokens = collapse_ngram_repeats(tokens, 3);
    let tokens = collapse_ngram_repeats(tokens, 2);
    let tokens = collapse_single_repeats(tokens);
    join_tokens(&tokens)
}

fn collapse_single_repeats(tokens: Vec<Token>) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        let tok = &tokens[i];
        if !tok.is_word || is_numeric_word(&tok.text) {
            out.push(tok.clone());
            i += 1;
            continue;
        }
        let lower = tok.text.to_lowercase();
        if PROTECTED_REPEATS.contains(&lower.as_str()) {
            out.push(tok.clone());
            i += 1;
            continue;
        }
        out.push(tok.clone());
        i += 1;

        while let (Some(gap), Some(next)) = (tokens.get(i), tokens.get(i + 1)) {
            if gap.is_word || !next.is_word {
                break;
            }
            let Some(is_pause) = is_stutter_gap(&gap.text) else {
                break;
            };
            // Don't collapse when the second word is capitalized without a pause (proper noun).
            if !is_pause && is_capitalized_proper_mid(&next.text) {
                break;
            }
            if next.text.to_lowercase() != lower {
                break;
            }
            i += 2;
        }
    }
    out
}

fn collapse_ngram_repeats(tokens: Vec<Token>, n: usize) -> Vec<Token> {
    let span = 2 * n - 1; // n words + (n - 1) single-space gaps
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len());
    let mut i = 0;

    while i < tokens.len() {
        if i + span + 1 + span <= tokens.len() && tokens[i].is_word {
            let first_ok = (0..n).all(|k| {
                let w = &tokens[i + 2 * k];
                w.is_word && !is_numeric_word(&w.text)
            }) && (0..n - 1).all(|k| {
                let g = &tokens[i + 2 * k + 1];
                !g.is_word && is_single_space(&g.text)
            });

            if first_ok {
                let between = &tokens[i + span];
                if !between.is_word && is_stutter_gap(&between.text).is_some() {
                    let second_start = i + span + 1;
                    let matches_second = (0..n).all(|k| {
                        let w1 = &tokens[i + 2 * k];
                        let w2 = &tokens[second_start + 2 * k];
                        w2.is_word && w1.text.to_lowercase() == w2.text.to_lowercase()
                    }) && (0..n - 1).all(|k| {
                        let g2 = &tokens[second_start + 2 * k + 1];
                        !g2.is_word && is_single_space(&g2.text)
                    });

                    if matches_second {
                        // Emit the first occurrence (preserving its casing) and skip all consecutive repeats.
                        out.extend_from_slice(&tokens[i..i + span]);
                        let mut cursor = second_start + span;
                        while cursor + 1 + span <= tokens.len() {
                            let sep = &tokens[cursor];
                            if sep.is_word || is_stutter_gap(&sep.text).is_none() {
                                break;
                            }
                            let next_start = cursor + 1;
                            let next_matches = (0..n).all(|k| {
                                let w1 = &tokens[i + 2 * k];
                                let w2 = &tokens[next_start + 2 * k];
                                w2.is_word && w1.text.to_lowercase() == w2.text.to_lowercase()
                            }) && (0..n - 1).all(|k| {
                                let g2 = &tokens[next_start + 2 * k + 1];
                                !g2.is_word && is_single_space(&g2.text)
                            });
                            if next_matches {
                                cursor = next_start + span;
                            } else {
                                break;
                            }
                        }
                        i = cursor;
                        continue;
                    }
                }
            }
        }
        out.push(tokens[i].clone());
        i += 1;
    }

    out
}

// ---------------------------------------------------------------------------
// Pass 2.5: Collapse spoken self-corrections (", точнее ...", ", ой нет, ...")
// ---------------------------------------------------------------------------

fn prep_group(word: &str) -> Option<&'static str> {
    match word {
        "в" | "во" => Some("в"),
        "с" | "со" => Some("с"),
        "к" | "ко" => Some("к"),
        "о" | "об" | "обо" => Some("о"),
        "на" => Some("на"),
        "за" => Some("за"),
        "по" => Some("по"),
        "до" => Some("до"),
        "от" | "ото" => Some("от"),
        "из" | "изо" => Some("из"),
        "у" => Some("у"),
        "для" => Some("для"),
        "через" => Some("через"),
        _ => None,
    }
}

fn match_correction_cue(tokens: &[Token], start: usize) -> Option<(usize, bool)> {
    let w0 = tokens.get(start)?;
    if !w0.is_word {
        return None;
    }
    let l0 = w0.text.to_lowercase();

    // ", ой нет, <replacement>"
    if l0 == "ой"
        && let (Some(g1), Some(w1), Some(g2)) = (
            tokens.get(start + 1),
            tokens.get(start + 2),
            tokens.get(start + 3),
        )
        && !g1.is_word
        && is_single_space(&g1.text)
        && w1.is_word
        && w1.text.to_lowercase() == "нет"
        && !g2.is_word
        && (is_comma_gap(&g2.text) || is_single_space(&g2.text))
    {
        return Some((start + 4, false));
    }

    // ", ой, <replacement>"
    if l0 == "ой"
        && let Some(g1) = tokens.get(start + 1)
        && !g1.is_word
        && is_comma_gap(&g1.text)
    {
        return Some((start + 2, false));
    }

    // ", точнее [,] <replacement>" or ", вернее [,] <replacement>"
    if matches!(l0.as_str(), "точнее" | "вернее")
        && let Some(g1) = tokens.get(start + 1)
        && !g1.is_word
        && (is_single_space(&g1.text) || is_comma_gap(&g1.text))
    {
        return Some((start + 2, false));
    }

    // ", нет, <single-word replacement>"
    if l0 == "нет"
        && let Some(g1) = tokens.get(start + 1)
        && !g1.is_word
        && is_comma_gap(&g1.text)
    {
        return Some((start + 2, true));
    }

    None
}

fn is_clause_end_after(tokens: &[Token], idx: usize) -> bool {
    match tokens.get(idx) {
        None => true,
        Some(t) => !t.is_word && !is_single_space(&t.text),
    }
}

fn collapse_self_corrections(text: &str) -> String {
    let tokens = tokenize(text);
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len());
    let mut i = 0;

    while i < tokens.len() {
        if !tokens[i].is_word
            && is_comma_gap(&tokens[i].text)
            && let Some((repl_start, strict_net)) = match_correction_cue(&tokens, i + 1)
            && let Some(repl_first) = tokens.get(repl_start)
            && repl_first.is_word
            && let Some(prev_word) = out.last()
            && prev_word.is_word
        {
            let repl_lower = repl_first.text.to_lowercase();

            // Pattern A: `<prep> <word1>, <cue> <prep> <word2>` -> `<prep> <word2>`
            if let Some(repl_prep) = prep_group(&repl_lower)
                && out.len() >= 3
                && !out[out.len() - 2].is_word
                && is_single_space(&out[out.len() - 2].text)
                && out[out.len() - 3].is_word
                && prep_group(&out[out.len() - 3].text.to_lowercase()) == Some(repl_prep)
                && let (Some(rg), Some(rw)) =
                    (tokens.get(repl_start + 1), tokens.get(repl_start + 2))
                && !rg.is_word
                && is_single_space(&rg.text)
                && rw.is_word
            {
                let prev_prep_cap = out[out.len() - 3]
                    .text
                    .chars()
                    .next()
                    .is_some_and(char::is_uppercase);
                out.truncate(out.len() - 3);
                let new_prep = if prev_prep_cap {
                    capitalize_first_char(&repl_first.text)
                } else {
                    repl_first.text.clone()
                };
                out.push(Token {
                    is_word: true,
                    text: new_prep,
                });
                out.push(rg.clone());
                out.push(rw.clone());
                i = repl_start + 3;
                continue;
            }

            // Pattern B: `<word1>, <cue> <word2>`
            let single_word_ok = !strict_net || is_clause_end_after(&tokens, repl_start + 1);
            if single_word_ok && prep_group(&repl_lower).is_none() {
                let prev_cap = prev_word
                    .text
                    .chars()
                    .next()
                    .is_some_and(char::is_uppercase);
                let was_sentence_start = out.len() == 1
                    || out
                        .get(out.len().wrapping_sub(2))
                        .is_some_and(|t| !t.is_word && is_sentence_boundary_gap(&t.text));
                out.pop();
                let new_word = if prev_cap && was_sentence_start {
                    capitalize_first_char(&repl_first.text)
                } else {
                    repl_first.text.clone()
                };
                out.push(Token {
                    is_word: true,
                    text: new_word,
                });
                i = repl_start + 1;
                continue;
            }
        }

        out.push(tokens[i].clone());
        i += 1;
    }

    join_tokens(&out)
}

// ---------------------------------------------------------------------------
// Pass 3: Basic Russian ITN for spoken numbers, decimals, and percentages
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NumKind {
    Zero,
    Unit(u64),    // 1..=9
    Teen(u64),    // 10..=19
    Ten(u64),     // 20, 30, ..., 90
    Hundred(u64), // 100, 200, ..., 900
    Scale(u64),   // 1_000, 1_000_000, 1_000_000_000
}

fn parse_ru_number_word(lower: &str) -> Option<NumKind> {
    match lower {
        "ноль" | "нуль" => Some(NumKind::Zero),
        "один" | "одна" | "одно" | "одну" => Some(NumKind::Unit(1)),
        "два" | "две" => Some(NumKind::Unit(2)),
        "три" => Some(NumKind::Unit(3)),
        "четыре" => Some(NumKind::Unit(4)),
        "пять" => Some(NumKind::Unit(5)),
        "шесть" => Some(NumKind::Unit(6)),
        "семь" => Some(NumKind::Unit(7)),
        "восемь" => Some(NumKind::Unit(8)),
        "девять" => Some(NumKind::Unit(9)),
        "десять" => Some(NumKind::Teen(10)),
        "одиннадцать" => Some(NumKind::Teen(11)),
        "двенадцать" => Some(NumKind::Teen(12)),
        "тринадцать" => Some(NumKind::Teen(13)),
        "четырнадцать" => Some(NumKind::Teen(14)),
        "пятнадцать" => Some(NumKind::Teen(15)),
        "шестнадцать" => Some(NumKind::Teen(16)),
        "семнадцать" => Some(NumKind::Teen(17)),
        "восемнадцать" => Some(NumKind::Teen(18)),
        "девятнадцать" => Some(NumKind::Teen(19)),
        "двадцать" => Some(NumKind::Ten(20)),
        "тридцать" => Some(NumKind::Ten(30)),
        "сорок" => Some(NumKind::Ten(40)),
        "пятьдесят" => Some(NumKind::Ten(50)),
        "шестьдесят" => Some(NumKind::Ten(60)),
        "семьдесят" => Some(NumKind::Ten(70)),
        "восемьдесят" => Some(NumKind::Ten(80)),
        "девяносто" => Some(NumKind::Ten(90)),
        "сто" => Some(NumKind::Hundred(100)),
        "двести" => Some(NumKind::Hundred(200)),
        "триста" => Some(NumKind::Hundred(300)),
        "четыреста" => Some(NumKind::Hundred(400)),
        "пятьсот" => Some(NumKind::Hundred(500)),
        "шестьсот" => Some(NumKind::Hundred(600)),
        "семьсот" => Some(NumKind::Hundred(700)),
        "восемьсот" => Some(NumKind::Hundred(800)),
        "девятьсот" => Some(NumKind::Hundred(900)),
        "тысяча" | "тысячи" | "тысяч" | "тысячу" => {
            Some(NumKind::Scale(1_000))
        }
        "миллион" | "миллиона" | "миллионов" => {
            Some(NumKind::Scale(1_000_000))
        }
        "миллиард" | "миллиарда" | "миллиардов" => {
            Some(NumKind::Scale(1_000_000_000))
        }
        _ => None,
    }
}

fn is_percent_word(lower: &str) -> bool {
    matches!(lower, "процент" | "процента" | "процентов")
}

/// Idiomatic phrases where a standalone number word must remain spelled out.
const IDIOM_AFTER_STO: &[&str] = &[
    "лет",
    "раз",
    "пудов",
    "процентный",
    "процентная",
    "процентное",
];
const IDIOM_AFTER_TYSIACHA: &[&str] = &["извинений", "благодарностей", "мелочей", "раз"];

fn is_protected_single_number(tokens: &[Token], idx: usize, lower: &str, kind: NumKind) -> bool {
    // Previous word (if separated by a single space).
    let prev_word = (idx >= 2
        && !tokens[idx - 1].is_word
        && is_single_space(&tokens[idx - 1].text)
        && tokens[idx - 2].is_word)
        .then(|| tokens[idx - 2].text.to_lowercase());
    // Next word (if separated by a single space).
    let next_word = (idx + 2 < tokens.len()
        && !tokens[idx + 1].is_word
        && is_single_space(&tokens[idx + 1].text)
        && tokens[idx + 2].is_word)
        .then(|| tokens[idx + 2].text.to_lowercase());

    // If followed by "процент(а/ов)", always convert (even 0..9 or 100).
    if next_word.as_deref().is_some_and(is_percent_word) {
        return false;
    }

    match kind {
        // Standalone 0..=9 stay as words in ordinary prose (e.g. "один вопрос", "два слова",
        // "три дня", "один в поле не воин") unless part of a compound number, decimal, negative, or %.
        NumKind::Zero | NumKind::Unit(_) => true,
        NumKind::Hundred(100) => {
            if prev_word.as_deref() == Some("все") {
                return true; // "на все сто"
            }
            next_word
                .as_deref()
                .is_some_and(|w| IDIOM_AFTER_STO.contains(&w))
        }
        NumKind::Scale(1_000) => next_word
            .as_deref()
            .is_some_and(|w| IDIOM_AFTER_TYSIACHA.contains(&w)),
        _ => {
            // Protect "раз" / non-standard contexts if needed.
            let _ = lower;
            false
        }
    }
}

/// Parses a contiguous sequence of Russian integer number words starting at `start`.
/// Returns `(value, next_token_idx, word_count, first_kind)`.
fn parse_integer_span(tokens: &[Token], start: usize) -> Option<(u64, usize, usize, NumKind)> {
    let first = tokens.get(start)?;
    if !first.is_word {
        return None;
    }
    let first_lower = first.text.to_lowercase();
    let first_kind = parse_ru_number_word(&first_lower)?;

    let mut total: u64 = 0;
    let mut current: u64 = 0;
    let mut last_rank: u8 = 255; // 3 = hundred, 2 = ten, 1 = teen/unit
    let mut last_scale: u64 = u64::MAX;
    let mut count = 0usize;
    let mut idx = start;
    let mut last_end = start;

    loop {
        let tok = match tokens.get(idx) {
            Some(t) if t.is_word => t,
            _ => break,
        };
        let lower = tok.text.to_lowercase();
        let Some(kind) = parse_ru_number_word(&lower) else {
            break;
        };

        let accepted = match kind {
            NumKind::Zero => {
                if count == 0 {
                    current = 0;
                    last_rank = 0;
                    true
                } else {
                    false
                }
            }
            NumKind::Hundred(v) => {
                if last_rank > 3 {
                    current += v;
                    last_rank = 3;
                    true
                } else {
                    false
                }
            }
            NumKind::Ten(v) => {
                if last_rank > 2 {
                    current += v;
                    last_rank = 2;
                    true
                } else {
                    false
                }
            }
            NumKind::Teen(v) => {
                if last_rank > 2 {
                    current += v;
                    last_rank = 1;
                    true
                } else {
                    false
                }
            }
            NumKind::Unit(v) => {
                if last_rank > 1 {
                    current += v;
                    last_rank = 1;
                    true
                } else {
                    false
                }
            }
            NumKind::Scale(scale) => {
                if scale < last_scale {
                    let mult = if current == 0 { 1 } else { current };
                    total += mult * scale;
                    current = 0;
                    last_scale = scale;
                    last_rank = 255;
                    true
                } else {
                    false
                }
            }
        };

        if !accepted {
            break;
        }
        count += 1;
        idx += 1;
        last_end = idx;

        // Check if the next token is a single space followed by another number word.
        if let (Some(gap), Some(next_tok)) = (tokens.get(idx), tokens.get(idx + 1))
            && !gap.is_word
            && is_single_space(&gap.text)
            && next_tok.is_word
        {
            idx += 1;
            continue;
        }
        break;
    }

    if count == 0 {
        return None;
    }
    Some((total + current, last_end, count, first_kind))
}

fn decimal_precision_width(word: &str) -> Option<usize> {
    match word {
        "десятая" | "десятых" | "десятые" => Some(1),
        "сотая" | "сотых" | "сотые" => Some(2),
        "тысячная" | "тысячных" | "тысячные" => Some(3),
        _ => None,
    }
}

fn normalize_numbers(text: &str) -> String {
    let tokens = tokenize(text);
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len());
    let mut i = 0;

    while i < tokens.len() {
        // Optional leading "минус" before a number word (e.g. "минус пять", "минус двадцать три").
        let mut negative = false;
        let mut num_start = i;
        if tokens[i].is_word
            && tokens[i].text.to_lowercase() == "минус"
            && let (Some(gap), Some(next)) = (tokens.get(i + 1), tokens.get(i + 2))
            && !gap.is_word
            && is_single_space(&gap.text)
            && next.is_word
            && parse_ru_number_word(&next.text.to_lowercase()).is_some()
        {
            negative = true;
            num_start = i + 2;
        }

        if let Some((int_val, mut next_idx, word_count, first_kind)) =
            parse_integer_span(&tokens, num_start)
        {
            // Check for decimal continuation:
            //   "<int> целых <frac> [десятых|сотых|тысячных]"
            //   "<int> запятая <frac>"
            //   "<int> точка <frac>"
            //   "<int> с половиной" -> "<int>,5"
            let mut formatted: Option<String> = None;

            if let (Some(g1), Some(sep_tok)) = (tokens.get(next_idx), tokens.get(next_idx + 1))
                && !g1.is_word
                && is_single_space(&g1.text)
                && sep_tok.is_word
            {
                let sep_lower = sep_tok.text.to_lowercase();
                // "<int> с половиной"
                if sep_lower == "с"
                    && let (Some(g2), Some(half_tok)) =
                        (tokens.get(next_idx + 2), tokens.get(next_idx + 3))
                    && !g2.is_word
                    && is_single_space(&g2.text)
                    && half_tok.is_word
                    && half_tok.text.to_lowercase() == "половиной"
                {
                    let sign = if negative { "-" } else { "" };
                    formatted = Some(format!("{sign}{int_val},5"));
                    next_idx += 4;
                } else if matches!(sep_lower.as_str(), "целых" | "целая" | "запятая" | "точка")
                    && let Some(g2) = tokens.get(next_idx + 2)
                    && !g2.is_word
                    && is_single_space(&g2.text)
                    && let Some((frac_val, frac_end, _, _)) =
                        parse_integer_span(&tokens, next_idx + 3)
                {
                    let sep_char = if sep_lower == "точка" { '.' } else { ',' };
                    let mut final_end = frac_end;
                    let mut width: Option<usize> = None;
                    if let (Some(g3), Some(unit_tok)) =
                        (tokens.get(frac_end), tokens.get(frac_end + 1))
                        && !g3.is_word
                        && is_single_space(&g3.text)
                        && unit_tok.is_word
                        && let Some(w) = decimal_precision_width(&unit_tok.text.to_lowercase())
                    {
                        width = Some(w);
                        final_end = frac_end + 2;
                    }
                    let frac_str = match width {
                        Some(w) => format!("{frac_val:0>w$}"),
                        None => frac_val.to_string(),
                    };
                    let sign = if negative { "-" } else { "" };
                    formatted = Some(format!("{sign}{int_val}{sep_char}{frac_str}"));
                    next_idx = final_end;
                }
            }

            // Check for trailing "процент / процента / процентов".
            let mut is_percent = false;
            if let (Some(gp), Some(ptok)) = (tokens.get(next_idx), tokens.get(next_idx + 1))
                && !gp.is_word
                && is_single_space(&gp.text)
                && ptok.is_word
                && is_percent_word(&ptok.text.to_lowercase())
            {
                is_percent = true;
                next_idx += 2;
            }

            let should_convert = formatted.is_some()
                || is_percent
                || negative
                || word_count >= 2
                || !is_protected_single_number(
                    &tokens,
                    num_start,
                    &tokens[num_start].text.to_lowercase(),
                    first_kind,
                );

            if should_convert {
                let mut value = formatted.unwrap_or_else(|| {
                    if negative {
                        format!("-{int_val}")
                    } else {
                        int_val.to_string()
                    }
                });
                if is_percent {
                    value.push('%');
                }
                out.push(Token {
                    is_word: true,
                    text: value,
                });
                i = next_idx;
                continue;
            }
        }

        out.push(tokens[i].clone());
        i += 1;
    }

    join_tokens(&out)
}

// ---------------------------------------------------------------------------
// Pass 4: Context-aware email and URL assembly
// ---------------------------------------------------------------------------

const KNOWN_TLDS: &[&str] = &[
    "com", "ru", "org", "net", "io", "dev", "ai", "co", "me", "info", "biz", "kz", "by", "ua",
    "de", "uk", "fr", "edu", "gov", "pro", "app", "xyz", "gg", "tv", "рф",
];

fn normalize_tld(lower: &str) -> Option<&'static str> {
    match lower {
        "ком" => Some("com"),
        "ру" => Some("ru"),
        "орг" => Some("org"),
        "нет" => Some("net"),
        other => KNOWN_TLDS.iter().copied().find(|&tld| tld == other),
    }
}

fn is_ascii_ident_token(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && s.bytes().any(|b| b.is_ascii_alphanumeric())
}

fn is_domain_with_dot(s: &str) -> bool {
    let Some((_, tld)) = s.rsplit_once('.') else {
        return false;
    };
    is_ascii_ident_token(s) && normalize_tld(&tld.to_lowercase()).is_some()
}

/// Spoken connector between email/URL parts: returns `(symbol, tokens_consumed)`.
fn spoken_connector_at(tokens: &[Token], idx: usize) -> Option<(&'static str, usize)> {
    let tok = tokens.get(idx)?;
    if !tok.is_word {
        return None;
    }
    let lower = tok.text.to_lowercase();
    match lower.as_str() {
        "точка" => Some((".", 1)),
        "дефис" | "тире" => Some(("-", 1)),
        "слэш" | "слеш" => Some(("/", 1)),
        "подчёркивание" | "подчеркивание" => Some(("_", 1)),
        "нижнее" => {
            if let (Some(gap), Some(next)) = (tokens.get(idx + 1), tokens.get(idx + 2))
                && !gap.is_word
                && is_single_space(&gap.text)
                && next.is_word
                && matches!(
                    next.text.to_lowercase().as_str(),
                    "подчёркивание" | "подчеркивание"
                )
            {
                Some(("_", 3))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Parses a domain name starting at `start` (e.g. `gmail точка com`,
/// `example дефис site точка ru`, or already `gmail.com`).
/// Returns `(domain, next_token_idx)`.
fn parse_domain_at(tokens: &[Token], start: usize) -> Option<(String, usize)> {
    let first = tokens.get(start)?;
    if !first.is_word {
        return None;
    }
    if is_domain_with_dot(&first.text) {
        return Some((first.text.to_lowercase(), start + 1));
    }
    if !is_ascii_ident_token(&first.text) {
        return None;
    }

    let mut parts: Vec<String> = vec![first.text.to_lowercase()];
    let mut idx = start + 1;
    let mut best: Option<(String, usize)> = None;

    while idx + 1 < tokens.len() {
        let gap = &tokens[idx];
        if gap.is_word || !is_single_space(&gap.text) {
            break;
        }
        let Some((sym, consumed)) = spoken_connector_at(tokens, idx + 1) else {
            break;
        };
        if !matches!(sym, "." | "-") {
            break;
        }
        let after_conn = idx + 1 + consumed;
        let (Some(g2), Some(next_tok)) = (tokens.get(after_conn), tokens.get(after_conn + 1))
        else {
            break;
        };
        if g2.is_word || !is_single_space(&g2.text) || !next_tok.is_word {
            break;
        }
        let next_lower = next_tok.text.to_lowercase();
        if sym == "."
            && let Some(tld) = normalize_tld(&next_lower)
        {
            parts.push(".".to_owned());
            parts.push(tld.to_owned());
            idx = after_conn + 2;
            best = Some((parts.concat(), idx));
            continue;
        }
        if is_ascii_ident_token(&next_tok.text) {
            parts.push(sym.to_owned());
            parts.push(next_lower);
            idx = after_conn + 2;
        } else {
            break;
        }
    }

    best
}

/// Parses an optional URL path starting with `слэш` / `слеш` at `start`.
fn parse_url_path_at(tokens: &[Token], start: usize) -> (String, usize) {
    let mut path = String::new();
    let mut idx = start;

    while let (Some(gap), Some(_)) = (tokens.get(idx), tokens.get(idx + 1)) {
        if gap.is_word || !is_single_space(&gap.text) {
            break;
        }
        let Some((sym, consumed)) = spoken_connector_at(tokens, idx + 1) else {
            break;
        };
        if sym != "/" {
            break;
        }
        let after_slash = idx + 1 + consumed;
        path.push('/');
        idx = after_slash;

        // Parse path segment: ASCII ident tokens joined by `-`, `_`, `.`.
        let (Some(g2), Some(seg)) = (tokens.get(idx), tokens.get(idx + 1)) else {
            break;
        };
        if g2.is_word
            || !is_single_space(&g2.text)
            || !seg.is_word
            || !is_ascii_ident_token(&seg.text)
        {
            break;
        }
        path.push_str(&seg.text.to_lowercase());
        idx += 2;

        while idx + 1 < tokens.len() {
            let g = &tokens[idx];
            if g.is_word || !is_single_space(&g.text) {
                break;
            }
            let Some((csym, cconsumed)) = spoken_connector_at(tokens, idx + 1) else {
                break;
            };
            if !matches!(csym, "-" | "_" | ".") {
                break;
            }
            let after_c = idx + 1 + cconsumed;
            let (Some(g3), Some(next_seg)) = (tokens.get(after_c), tokens.get(after_c + 1)) else {
                break;
            };
            if g3.is_word
                || !is_single_space(&g3.text)
                || !next_seg.is_word
                || !is_ascii_ident_token(&next_seg.text)
            {
                break;
            }
            path.push_str(csym);
            path.push_str(&next_seg.text.to_lowercase());
            idx = after_c + 2;
        }
    }

    (path, idx)
}

/// Consumes an email local part backwards from `out` (just before `собака`).
/// Only consumes ASCII identifiers joined by spoken connectors (`.`, `-`, `_`).
fn take_email_local_part(out: &mut Vec<Token>) -> Option<String> {
    // Strip trailing space before "собака" temporarily.
    let trailing_space = out
        .last()
        .is_some_and(|t| !t.is_word && is_single_space(&t.text));
    if !trailing_space {
        return None;
    }

    // Walk backwards from `out.len() - 2`.
    let mut end = out.len() - 1; // index of the trailing space
    let last_word = out.get(end.checked_sub(1)?)?;
    if !last_word.is_word || !is_ascii_ident_token(&last_word.text) {
        return None;
    }

    let mut pieces: Vec<String> = vec![last_word.text.to_lowercase()];
    let mut cursor = end - 1;

    while cursor >= 3 {
        // Expect: <prev_ident> <space> <connector> <space> <current>
        if out[cursor - 1].is_word || !is_single_space(&out[cursor - 1].text) {
            break;
        }
        // Check 3-token connector "нижнее подчёркивание".
        if cursor >= 5
            && out[cursor - 2].is_word
            && matches!(
                out[cursor - 2].text.to_lowercase().as_str(),
                "подчёркивание" | "подчеркивание"
            )
            && !out[cursor - 3].is_word
            && is_single_space(&out[cursor - 3].text)
            && out[cursor - 4].is_word
            && out[cursor - 4].text.to_lowercase() == "нижнее"
            && cursor >= 6
            && !out[cursor - 5].is_word
            && is_single_space(&out[cursor - 5].text)
            && out[cursor - 6].is_word
            && is_ascii_ident_token(&out[cursor - 6].text)
        {
            pieces.push("_".to_owned());
            pieces.push(out[cursor - 6].text.to_lowercase());
            cursor -= 6;
            continue;
        }

        // Check 1-token connector: "точка", "дефис", "тире", "подчёркивание".
        if cursor >= 4
            && out[cursor - 2].is_word
            && !out[cursor - 3].is_word
            && is_single_space(&out[cursor - 3].text)
            && out[cursor - 4].is_word
            && is_ascii_ident_token(&out[cursor - 4].text)
        {
            let conn = match out[cursor - 2].text.to_lowercase().as_str() {
                "точка" => Some("."),
                "дефис" | "тире" => Some("-"),
                "подчёркивание" | "подчеркивание" => Some("_"),
                _ => None,
            };
            if let Some(sym) = conn {
                pieces.push(sym.to_owned());
                pieces.push(out[cursor - 4].text.to_lowercase());
                cursor -= 4;
                continue;
            }
        }
        break;
    }

    end += 1; // include the trailing space we checked
    out.truncate(cursor);
    let _ = end;
    pieces.reverse();
    Some(pieces.concat())
}

fn format_emails_and_urls(text: &str) -> String {
    let tokens = tokenize(text);
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len());
    let mut i = 0;

    while i < tokens.len() {
        if tokens[i].is_word {
            let lower = tokens[i].text.to_lowercase();

            // 1. Email: `<local> собака <domain>`
            if matches!(lower.as_str(), "собака" | "собачка")
                && let Some(gap) = tokens.get(i + 1)
                && !gap.is_word
                && is_single_space(&gap.text)
                && let Some((domain, domain_end)) = parse_domain_at(&tokens, i + 2)
                && let Some(local) = take_email_local_part(&mut out)
            {
                out.push(Token {
                    is_word: true,
                    text: format!("{local}@{domain}"),
                });
                i = domain_end;
                continue;
            }

            // 2. Protocol URL: `https [двоеточие] [слэш слэш] <domain>[/<path>]`
            if matches!(lower.as_str(), "http" | "https") {
                let mut cursor = i + 1;
                // Optional "двоеточие" or "://"
                if let (Some(g), Some(t)) = (tokens.get(cursor), tokens.get(cursor + 1))
                    && !g.is_word
                    && is_single_space(&g.text)
                    && t.is_word
                    && t.text.to_lowercase() == "двоеточие"
                {
                    cursor += 2;
                }
                // Optional up to two "слэш"
                let mut slashes = 0;
                while slashes < 2 {
                    if let (Some(g), Some(t)) = (tokens.get(cursor), tokens.get(cursor + 1))
                        && !g.is_word
                        && is_single_space(&g.text)
                        && t.is_word
                        && matches!(t.text.to_lowercase().as_str(), "слэш" | "слеш")
                    {
                        cursor += 2;
                        slashes += 1;
                    } else {
                        break;
                    }
                }
                if let Some(g) = tokens.get(cursor)
                    && !g.is_word
                    && is_single_space(&g.text)
                    && let Some((domain, domain_end)) = parse_domain_at(&tokens, cursor + 1)
                {
                    let (path, path_end) = parse_url_path_at(&tokens, domain_end);
                    out.push(Token {
                        is_word: true,
                        text: format!("{lower}://{domain}{path}"),
                    });
                    i = path_end;
                    continue;
                }
            }

            // 3. Bare domain / `www` URL: `github точка com [слэш ...]`
            // Only trigger if this isn't immediately followed by `собака` (which is an email local part).
            if let Some((domain, domain_end)) = parse_domain_at(&tokens, i) {
                let followed_by_at = tokens
                    .get(domain_end)
                    .is_some_and(|g| !g.is_word && is_single_space(&g.text))
                    && tokens.get(domain_end + 1).is_some_and(|t| {
                        t.is_word && matches!(t.text.to_lowercase().as_str(), "собака" | "собачка")
                    });
                if !followed_by_at {
                    let (path, path_end) = parse_url_path_at(&tokens, domain_end);
                    out.push(Token {
                        is_word: true,
                        text: format!("{domain}{path}"),
                    });
                    i = path_end;
                    continue;
                }
            }
        }

        out.push(tokens[i].clone());
        i += 1;
    }

    join_tokens(&out)
}

// ---------------------------------------------------------------------------
// Pass 5: Final typography hygiene
// ---------------------------------------------------------------------------

fn tidy_text(text: &str) -> String {
    // Process line by line to preserve intentional newlines.
    text.split('\n')
        .map(tidy_line)
        .collect::<Vec<_>>()
        .join("\n")
}

fn tidy_line(line: &str) -> String {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    // 1. Collapse runs of horizontal whitespace to a single space and strip spaces
    //    immediately before closing punctuation.
    let mut cleaned = String::with_capacity(trimmed.len());
    let mut prev_space = false;
    let chars: Vec<char> = trimmed.chars().collect();
    let mut idx = 0;

    while idx < chars.len() {
        let c = chars[idx];
        if is_space(c) {
            if !prev_space && !cleaned.is_empty() {
                cleaned.push(' ');
                prev_space = true;
            }
            idx += 1;
            continue;
        }
        if matches!(c, ',' | '.' | '!' | '?' | ';' | ':' | ')' | ']') {
            while cleaned.ends_with(' ') {
                cleaned.pop();
            }
            // Drop duplicate commas (", ,") or comma before sentence terminator (",.").
            if c == ',' && cleaned.ends_with(',') {
                idx += 1;
                prev_space = false;
                continue;
            }
            if matches!(c, '.' | '!' | '?' | ';' | ':') && cleaned.ends_with(',') {
                cleaned.pop();
            }
            // Drop leading dangling comma at the very start of the line.
            if c == ',' && cleaned.is_empty() {
                idx += 1;
                prev_space = false;
                continue;
            }
        }
        cleaned.push(c);
        prev_space = false;
        idx += 1;
    }

    let cleaned = cleaned.trim().trim_start_matches(',').trim();

    // 2. Restore sentence-start capitalization without touching URLs or emails.
    capitalize_sentences(cleaned)
}

fn capitalize_sentences(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at_start = true;
    let bytes = text.as_bytes();
    let mut idx = 0;

    while idx < text.len() {
        let rest = &text[idx..];
        let c = rest.chars().next().unwrap_or(' ');
        let clen = c.len_utf8();

        if at_start && c.is_alphabetic() {
            // Skip capitalization if this word is a URL or email address.
            let word_end = rest
                .find(|ch: char| ch.is_whitespace())
                .unwrap_or(rest.len());
            let word = &rest[..word_end];
            let is_technical = word.contains('@')
                || word.starts_with("http://")
                || word.starts_with("https://")
                || word.starts_with("www.");
            if !is_technical && c.is_lowercase() {
                out.extend(c.to_uppercase());
            } else {
                out.push(c);
            }
            at_start = false;
            idx += clen;
            continue;
        }

        if matches!(c, '.' | '!' | '?') {
            // Only treat '.' as sentence end if followed by whitespace or end of string
            // (so "3.5", "gmail.com", "etc." mid-token stay untouched).
            let next_byte = bytes.get(idx + clen).copied();
            if next_byte.is_none() || next_byte.is_some_and(|b| b == b' ' || b == b'\t') {
                at_start = true;
            }
        } else if !is_space(c) && !matches!(c, '"' | '«' | '(' | '[' | '—' | '-') {
            at_start = false;
        }

        out.push(c);
        idx += clen;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::{applies_to, applies_to_dictation, apply};

    #[test]
    fn language_matching_covers_ru_and_auto_cyrillic() {
        for lang in ["ru", "RU", "ru-RU", "ru_RU", " ru "] {
            assert!(applies_to(lang), "{lang}");
            assert!(applies_to_dictation(lang, None, "hello"), "{lang}");
        }
        for lang in ["en", "en-US", "es", "de", "auto", ""] {
            assert!(!applies_to(lang), "{lang}");
        }
        // Auto with heard=ru applies; auto with heard=en/es does not.
        assert!(applies_to_dictation("auto", Some("ru"), "test"));
        assert!(applies_to_dictation("auto", Some("ru-RU"), "test"));
        assert!(!applies_to_dictation("auto", Some("en"), "Привет"));
        assert!(!applies_to_dictation("auto", Some("es"), "Привет"));
        // Auto with no heard language falls back to Cyrillic detection.
        assert!(applies_to_dictation("auto", None, "Э-э, привет мир"));
        assert!(!applies_to_dictation("auto", None, "Um, hello world"));
        assert!(!applies_to_dictation(
            "auto",
            None,
            "Te digo que no puedo ir"
        ));
    }

    #[test]
    fn removes_hesitations_and_boundary_fillers() {
        for (raw, expected) in [
            ("Э-э, привет, как дела?", "Привет, как дела?"),
            (
                "Я эээ думаю, что м-м всё получится.",
                "Я думаю, что всё получится.",
            ),
            ("Ммм, а-а, давай проверим.", "Давай проверим."),
            ("Гм, интересная мысль.", "Интересная мысль."),
            ("Хм... ну, я согласен.", "Я согласен."),
            ("Короче, мы решили ехать завтра.", "Мы решили ехать завтра."),
            ("Мы, типа, уже всё обсудили.", "Мы уже всё обсудили."),
            ("Он, как бы, не против.", "Он не против."),
            ("Ну, давай начнём.", "Давай начнём."),
        ] {
            assert_eq!(apply(raw), expected, "{raw}");
        }
    }

    #[test]
    fn preserves_meaningful_words_and_acronyms() {
        for clean in [
            "А я уже здесь.",
            "Толщина 5 мм и длина 10 мм.",
            "Этот путь короче, чем тот.",
            "У нас задача такого типа.",
            "Как бы то ни было, мы справимся.",
            "МММ и ХМ — это аббревиатуры.",
            "Ну.",
        ] {
            assert_eq!(apply(clean), clean, "{clean}");
        }
    }

    #[test]
    fn collapses_word_and_phrase_repeats() {
        for (raw, expected) in [
            ("я я хочу сказать", "Я хочу сказать"),
            ("в в общем мы готовы", "В общем мы готовы"),
            ("Мы мы пошли домой.", "Мы пошли домой."),
            ("я хочу я хочу проверить код", "Я хочу проверить код"),
            ("то есть то есть это работает", "То есть это работает"),
            ("мы не мы не успели", "Мы не успели"),
            ("я... я думаю это верно", "Я думаю это верно"),
            ("на на на сервере", "На сервере"),
        ] {
            assert_eq!(apply(raw), expected, "{raw}");
        }
    }

    #[test]
    fn preserves_legitimate_russian_repeats() {
        for clean in [
            "Осталось чуть чуть подождать.",
            "Он еле еле успел.",
            "Это очень очень важно.",
        ] {
            assert_eq!(apply(clean), clean, "{clean}");
        }
    }

    #[test]
    fn normalizes_russian_numbers_decimals_and_percentages() {
        for (raw, expected) in [
            ("двадцать пять", "25"),
            ("сто сорок два", "142"),
            ("две тысячи двадцать шесть", "2026"),
            ("три тысячи пятьсот рублей", "3500 рублей"),
            ("один миллион двести тысяч", "1200000"),
            ("скидка пятнадцать процентов", "Скидка 15%"),
            ("рост пять процентов", "Рост 5%"),
            ("ноль целых пять десятых", "0,5"),
            ("три целых четырнадцать сотых", "3,14"),
            ("два целых пять сотых", "2,05"),
            ("версия три точка пять", "Версия 3.5"),
            ("три с половиной процента", "3,5%"),
            (
                "температура минус пятнадцать градусов",
                "Температура -15 градусов",
            ),
        ] {
            assert_eq!(apply(raw), expected, "{raw}");
        }
    }

    #[test]
    fn preserves_idiomatic_number_expressions() {
        for clean in [
            "Один в поле не воин.",
            "У меня один вопрос и два предложения.",
            "Мы выложились на все сто.",
            "Сто лет тебя не видел.",
            "Тысяча извинений за задержку.",
        ] {
            assert_eq!(apply(clean), clean, "{clean}");
        }
    }

    #[test]
    fn formats_emails_and_urls_only_in_context() {
        for (raw, expected) in [
            (
                "напиши на ivan точка petrov собака gmail точка com",
                "Напиши на ivan.petrov@gmail.com",
            ),
            (
                "почта dev нижнее подчёркивание team собака example дефис app точка io",
                "Почта dev_team@example-app.io",
            ),
            (
                "отправь на support собака yandex точка ру",
                "Отправь на support@yandex.ru",
            ),
            (
                "открой github точка com слэш anomalyco слэш hex",
                "Открой github.com/anomalyco/hex",
            ),
            (
                "ссылка https двоеточие слэш слэш example дефис site точка ru слэш docs",
                "Ссылка https://example-site.ru/docs",
            ),
            (
                "посмотри на www точка rust дефис lang точка org",
                "Посмотри на www.rust-lang.org",
            ),
        ] {
            assert_eq!(apply(raw), expected, "{raw}");
        }
    }

    #[test]
    fn does_not_mangle_ordinary_russian_words_like_sobaka_tochka_tire() {
        for clean in [
            "Моя собака любит гулять в парке.",
            "Это важная точка зрения, и на этом точка.",
            "Поставь тире вместо дефиса в этом предложении.",
            "У соседа собака большая, а у нас маленькая.",
            "Точка доступа работает стабильно.",
        ] {
            assert_eq!(apply(clean), clean, "{clean}");
        }
    }

    #[test]
    fn final_hygiene_fixes_spaces_commas_and_capitalization() {
        for (raw, expected) in [
            ("  привет  ,   мир  !  ", "Привет, мир!"),
            (", , привет мир.   как дела?", "Привет мир. Как дела?"),
            (
                "э-э,  я я купил двадцать пять яблок ,  и ушёл.",
                "Я купил 25 яблок, и ушёл.",
            ),
            ("https двоеточие слэш слэш hex точка dev", "https://hex.dev"),
            (
                "первая строка.\nвторая строка.",
                "Первая строка.\nВторая строка.",
            ),
        ] {
            assert_eq!(apply(raw), expected, "{raw}");
        }
    }

    #[test]
    fn collapses_spoken_self_corrections_and_water_openings() {
        for (raw, expected) in [
            (
                "Встречаемся в три, точнее в четыре.",
                "Встречаемся в четыре.",
            ),
            (
                "Приеду в понедельник, вернее во вторник.",
                "Приеду во вторник.",
            ),
            ("Отправь сегодня, ой, завтра.", "Отправь завтра."),
            ("Напиши Ивану, нет, Петру.", "Напиши Петру."),
            ("Купи молоко, ой нет, кефир.", "Купи кефир."),
            (
                "В принципе, на самом деле, задача простая.",
                "Задача простая.",
            ),
            (
                "Ну смотри, мы, честно говоря, уже готовы.",
                "Мы уже готовы.",
            ),
        ] {
            assert_eq!(apply(raw), expected, "{raw}");
        }
    }

    #[test]
    fn preserves_non_correction_uses_of_net_and_tochnee() {
        for clean in [
            "Нет, я не согласен.",
            "Он ответил точнее всех.",
            "Я думал об этом, нет, я точно не пойду.",
        ] {
            assert_eq!(apply(clean), clean, "{clean}");
        }
    }
}
