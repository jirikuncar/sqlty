use std::fmt::Write as _;

struct Parameter {
    name: Option<String>,
    label: (usize, usize),
    optional: bool,
}

struct Signature {
    name: String,
    label: String,
    parameters: Vec<Parameter>,
    variadic: bool,
    returns: String,
    page: String,
    since: Vec<u32>,
}

/// The Rust items of the catalog `text` of `file`, named `name`: a `Catalog` static.
pub fn compile(file: &str, name: &str, text: &str) -> Result<String, String> {
    if !text.lines().any(|line| line.starts_with("# docs: ")) {
        return Err(format!("{file}: no `# docs:` line"));
    }
    let mut signatures = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let at = |message: &str| format!("{file}:{}: {message}", number + 1);
        if !line.is_empty() && !line.starts_with('#') {
            signatures.push(signature(line).map_err(|e| at(&e))?);
        }
    }
    signatures.sort_by(|a, b| a.name.cmp(&b.name));
    let dialect = match name {
        "POSTGRES" => "SqlDialect::POSTGRES",
        "MYSQL" => "SqlDialect::MYSQL",
        "MARIADB" => "SqlDialect::MARIADB",
        "COCKROACHDB" => "SqlDialect::COCKROACHDB",
        "SQLITE" => "SqlDialect::Sqlite",
        other => &format!("SqlDialect::Other({:?})", other.to_lowercase()),
    };
    let mut code = format!("pub(crate) static {name}: Catalog = Catalog {{\n    signatures: &[\n");
    for s in &signatures {
        let required = s.parameters.iter().filter(|p| !p.optional).count();
        write!(
            code,
            "        Signature {{ name: {:?}, label: {:?}, returns: {:?}, dialect: {dialect}, page: {:?}, since: &{:?}, required: {required}, variadic: {}, parameters: &[",
            s.name, s.label, s.returns, s.page, s.since, s.variadic
        )
        .unwrap();
        for p in &s.parameters {
            write!(
                code,
                "Parameter {{ name: {:?}, label: ({}, {}), optional: {} }}, ",
                p.name, p.label.0, p.label.1, p.optional
            )
            .unwrap();
        }
        code.push_str("] },\n");
    }
    code.push_str("    ],\n};\n");
    Ok(code)
}

fn signature(line: &str) -> Result<Signature, String> {
    let (label, page) = line.split_once('\t').ok_or("no tab before the page")?;
    let (page, since) = match page.split_once('\t') {
        Some((page, since)) => (
            page,
            since
                .split('.')
                .map(str::parse)
                .collect::<Result<_, _>>()
                .map_err(|_| "the release after the page is not a version")?,
        ),
        None => (page, Vec::new()),
    };
    if !label.is_ascii() {
        return Err("a signature must be ASCII".to_string());
    }
    let open = label.find('(').ok_or("no `(`")?;
    let name = &label[..open];
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return Err(format!("`{name}` is not a lower-case function name"));
    }
    let rest = &label[open + 1..];
    let (params, returns) = rest
        .split_once(") -> ")
        .or_else(|| Some((rest.strip_suffix(')')?, "")))
        .ok_or("no `)` at the end or before ` -> `")?;
    let mut parameters = Vec::new();
    let mut variadic = false;
    let mut depth = 0usize;
    let mut start = open + 1;
    let bytes = label.as_bytes();
    let end = open + 1 + params.len();
    let mut nested = 0usize;
    let mut i = start;
    while i <= end {
        let c = if i == end { b',' } else { bytes[i] };
        let in_type = nested > 0
            || c == b'('
            || c == b'['
                && (bytes[i - 1].is_ascii_alphanumeric()
                    || matches!(bytes[i - 1], b']' | b')' | b'"'))
                && bytes.get(i + 1) != Some(&b',');
        if in_type {
            match c {
                b'(' | b'[' => nested += 1,
                b')' | b']' => nested -= 1,
                _ => {}
            }
            i += 1;
            continue;
        }
        if c == b')' {
            return Err("unbalanced `)`".to_string());
        }
        if matches!(c, b'[' | b']' | b',') {
            let item = &label[start..i];
            let trimmed = item.trim();
            if trimmed == "..." {
                variadic = true;
            } else if !trimmed.is_empty() {
                let lead = start + (item.len() - item.trim_start().len());
                let (item, lead) = match trimmed.strip_prefix("VARIADIC ") {
                    Some(rest) => {
                        variadic = true;
                        (rest, lead + "VARIADIC ".len())
                    }
                    None => (trimmed, lead),
                };
                let name = item.split_once(": ").map(|(name, _)| name.to_string());
                parameters.push(Parameter {
                    name,
                    label: (lead, lead + item.len()),
                    optional: depth > 0,
                });
            }
            match c {
                b'[' => depth += 1,
                b']' => depth = depth.checked_sub(1).ok_or("unbalanced `]`")?,
                _ => {}
            }
            start = i + 1;
        }
        i += 1;
    }
    if depth != 0 || nested != 0 {
        return Err("unbalanced `[` or `(`".to_string());
    }
    if variadic && parameters.is_empty() {
        return Err("`...` repeats no parameter".to_string());
    }
    Ok(Signature {
        name: name.to_string(),
        label: label.to_string(),
        parameters,
        variadic,
        returns: returns.to_string(),
        page: page.to_string(),
        since,
    })
}

pub fn casts(file: &str, text: &str) -> Result<String, String> {
    let list = |names: &str| {
        let names = names.split_whitespace().filter(|name| *name != "-");
        names.map(str::to_string).collect::<Vec<_>>()
    };
    builtins(file, text, "Builtin", |name, rest| {
        let (automatic, explicit) = rest.split_once('\t').ok_or("not three fields")?;
        let (automatic, explicit) = (list(automatic), list(explicit));
        Ok(format!(
            "Builtin {{ name: {name:?}, automatic: &{automatic:?}, explicit: &{explicit:?} }}"
        ))
    })
}

pub fn volatility(file: &str, text: &str) -> Result<String, String> {
    builtins(file, text, "(&str, Volatile)", |name, arities| {
        let volatile = match arities {
            "" => "Volatile::Never".to_string(),
            "*" => "Volatile::Always".to_string(),
            counts => format!("Volatile::Arities(&[{counts}])"),
        };
        Ok(format!("({name:?}, {volatile})"))
    })
}

fn builtins(
    file: &str,
    text: &str,
    ty: &str,
    entry: impl Fn(&str, &str) -> Result<String, &'static str>,
) -> Result<String, String> {
    let mut code = format!("static BUILTINS: &[{ty}] = &[\n");
    let mut last = "";
    for (number, line) in text.lines().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, rest) = line.split_once('\t').unwrap_or((line, ""));
        if name <= last {
            return Err(format!("{file}:{}: `{name}` is not sorted", number + 1));
        }
        last = name;
        let entry = entry(name, rest).map_err(|e| format!("{file}:{}: {e}", number + 1))?;
        writeln!(code, "    {entry},").unwrap();
    }
    code.push_str("];\n");
    Ok(code)
}
