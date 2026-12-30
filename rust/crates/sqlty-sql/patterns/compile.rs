use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use sqlty_rules::Rule;

mod automaton;

const CONDITIONS: [(Subject, &str, &str); 25] = [
    (Subject::Column, "name", "primary-key"),
    (Subject::Column, "name", "identity"),
    (Subject::Column, "name", "scalar"),
    (Subject::Check, "expr", "always-true"),
    (Subject::Statement, "table", "existing"),
    (Subject::Action, "table", "referencing"),
    (Subject::Statement, "tables", "referenced"),
    (Subject::Action, "column", "unproven"),
    (Subject::Action, "partition", "unproven"),
    (Subject::Partition, "default", "unproven"),
    (Subject::Action, "new", "converted"),
    (Subject::Action, "new", "stored-differently"),
    (Subject::Query, "expr", "true-by-accident"),
    (Subject::Policy, "expr", "true"),
    (Subject::Statement, "table", "unbatched"),
    (Subject::Statement, "table", "refilled"),
    (Subject::Write, "column", "not-null"),
    (Subject::Write, "value", "null"),
    (Subject::Write, "value", "nullable"),
    (Subject::Write, "value", "unlisted"),
    (Subject::Condition, "value", "unlisted"),
    (Subject::Condition, "column", "nullable"),
    (Subject::Condition, "list", "holding-null"),
    (Subject::Condition, "column", "indexed"),
    (Subject::Condition, "pattern", "open"),
];

const FACTS: [(Subject, &str); 11] = [
    (Subject::Statement, "locking"),
    (Subject::Action, "locking"),
    (Subject::Statement, "in-transaction"),
    (Subject::Action, "in-transaction"),
    (Subject::Statement, "unpartitioned"),
    (Subject::Statement, "every-table"),
    (Subject::Action, "held"),
    (Subject::Action, "run-by-tool"),
    (Subject::Action, "volatile-default"),
    (Subject::Action, "unclassified-default"),
    (Subject::Policy, "permissive"),
];

const GIVEN: [(Subject, &str); 18] = [
    (Subject::Column, "type"),
    (Subject::Expression, "found"),
    (Subject::Statement, "locks"),
    (Subject::Statement, "them"),
    (Subject::Action, "lock"),
    (Subject::Partition, "lock"),
    (Subject::Action, "held"),
    (Subject::Action, "call"),
    (Subject::Action, "type"),
    (Subject::Action, "using"),
    (Subject::Write, "listed"),
    (Subject::Write, "values"),
    (Subject::Condition, "values"),
    (Subject::Condition, "read"),
    (Subject::Condition, "wildcard"),
    (Subject::Condition, "index"),
    (Subject::Statement, "remedy"),
    (Subject::Action, "remedy"),
];

const NESTED: &str = "nested";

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
    when: Vec<String>,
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

#[derive(Clone, Copy, PartialEq)]
enum Subject {
    Statement,
    Query,
    Column,
    Check,
    Grant,
    Function,
    Expression,
    Action,
    Partition,
    Policy,
    Write,
    Condition,
}

impl Subject {
    fn of(head: &str, parts: &[Part]) -> Subject {
        match head {
            "alter" if parts.get(1) == Some(&Part::Word("table".to_string())) => Subject::Action,
            "partition" => Subject::Partition,
            "policy" => Subject::Policy,
            "write" => Subject::Write,
            "condition" => Subject::Condition,
            "copy" | "set" | "query" => Subject::Query,
            "column" => Subject::Column,
            "check" => Subject::Check,
            "grant" => Subject::Grant,
            "function" => Subject::Function,
            "compare" | "assign" => Subject::Expression,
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

#[derive(Clone, PartialEq)]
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
    let globs = patterns.iter().filter_map(Pattern::globs);
    if globs.collect::<BTreeSet<_>>().len() > 1 {
        return Err("every `compare` and `assign` lists the same parts of a name".to_string());
    }
    Ok(generate(&patterns))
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
    let mut nested: Vec<Pattern> = Vec::new();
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
            if pattern.subject == Subject::Expression {
                let calls = entry.nested(rule)?;
                if !nested.is_empty() && nested != calls {
                    return Err(format!(
                        "`{shape}`: the expressions of a rule have the same `contains`"
                    ));
                }
                nested = calls;
            }
            patterns.push(pattern);
        }
    }
    patterns.extend(nested);
    Ok(patterns)
}

impl Entry {
    fn nested(&self, rule: Rule) -> Result<Vec<Pattern>, String> {
        let call = |text: &String| Pattern {
            rule,
            subject: Subject::Function,
            parts: self.parts(&format!("function {text}")),
            conditions: BTreeSet::from([NESTED]),
            contains: Vec::new(),
            lacks: Vec::new(),
            message: format!("&[Piece::Text({:?})]", labelled(text)),
            fix: None,
        };
        let calls: Vec<Pattern> = self.contains.iter().map(call).collect();
        let named = |call: &Pattern| matches!(call.parts.as_slice(), [_, Part::Word(_), Part::Word(open), ..] if open == "(");
        match !calls.is_empty() && calls.iter().all(named) {
            true => Ok(calls),
            false => Err("an expression `contains` calls, as `f(__rest)`".to_string()),
        }
    }

    fn compile(&self, rule: Rule, shape: &str) -> Result<Pattern, String> {
        let parts = self.parts(shape);
        let Some(Part::Word(head)) = parts.first() else {
            return Err("a pattern starts with a word".to_string());
        };
        let subject = Subject::of(head, &parts);
        let calls = subject == Subject::Expression;
        let contains = match calls {
            true => Vec::new(),
            false => self.sequences(&self.contains)?,
        };
        let lacks = self.sequences(&self.lacks)?;
        if lacks.iter().any(|parts| names(parts).next().is_some()) {
            return Err("`lacks` has no wildcard".to_string());
        }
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
        let values = self.among.values().filter_map(|filter| match filter {
            Filter::Values(values) => Some(values),
            Filter::Named(_) => None,
        });
        if values
            .clone()
            .flatten()
            .any(|value| value.contains('*') != calls)
        {
            return Err(
                "`where` lists parts of a name, as `*x*`, in `compare` and `assign` only"
                    .to_string(),
            );
        }
        let mut listed = values.chain(self.except.values()).flatten();
        if let Some(value) = listed.find(|value| value.contains(char::is_whitespace)) {
            return Err(format!("`{value}`: a wildcard matches one word"));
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
        self.fixes(rule, subject)?;
        let bound = |wanted: &str| {
            let named = |part: &Part| matches!(part, Part::Any { name, .. } if name == wanted);
            let at = parts.iter().position(named)?;
            Some((at, listed_values(self.among.get(wanted))))
        };
        let message = message(&self.message, |name| match (name, bound(name)) {
            (_, Some((at, values))) => Some(format!("Value::Part({at}, &{values:?})")),
            (name, _) if GIVEN.contains(&(subject, name)) => {
                Some(format!("Given::{}", capitalized(name)))
            }
            ("found", _) if !contains.is_empty() => Some("Value::Found".to_string()),
            ("statement", _) if subject == Subject::Query => Some("Value::Statement".to_string()),
            _ => None,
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
        let named = match subject {
            Subject::Column => pattern.parts.get(2),
            Subject::Function => pattern.parts.get(1),
            _ => pattern.parts.first(),
        };
        if named.is_none_or(|part| *part == Part::Rest || part.is_open()) {
            return Err(
                "a column pattern names its types, a function pattern its names".to_string(),
            );
        }
        Ok(pattern)
    }

    fn fixes(&self, rule: Rule, subject: Subject) -> Result<(), String> {
        match self.fix {
            Some(_) if !rule.fixable() => Err("the rule's page is not `fixable`".to_string()),
            Some(_) if subject != Subject::Column => {
                Err("only a column has a type to fix".to_string())
            }
            _ => Ok(()),
        }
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
                    among: listed_values(self.among.get(name)),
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
        let word = |part: &Part| matches!(part, Part::Word(_));
        let valid = |parts: &Vec<Part>| match parts.as_slice() {
            [only] => word(only),
            [before @ .., last] => before.iter().all(word) && *last != Part::Rest,
            [] => false,
        };
        match sequences.iter().all(valid) {
            true => Ok(sequences),
            false => Err(
                "`contains` and `lacks` are words, the last of which may be a wildcard".to_string(),
            ),
        }
    }

    fn conditions(&self, subject: Subject) -> Result<BTreeSet<&'static str>, String> {
        let named = self.among.iter().filter_map(|(on, filter)| match filter {
            Filter::Named(name) => Some((on, name)),
            Filter::Values(_) => None,
        });
        let facts = self.when.iter().map(|name| {
            let known = FACTS
                .iter()
                .find(|(of, known)| *of == subject && known == name);
            let known = known.map(|(_, known)| *known);
            known.ok_or_else(|| format!("unknown condition `{name}` in `when`"))
        });
        named
            .map(|(on, name)| {
                CONDITIONS
                    .iter()
                    .find(|(of, wildcard, known)| *of == subject && wildcard == on && known == name)
                    .map(|(.., known)| *known)
                    .ok_or_else(|| format!("unknown condition `{name}` of `__{on}`"))
            })
            .chain(facts)
            .collect()
    }
}

impl Pattern {
    fn globs(&self) -> Option<BTreeSet<&String>> {
        let listed = self.parts.iter().find_map(|part| match part {
            Part::Any { among, .. } if among.iter().any(|name| name.contains('*')) => Some(among),
            _ => None,
        });
        listed.map(|names| names.iter().collect())
    }

    fn reads(&self) -> String {
        let whole = ["Value::Found", "Value::Statement"];
        if whole.iter().any(|value| self.message.contains(value)) {
            return "usize::MAX".to_string();
        }
        let named = |at: &usize| self.message.contains(&format!("Value::Part({at},"));
        let last = (0..self.parts.len()).rev().find(named);
        last.map_or(0, |at| at + 1).to_string()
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
        ([first, rest @ ..], [part, others @ ..]) => admits(first, part) && covers(rest, others),
        _ => false,
    }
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

fn listed_values(filter: Option<&Filter>) -> Vec<String> {
    match filter {
        Some(Filter::Values(values)) => lowercase(values),
        _ => Vec::new(),
    }
}

fn lowercase(words: &[String]) -> Vec<String> {
    words.iter().map(|word| word.to_lowercase()).collect()
}

fn message(text: &str, value: impl Fn(&str) -> Option<String>) -> Result<String, String> {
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
        let value = value(&lower).ok_or_else(|| format!("nothing binds `{{{name}}}`"))?;
        let kind = match (value.starts_with("Given::"), lower == name) {
            (true, true) => "Given",
            (true, false) => return Err(format!("`{{{name}}}` is not in capitals")),
            (false, true) => "Value",
            (false, false) => "Capitals",
        };
        pieces.push(format!("Piece::{kind}({value})"));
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
        Part::Any { among, except, .. } => {
            format!("Part::Any {{ among: &{among:?}, except: &{except:?} }}")
        }
        Part::Rest => "Part::Rest".to_string(),
    })
}

fn labelled(call: &str) -> String {
    let words = call.replace("__rest", "");
    let words = words.split_inclusive(['(', ',', ' ']).map(|word| {
        let end = word
            .trim_start_matches("__")
            .trim_start_matches(char::is_alphanumeric);
        match word.starts_with("__") {
            true => format!("...{end}"),
            false => word.to_string(),
        }
    });
    words.collect()
}

fn capitalized(name: &str) -> String {
    let (initial, rest) = name.split_at(1);
    initial.to_uppercase() + rest
}

fn generate(patterns: &[Pattern]) -> String {
    let given: BTreeSet<String> = GIVEN.iter().map(|(_, name)| capitalized(name)).collect();
    let given = given.into_iter().collect::<Vec<_>>().join(", ");
    let mut code =
        format!("#[derive(Clone, Copy, PartialEq)]\npub(crate) enum Given {{ {given} }}\n\n");
    let conditions = CONDITIONS.iter().map(|(.., name)| *name);
    let conditions = conditions
        .chain(FACTS.iter().map(|(_, name)| *name))
        .chain([NESTED]);
    let conditions: BTreeSet<String> = conditions
        .map(|name| name.replace('-', "_").to_uppercase())
        .collect();
    for (bit, name) in conditions.iter().enumerate() {
        code += &format!("pub(crate) const {name}: Conditions = {};\n", 1 << bit);
    }
    let mut globs = BTreeSet::new();
    code += "\nstatic PATTERNS: &[Pattern] = &[\n";
    for pattern in patterns {
        let needs = pattern.conditions.iter();
        let needs = needs.map(|name| name.replace('-', "_").to_uppercase());
        let needs = needs.reduce(|needs, name| needs + " | " + &name);
        code += &format!(
            "    Pattern {{ rule: Rule::{:?}, parts: {}, reads: {}, needs: {}, contains: {}, message: {}, fix: {:?} }},\n",
            pattern.rule,
            render(&pattern.parts),
            pattern.reads(),
            needs.unwrap_or_else(|| "0".to_string()),
            list(&pattern.contains, |parts| render(parts)),
            pattern.message,
            pattern.fix,
        );
        globs.extend(pattern.globs().into_iter().flatten());
    }
    let globs: Vec<(&String, &str)> = globs
        .into_iter()
        .map(|glob: &String| (glob, glob.trim_matches('*')))
        .collect();
    code += &format!("];\n\nstatic GLOBS: &[(&str, &str)] = &{globs:?};\n\n");
    code + &automaton::generate(patterns)
}
