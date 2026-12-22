//! The terminal page of `formation rule list`: full sentences under the subject they are about.
//!
//! Seats read the piped list instead, one line per rule, which the core formats.

use formation_core::app::grant::{ALL_WORKSPACES, RuleView, SeatRuleList};
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::process::ExitCode;

use crate::output::Mode;
use crate::output::common::text::{display_line, wrap};
use crate::output::common::{failure, terminal};

const NAME_INDENT: usize = 2;

const TEXT_INDENT: usize = 6;

const NO_SUBJECT: &str = "no subject";

const HOUSE: &str = "house";

/// The rules of one list and what a reader needs to place them.
pub(super) struct Page<'a> {
    group: &'a str,
    seat: Option<&'a str>,
    retired: bool,
    rules: Vec<&'a RuleView>,
    /// The workspaces in which a narrower rule replaces the rule with this ID, for the listed seat.
    replaced_in: BTreeMap<&'a str, Vec<&'a str>>,
}

impl<'a> Page<'a> {
    pub(super) fn of_group(group: &'a str, rules: &'a [RuleView], retired: bool) -> Self {
        Self {
            group,
            seat: None,
            retired,
            rules: rules.iter().collect(),
            replaced_in: BTreeMap::new(),
        }
    }

    pub(super) fn of_seat(group: &'a str, list: &'a SeatRuleList) -> Self {
        let mut replaced_in: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for section in &list.by_workspace {
            for id in &section.suppressed {
                let workspaces = replaced_in.entry(id).or_default();
                workspaces.push(&section.workspace);
            }
        }
        Self {
            group,
            seat: Some(&list.seat),
            retired: list.retired,
            rules: list.all_rules(),
            replaced_in,
        }
    }

    /// Print the page: the rules on stdout, the count and the hint around them on stderr.
    pub(super) fn print(&self) -> ExitCode {
        let width = terminal::decide(Mode::Human).width();
        let traits = Traits::of(self);
        let heading = wrap(&self.heading(&traits), width).join("\n");
        let mut err = io::stderr().lock();
        let _ = writeln!(err, "{heading}\n");
        let mut out = io::stdout().lock();
        let written = self
            .write(&mut out, &traits, width)
            .and_then(|()| out.flush());
        match written {
            Ok(()) => {
                let hint = "A rule's source and date: formation rule show <id>";
                let _ = writeln!(err, "\n{}", wrap(hint, width).join("\n"));
                ExitCode::SUCCESS
            }
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
            Err(error) => failure(&error),
        }
    }

    fn heading(&self, traits: &Traits<'_>) -> String {
        let count = self.rules.len();
        let state = if self.retired { "retired" } else { "active" };
        let noun = if count == 1 { "rule" } else { "rules" };
        let seat = self
            .seat
            .map(|seat| format!(" for {}", display_line(seat)))
            .unwrap_or_default();
        let mut text = format!(
            "{count} {state} {noun}{seat} in {}",
            display_line(self.group)
        );
        for part in traits.heading() {
            text.push_str(", ");
            text.push_str(&part);
        }
        text
    }

    fn write(
        &self,
        out: &mut impl Write,
        traits: &Traits<'_>,
        width: Option<usize>,
    ) -> io::Result<()> {
        let mut subjects: BTreeMap<&str, Vec<&RuleView>> = BTreeMap::new();
        let mut unplaced = Vec::new();
        for rule in &self.rules {
            match rule.about.first() {
                Some(subject) => subjects.entry(subject).or_default().push(rule),
                None => unplaced.push(*rule),
            }
        }
        let sections = subjects
            .into_iter()
            .chain((!unplaced.is_empty()).then_some((NO_SUBJECT, unplaced)));
        for (index, (subject, rules)) in sections.enumerate() {
            if index > 0 {
                writeln!(out)?;
            }
            write_block(out, subject, 0, width)?;
            for rule in rules {
                write_block(out, &rule.id, NAME_INDENT, width)?;
                write_block(out, &rule.rule, TEXT_INDENT, width)?;
                let notes = self.notes(rule, traits);
                if !notes.is_empty() {
                    write_block(out, &format!("({})", notes.join("; ")), TEXT_INDENT, width)?;
                }
            }
        }
        Ok(())
    }

    /// What sets one rule apart from the heading, and how it relates to other rules.
    fn notes(&self, rule: &RuleView, traits: &Traits<'_>) -> Vec<String> {
        let mut notes = traits.notes(rule);
        if let Some(workspaces) = self.replaced_in.get(rule.id.as_str()) {
            notes.push(format!("replaced in {}", workspaces.join(", ")));
        }
        for (relation, ids) in [("instead of", &rule.instead_of), ("beside", &rule.beside)] {
            if !ids.is_empty() {
                notes.push(format!("{relation} {}", ids.join(", ")));
            }
        }
        if rule.about.len() > 1 {
            notes.push(format!("also about {}", rule.about[1..].join(", ")));
        }
        notes
    }
}

/// One property of the listed rules, said once in the heading or on each rule it sets apart.
enum Trait<T> {
    /// Every rule has this value.
    Shared(T),
    /// The rules without a note have the usual value.
    Usual,
    /// Every rule names its own.
    Mixed,
}

impl<T: Copy + PartialEq> Trait<T> {
    fn of(mut values: impl Iterator<Item = T> + Clone, usual: impl Fn(T) -> bool) -> Self {
        let all = values.clone();
        let Some(first) = values.next() else {
            return Self::Mixed;
        };
        if values.all(|value| value == first) {
            Self::Shared(first)
        } else if all.into_iter().any(usual) {
            Self::Usual
        } else {
            Self::Mixed
        }
    }

    fn is_noted(&self, usual: bool) -> bool {
        match self {
            Self::Shared(_) => false,
            Self::Usual => !usual,
            Self::Mixed => true,
        }
    }
}

struct Traits<'a> {
    origin: Trait<&'a str>,
    /// Left out for one seat, whose rules all bind it.
    audience: Option<Trait<&'a [String]>>,
    workspaces: Trait<&'a [String]>,
}

impl<'a> Traits<'a> {
    fn of(page: &Page<'a>) -> Self {
        let rules = page.rules.iter().copied();
        Self {
            origin: Trait::of(rules.clone().map(|rule| rule.origin.as_str()), |origin| {
                origin == HOUSE
            }),
            audience: page
                .seat
                .is_none()
                .then(|| Trait::of(rules.clone().map(|rule| rule.to.as_slice()), is_all)),
            workspaces: Trait::of(rules.map(|rule| rule.workspaces.as_slice()), is_all),
        }
    }

    fn heading(&self) -> Vec<String> {
        let mut parts = Vec::new();
        match self.origin {
            Trait::Shared(origin) => parts.push(origin_text(origin).to_owned()),
            Trait::Usual => parts.push(format!("{} unless noted", origin_text(HOUSE))),
            Trait::Mixed => {}
        }
        match self.audience {
            Some(Trait::Shared(to)) => parts.push(audience_text(to)),
            Some(Trait::Usual) => parts.push("for every seat unless noted".to_owned()),
            Some(Trait::Mixed) | None => {}
        }
        // A rule that names no workspace applies in all of them.
        if let Trait::Shared(workspaces) = self.workspaces
            && !is_all(workspaces)
        {
            parts.push(format!("in {}", workspaces.join(", ")));
        }
        parts
    }

    fn notes(&self, rule: &RuleView) -> Vec<String> {
        let mut notes = Vec::new();
        let origin = rule.origin.as_str();
        if self.origin.is_noted(origin == HOUSE) {
            notes.push(origin_text(origin).to_owned());
        }
        if let Some(audience) = &self.audience
            && audience.is_noted(is_all(&rule.to))
        {
            notes.push(audience_text(&rule.to));
        }
        if !matches!(self.workspaces, Trait::Shared(_)) && !is_all(&rule.workspaces) {
            notes.push(format!("in {}", rule.workspaces.join(", ")));
        }
        notes
    }
}

fn is_all(names: &[String]) -> bool {
    matches!(names, [name] if name == ALL_WORKSPACES)
}

fn origin_text(origin: &str) -> &str {
    match origin {
        HOUSE => "from the house catalog",
        _ => "entered for the day",
    }
}

fn audience_text(to: &[String]) -> String {
    if is_all(to) {
        "for every seat".to_owned()
    } else {
        format!("for {}", to.join(", "))
    }
}

/// Write `text` as one escaped paragraph, wrapped to `width` with every line indented.
fn write_block(
    out: &mut impl Write,
    text: &str,
    indent: usize,
    width: Option<usize>,
) -> io::Result<()> {
    let width = width.map(|width| width.saturating_sub(indent));
    for line in wrap(&display_line(text), width) {
        writeln!(out, "{:indent$}{line}", "")?;
    }
    Ok(())
}
