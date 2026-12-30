//! What is a person's name: the words apps put after one taken off, two ways of writing one known
//! to be the same person, and the people a call's title names.
//!
//! Plain logic, shared by what reads the meeting app's window, what names the voices, and what
//! shows a call.

/// What a meeting app writes straight after a name, with no comma or brackets: whether the person
/// is outside the owner's organisation, and whether they've met before. Never part of the name.
const AFTER_A_NAME: &[&str] = &[" external unfamiliar", " unfamiliar", " external", " unverified"];

/// A name without what the app says about the person after it: "Jane Doe External unfamiliar" is
/// "Jane Doe".
pub fn clean_person(name: &str) -> String {
    let mut t = name.split_whitespace().collect::<Vec<_>>().join(" ");
    for _ in 0..3 {
        let low = t.to_lowercase();
        // Only ASCII words are cut, so the lengths of the lower-case text are the text's.
        let Some(s) = AFTER_A_NAME.iter().find(|s| low.len() == t.len() && low.len() > s.len() && low.ends_with(*s)) else { break };
        t = t.get(..t.len() - s.len()).unwrap_or_default().trim_end().to_string();
    }
    t
}

/// A name in lower case, first name first: "Doe, Jane" is "jane doe".
pub fn first_last(name: &str) -> String {
    let n = name.trim().to_lowercase();
    match n.split_once(',') {
        Some((last, first)) if !first.trim().is_empty() && !first.contains(',') => format!("{} {}", first.trim(), last.trim()),
        _ => n,
    }
    .split_whitespace()
    .collect::<Vec<_>>()
    .join(" ")
}

/// Whether two names are one person's: "Doe, Jane", "Jane Doe" and "Jane Doe External unfamiliar".
pub fn same_person(a: &str, b: &str) -> bool {
    let (a, b) = (first_last(&clean_person(a)), first_last(&clean_person(b)));
    !a.is_empty() && a == b
}

/// Whether a name is the owner's (`your_name` from the settings, or one of `own`, from the
/// meeting app and their account), as "Jane Doe" or "Doe, Jane".
pub fn is_own(name: &str, your_name: &str, own: &[String]) -> bool {
    let n = first_last(name);
    let first = n.split_whitespace().next().unwrap_or_default().to_string();
    !n.is_empty()
        && ((!your_name.trim().is_empty() && n == first_last(your_name))
            || own
                .iter()
                .map(|o| first_last(o))
                .any(|o| o == n || (o.split_whitespace().count() > 1 && o.starts_with(&format!("{first} ")) && n.split_whitespace().count() == 1)))
}

/// Adds a person to a list, unless they're on it (however their name is written).
pub fn add_person(list: &mut Vec<String>, name: &str, most: usize) {
    let n = clean_person(name);
    if !n.is_empty() && list.len() < most && !list.iter().any(|p| same_person(p, &n)) {
        list.push(n);
    }
}

/// Words a meeting's title has that a person's name doesn't.
const MEETING_WORDS: &[&str] = &[
    // What kind of meeting it is.
    "meeting",
    "sync",
    "standup",
    "stand-up",
    "review",
    "call",
    "weekly",
    "daily",
    "monthly",
    "quarterly",
    "team",
    "1:1",
    "huddle",
    "planning",
    "retro",
    "demo",
    "interview",
    "chat",
    "update",
    "check-in",
    "catch",
    "catchup",
    "catch-up",
    "scrum",
    "discussion",
    "brainstorm",
    "onboarding",
    "kickoff",
    "all-hands",
    "webinar",
    "training",
    "session",
    "workshop",
    "office",
    "hours",
    "intro",
    "introduction",
    "overview",
    "follow-up",
    "followup",
    "questions",
    // What it's about.
    "development",
    "dev",
    "devops",
    "updates",
    "deployment",
    "release",
    "status",
    "design",
    "strategy",
    "support",
    "patching",
    "security",
    "board",
    "project",
    "sprint",
    "general",
    "random",
    "channel",
    "architecture",
    "budget",
    "database",
    "data",
    "engineering",
    "finance",
    "integration",
    "issue",
    "issues",
    "launch",
    "marketing",
    "migration",
    "product",
    "production",
    "roadmap",
    "sales",
    "server",
    "software",
    "sql",
    "testing",
    // An organisation, or a phone line's name.
    "company",
    "corp",
    "corp.",
    "corporation",
    "group",
    "inc",
    "inc.",
    "llc",
    "ltd",
    "ltd.",
    "management",
    "partners",
    "property",
    "services",
    "solutions",
    "systems",
    // Apps, and small words.
    "meet",
    "zoom",
    "teams",
    "slack",
    "discord",
    "with",
    "and",
    "the",
    "for",
    "&",
];

/// Whether some text looks like a person's name: two or three words, each starting with a
/// capital, letters (and `'-.`) only.
pub fn looks_like_a_name(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    if !(2..=4).contains(&words.len()) || text.len() > 48 {
        return false;
    }
    words.iter().all(|w| {
        let lower = w.to_lowercase();
        w.chars().next().is_some_and(char::is_uppercase)
            && w.chars().all(|c| c.is_alphabetic() || "'-.".contains(c))
            && !MEETING_WORDS.contains(&lower.as_str())
    })
}

/// The other person's name, when a one-to-one call's title says it.
pub fn person(title: &str) -> Option<String> {
    // "(External)", "(Guest)" and the like aren't part of the name.
    let t = title.split(" (").next().unwrap_or_default().trim();
    for p in [
        "Call with ",
        "call with ",
        "Meeting with ",
        "Huddle with ",
        "Chat with ",
        "Video call with ",
        "Audio call with ",
        "Calling ",
        "In a call with ",
    ] {
        if let Some(rest) = t.strip_prefix(p) {
            let name = rest.split([',', '|', '(']).next().unwrap_or_default().trim();
            return looks_like_a_name(name)
                .then(|| name.to_string())
                .or_else(|| (name.split_whitespace().count() == 1 && name.len() > 1).then(|| name.to_string()));
        }
    }
    looks_like_a_name(t).then(|| t.to_string())
}

/// The people a title names, and whether it says there are more ("+2"): a call with no title of
/// its own is titled with who's on it ("Jane Doe, John Smith +1"). None from a meeting's name.
pub fn title_people(title: &str) -> (Vec<String>, bool) {
    let mut out: Vec<String> = Vec::new();
    let mut more = false;
    let parts: Vec<&str> = title.split(',').map(str::trim).filter(|p| !p.is_empty()).take(40).collect();
    if parts.len() < 2 {
        // "Jane Doe +1" is Jane Doe and someone else.
        let (name, others) = without_count(title.trim());
        return (person(name).into_iter().collect(), others);
    }
    for p in parts {
        let (name, others) = without_count(p);
        more |= others;
        if name.is_empty() {
            continue;
        }
        let name = name.split(" (").next().unwrap_or_default().trim();
        if !looks_like_a_name(name) {
            // One part that isn't a name: it's a title with a comma in it.
            return (Vec::new(), false);
        }
        add_person(&mut out, name, 40);
    }
    (out, more)
}

/// A name without the count of others after it: "Dana Fox +1" is ("Dana Fox", true).
fn without_count(p: &str) -> (&str, bool) {
    match p.rsplit_once('+') {
        Some((name, n)) if !n.trim().is_empty() && n.trim().chars().all(|c| c.is_ascii_digit()) => (name.trim(), true),
        _ => (p, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_app_says_after_a_name_is_not_the_name() {
        // As Teams shows someone outside the organisation, on tiles and in the People pane.
        assert_eq!(clean_person("Jane Doe External unfamiliar"), "Jane Doe");
        assert_eq!(clean_person("Andrew J. Doe  External"), "Andrew J. Doe");
        assert_eq!(clean_person("Jane Doe Unverified"), "Jane Doe");
        assert_eq!(clean_person("Jane Doe"), "Jane Doe");
        // A name of its own is never cut away, nor a family name that is also a word.
        assert_eq!(clean_person("External"), "External");
        assert_eq!(clean_person("Christopher Guest"), "Christopher Guest");
        assert_eq!(clean_person("  "), "");
        assert_eq!(clean_person("İpek External"), "İpek External", "lower case of another length is left alone");
    }

    #[test]
    fn one_person_written_two_ways_is_one_person() {
        assert!(same_person("Jane Doe", "Doe, Jane"));
        assert!(same_person("jane doe", "Jane Doe External unfamiliar"));
        assert!(!same_person("Jane Doe", "John Doe"));
        assert!(!same_person("", ""));
        let mut list = Vec::new();
        for n in ["Jane Doe External unfamiliar", "Doe, Jane", "John Smith", " "] {
            add_person(&mut list, n, 10);
        }
        assert_eq!(list, vec!["Jane Doe", "John Smith"]);
        add_person(&mut list, "Ann Lee", 2);
        assert_eq!(list.len(), 2, "never more than asked");
    }

    #[test]
    fn a_person_is_named_by_a_one_to_one_title() {
        assert_eq!(person("Call with John Smith").as_deref(), Some("John Smith"));
        assert_eq!(person("Huddle with Priya").as_deref(), Some("Priya"));
        assert_eq!(person("Ann Lee").as_deref(), Some("Ann Lee"));
        assert_eq!(person("Mary-Jane O'Neil").as_deref(), Some("Mary-Jane O'Neil"));
        for not in [
            "Weekly Sync",
            "Budget review",
            "Design Team Standup",
            "John",
            "Q3 Planning",
            "",
            // Titles that were once taken for people.
            "Database Server Testing",
            "Contoso Support Services Ltd",
        ] {
            assert_eq!(person(not), None, "{not}");
        }
        assert_eq!(first_last("  Doe,   Jane "), "jane doe");
        assert_eq!(first_last("Jane Doe"), "jane doe");
        assert_eq!(first_last("Doe,"), "doe,");
    }

    #[test]
    fn a_call_titled_with_who_is_on_it_names_them_all() {
        let names = |t: &str| title_people(t);
        assert_eq!(names("Jane Doe, John Smith, Ann Lee"), (vec!["Jane Doe".into(), "John Smith".into(), "Ann Lee".into()], false));
        assert_eq!(names("Jane Doe, John Smith +2"), (vec!["Jane Doe".into(), "John Smith".into()], true));
        assert_eq!(names("Jane Doe, John Smith, +2"), (vec!["Jane Doe".into(), "John Smith".into()], true));
        assert_eq!(names("Jane Doe +1"), (vec!["Jane Doe".into()], true));
        // One person on two devices.
        assert_eq!(names("Jane Doe, Jane Doe"), (vec!["Jane Doe".into()], false));
        assert_eq!(names("Jane Doe"), (vec!["Jane Doe".into()], false));
        assert_eq!(names("Budget, Roadmap and Hiring"), (vec![], false));
        assert_eq!(names("Platform Dev Scrum"), (vec![], false));
        assert_eq!(names(", ,"), (vec![], false));
        assert_eq!(names(""), (vec![], false));
    }
}
