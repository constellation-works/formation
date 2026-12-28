use cw_base::Error;

use super::Failure;

// Marks a comma kept inside a coordinated list; no pickup word can equal it.
const LIST_COMMA: &str = ",";

enum PickupToken {
    Word(String),
    Comma,
    Boundary,
}

pub(super) fn validate_pickup_text(
    value: Option<&str>,
    field: &str,
    reject_none: bool,
) -> Result<String, Error> {
    let Some(raw) = value else {
        return Err(Failure::Refused(
            "pickup_required",
            format!("confirmed retirement requires `--{field} <text>` documenting pickup"),
        )
        .into());
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() || raw.chars().any(char::is_control) {
        return Err(Failure::Usage(
            "invalid_text",
            format!("field `{field}` must be non-empty single-line text"),
        )
        .into());
    }
    if indicates_abandonment(trimmed) || (reject_none && is_empty_helper_pickup(trimmed)) {
        return Err(Failure::Refused(
            "retirement_abandonment",
            format!(
                "refusing retirement with abandoned or uncollected `{field}` ({trimmed:?}); \
                 complete pickup before retiring"
            ),
        )
        .into());
    }
    Ok(trimmed.to_owned())
}

pub(super) fn validate_pickup_evidence(items: &[String]) -> Result<Vec<String>, Error> {
    if items.is_empty() {
        return Err(Failure::Refused(
            "pickup_required",
            "confirmed retirement requires at least one `--evidence <ref>`".to_owned(),
        )
        .into());
    }
    let mut collected = Vec::with_capacity(items.len());
    for raw in items {
        let value = validate_pickup_text(Some(raw.as_str()), "evidence", true)?;
        if !collected.iter().any(|existing| existing == &value) {
            collected.push(value);
        }
    }
    Ok(collected)
}

fn indicates_abandonment(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let tokens = tokens_for_negation(tokenize_pickup(&lower));

    let is_negator = |token: &str| {
        matches!(
            token,
            "0" | "never"
                | "neither"
                | "no"
                | "nobody"
                | "none"
                | "nor"
                | "not"
                | "nothing"
                | "zero"
        )
    };
    // A negator covers only the previous four tokens of the same clause. Inside
    // a coordinated list, the window restarts at each list comma, so one
    // negator reaches every item of the list.
    let is_negated = |index: usize| {
        let mut words = 0;
        for slot in tokens[..index].iter().rev() {
            match slot {
                None => return false,
                Some(token) if token == LIST_COMMA => words = 0,
                Some(token) if token == "but" || token == "however" => return false,
                Some(token) if is_negator(token) => return true,
                Some(_) => {
                    words += 1;
                    if words >= 4 {
                        return false;
                    }
                }
            }
        }
        false
    };

    for index in 0..tokens.len() {
        let Some(token) = &tokens[index] else {
            continue;
        };
        if is_abandonment_word(token) && !is_negated(index) {
            return true;
        }
        for phrase in abandonment_phrases() {
            let mut cursor = index;
            let matches_phrase = phrase.iter().all(|word| {
                while tokens[cursor..]
                    .first()
                    .is_some_and(|slot| slot.as_deref() == Some(LIST_COMMA))
                {
                    cursor += 1;
                }
                let hit = tokens
                    .get(cursor)
                    .is_some_and(|slot| slot.as_deref() == Some(*word));
                cursor += 1;
                hit
            });
            if matches_phrase && !is_negated(index) {
                return true;
            }
        }
    }
    false
}

fn is_abandonment_word(token: &str) -> bool {
    matches!(
        token,
        "abandon"
            | "abandoned"
            | "abandoning"
            | "abandons"
            | "unclaimed"
            | "dropped"
            | "lost"
            | "discarded"
            | "unverified"
            | "skipped"
            | "pending"
            | "unresolved"
            | "unfinished"
            | "dirty"
            | "missing"
    )
}

fn abandonment_phrases() -> &'static [&'static [&'static str]] {
    &[
        &["left", "behind"],
        &["not", "collected"],
        &["not", "verified"],
        &["not", "picked", "up"],
        &["still", "open"],
        &["still", "active"],
    ]
}

fn tokenize_pickup(lower: &str) -> Vec<PickupToken> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in lower.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            current.push(ch);
        } else {
            if !current.is_empty() {
                tokens.push(PickupToken::Word(std::mem::take(&mut current)));
            }
            if ch == ',' {
                tokens.push(PickupToken::Comma);
            } else if matches!(ch, '.' | ';' | ':' | '!' | '?') {
                tokens.push(PickupToken::Boundary);
            }
        }
    }
    if !current.is_empty() {
        tokens.push(PickupToken::Word(current));
    }
    tokens
}

fn tokens_for_negation(raw: Vec<PickupToken>) -> Vec<Option<String>> {
    let mut out = Vec::new();
    let mut clause = Vec::new();
    for token in raw {
        if matches!(token, PickupToken::Boundary) {
            push_pickup_clause(&mut out, &mut clause);
            out.push(None);
        } else {
            clause.push(token);
        }
    }
    push_pickup_clause(&mut out, &mut clause);
    out
}

fn push_pickup_clause(out: &mut Vec<Option<String>>, clause: &mut Vec<PickupToken>) {
    let keep_commas = commas_keep_negation(clause);
    for token in clause.drain(..) {
        match token {
            PickupToken::Word(word) => out.push(Some(word)),
            PickupToken::Comma if keep_commas => out.push(Some(LIST_COMMA.to_owned())),
            PickupToken::Comma => out.push(None),
            PickupToken::Boundary => {}
        }
    }
}

// A comma keeps the surrounding negation only inside one coordinated list:
// the last item opens with `and`, `or` or `nor`, and each later item is a
// noun phrase (`no pending cleanup, unresolved claims, or losses`). A
// predicative item (`cleanup pending`), an abandonment phrase, or a small
// clause stays a boundary, so `No conflicts, cleanup pending.` still refuses.
// A two-item `, and` (`No conflicts, and dirty files.`) is two clauses and
// also stays a boundary.
fn commas_keep_negation(clause: &[PickupToken]) -> bool {
    if !clause
        .iter()
        .any(|token| matches!(token, PickupToken::Comma))
    {
        return false;
    }
    let mut segments: Vec<Vec<&str>> = vec![Vec::new()];
    for token in clause {
        match token {
            PickupToken::Word(word) => {
                if let Some(segment) = segments.last_mut() {
                    segment.push(word.as_str());
                }
            }
            PickupToken::Comma => segments.push(Vec::new()),
            PickupToken::Boundary => {}
        }
    }
    match segments.split_last() {
        Some((last, earlier)) if !earlier.is_empty() => {
            // `No conflicts, and dirty files.` is two clauses, not a list: a
            // list needs a second comma before `and`, while `or` and `nor`
            // may join the two items of a negated alternative.
            if earlier.len() == 1 && last.first() == Some(&"and") {
                return false;
            }
            last.first().is_some_and(|word| is_list_coordinator(word))
                && segments.iter().skip(1).all(|segment| is_list_item(segment))
        }
        _ => false,
    }
}

fn is_list_coordinator(word: &str) -> bool {
    matches!(word, "and" | "or" | "nor")
}

fn is_list_item(segment: &[&str]) -> bool {
    let content = match segment.first().copied() {
        Some(word) if is_list_coordinator(word) => &segment[1..],
        _ => segment,
    };
    if content.is_empty() || content.iter().any(|word| is_clause_breaker(word)) {
        return false;
    }
    if (0..content.len()).any(|index| abandonment_phrase_at(content, index)) {
        return false;
    }
    let mut seen_head = false;
    for word in content {
        if is_abandonment_word(word) && seen_head {
            return false;
        }
        if !is_abandonment_word(word) {
            seen_head = true;
        }
    }
    true
}

fn abandonment_phrase_at(tokens: &[&str], index: usize) -> bool {
    abandonment_phrases().iter().any(|phrase| {
        phrase.iter().enumerate().all(|(offset, word)| {
            tokens
                .get(index + offset)
                .is_some_and(|token| *token == *word)
        })
    })
}

fn is_clause_breaker(word: &str) -> bool {
    matches!(
        word,
        "although"
            | "am"
            | "are"
            | "be"
            | "because"
            | "been"
            | "before"
            | "being"
            | "but"
            | "continue"
            | "continued"
            | "continues"
            | "did"
            | "do"
            | "does"
            | "during"
            | "get"
            | "gets"
            | "got"
            | "had"
            | "has"
            | "have"
            | "however"
            | "if"
            | "is"
            | "leave"
            | "leaves"
            | "leaving"
            | "need"
            | "needed"
            | "needs"
            | "remain"
            | "remained"
            | "remains"
            | "stay"
            | "stayed"
            | "stays"
            | "still"
            | "that"
            | "these"
            | "this"
            | "those"
            | "though"
            | "until"
            | "wait"
            | "waited"
            | "waits"
            | "was"
            | "were"
            | "when"
            | "where"
            | "which"
            | "while"
            | "with"
            | "without"
    )
}

pub(super) fn is_empty_helper_pickup(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "none" | "n/a" | "na" | "no" | "no helpers" | "nothing" | "-"
    )
}
