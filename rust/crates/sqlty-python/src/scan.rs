use std::borrow::Cow;
use std::cell::OnceCell;
use std::ops::Range;

use crate::import_lines::{imports_of, sql_names, Import};
use crate::lines::Lines;
use crate::rules::Rule;
use crate::sql_marker::{after_marker, decode_escapes};
use crate::template::template_content;
use crate::tokens::{tokenize, Kind, Token};
use crate::wrappers::{content, is_template_token, string_groups, wrapper_calls, Call, Calls};

pub(crate) struct Group {
    /// Indices into [`Scan::tokens`].
    pub tokens: Vec<usize>,
    /// Source offsets of the first token's start and the last token's end.
    pub start: usize,
    pub end: usize,
    /// 1-indexed line of `start`.
    pub line: usize,
    /// Index into [`Scan::calls`] of the first call holding the group.
    pub enclosing: Option<usize>,
    /// Why rewrite leaves the group alone although it holds a `--sql` string.
    pub skipped: Option<Rule>,
    /// Whether `+` joins the group to another operand: part of a query, not a query.
    pub concatenated: bool,
}

pub(crate) struct Scan<'s> {
    text: Cow<'s, str>,
    pub tokens: Vec<Token>,
    pub calls: Calls,
    pub lines: Lines,
    /// The names sqlty's `SQL` is bound to (see [`sql_names`]).
    pub sql_names: Vec<String>,
    groups: OnceCell<Vec<Group>>,
    imports: OnceCell<Vec<Import>>,
}

impl<'s> Scan<'s> {
    pub(crate) fn new(source: impl Into<Cow<'s, str>>, wrapper: &str) -> Self {
        let text = source.into();
        let tokens = tokenize(&text);
        let imports = OnceCell::new();
        let sql_names = if text.contains("sqlty") {
            sql_names(imports.get_or_init(|| imports_of(&text, &tokens)))
        } else {
            Vec::new()
        };
        let calls = wrapper_calls(&text, &tokens, wrapper, &sql_names);
        let lines = Lines::new(&text);
        Self {
            text,
            tokens,
            calls,
            lines,
            sql_names,
            groups: OnceCell::new(),
            imports,
        }
    }

    pub(crate) fn imports(&self) -> &[Import] {
        self.imports
            .get_or_init(|| imports_of(&self.text, &self.tokens))
    }

    pub(crate) fn source(&self) -> &str {
        &self.text
    }

    pub(crate) fn enclosing_call(&self, group: &Group) -> Option<&Call> {
        group.enclosing.map(|i| &self.calls[i])
    }

    pub(crate) fn groups(&self) -> &[Group] {
        self.groups.get_or_init(|| {
            string_groups(&self.text, &self.tokens)
                .into_iter()
                .map(|tokens| self.group(tokens))
                .collect()
        })
    }

    fn group(&self, tokens: Vec<usize>) -> Group {
        let start = self.tokens[tokens[0]].span.start;
        let end = self.tokens[tokens[tokens.len() - 1]].span.end;
        let skipped = self.skipped_rule(&tokens);
        let plus = |token: Option<&Token>| {
            token.is_some_and(|t| t.kind == Kind::Op && &self.text[t.span.clone()] == "+")
        };
        let after = self.tokens[tokens[tokens.len() - 1] + 1..]
            .iter()
            .find(|t| t.kind != Kind::Comment);
        let before = self.tokens[..tokens[0]]
            .iter()
            .rev()
            .find(|t| t.kind != Kind::Comment);
        let concatenated = plus(before) || plus(after);
        Group {
            concatenated,
            line: self.lines.line(start),
            enclosing: self
                .calls
                .enclosing_index(start, self.tokens[tokens[0]].span.end),
            tokens,
            start,
            end,
            skipped,
        }
    }

    pub(crate) fn spans(&self, group: &Group) -> Vec<Range<usize>> {
        group
            .tokens
            .iter()
            .map(|&i| self.tokens[i].span.clone())
            .collect()
    }

    pub(crate) fn content(&self, group: &Group) -> String {
        content(&self.text, &self.spans(group))
    }

    pub(crate) fn is_plain(&self, group: &Group) -> bool {
        group
            .tokens
            .iter()
            .all(|&i| self.tokens[i].is_plain(&self.text))
    }

    pub(crate) fn is_template(&self, group: &[usize]) -> bool {
        group
            .iter()
            .all(|&i| is_template_token(&self.tokens[i], &self.text))
    }

    pub(crate) fn template_blocker(&self, group: &[usize]) -> Option<String> {
        group.iter().find_map(|&i| {
            let token = &self.tokens[i];
            (token.prefix(&self.text) == "t")
                .then(|| template_content(&self.text[token.span.clone()], &self.text).err())
                .flatten()
                .filter(|field| !field.is_empty())
        })
    }

    pub(crate) fn marked_strings(&self) -> Vec<(usize, Vec<Range<usize>>, bool)> {
        let marked = |content: &str| after_marker(&decode_escapes(content)).is_some();
        let groups = self
            .groups()
            .iter()
            .filter(|group| {
                group.skipped.is_none()
                    && !group.concatenated
                    && self.enclosing_call(group).is_none()
            })
            .filter(|group| marked(&self.content(group)))
            .map(|group| (group.line, self.spans(group), false));
        let calls = self
            .calls
            .iter()
            .filter(|call| {
                !call.template
                    && call
                        .content(&self.text)
                        .is_some_and(|text| marked(&call.query(text)))
            })
            .map(|call| (self.lines.line(call.span.start), call.strings.clone(), true));
        groups.chain(calls).collect()
    }

    pub(crate) fn plain_literals(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.tokens
            .iter()
            .filter(|t| t.is_plain(&self.text))
            .map(|t| (t.span.start, t.span.end))
    }

    fn skipped_rule(&self, group: &[usize]) -> Option<Rule> {
        let prefixes: String = group
            .iter()
            .map(|&i| self.tokens[i].prefix(&self.text))
            .collect();
        let spans: Vec<Range<usize>> = group.iter().map(|&i| self.tokens[i].span.clone()).collect();
        if prefixes.trim_matches('u').is_empty()
            || self.is_template(group)
            || after_marker(&content(&self.text, &spans)).is_none()
        {
            return None;
        }
        Some(if prefixes.contains('t') {
            Rule::TstringSkipped
        } else if prefixes.contains('f') {
            Rule::FstringSkipped
        } else {
            Rule::UncheckedQuery
        })
    }

    pub(crate) fn in_case_pattern(&self, first: usize) -> bool {
        let text = |i: usize| &self.text[self.tokens[i].span.clone()];
        let start = (0..first)
            .rev()
            .find(|&i| self.tokens[i].kind == Kind::Newline && self.tokens[i].depth == 0)
            .map_or(0, |i| i + 1);
        if start >= first
            || self.tokens[start].kind != Kind::Name
            || text(start) != "case"
            || (self.tokens[start + 1].kind == Kind::Op
                && !matches!(text(start + 1), "(" | "[" | "{" | "-"))
        {
            return false;
        }
        !(start + 1..first).any(|i| {
            self.tokens[i].depth == 0
                && matches!(
                    (&self.tokens[i].kind, text(i)),
                    (Kind::Op, ":") | (Kind::Name, "if")
                )
        })
    }

    pub(crate) fn bare_call(&self, group: &Group) -> Option<(Range<usize>, usize)> {
        let (first, last) = (group.tokens[0], group.tokens[group.tokens.len() - 1]);
        let text = |i: usize| &self.text[self.tokens[i].span.clone()];
        let is_op = |i: usize, op: &str| self.tokens[i].kind == Kind::Op && text(i) == op;
        let close = (last + 1..self.tokens.len())
            .find(|&i| self.tokens[i].kind != Kind::Comment && !is_op(i, ","))?;
        let name = first.checked_sub(2)?;
        let bare = is_op(first - 1, "(")
            && is_op(close, ")")
            && self.tokens[name].kind == Kind::Name
            && self.sql_names.iter().any(|n| n == text(name))
            && !(name > 0 && is_op(name - 1, "."));
        let name = &self.tokens[name].span;
        bare.then(|| (name.start..self.tokens[close].span.end, name.end))
    }

    pub(crate) fn in_model_raw(&self, first: usize) -> bool {
        let text = |i: usize| &self.text[self.tokens[i].span.clone()];
        first >= 2
            && self.tokens[first - 1].kind == Kind::Op
            && text(first - 1) == "("
            && self.tokens[first - 2].kind == Kind::Name
            && text(first - 2).ends_with(".objects.raw")
    }

    pub(crate) fn in_composed_sql(&self, first: usize) -> bool {
        let call = |i: usize| {
            self.tokens[i].kind == Kind::Name
                && self.text[self.tokens[i].span.clone()].ends_with("SQL")
        };
        first >= 2
            && self.tokens[first - 1].kind == Kind::Op
            && &self.text[self.tokens[first - 1].span.clone()] == "("
            && call(first - 2)
    }
}
