use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::Deserialize;
use sqlty_rules::Rule;

const CONDITIONS: [(Subject, &str, &str, &str); 7] = [
    (Subject::Column, "name", "primary-key", "PrimaryKey"),
    (Subject::Column, "name", "identity", "Identity"),
    (Subject::Column, "name", "scalar", "Scalar"),
    (Subject::Check, "expr", "always-true", "AlwaysTrue"),
    (Subject::Statement, "table", "existing", "Existing"),
    (Subject::Statement, "table", "referencing", "Referencing"),
    (Subject::Statement, "tables", "referenced", "Referenced"),
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    pattern: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    #[serde(rename = "match")]
    shapes: Shapes,
    #[serde(default, rename = "where")]
    among: BTreeMap<String, Filter>,
    #[serde(default)]
    except: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    contains: Vec<String>,
    #[serde(default)]
    lacks: Vec<String>,
    message: String,
    fix: Option<Fix>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Shapes {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Filter {
    Named(String),
    Values(Vec<String>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fix {
    #[serde(rename = "type")]
    data_type: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Subject {
    Statement,
    Query,
    Column,
    Check,
    Grant,
    Function,
}

impl Subject {
    fn of(head: &str) -> Subject {
        match head {
            "copy" | "set" => Subject::Query,
            "column" => Subject::Column,
            "check" => Subject::Check,
            "grant" => Subject::Grant,
            "function" => Subject::Function,
            _ => Subject::Statement,
        }
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Word(String),
    Any {
        name: String,
        among: Vec<String>,
        except: Vec<String>,
    },
    Rest,
}

struct Pattern {
    rule: Rule,
    subject: Subject,
    parts: Vec<Part>,
    conditions: BTreeSet<&'static str>,
    contains: Vec<Vec<Part>>,
    lacks: Vec<Vec<Part>>,
    message: String,
    fix: Option<String>,
}

pub fn compile(files: &[(String, String)]) -> Result<String, String> {
    let mut patterns: Vec<Pattern> = Vec::new();
    for (path, text) in files {
        let found = read(path, text).map_err(|e| format!("{path}: {e}"))?;
        patterns.extend(found);
    }
    generate(&patterns)
}

fn read(path: &str, text: &str) -> Result<Vec<Pattern>, String> {
    let stem = path
        .rsplit('/')
        .next()
        .and_then(|f| f.strip_suffix(".toml"));
    let rule = stem
        .and_then(Rule::parse)
        .ok_or("no rule page has this name")?;
    let file: File = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut patterns: Vec<Pattern> = Vec::new();
    for entry in &file.pattern {
        let shapes = match &entry.shapes {
            Shapes::One(shape) => std::slice::from_ref(shape),
            Shapes::Many(shapes) => shapes,
        };
        for shape in shapes {
            let pattern = entry
                .compile(rule, shape)
                .map_err(|e| format!("`{shape}`: {e}"))?;
            if patterns.iter().any(|earlier| earlier.precedes(&pattern)) {
                return Err(format!(
                    "`{shape}`: an earlier pattern always matches first"
                ));
            }
            patterns.push(pattern);
        }
    }
    Ok(patterns)
}

impl Entry {
    fn compile(&self, rule: Rule, shape: &str) -> Result<Pattern, String> {
        let parts = self.parts(shape);
        let Some(Part::Word(head)) = parts.first() else {
            return Err("a pattern starts with a word".to_string());
        };
        let subject = Subject::of(head);
        let contains = self.sequences(&self.contains)?;
        let lacks = self.sequences(&self.lacks)?;
        if parts.iter().rev().skip(1).any(|part| *part == Part::Rest) {
            return Err("`__rest` comes last".to_string());
        }
        let sequences = !contains.is_empty() || !lacks.is_empty();
        if sequences && parts.last() != Some(&Part::Rest) {
            return Err("`contains` and `lacks` search `__rest`".to_string());
        }
        let bound: BTreeSet<&str> = names(&parts).collect();
        let searched = contains.iter().chain(&lacks).flat_map(|part| names(part));
        let known: BTreeSet<&str> = bound.iter().copied().chain(searched).collect();
        if let Some(name) = self
            .among
            .keys()
            .chain(self.except.keys())
            .find(|name| !known.contains(name.as_str()))
        {
            return Err(format!("`match` has no `__{name}`"));
        }
        let empty = |filter: &Filter| matches!(filter, Filter::Values(values) if values.is_empty());
        if let Some((name, _)) = self.among.iter().find(|(_, filter)| empty(filter)) {
            return Err(format!("`where.{name}` lists no value"));
        }
        let listed = |name: &&String| matches!(self.among.get(*name), Some(Filter::Values(_)));
        if let Some(name) = self.except.keys().find(listed) {
            return Err(format!(
                "`where.{name}` already lists the values of `except.{name}`"
            ));
        }
        if self.fix.is_some() && !rule.fixable() {
            return Err("the rule's page is not `fixable`".to_string());
        }
        if self.fix.is_some() && subject != Subject::Column {
            return Err("only a column has a type to fix".to_string());
        }
        let message = message(&self.message, |name| match name {
            "type" => subject == Subject::Column,
            "found" => !contains.is_empty(),
            "statement" => subject == Subject::Query,
            _ => bound.contains(name),
        })?;
        let pattern = Pattern {
            rule,
            subject,
            conditions: self.conditions(subject)?,
            contains,
            lacks,
            message,
            fix: self.fix.as_ref().map(|fix| fix.data_type.clone()),
            parts,
        };
        if pattern.keys().is_empty() {
            return Err(
                "a column pattern names its types, a function pattern its names".to_string(),
            );
        }
        Ok(pattern)
    }

    fn parts(&self, shape: &str) -> Vec<Part> {
        let mut spaced = shape.to_lowercase().replace("__rest)", "__rest");
        for mark in ["(", ",", ")"] {
            spaced = spaced.replace(mark, &format!(" {mark} "));
        }
        spaced
            .split_whitespace()
            .map(|word| match word.strip_prefix("__") {
                None => Part::Word(word.to_string()),
                Some("rest") => Part::Rest,
                Some(name) => Part::Any {
                    name: name.to_string(),
                    among: match self.among.get(name) {
                        Some(Filter::Values(values)) => lowercase(values),
                        _ => Vec::new(),
                    },
                    except: self
                        .except
                        .get(name)
                        .map(|v| lowercase(v))
                        .unwrap_or_default(),
                },
            })
            .collect()
    }

    fn sequences(&self, texts: &[String]) -> Result<Vec<Vec<Part>>, String> {
        let sequences: Vec<Vec<Part>> = texts.iter().map(|text| self.parts(text)).collect();
        match sequences.iter().all(|parts| {
            matches!(parts.first(), Some(Part::Word(_))) && !parts.contains(&Part::Rest)
        }) {
            true => Ok(sequences),
            false => {
                Err("`contains` and `lacks` start with a word and have no `__rest`".to_string())
            }
        }
    }

    fn conditions(&self, subject: Subject) -> Result<BTreeSet<&'static str>, String> {
        let named = self.among.iter().filter_map(|(on, filter)| match filter {
            Filter::Named(name) => Some((on, name)),
            Filter::Values(_) => None,
        });
        named
            .map(|(on, name)| {
                CONDITIONS
                    .iter()
                    .find(|(of, wildcard, known, _)| {
                        *of == subject && wildcard == on && known == name
                    })
                    .map(|(.., variant)| *variant)
                    .ok_or_else(|| format!("unknown condition `{name}` of `__{on}`"))
            })
            .collect()
    }
}

impl Pattern {
    fn keys(&self) -> &[String] {
        let key = match self.subject {
            Subject::Column => self.parts.get(2),
            Subject::Function => self.parts.get(1),
            Subject::Statement | Subject::Query | Subject::Check | Subject::Grant => {
                self.parts.first()
            }
        };
        match key {
            Some(Part::Word(word)) => std::slice::from_ref(word),
            Some(Part::Any { among, .. }) => among,
            Some(Part::Rest) | None => &[],
        }
    }

    fn precedes(&self, later: &Pattern) -> bool {
        let begins = |long: &[Part], starts: &[Vec<Part>]| {
            starts.iter().any(|start| long.starts_with(start))
        };
        let contains = self.contains.is_empty()
            || !later.contains.is_empty()
                && later
                    .contains
                    .iter()
                    .all(|found| begins(found, &self.contains));
        contains
            && self.conditions.is_subset(&later.conditions)
            && (self.lacks.is_empty() || self.parts.len() == later.parts.len())
            && self.lacks.iter().all(|lacked| begins(lacked, &later.lacks))
            && covers(&self.parts, &later.parts)
    }
}

fn covers(earlier: &[Part], later: &[Part]) -> bool {
    match (earlier, later) {
        ([Part::Rest, ..], _) | ([], []) => true,
        ([], [Part::Word(open), ..]) => open == "(",
        ([first, rest @ ..], [part, others @ ..]) => {
            let word_follows = |parts: &[Part]| matches!(parts.first(), Some(Part::Word(_)));
            let spans = word_follows(rest);
            let wider = matches!(part, Part::Any { .. }) && word_follows(others) && !spans;
            let start = match spans && open(first) {
                true => others.iter().position(|part| Some(part) == rest.first()),
                false => (!wider && admits(first, part)).then_some(0),
            };
            let left = start.and_then(|start| others.get(start..));
            left.is_some_and(|left| covers(rest, left))
        }
        _ => false,
    }
}

fn open(part: &Part) -> bool {
    matches!(part, Part::Any { among, except, .. } if among.is_empty() && except.is_empty())
}

fn admits(earlier: &Part, later: &Part) -> bool {
    match (earlier, later) {
        (Part::Any { among, except, .. }, Part::Word(word)) => {
            (among.is_empty() || among.contains(word)) && !except.contains(word)
        }
        (
            Part::Any { among, except, .. },
            Part::Any {
                among: narrower,
                except: excluded,
                ..
            },
        ) => {
            let allowed = among.is_empty()
                || !narrower.is_empty() && narrower.iter().all(|word| among.contains(word));
            let ruled_out =
                |word| excluded.contains(word) || !narrower.is_empty() && !narrower.contains(word);
            allowed && except.iter().all(ruled_out)
        }
        (Part::Word(_) | Part::Rest, _) | (_, Part::Rest) => earlier == later,
    }
}

fn names(parts: &[Part]) -> impl Iterator<Item = &str> {
    parts.iter().filter_map(|part| match part {
        Part::Any { name, .. } => Some(name.as_str()),
        Part::Word(_) | Part::Rest => None,
    })
}

fn lowercase(words: &[String]) -> Vec<String> {
    words.iter().map(|word| word.to_lowercase()).collect()
}

fn message(text: &str, bound: impl Fn(&str) -> bool) -> Result<String, String> {
    let mut chunks = text.split('{');
    let mut pieces: Vec<String> = chunks
        .next()
        .filter(|chunk| !chunk.is_empty())
        .map(|chunk| format!("Piece::Text({chunk:?})"))
        .into_iter()
        .collect();
    for chunk in chunks {
        let (name, rest) = chunk.split_once('}').ok_or("a `{` without a `}`")?;
        let lower = name.to_lowercase();
        if !bound(&lower) {
            return Err(format!("nothing binds `{{{name}}}`"));
        }
        let kind = if lower == name { "Value" } else { "Capitals" };
        pieces.push(format!("Piece::{kind}({lower:?})"));
        if !rest.is_empty() {
            pieces.push(format!("Piece::Text({rest:?})"));
        }
    }
    Ok(list(&pieces, String::clone))
}

fn list<T>(items: &[T], render: impl Fn(&T) -> String) -> String {
    let items: Vec<String> = items.iter().map(render).collect();
    format!("&[{}]", items.join(", "))
}

fn render(parts: &[Part]) -> String {
    list(parts, |part| match part {
        Part::Word(word) => format!("Part::Word({word:?})"),
        Part::Any {
            name,
            among,
            except,
        } => format!("Part::Any {{ name: {name:?}, among: &{among:?}, except: &{except:?} }}"),
        Part::Rest => "Part::Rest".to_string(),
    })
}

fn generate(patterns: &[Pattern]) -> Result<String, String> {
    let sequences: BTreeSet<&Vec<Part>> = patterns
        .iter()
        .flat_map(|pattern| pattern.contains.iter().chain(&pattern.lacks))
        .collect();
    let sequences: Vec<&Vec<Part>> = sequences.into_iter().collect();
    let ids = |wanted: &[Vec<Part>]| {
        list(wanted, |parts| {
            let at = sequences.iter().position(|known| *known == parts);
            at.unwrap_or_default().to_string()
        })
    };
    let mut code = "static PATTERNS: &[Pattern] = &[\n".to_string();
    let mut keyed: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (at, pattern) in patterns.iter().enumerate() {
        writeln!(
            code,
            "    Pattern {{ rule: Rule::{:?}, parts: {}, conditions: {}, contains: {}, lacks: {}, message: {}, fix: {:?} }},",
            pattern.rule,
            render(&pattern.parts),
            list(&Vec::from_iter(&pattern.conditions), |name| format!("Condition::{name}")),
            ids(&pattern.contains),
            ids(&pattern.lacks),
            pattern.message,
            pattern.fix,
        )
        .map_err(|e| e.to_string())?;
        for key in pattern.keys() {
            let arm = format!("(Subject::{:?}, {key:?})", pattern.subject);
            keyed.entry(arm).or_default().push(at);
        }
    }
    code += "];\n\nstatic SEQUENCES: &[&[Part]] = &[";
    let mut starts: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (at, parts) in sequences.iter().enumerate() {
        code += &format!("{}, ", render(parts));
        if let Some(Part::Word(word)) = parts.first() {
            starts.entry(format!("{word:?}")).or_default().push(at);
        }
    }
    code += "];\n\n";
    code += &lookup(
        "candidates(subject: Subject, key: &str)",
        "(subject, key)",
        &keyed,
    );
    code += &lookup("sequences(word: &str)", "word", &starts);
    Ok(code)
}

fn lookup(signature: &str, on: &str, arms: &BTreeMap<String, Vec<usize>>) -> String {
    let arms: String = arms
        .iter()
        .map(|(key, ids)| format!("        {key} => &{ids:?},\n"))
        .collect();
    format!("fn {signature} -> &'static [usize] {{\n    match {on} {{\n{arms}        _ => &[],\n    }}\n}}\n\n")
}
