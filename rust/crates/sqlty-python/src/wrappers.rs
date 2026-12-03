use std::ops::Range;

use crate::options::template_wrapper;
use crate::template::template_content;
use crate::tokens::{Kind, Token};

pub(crate) fn is_template_token(token: &Token, source: &str) -> bool {
    token.kind == Kind::Str
        && token.prefix(source) == "t"
        && template_content(&source[token.span.clone()], source).is_ok()
}

fn is_op(source: &str, tokens: &[Token], i: usize, op: &str) -> bool {
    tokens
        .get(i)
        .is_some_and(|t| t.kind == Kind::Op && &source[t.span.clone()] == op)
}

fn closing(source: &str, tokens: &[Token], open: usize) -> Option<usize> {
    let close = match &source[tokens[open].span.clone()] {
        "(" => ")",
        "[" => "]",
        _ => "}",
    };
    let depth = tokens[open].depth;
    (open + 1..tokens.len())
        .find(|&i| {
            tokens[i].kind == Kind::Newline
                || (tokens[i].kind == Kind::Op && tokens[i].depth == depth)
        })
        .filter(|&i| is_op(source, tokens, i, close))
}

fn enclosing(source: &str, tokens: &[Token], from: usize, to: usize) -> Option<(usize, usize)> {
    let mut balance = 0usize;
    for i in (0..from).rev() {
        let token = &tokens[i];
        match (token.kind, &source[token.span.clone()]) {
            (Kind::Newline, _) => return None,
            (Kind::Op, ")" | "]" | "}") => balance += 1,
            (Kind::Op, "(" | "[" | "{") if balance > 0 => balance -= 1,
            (Kind::Op, "(" | "[" | "{") => {
                return closing(source, tokens, i)
                    .filter(|&close| close > to)
                    .map(|close| (i, close));
            }
            _ => {}
        }
    }
    None
}

fn needs_brackets(source: &str, tokens: &[Token], a: usize, b: usize) -> bool {
    let between = &source[tokens[a].span.end..tokens[b].span.start];
    between
        .replace("\\\r\n", "")
        .replace("\\\n", "")
        .contains('\n')
}

pub(crate) fn string_groups(source: &str, tokens: &[Token]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut open = false;
    for (i, token) in tokens.iter().enumerate() {
        match token.kind {
            Kind::Str => match groups.last_mut().filter(|_| open) {
                Some(group) => {
                    let last = group[group.len() - 1];
                    if needs_brackets(source, tokens, last, i)
                        && enclosing(source, tokens, group[0], i).is_none()
                    {
                        groups.push(vec![i]);
                    } else {
                        group.push(i);
                    }
                }
                None => {
                    groups.push(vec![i]);
                    open = true;
                }
            },
            Kind::Comment => {}
            _ => open = false,
        }
    }
    groups
}

pub(crate) fn content(source: &str, spans: &[Range<usize>]) -> String {
    spans
        .iter()
        .map(|span| {
            let literal = &source[span.clone()];
            let quoted = literal.trim_start_matches(|c: char| c.is_ascii_alphabetic());
            let prefix = &literal[..literal.len() - quoted.len()];
            match prefix
                .eq_ignore_ascii_case("t")
                .then(|| template_content(literal, source))
            {
                Some(Ok(query)) => query,
                _ => crate::sql_marker::extract_string_content(quoted).to_string(),
            }
        })
        .collect()
}

pub(crate) fn query_offset(
    source: &str,
    spans: &[Range<usize>],
    offset: usize,
    end: bool,
) -> Option<usize> {
    let mut joined = String::new();
    let mut starts = Vec::with_capacity(spans.len());
    for span in spans {
        let literal = &source[span.clone()];
        let quoted = literal.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        if literal[..literal.len() - quoted.len()].eq_ignore_ascii_case("t") {
            return None;
        }
        let inner = crate::sql_marker::extract_string_content(quoted);
        let opening = (quoted.len() - inner.len()) / 2;
        starts.push((joined.len(), span.end - quoted.len() + opening));
        joined.push_str(inner);
    }
    let decoded = crate::sql_marker::decode_escapes(&joined);
    let after = crate::sql_marker::after_marker(&decoded)?;
    let at = offset.checked_sub("--sql".len())? + decoded.len() - after.len();
    let at = crate::sql_marker::escaped_offset(&joined, at, end);
    let &(written, start) = starts
        .iter()
        .rev()
        .find(|&&(written, _)| written < at || (!end && written == at))?;
    Some(start + at - written)
}

pub(crate) struct Call {
    pub span: Range<usize>,
    /// `R`, the first type argument between the brackets: `P` in `SQL[R, P]` is not a row.
    pub annotation: Range<usize>,
    /// The `(` opening the argument.
    pub open: usize,
    /// Whether the name is the wrapper itself, not `mod.{wrapper}`.
    pub exact: bool,
    /// Whether it is a `SQLTemplate[T](t"...")` call.
    pub template: bool,
    /// The argument's string literals.
    pub strings: Vec<Range<usize>>,
    /// Whether the argument is plain string literals only (t-strings of value fields for a
    /// `SQLTemplate` call), with comments and a trailing comma.
    pub plain: bool,
    /// The trailing comma.
    pub comma: Option<Range<usize>>,
    /// Whether the literals can stand in for the call: no comment outside them,
    /// and no line break that only the call's parentheses allow.
    pub bare: bool,
}

impl Call {
    pub(crate) fn content(&self, source: &str) -> Option<String> {
        self.plain.then(|| content(source, &self.strings))
    }

    pub(crate) fn is_any(&self, any_calls: &[usize]) -> bool {
        any_calls.binary_search(&self.span.start).is_ok()
    }

    pub(crate) fn row_type<'a>(&self, source: &'a str) -> &'a str {
        let written = source[self.annotation.clone()].trim();
        ['"', '\'']
            .into_iter()
            .find_map(|quote| {
                let inner = written.strip_prefix(quote)?.strip_suffix(quote)?;
                (!inner.contains([quote, '\\'])).then_some(inner.trim())
            })
            .unwrap_or(written)
    }

    pub(crate) fn argument<'a>(&self, source: &'a str) -> &'a str {
        &source[self.strings[0].start..self.strings[self.strings.len() - 1].end]
    }
}

pub(crate) struct Calls {
    calls: Vec<Call>,
    reach: Vec<usize>,
}

impl Calls {
    fn new(calls: Vec<Call>) -> Self {
        let reach = calls
            .iter()
            .scan(0, |furthest, call| {
                *furthest = (*furthest).max(call.span.end);
                Some(*furthest)
            })
            .collect();
        Self { calls, reach }
    }

    pub(crate) fn enclosing(&self, start: usize, end: usize) -> Option<&Call> {
        self.enclosing_index(start, end).map(|i| &self.calls[i])
    }

    pub(crate) fn enclosing_index(&self, start: usize, end: usize) -> Option<usize> {
        let first = self.reach.partition_point(|&reach| reach < end);
        (self.calls.get(first)?.span.start <= start).then_some(first)
    }
}

impl<'a> IntoIterator for &'a Calls {
    type Item = &'a Call;
    type IntoIter = std::slice::Iter<'a, Call>;

    fn into_iter(self) -> Self::IntoIter {
        self.calls.iter()
    }
}

impl std::ops::Deref for Calls {
    type Target = [Call];

    fn deref(&self) -> &[Call] {
        &self.calls
    }
}

pub(crate) fn wrapper_calls(
    source: &str,
    tokens: &[Token],
    wrapper: &str,
    aliases: &[String],
) -> Calls {
    let template = template_wrapper(wrapper);
    let dotted = format!(".{wrapper}");
    let mut calls = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        let name = &source[token.span.clone()];
        let is_template = name == template || name.ends_with(".SQLTemplate");
        if token.kind != Kind::Name
            || !(name == wrapper
                || name.ends_with(&dotted)
                || is_template
                || aliases.iter().any(|a| a == name))
            || !is_op(source, tokens, i + 1, "[")
        {
            continue;
        }
        let Some(close_bracket) = closing(source, tokens, i + 1) else {
            continue;
        };
        let row_end = (i + 2..close_bracket)
            .find(|&j| {
                tokens[j].depth == tokens[close_bracket].depth + 1 && is_op(source, tokens, j, ",")
            })
            .unwrap_or(close_bracket);
        let open = close_bracket + 1;
        let Some(close) = Some(open)
            .filter(|&j| is_op(source, tokens, j, "("))
            .and_then(|j| closing(source, tokens, j))
        else {
            continue;
        };
        let mut args = open + 1..close;
        let mut comma = None;
        if let Some(last) = tokens[args.clone()]
            .iter()
            .rposition(|t| t.kind != Kind::Comment)
        {
            if is_op(source, tokens, open + 1 + last, ",") {
                comma = Some(tokens[open + 1 + last].span.clone());
                args = open + 1..open + 1 + last;
            }
        }
        let code: Vec<usize> = args
            .clone()
            .filter(|&j| tokens[j].kind != Kind::Comment)
            .collect();
        let strings: Vec<Range<usize>> = code
            .iter()
            .filter(|&&j| tokens[j].kind == Kind::Str)
            .map(|&j| tokens[j].span.clone())
            .collect();
        let plain = !code.is_empty()
            && code.iter().all(|&j| {
                if is_template {
                    is_template_token(&tokens[j], source)
                } else {
                    tokens[j].is_plain(source)
                }
            });
        let bare = plain && {
            let (first, last) = (code[0], code[code.len() - 1]);
            let outside = (open + 1..close)
                .any(|j| tokens[j].kind == Kind::Comment && (j < first || j > last));
            let split = code
                .windows(2)
                .any(|w| needs_brackets(source, tokens, w[0], w[1]));
            !outside && (!split || enclosing(source, tokens, i, close).is_some())
        };
        calls.push(Call {
            span: token.span.start..tokens[close].span.end,
            annotation: tokens[i + 1].span.end..tokens[row_end].span.start,
            open: tokens[open].span.start,
            exact: name == wrapper || name == template,
            template: is_template,
            strings,
            plain,
            comma,
            bare,
        });
    }
    Calls::new(calls)
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;
    use crate::tokens::{field_end, string_at, tokenize};

    fn calls(source: &str) -> Calls {
        wrapper_calls(source, &tokenize(source), "SQL", &[])
    }

    #[test]
    fn test_enclosing_finds_the_outermost_call_holding_a_span() {
        let source = "SQL[A](\"a\")\nSQL[B](SQL[C](\"c\"))\n";
        let found = calls(source);
        let inner = source.find("SQL[C]").unwrap();
        let outer = source.find("SQL[B]").unwrap();
        let hit = |start: usize, end: usize| found.enclosing(start, end).map(|c| c.span.start);
        assert_eq!(hit(inner, inner + 3), Some(outer));
        assert_eq!(hit(source.find("\"a\"").unwrap(), 11), Some(0));
        assert_eq!(hit(source.len() - 1, source.len()), None);
        assert_eq!(hit(outer - 1, outer + 2), None);
    }

    #[test]
    fn test_call_spans_concatenation_and_comments() {
        let source = "q = SQL[tuple[int]](\"a \\\"b\\\" \"  # c\n  'd'  # e\n)\nr = SQL[T](x)";
        let found = calls(source);
        assert_eq!(found.len(), 2);
        assert_eq!(&source[found[0].annotation.clone()], "tuple[int]");
        assert_eq!(found[0].content(source).as_deref(), Some("a \\\"b\\\" d"));
        assert!(!found[0].bare);
        assert_eq!(&source[found[1].span.clone()], "SQL[T](x)");
        assert!(!found[1].plain);
    }

    #[test]
    fn test_annotation_is_the_row_type() {
        let source =
            "a = SQL[dict[str, int], tuple[int, str]](\"x\")\nb = SQL[\n    tuple[int],\n]('y')";
        let found = calls(source);
        assert_eq!(&source[found[0].annotation.clone()], "dict[str, int]");
        assert_eq!(found[1].row_type(source), "tuple[int]");
    }

    #[test]
    fn test_calls() {
        let source = "a, b = SQL[T](f(\"(\", (1))), mod.SQL[U](\"x\")";
        let found = calls(source);
        assert_eq!(found.len(), 2);
        assert_eq!(&source[found[0].span.clone()], "SQL[T](f(\"(\", (1)))");
        assert!(found[0].exact && !found[0].plain);
        assert_eq!(&source[found[1].span.clone()], "mod.SQL[U](\"x\")");
        assert!(!found[1].exact && found[1].plain);
    }

    #[test]
    fn test_bare() {
        for (source, expected) in [
            ("q = SQL[T](\"a\",)", true),
            ("q = SQL[T](\"a\" \"b\")", true),
            ("q = SQL[T](\"a\" \\\n \"b\")", true),
            ("q = SQL[T](\"a\"\n \"b\")", false),
            ("q = (SQL[T](\"a\"\n \"b\"))", true),
            ("q = (SQL[T](  # c\n\"a\"))", false),
            ("q = SQL[T](f\"a\")", false),
            ("q = SQL[T](\"a\",  # c\n)", false),
            ("if\"(\": pass\nq = SQL[T](\n \"a\"\n \"b\"\n)", false),
        ] {
            let found = calls(source);
            assert_eq!(found[0].bare, expected, "{source}");
        }
    }

    #[test]
    fn test_groups_end_at_logical_lines() {
        let source = "a = (\"x\"  # c\n \"y\")\nb = \"z\"\n\"w\"\nx = f\"{\"(\"}\"\nq = \"v\"\n\"\"\"doc\"\"\"";
        let tokens = tokenize(source);
        let groups: Vec<usize> = string_groups(source, &tokens)
            .iter()
            .map(Vec::len)
            .collect();
        assert_eq!(groups, vec![2, 1, 1, 1, 1, 1]);
    }

    #[test]
    fn test_depth_resyncs_at_statement() {
        let source = "x = (\ndef f(): pass\nq = (\"a\"\n \"b\")\n";
        let tokens = tokenize(source);
        assert_eq!(string_groups(source, &tokens).len(), 1);
        assert!(tokens
            .iter()
            .any(|t| t.kind == Kind::Newline && t.span.start == 5));
    }

    #[test]
    fn test_matmul_at_line_start_keeps_depth() {
        let source = "x = (a\n@ b, \"q \"\n\"n\")\n";
        let tokens = tokenize(source);
        let groups: Vec<usize> = string_groups(source, &tokens)
            .iter()
            .map(Vec::len)
            .collect();
        assert_eq!(groups, vec![2]);
    }

    #[test]
    fn rarer_tokens_and_wrappers() {
        assert_eq!(field_end(b"{a", 1, false), None);
        assert_eq!(field_end(b"{a:x", 1, true), None);
        assert_eq!(string_at(" 'x'", 0), None);
        let groups = |source: &str| -> Vec<usize> {
            string_groups(source, &tokenize(source))
                .iter()
                .map(Vec::len)
                .collect()
        };
        assert_eq!(groups("x = {\"a\"\n\"b\"}"), [2]);
        assert_eq!(groups("f(g(), \"a\"\n\"b\")"), [2]);
        assert_eq!(groups("x = (\"a\"\n\"b\""), [1, 1]);
        let source = "q = t\"x\"";
        let span = source.find('t').unwrap()..source.len();
        assert_eq!(query_offset(source, &[span], 0, false), None);
        assert!(calls("SQL[A(\"a\")\n").is_empty());
        assert!(!calls("SQL[A]()").first().unwrap().plain);
    }
}
