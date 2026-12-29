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

/// What the caller narrowed the list to, as named in its heading.
#[derive(Clone, Copy)]
pub(crate) struct Filter<'a> {
    pub(crate) workspace: Option<&'a str>,
    pub(crate) about: Option<&'a str>,
}

/// One listed rule, with the workspaces where it is in force and where another rule replaces it.
struct Entry<'a> {
    rule: &'a RuleView,
    scope: Vec<&'a str>,
    replaced_in: Vec<&'a str>,
}

impl<'a> Entry<'a> {
    fn declared(rule: &'a RuleView) -> Self {
        Self {
            rule,
            scope: rule.workspaces.iter().map(String::as_str).collect(),
            replaced_in: Vec::new(),
        }
    }
}

/// The rules of one list and what a reader needs to place them.
pub(super) struct Page<'a> {
    group: &'a str,
    seat: Option<&'a str>,
    filter: Filter<'a>,
    retired: bool,
    entries: Vec<Entry<'a>>,
}

impl<'a> Page<'a> {
    pub(super) fn of_group(
        group: &'a str,
        rules: &'a [RuleView],
        retired: bool,
        filter: Filter<'a>,
    ) -> Self {
        Self {
            group,
            seat: None,
            filter,
            retired,
            entries: rules.iter().map(Entry::declared).collect(),
        }
    }

    pub(super) fn of_seat(group: &'a str, list: &'a SeatRuleList) -> Self {
        let mut entries: Vec<Entry<'_>> =
            list.all_rules().into_iter().map(Entry::declared).collect();
        // A retired rule is in force nowhere, so nothing replaces it.
        if !list.retired && !list.by_workspace.is_empty() {
            for entry in &mut entries {
                place(entry, list);
            }
        }
        Self {
            group,
            seat: Some(&list.seat),
            filter: Filter {
                workspace: list.filter_workspace.as_deref(),
                about: list.about.as_deref(),
            },
            retired: list.retired,
            entries,
        }
    }

    /// Print the page: the rules on stdout, the count and (on an active page) the hint on stderr.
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
                // Active IDs are unique in a group, so `rule show` finds the listed record. A
                // retired ID can be shared: `rule show` reads the active record, else the newest
                // retired one. So a retired page names no command for a source or date.
                if !self.retired {
                    let hint = "A rule's source and date: formation rule show <id>";
                    let _ = writeln!(err, "\n{}", wrap(hint, width).join("\n"));
                }
                ExitCode::SUCCESS
            }
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
            Err(error) => failure(&error),
        }
    }

    fn heading(&self, traits: &Traits<'_>) -> String {
        let count = self.entries.len();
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
        if let Some(subject) = self.filter.about {
            text.push_str(&format!(" about {}", display_line(subject)));
        }
        let workspace = self
            .filter
            .workspace
            .map(|workspace| match (workspace, self.seat) {
                // A seat's list does not mark a rule that another replaces in one workspace, so it
                // says only what the rules declare.
                (ALL_WORKSPACES, Some(_)) => "declared for all workspaces".to_owned(),
                (ALL_WORKSPACES, None) => "for every workspace".to_owned(),
                (workspace, _) => format!("in {}", display_line(workspace)),
            });
        for part in workspace.into_iter().chain(traits.heading()) {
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
        let mut subjects: BTreeMap<&str, Vec<&Entry<'_>>> = BTreeMap::new();
        let mut unplaced = Vec::new();
        for entry in &self.entries {
            match entry.rule.about.first() {
                Some(subject) => subjects.entry(subject).or_default().push(entry),
                None => unplaced.push(entry),
            }
        }
        let sections = subjects
            .into_iter()
            .chain((!unplaced.is_empty()).then_some((NO_SUBJECT, unplaced)));
        for (index, (subject, entries)) in sections.enumerate() {
            if index > 0 {
                writeln!(out)?;
            }
            write_block(out, subject, 0, width)?;
            for entry in entries {
                write_block(out, &entry.rule.id, NAME_INDENT, width)?;
                write_block(out, &entry.rule.rule, TEXT_INDENT, width)?;
                let notes = self.notes(entry, traits);
                if !notes.is_empty() {
                    write_block(out, &format!("({})", notes.join("; ")), TEXT_INDENT, width)?;
                }
            }
        }
        Ok(())
    }

    /// What sets one rule apart from the heading, and how it relates to other rules.
    fn notes(&self, entry: &Entry<'_>, traits: &Traits<'_>) -> Vec<String> {
        let rule = entry.rule;
        let mut notes = traits.notes(entry);
        if !entry.replaced_in.is_empty() {
            notes.push(format!("replaced in {}", entry.replaced_in.join(", ")));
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

/// The seat that recorded a rule for the general, and the seat that retired it for him.
type Relay<'a> = (Option<&'a str>, Option<&'a str>);

struct Traits<'a> {
    origin: Trait<&'a str>,
    /// Left out for one seat, whose rules all bind it.
    audience: Option<Trait<&'a [String]>>,
    /// Left out when the heading names the one workspace that the list is for.
    scope: Option<Trait<&'a [&'a str]>>,
    /// Which seats recorded and retired each rule for the general.
    relay: Trait<Relay<'a>>,
}

impl<'a> Traits<'a> {
    fn of(page: &'a Page<'a>) -> Self {
        let entries = page.entries.iter();
        let origins = entries.clone().map(|entry| entry.rule.origin.as_str());
        let audiences = entries.clone().map(|entry| entry.rule.to.as_slice());
        let scopes = entries.clone().map(|entry| entry.scope.as_slice());
        let relays = entries.map(|entry| relay(entry.rule));
        Self {
            origin: Trait::of(origins, |origin| origin == HOUSE),
            audience: page.seat.is_none().then(|| Trait::of(audiences, is_all)),
            scope: match (page.seat, page.filter.workspace) {
                // The core resolved the rules for this workspace alone.
                (Some(_), Some(_)) => None,
                // The heading names the workspace asked for, so each rule says how far it reaches.
                (None, Some(_)) => Some(Trait::Mixed),
                (_, None) => Some(Trait::of(scopes, is_everywhere)),
            },
            relay: Trait::of(relays, |relay| relay == (None, None)),
        }
    }

    fn heading(&self) -> Vec<String> {
        let mut parts = Vec::new();
        match self.origin {
            Trait::Shared(origin) => parts.push(origin_text(origin).to_owned()),
            Trait::Usual => parts.push(format!("{} unless noted", origin_text(HOUSE))),
            Trait::Mixed => {}
        }
        if let Trait::Shared(relay) = self.relay {
            parts.extend(relay_text(relay));
        }
        match self.audience {
            Some(Trait::Shared(to)) => parts.push(audience_text(to)),
            Some(Trait::Usual) => parts.push("for every seat unless noted".to_owned()),
            Some(Trait::Mixed) | None => {}
        }
        // A rule that names no workspace applies in all of them.
        if let Some(Trait::Shared(scope)) = self.scope
            && !is_everywhere(scope)
        {
            parts.push(format!("in {}", scope.join(", ")));
        }
        parts
    }

    fn notes(&self, entry: &Entry<'_>) -> Vec<String> {
        let rule = entry.rule;
        let mut notes = Vec::new();
        let origin = rule.origin.as_str();
        if self.origin.is_noted(origin == HOUSE) {
            notes.push(origin_text(origin).to_owned());
        }
        if self.relay.is_noted(false) {
            notes.extend(relay_text(relay(rule)));
        }
        if let Some(audience) = &self.audience
            && audience.is_noted(is_all(&rule.to))
        {
            notes.push(audience_text(&rule.to));
        }
        if matches!(self.scope, Some(Trait::Usual | Trait::Mixed)) && !is_everywhere(&entry.scope) {
            notes.push(format!("in {}", entry.scope.join(", ")));
        }
        notes
    }
}

/// Work out where `entry` is in force for a seat that works across workspaces.
///
/// A rule for every workspace is replaced where a section says so. A rule for named workspaces is
/// replaced in each one whose section does not list it, or that has no section left to show.
fn place<'a>(entry: &mut Entry<'a>, list: &'a SeatRuleList) {
    let sections = &list.by_workspace;
    let rule = entry.rule;
    if is_everywhere(&entry.scope) {
        entry.replaced_in = sections
            .iter()
            .filter(|section| section.suppressed.contains(&rule.id))
            .map(|section| section.workspace.as_str())
            .collect();
        return;
    }
    // A rule that also names every workspace stands in the first list and is in force there.
    if list.rules.contains(rule) {
        return;
    }
    let listed = |workspace: &&str| {
        sections
            .iter()
            .any(|section| section.workspace == *workspace && section.rules.contains(rule))
    };
    (entry.scope, entry.replaced_in) = entry.scope.iter().copied().partition(listed);
}

fn is_everywhere(scope: &[&str]) -> bool {
    matches!(scope, [name] if *name == ALL_WORKSPACES)
}

fn is_all(names: &[String]) -> bool {
    matches!(names, [name] if name == ALL_WORKSPACES)
}

fn relay(rule: &RuleView) -> Relay<'_> {
    (rule.relayed_by(), rule.retirement_relayed_by())
}

fn relay_text((recorded, retired): Relay<'_>) -> Option<String> {
    let recorded = recorded.map(|seat| format!("relayed by {seat}"));
    let retired = retired.map(|seat| format!("retirement relayed by {seat}"));
    match (recorded, retired) {
        (Some(recorded), Some(retired)) => Some(format!("{recorded}, {retired}")),
        (recorded, retired) => recorded.or(retired),
    }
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
///
/// The indent is at most half the width, so on a narrow terminal the text keeps at least half the
/// columns. The text also keeps two, so a double-width glyph fits. Every line still fits `width`.
fn write_block(
    out: &mut impl Write,
    text: &str,
    indent: usize,
    width: Option<usize>,
) -> io::Result<()> {
    let indent = width.map_or(indent, |width| {
        indent.min(width / 2).min(width.saturating_sub(2))
    });
    let width = width.map(|width| width.saturating_sub(indent));
    for line in wrap(&display_line(text), width) {
        writeln!(out, "{:indent$}{line}", "")?;
    }
    Ok(())
}
