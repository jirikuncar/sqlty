use super::dialect::SqlDialect;
use super::tokens::{arguments, closing, Edit, Kind, Token};

#[derive(Clone, Copy)]
enum Keyword {
    At,
    Between,
    Char,
    Collation,
    Exclude,
    Interval,
    Isnull,
    JsonArray,
    JsonExists,
    JsonQuery,
    JsonValue,
    Lock,
    Mod,
    Sounds,
    Substring,
    Update,
    XmlAttributes,
    XmlElement,
    XmlExists,
    XmlParse,
    XmlPi,
    XmlRoot,
    XmlSerialize,
    XmlTable,
}

impl Keyword {
    fn of(text: &str) -> Option<Self> {
        let is = |name: &str| text.eq_ignore_ascii_case(name);
        Some(match text.len() {
            2 if is("AT") => Keyword::At,
            3 if is("MOD") => Keyword::Mod,
            4 if is("CHAR") => Keyword::Char,
            4 if is("LOCK") => Keyword::Lock,
            5 if is("XMLPI") => Keyword::XmlPi,
            6 if is("ISNULL") => Keyword::Isnull,
            6 if is("SOUNDS") => Keyword::Sounds,
            6 if is("UPDATE") => Keyword::Update,
            7 if is("BETWEEN") => Keyword::Between,
            7 if is("EXCLUDE") => Keyword::Exclude,
            7 if is("XMLROOT") => Keyword::XmlRoot,
            8 if is("INTERVAL") => Keyword::Interval,
            8 if is("XMLPARSE") => Keyword::XmlParse,
            8 if is("XMLTABLE") => Keyword::XmlTable,
            9 if is("COLLATION") => Keyword::Collation,
            9 if is("SUBSTRING") => Keyword::Substring,
            9 if is("XMLEXISTS") => Keyword::XmlExists,
            10 if is("JSON_ARRAY") => Keyword::JsonArray,
            10 if is("JSON_QUERY") => Keyword::JsonQuery,
            10 if is("JSON_VALUE") => Keyword::JsonValue,
            10 if is("XMLELEMENT") => Keyword::XmlElement,
            11 if is("JSON_EXISTS") => Keyword::JsonExists,
            12 if is("XMLSERIALIZE") => Keyword::XmlSerialize,
            13 if is("XMLATTRIBUTES") => Keyword::XmlAttributes,
            _ => return None,
        })
    }
}

struct Respell<'a> {
    sql: &'a str,
    tokens: &'a [Token],
    dialect: SqlDialect,
}

pub(super) fn respell(sql: &str, tokens: &[Token], dialect: SqlDialect, edits: &mut Vec<Edit>) {
    if let Some(pass) = Respell::new(sql, tokens, dialect) {
        pass.words(edits);
        pass.symbols(edits);
    }
}

pub(super) fn respell_words(
    sql: &str,
    tokens: &[Token],
    dialect: SqlDialect,
    edits: &mut Vec<Edit>,
) {
    if let Some(pass) = Respell::new(sql, tokens, dialect) {
        pass.words(edits);
    }
}

impl<'a> Respell<'a> {
    fn new(sql: &'a str, tokens: &'a [Token], dialect: SqlDialect) -> Option<Self> {
        matches!(
            dialect,
            SqlDialect::Postgres(_) | SqlDialect::MySql(_) | SqlDialect::Sqlite
        )
        .then_some(Respell {
            sql,
            tokens,
            dialect,
        })
    }

    fn words(&self, edits: &mut Vec<Edit>) {
        let (sql, tokens) = (self.sql, self.tokens);
        for (i, token) in tokens.iter().enumerate() {
            let starts_statement = i == 0 || self.symbol(i - 1, ";");
            if matches!(self.dialect, SqlDialect::Postgres(_)) && starts_statement {
                if let Some(edit) =
                    set_constraints(sql, tokens, i).or_else(|| do_block(sql, tokens, i))
                {
                    edits.push(edit);
                }
            }
            if token.kind == Kind::Word {
                let text = &sql[token.start..token.end];
                if let Some(integer) = prefixed_integer(text, self.dialect) {
                    edits.push((token.start, token.end, integer));
                }
                if let Some(keyword) = Keyword::of(text) {
                    self.keyword(keyword, i, edits);
                }
            }
        }
    }

    fn symbols(&self, edits: &mut Vec<Edit>) {
        for (i, token) in self.tokens.iter().enumerate() {
            match token.kind {
                Kind::Other => self.operator(&self.sql[token.start..token.end], i, edits),
                Kind::Close => self.star(i, edits),
                Kind::Word | Kind::Open | Kind::Comma => {}
            }
        }
    }

    fn word(&self, i: usize, name: &str) -> bool {
        self.tokens.get(i).is_some_and(|t| {
            t.kind == Kind::Word && self.sql[t.start..t.end].eq_ignore_ascii_case(name)
        })
    }

    fn is(&self, i: usize, kind: Kind) -> bool {
        self.tokens.get(i).is_some_and(|t| t.kind == kind)
    }

    fn symbol(&self, i: usize, text: &str) -> bool {
        self.tokens
            .get(i)
            .is_some_and(|t| t.kind == Kind::Other && &self.sql[t.start..t.end] == text)
    }

    fn replace(&self, first: usize, last: usize, text: &str, edits: &mut Vec<Edit>) {
        edits.push((
            self.tokens[first].start,
            self.tokens[last].end,
            text.to_string(),
        ));
    }

    fn operator(&self, text: &str, i: usize, edits: &mut Vec<Edit>) {
        match self.dialect {
            SqlDialect::Postgres(_)
                if text == "^"
                    || text == "?"
                    || (text == "<" && self.sql[self.tokens[i].end..].starts_with('+')) =>
            {
                edits.extend(split_operator(self.sql, self.tokens, i));
            }
            SqlDialect::MySql(_) if bang(self.sql, self.tokens, i) => {
                if let Some(end) = operand_end(self.sql, self.tokens, i + 1) {
                    self.replace(i, i, "(NOT ", edits);
                    insert(self.tokens[end].end, ")", edits);
                }
            }
            _ => {}
        }
    }

    fn star(&self, i: usize, edits: &mut Vec<Edit>) {
        if matches!(self.dialect, SqlDialect::Postgres(_))
            && self.symbol(i + 1, ".")
            && self.symbol(i + 2, "*")
        {
            self.replace(i + 2, i + 2, "\"*\"", edits);
        }
    }

    fn keyword(&self, keyword: Keyword, i: usize, edits: &mut Vec<Edit>) {
        let (sql, tokens, dialect) = (self.sql, self.tokens, self.dialect);
        let call = self.is(i + 1, Kind::Open);
        let mysql = matches!(dialect, SqlDialect::MySql(_));
        match keyword {
            Keyword::Exclude if !mysql => self.exclude(i, edits),
            Keyword::Isnull if !mysql && !call && i > 0 && ends_operand(sql, &tokens[i - 1]) => {
                self.replace(i, i, "IS NULL", edits);
            }
            Keyword::Between if self.word(i + 1, "SYMMETRIC") || self.word(i + 1, "ASYMMETRIC") => {
                self.replace(i + 1, i + 1, "", edits);
            }
            Keyword::At if self.word(i + 1, "LOCAL") => {
                self.replace(i + 1, i + 1, "TIME ZONE current_setting('TimeZone')", edits);
            }
            Keyword::Collation if self.word(i + 1, "FOR") && self.is(i + 2, Kind::Open) => {
                self.replace(i, i + 1, "pg_collation_for", edits);
            }
            Keyword::Substring if call => self.substring(i, edits),
            Keyword::JsonExists | Keyword::JsonQuery | Keyword::JsonValue if call => {
                let exists = matches!(keyword, Keyword::JsonExists);
                edits.extend(json_clauses(sql, tokens, i + 1, exists));
            }
            Keyword::Update
                if !self.word(i.wrapping_sub(1), "KEY") && !self.word(i.wrapping_sub(1), "ON") =>
            {
                edits.extend(update_tables(sql, tokens, i));
            }
            Keyword::XmlElement | Keyword::XmlPi if call && self.word(i + 2, "NAME") => {
                self.replace(i + 2, i + 3, "''", edits);
            }
            Keyword::XmlAttributes if call => self.xml_attributes(i, edits),
            Keyword::XmlParse if call => self.xml_parse(i, edits),
            Keyword::XmlSerialize
                if call && (self.word(i + 2, "DOCUMENT") || self.word(i + 2, "CONTENT")) =>
            {
                self.xml_serialize(i, edits);
            }
            Keyword::XmlRoot if call => self.xml_root(i, edits),
            Keyword::XmlTable if call => edits.extend(xmltable_options(sql, tokens, i + 1)),
            Keyword::XmlExists if call => self.xml_exists(i, edits),
            Keyword::Char if mysql && call => self.char_using(i, edits),
            Keyword::Sounds if mysql && self.word(i + 1, "LIKE") => {
                self.replace(i, i + 1, "=", edits);
            }
            Keyword::Lock
                if mysql
                    && self.word(i + 1, "IN")
                    && self.word(i + 2, "SHARE")
                    && self.word(i + 3, "MODE") =>
            {
                self.replace(i, i + 3, "FOR SHARE", edits);
            }
            Keyword::Interval
                if mysql
                    && call
                    && arguments(tokens, i + 1)
                        .iter()
                        .any(|&j| tokens[j].kind == Kind::Comma) =>
            {
                self.replace(i, i, "`INTERVAL`", edits);
            }
            Keyword::Mod if mysql && i > 0 && ends_operand(sql, &tokens[i - 1]) => {
                self.replace(i, i, "%", edits);
            }
            Keyword::JsonArray if call && self.word(i + 2, "SELECT") => {
                if let Some(close) = closing(tokens, i + 1) {
                    insert(tokens[i + 2].start, "(", edits);
                    insert(tokens[close].start, ")", edits);
                }
            }
            Keyword::At
            | Keyword::Between
            | Keyword::Char
            | Keyword::Collation
            | Keyword::Exclude
            | Keyword::Interval
            | Keyword::Isnull
            | Keyword::JsonArray
            | Keyword::JsonExists
            | Keyword::JsonQuery
            | Keyword::JsonValue
            | Keyword::Lock
            | Keyword::Mod
            | Keyword::Sounds
            | Keyword::Substring
            | Keyword::Update
            | Keyword::XmlAttributes
            | Keyword::XmlElement
            | Keyword::XmlExists
            | Keyword::XmlParse
            | Keyword::XmlPi
            | Keyword::XmlRoot
            | Keyword::XmlSerialize
            | Keyword::XmlTable => {}
        }
    }

    fn exclude(&self, i: usize, edits: &mut Vec<Edit>) {
        let group = self.word(i + 1, "GROUP");
        let last = if group || self.word(i + 1, "TIES") {
            i + 1
        } else if (self.word(i + 1, "CURRENT") && self.word(i + 2, "ROW"))
            || (self.word(i + 1, "NO") && self.word(i + 2, "OTHERS"))
        {
            i + 2
        } else {
            return;
        };
        let frame = (0..i)
            .rev()
            .take_while(|&j| !matches!(self.tokens[j].kind, Kind::Open | Kind::Close))
            .find(|&j| self.word(j, "ROWS") || self.word(j, "RANGE") || self.word(j, "GROUPS"));
        match frame {
            Some(start) if group || self.word(i + 1, "CURRENT") => {
                self.replace(
                    start,
                    last,
                    "ROWS BETWEEN 1 FOLLOWING AND 1 FOLLOWING",
                    edits,
                );
            }
            _ => self.replace(i, last, "", edits),
        }
    }

    fn substring(&self, i: usize, edits: &mut Vec<Edit>) {
        let inside = arguments(self.tokens, i + 1);
        let similar = inside
            .iter()
            .find(|&&j| self.word(j, "SIMILAR") && !self.word(j + 1, "TO"));
        if let Some(&similar) = similar {
            self.replace(similar, similar, "FROM", edits);
            if let Some(&escape) = inside.iter().find(|&&j| self.word(j, "ESCAPE")) {
                self.replace(escape, escape, "FOR", edits);
            }
        }
    }

    fn xml_attributes(&self, i: usize, edits: &mut Vec<Edit>) {
        self.replace(i, i, "ROW", edits);
        for j in arguments(self.tokens, i + 1) {
            if self.word(j, "AS") {
                self.replace(j, j + 1, "", edits);
            }
        }
    }

    fn xml_parse(&self, i: usize, edits: &mut Vec<Edit>) {
        for j in arguments(self.tokens, i + 1) {
            if (self.word(j, "PRESERVE") || self.word(j, "STRIP")) && self.word(j + 1, "WHITESPACE")
            {
                self.replace(j, j + 1, "", edits);
            }
        }
    }

    fn xml_serialize(&self, i: usize, edits: &mut Vec<Edit>) {
        self.replace(i, i + 2, "CAST(", edits);
        for j in arguments(self.tokens, i + 1) {
            if self.word(j, "NO") && self.word(j + 1, "INDENT") {
                self.replace(j, j + 1, "", edits);
            } else if self.word(j, "INDENT") {
                self.replace(j, j, "", edits);
            }
        }
    }

    fn xml_root(&self, i: usize, edits: &mut Vec<Edit>) {
        for j in arguments(self.tokens, i + 1) {
            match self.tokens[j].kind {
                Kind::Word if self.word(j, "VERSION") => self.replace(j, j, "", edits),
                Kind::Word
                    if self.word(j, "NO")
                        && self.word(j + 1, "VALUE")
                        && self.word(j.wrapping_sub(1), "VERSION") =>
                {
                    self.replace(j, j + 1, "NULL", edits);
                }
                Kind::Comma if self.word(j + 1, "STANDALONE") => {
                    let end = closing(self.tokens, i + 1)
                        .map_or(self.sql.len(), |close| self.tokens[close].start);
                    edits.push((self.tokens[j].start, end, String::new()));
                }
                _ => {}
            }
        }
    }

    fn xml_exists(&self, i: usize, edits: &mut Vec<Edit>) {
        for j in arguments(self.tokens, i + 1) {
            if self.word(j, "PASSING") {
                self.replace(j, j, ",", edits);
            }
            if self.word(j, "BY") && (self.word(j + 1, "REF") || self.word(j + 1, "VALUE")) {
                self.replace(j, j + 1, "", edits);
            }
        }
    }

    fn char_using(&self, i: usize, edits: &mut Vec<Edit>) {
        let arguments = arguments(self.tokens, i + 1);
        if let Some(&using) = arguments.iter().find(|&&j| self.word(j, "USING")) {
            insert(self.tokens[i].start, "CONVERT(", edits);
            insert(self.tokens[using].start, ") ", edits);
        }
    }
}

fn insert(at: usize, text: &str, edits: &mut Vec<Edit>) {
    edits.push((at, at, text.to_string()));
}

const KEEPS_TRAILING_SIGN: &str = "~!@#%^&|`?";

const WHOLE: [&str; 7] = ["^@", "?|", "?||", "?&", "?-", "?-|", "?#"];

fn split_operator(sql: &str, tokens: &[Token], i: usize) -> Option<Edit> {
    let operator_char = |j: usize| {
        tokens.get(j).is_some_and(|t| {
            t.kind == Kind::Other
                && t.end == t.start + 1
                && b"+-*/<>=~!@#%^&|`?".contains(&sql.as_bytes()[t.start])
                && !is_placeholder(&sql[t.start..])
        })
    };
    let joined = |j: usize| tokens[j].start == tokens[j - 1].end;
    if i > 0 && joined(i) && operator_char(i - 1) {
        return None;
    }
    let mut end = i;
    while operator_char(end + 1) && joined(end + 1) {
        end += 1;
    }
    if !sql[tokens[i].start..tokens[end].end].contains(|c| KEEPS_TRAILING_SIGN.contains(c)) {
        while end > i && matches!(&sql[tokens[end].start..tokens[end].end], "+" | "-") {
            end -= 1;
        }
    }
    let operator = &sql[tokens[i].start..tokens[end].end];
    (end > i && !WHOLE.contains(&operator)).then(|| {
        (
            tokens[i].start,
            tokens[end].end,
            format!(" OPERATOR(\"{operator}\") "),
        )
    })
}

fn is_placeholder(text: &str) -> bool {
    matches!(text.as_bytes(), [b'%', b's' | b'b' | b't' | b'(', ..])
}

fn prefixed_integer(text: &str, dialect: SqlDialect) -> Option<String> {
    if dialect != SqlDialect::Sqlite || !matches!(text.as_bytes(), [b'0', b'x' | b'X', _, ..]) {
        return None;
    }
    let digits: String = text[2..].chars().filter(|&c| c != '_').collect();
    let integer = format!("0x{digits}");
    (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_hexdigit()) && integer != text)
        .then_some(integer)
}

fn set_constraints(sql: &str, tokens: &[Token], i: usize) -> Option<(usize, usize, String)> {
    let word = |j: usize, name: &str| {
        tokens
            .get(j)
            .is_some_and(|t| t.kind == Kind::Word && sql[t.start..t.end].eq_ignore_ascii_case(name))
    };
    if !word(i, "SET") || !word(i + 1, "CONSTRAINTS") {
        return None;
    }
    let mode = (i + 2..tokens.len()).find(|&j| word(j, "DEFERRED") || word(j, "IMMEDIATE"))?;
    let names = tokens[i + 2..mode].iter().all(|t| {
        matches!(t.kind, Kind::Word | Kind::Comma)
            || &sql[t.start..t.end] == "."
            || sql[t.start..].starts_with('"')
    });
    (names && mode > i + 2).then(|| {
        (
            tokens[i].start,
            tokens[mode].end,
            "SET CONSTRAINTS TO DEFAULT".to_string(),
        )
    })
}

fn do_block(sql: &str, tokens: &[Token], i: usize) -> Option<(usize, usize, String)> {
    let word = |j: usize, name: &str| {
        tokens
            .get(j)
            .is_some_and(|t| t.kind == Kind::Word && sql[t.start..t.end].eq_ignore_ascii_case(name))
    };
    if !word(i, "DO") {
        return None;
    }
    let code = if word(i + 1, "LANGUAGE") {
        i + 3
    } else {
        i + 1
    };
    let token = tokens.get(code)?;
    if token.kind != Kind::Other || !sql[token.start..].starts_with(['\'', '$']) {
        return None;
    }
    let last = if word(code + 1, "LANGUAGE") && code + 2 < tokens.len() {
        code + 2
    } else {
        code
    };
    Some((tokens[i].start, tokens[last].end, "RESET ALL".to_string()))
}

fn ends_operand(sql: &str, token: &Token) -> bool {
    const KEYWORDS: [&str; 20] = [
        "SELECT",
        "AS",
        "WHERE",
        "AND",
        "OR",
        "NOT",
        "XOR",
        "ON",
        "BY",
        "WHEN",
        "THEN",
        "ELSE",
        "HAVING",
        "DISTINCT",
        "ALL",
        "RETURNING",
        "BETWEEN",
        "LIKE",
        "CASE",
        "IN",
    ];
    let text = &sql[token.start..token.end];
    match token.kind {
        Kind::Close => true,
        Kind::Word => !KEYWORDS.iter().any(|k| text.eq_ignore_ascii_case(k)),
        Kind::Other => text.starts_with(['\'', '"', '`']) || text == "]",
        Kind::Open | Kind::Comma => false,
    }
}

fn json_clauses(
    sql: &str,
    tokens: &[Token],
    open: usize,
    exists: bool,
) -> Option<(usize, usize, String)> {
    const CLAUSES: [&str; 12] = [
        "PASSING", "WITH", "WITHOUT", "KEEP", "OMIT", "ERROR", "NULL", "EMPTY", "DEFAULT", "TRUE",
        "FALSE", "UNKNOWN",
    ];
    let text = |j: usize| &sql[tokens[j].start..tokens[j].end];
    let inside = arguments(tokens, open);
    let comma = inside.iter().position(|&j| tokens[j].kind == Kind::Comma)?;
    let path = *inside.get(comma + 1)?;
    let close = closing(tokens, open)?;
    let rest = &inside[comma + 2..];
    let clause = |j: &usize| CLAUSES.iter().any(|c| text(*j).eq_ignore_ascii_case(c));
    if rest.is_empty()
        || tokens[path].kind != Kind::Other
        || (exists
            && rest
                .iter()
                .any(|&j| text(j).eq_ignore_ascii_case("UNKNOWN")))
    {
        return None;
    }
    let returning = rest
        .iter()
        .position(|&j| text(j).eq_ignore_ascii_case("RETURNING"))
        .map(|at| {
            let end = rest[at + 1..]
                .iter()
                .find(|j| clause(j))
                .map_or(tokens[close].start, |&j| tokens[j].start);
            format!(" {}", sql[tokens[rest[at]].start..end].trim_end())
        });
    Some((
        tokens[path].end,
        tokens[close].start,
        returning.unwrap_or_default(),
    ))
}

fn update_tables(sql: &str, tokens: &[Token], update: usize) -> Vec<(usize, usize, String)> {
    let mut depth = 0;
    let mut commas = Vec::new();
    for token in &tokens[update + 1..] {
        match token.kind {
            Kind::Open => depth += 1,
            Kind::Close if depth == 0 => break,
            Kind::Close => depth -= 1,
            Kind::Comma if depth == 0 => {
                commas.push((token.start, token.end, " CROSS JOIN".to_string()));
            }
            Kind::Word if depth == 0 => match &sql[token.start..token.end] {
                word if word.eq_ignore_ascii_case("SET") => return commas,
                word if word.eq_ignore_ascii_case("UPDATE") => break,
                _ => {}
            },
            Kind::Other if &sql[token.start..token.end] == ";" => break,
            _ => {}
        }
    }
    Vec::new()
}

const XMLTABLE_OPTIONS: [&str; 4] = ["PATH", "DEFAULT", "NOT", "NULL"];

fn xmltable_options(sql: &str, tokens: &[Token], open: usize) -> Vec<(usize, usize, String)> {
    let word = |j: usize, name: &str| {
        let token = &tokens[j];
        token.kind == Kind::Word && sql[token.start..token.end].eq_ignore_ascii_case(name)
    };
    let inside = arguments(tokens, open);
    let Some(columns) = inside.iter().position(|&j| word(j, "COLUMNS")) else {
        return Vec::new();
    };
    let end = closing(tokens, open).map_or(sql.len(), |close| tokens[close].start);
    let mut edits = Vec::new();
    let mut rest = &inside[columns + 1..];
    while !rest.is_empty() {
        let comma = rest.iter().position(|&j| tokens[j].kind == Kind::Comma);
        let (column, column_end) = match comma {
            Some(k) => (&rest[..k], tokens[rest[k]].start),
            None => (rest, end),
        };
        rest = comma.map_or(&[][..], |k| &rest[k + 1..]);
        let mut options: Vec<(u8, usize)> = Vec::new();
        for (k, &j) in column.iter().enumerate() {
            let Some(rank) = XMLTABLE_OPTIONS.iter().position(|name| word(j, name)) else {
                continue;
            };
            let after = |name: &str| k > 0 && word(column[k - 1], name);
            let applies = match XMLTABLE_OPTIONS[rank] {
                "NOT" => column.get(k + 1).is_some_and(|&n| word(n, "NULL")),
                "NULL" => !(after("PATH") || after("DEFAULT") || after("NOT")),
                _ => true,
            };
            if applies {
                options.push((rank as u8, tokens[j].start));
            }
        }
        if options.is_sorted_by_key(|&(rank, _)| rank) && options.iter().all(|o| o.0 < 3) {
            continue;
        }
        let mut clauses: Vec<(u8, &str)> = options
            .iter()
            .enumerate()
            .map(|(k, &(rank, start))| {
                let stop = options.get(k + 1).map_or(column_end, |&(_, next)| next);
                (rank, sql[start..stop].trim())
            })
            .filter(|&(rank, _)| rank < 3)
            .collect();
        clauses.sort_by_key(|&(rank, _)| rank);
        let text: Vec<&str> = clauses.into_iter().map(|(_, text)| text).collect();
        edits.push((options[0].1, column_end, text.join(" ")));
    }
    edits
}

fn bang(sql: &str, tokens: &[Token], i: usize) -> bool {
    let text = |j: usize| tokens.get(j).map(|t| &sql[t.start..t.end]);
    text(i) == Some("!") && !(text(i + 1) == Some("=") && tokens[i + 1].start == tokens[i].end)
}

fn operand_end(sql: &str, tokens: &[Token], j: usize) -> Option<usize> {
    let token = tokens.get(j)?;
    let text = |k: usize| tokens.get(k).map(|t| &sql[t.start..t.end]);
    if bang(sql, tokens, j) {
        return operand_end(sql, tokens, j + 1);
    }
    let mut end = match token.kind {
        Kind::Open => return closing(tokens, j),
        Kind::Word => j,
        Kind::Other if text(j)?.starts_with(['\'', '"', '`']) => j,
        _ => return None,
    };
    while text(end + 1) == Some(".")
        && tokens.get(end + 2).is_some_and(|t| {
            t.kind == Kind::Word || text(end + 2).is_some_and(|s| s.starts_with('`'))
        })
    {
        end += 2;
    }
    if tokens.get(end + 1).is_some_and(|t| t.kind == Kind::Open) {
        return closing(tokens, end + 1);
    }
    Some(end)
}
