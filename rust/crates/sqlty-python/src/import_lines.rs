use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use regex::Regex;

use crate::header::is_compound;
use crate::tokens::{Kind, Token};

pub(crate) fn sql_names(imports: &[Import]) -> Vec<String> {
    imports
        .iter()
        .filter_map(|(from, name, binding)| match from.as_deref() {
            Some("sqlty") if name == "SQL" => Some(binding.clone()),
            Some("sqlty") if name == "*" => Some("SQL".to_string()),
            None if name == "sqlty" || (name.starts_with("sqlty.") && binding == "sqlty") => {
                Some(format!("{binding}.SQL"))
            }
            _ => None,
        })
        .collect()
}

pub(crate) fn sqlty_imports(imports: &[Import]) -> Vec<(String, String)> {
    from_imports(imports, "sqlty")
}

fn from_imports(imports: &[Import], module: &str) -> Vec<(String, String)> {
    imports
        .iter()
        .filter(|(from, _, _)| from.as_deref() == Some(module))
        .map(|(_, name, binding)| (name.clone(), binding.clone()))
        .collect()
}

pub(crate) fn imported_names(imports: &[Import]) -> Vec<(String, String)> {
    imports
        .iter()
        .filter_map(|(from, name, binding)| match from {
            Some(module) if name != "*" => Some((binding.clone(), format!("{module}.{name}"))),
            None if name != binding => Some((binding.clone(), name.clone())),
            _ => None,
        })
        .collect()
}

pub(crate) type Import = (Option<String>, String, String);

pub(crate) fn imports_of(source: &str, tokens: &[Token]) -> Vec<Import> {
    let text = |i: usize| {
        tokens
            .get(i)
            .map_or("", |t: &Token| &source[t.span.clone()])
    };
    let mut found = Vec::new();
    let mut logical = 0;
    for i in 0..tokens.len() {
        if i > 0 && tokens[i - 1].kind == Kind::Newline {
            logical = i;
        }
        let (from, names_at) = match text(i) {
            "from" if text(i + 2) == "import" => (Some(text(i + 1).to_string()), i + 3),
            "import" => (None, i + 1),
            _ => continue,
        };
        let first = (logical..i)
            .find(|&j| tokens[j].kind != Kind::Comment)
            .unwrap_or(i);
        let line_start = source[..tokens[first].span.start]
            .rfind('\n')
            .map_or(0, |n| n + 1);
        let line = &source[line_start..tokens[i].span.start];
        let statement = match text(i.wrapping_sub(1)) {
            "" | "\n" | "\r\n" => true,
            ";" => !is_compound(line),
            _ => false,
        };
        if !statement || line.starts_with([' ', '\t']) {
            continue;
        }
        let mut pairs = Vec::new();
        let mut names = Vec::new();
        for token in &tokens[names_at..] {
            match (token.kind, &source[token.span.clone()]) {
                (Kind::Name, name) => names.push(name),
                (Kind::Op, "*") => names.push("*"),
                (Kind::Op, "," | "(" | ")") | (Kind::Comment, _) => flush(&mut names, &mut pairs),
                _ => break,
            }
        }
        flush(&mut names, &mut pairs);
        for (name, binding) in pairs {
            let binding = match (&from, name == binding) {
                (None, true) => binding.split('.').next().unwrap_or_default().to_string(),
                _ => binding,
            };
            found.push((from.clone(), name, binding));
        }
    }
    found
}

#[derive(Default)]
pub(crate) struct Spelling {
    names: Vec<(String, String)>,
    imports: Vec<(String, String)>,
}

pub(crate) const DATETIME_CLASSES: [&str; 5] =
    ["datetime", "date", "time", "timedelta", "timezone"];

impl Spelling {
    pub(crate) fn of(source: &str, imports: &[Import]) -> Self {
        if !source.contains("datetime") {
            return Self::default();
        }
        if !imports
            .iter()
            .any(|(from, _, binding)| from.is_some() && binding == "datetime")
        {
            return Self::default();
        }
        let bound = |name: &str| imports.iter().any(|(_, _, binding)| binding == name);
        let mut spelling = Self::default();
        for class in DATETIME_CLASSES {
            let imported = imports
                .iter()
                .find(|(from, name, _)| from.as_deref() == Some("datetime") && name == class);
            let spelled = match imported {
                Some((_, _, binding)) => binding.clone(),
                None => {
                    let spelled = if bound(class) {
                        format!("datetime_{class}")
                    } else {
                        class.to_string()
                    };
                    let line = if spelled == class {
                        format!("from datetime import {class}")
                    } else {
                        format!("from datetime import {class} as {spelled}")
                    };
                    spelling.imports.push((spelled.clone(), line));
                    spelled
                }
            };
            spelling.names.push((format!("datetime.{class}"), spelled));
        }
        spelling
    }

    pub(crate) fn respell(&self, row_type: String) -> String {
        self.respell_noting(row_type, &mut Vec::new())
    }

    pub(crate) fn respell_noting<'s>(
        &'s self,
        row_type: String,
        used: &mut Vec<&'s str>,
    ) -> String {
        if self.names.is_empty() || !row_type.contains("datetime.") {
            return row_type;
        }
        DATETIME_TYPE
            .replace_all(&row_type, |caps: &regex::Captures| {
                let canonical = &caps[0];
                let found = self.names.iter().find(|(name, _)| name == canonical);
                used.extend(found.map(|(_, spelled)| spelled.as_str()));
                found.map_or(canonical, |(_, spelled)| spelled).to_string()
            })
            .into_owned()
    }

    pub(crate) fn imports_for(&self, wrapped: &[&str]) -> Vec<String> {
        self.imports
            .iter()
            .filter(|(spelled, _)| {
                let word = word_regex(spelled);
                wrapped.iter().any(|text| {
                    text.split_once('(')
                        .is_some_and(|(head, _)| word.is_match(head))
                })
            })
            .map(|(_, line)| line.clone())
            .collect()
    }

    pub(crate) fn imports_of(&self, used: &[&str]) -> Vec<String> {
        self.imports
            .iter()
            .filter(|(spelled, _)| used.contains(&spelled.as_str()))
            .map(|(_, line)| line.clone())
            .collect()
    }
}

static DATETIME_TYPE: LazyLock<Regex> =
    LazyLock::new(|| sqlty_sql::regex(r"\bdatetime\.(?:datetime|date|timedelta|timezone|time)\b"));

fn flush(names: &mut Vec<&str>, pairs: &mut Vec<(String, String)>) {
    match names[..] {
        [name] => pairs.push((name.to_string(), name.to_string())),
        [name, "as", alias] => pairs.push((name.to_string(), alias.to_string())),
        _ => {}
    }
    names.clear();
}

pub(crate) fn word_regex(name: &str) -> Arc<Regex> {
    static CACHE: LazyLock<Mutex<HashMap<String, Arc<Regex>>>> = LazyLock::new(Mutex::default);
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(found) = cache.get(name) {
        return Arc::clone(found);
    }
    let compiled = Arc::new(sqlty_sql::regex(&format!(r"\b{}\b", regex::escape(name))));
    cache.insert(name.to_string(), Arc::clone(&compiled));
    compiled
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;

    #[test]
    fn a_word_regex_compiles_once() {
        assert!(Arc::ptr_eq(
            &word_regex("datetime"),
            &word_regex("datetime")
        ));
    }
}
