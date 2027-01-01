pub(super) struct Signature {
    pub(super) names: Vec<String>,
    pub(super) slots: Vec<Slot>,
    pub(super) result: String,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Slot {
    pub(super) any: bool,
    pub(super) types: Vec<String>,
    pub(super) parameter: Option<String>,
    pub(super) repeat: Repeat,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Repeat {
    #[default]
    Once,
    Times(usize),
    Rest,
}

impl Signature {
    pub(super) fn parse(text: &str) -> Result<Self, String> {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let fail = || format!("signature {text:?} is not `Name(types: parameter, ...) -> type`");
        let (call, result) = text.rsplit_once(" -> ").ok_or_else(fail)?;
        let (names, slots) = call
            .strip_suffix(')')
            .and_then(|call| call.split_once('('))
            .ok_or_else(fail)?;
        let slots = match slots {
            "" => Vec::new(),
            _ => slots
                .split(", ")
                .map(Slot::parse)
                .collect::<Option<_>>()
                .ok_or_else(fail)?,
        };
        if let Some(at) = slots.iter().position(|slot| slot.repeat != Repeat::Once) {
            if at + 1 != slots.len() {
                return Err(format!("signature {text:?}: only the last operand repeats"));
            }
        }
        Ok(Self {
            names: names.split(" | ").map(String::from).collect(),
            slots,
            result: result.to_string(),
        })
    }

    pub(super) fn is_function(&self) -> bool {
        let upper = |name: &String| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        };
        self.names.iter().all(upper)
    }
}

impl Slot {
    fn parse(text: &str) -> Option<Self> {
        let (text, repeat) = match text.strip_suffix("...") {
            Some(text) => (text, Repeat::Rest),
            None => match text.strip_suffix('}') {
                Some(text) => {
                    let (text, times) = text.split_once('{')?;
                    (text, Repeat::Times(times.parse().ok()?))
                }
                None => (text, Repeat::Once),
            },
        };
        let (any, text) = match text.strip_prefix("any ") {
            Some(text) => (true, text),
            None => (false, text),
        };
        let (types, parameter) = match text.split_once(": ") {
            Some((types, parameter)) => (types, Some(parameter.to_string())),
            None => (text, None),
        };
        let types = match types {
            "" => return None,
            "_" => Vec::new(),
            _ => types.split(" | ").map(String::from).collect(),
        };
        Some(Self {
            any,
            types,
            parameter,
            repeat,
        })
    }
}
