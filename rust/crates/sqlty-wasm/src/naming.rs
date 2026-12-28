use serde::Deserialize;
#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mapper {
    #[default]
    Lower,
    Upper,
    Snake,
    Exact,
    Unknown,
}
#[derive(Deserialize)]
pub(crate) struct Part {
    name: String,
    #[serde(default)]
    tag: bool,
}

impl Mapper {
    pub(crate) fn map(self, name: &str) -> String {
        match self {
            Mapper::Lower => name.chars().map(lower).collect(),
            Mapper::Upper => name.chars().map(upper).collect(),
            Mapper::Snake => snake(name).chars().map(lower).collect(),
            Mapper::Exact | Mapper::Unknown => name.to_string(),
        }
    }

    pub(crate) fn example(self) -> String {
        match self {
            Mapper::Unknown => "by tag".to_string(),
            _ => format!("`{}`", self.map("FieldName")),
        }
    }

    pub(crate) fn of_a_field(self) -> &'static str {
        match self {
            Mapper::Lower => "the lowercased name",
            Mapper::Upper => "the uppercased name",
            Mapper::Snake => "the snake-case name",
            Mapper::Exact => "the name",
            Mapper::Unknown => "what its mapper returns",
        }
    }

    pub(crate) fn column(self, path: &[Part]) -> String {
        let parts: Vec<String> = path
            .iter()
            .filter(|part| !part.name.is_empty())
            .map(|part| match part.tag {
                true => part.name.clone(),
                false => self.map(&part.name),
            })
            .collect();
        parts.join(".")
    }
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn upper(c: char) -> char {
    let mut mapped = c.to_uppercase();
    match (mapped.next(), mapped.next(), c) {
        (Some(one), None, _) => one,
        (_, _, '\u{1f80}'..='\u{1f87}' | '\u{1f90}'..='\u{1f97}' | '\u{1fa0}'..='\u{1fa7}') => {
            shifted(c, 8)
        }
        (_, _, '\u{1fb3}' | '\u{1fc3}' | '\u{1ff3}') => shifted(c, 9),
        _ => c,
    }
}

fn shifted(c: char, by: u32) -> char {
    char::from_u32(u32::from(c) + by).unwrap_or(c)
}

fn snake(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut before: Option<char> = None;
    let mut rest = name.chars().peekable();
    while let Some(c) = rest.next() {
        let starts = |previous: char| {
            previous.is_ascii_lowercase()
                || previous.is_ascii_digit()
                || rest.peek().is_some_and(char::is_ascii_lowercase)
        };
        if c.is_ascii_uppercase() && before.is_some_and(starts) {
            out.push('_');
        }
        out.push(c);
        before = Some(c);
    }
    out
}
