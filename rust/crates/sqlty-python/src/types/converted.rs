use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ruff_python_ast::{Expr, ExprCall, Operator};

use super::extract::{is_const_false, ClassNode};
use super::info::TypeInfo;
use super::resolve::{qualname, slice_items, MAX_PARTS, QUALIFIERS};
use super::symbols::{Index, Source};
use super::ty::py_strip;

const EVERY_FIELD: &str = "*";

/// The fields of a class whose value a Pydantic validator sees before their type does.
#[derive(Clone, Debug, Default)]
pub struct Converted {
    annotated: BTreeSet<String>,
    methods: BTreeMap<String, Vec<String>>,
}

impl Converted {
    pub(super) fn read(
        node: &ClassNode<'_>,
        parents: &[Arc<TypeInfo>],
        source: &Source,
        index: Option<&Arc<dyn Index>>,
    ) -> Self {
        let mut found = Converted::default();
        for parent in parents.iter().rev() {
            for (field, _) in &parent.fields {
                found.annotated.remove(field);
            }
            let inherited = parent.converted.clone();
            found.annotated.extend(inherited.annotated);
            found.methods.extend(inherited.methods);
        }
        for (field, annotation, _) in node.fields() {
            found.annotated.remove(field);
            if converts(annotation, source, index, &mut { MAX_PARTS }) {
                found.annotated.insert(field.to_string());
            }
        }
        for method in node.methods() {
            let decorators = method.decorator_list.iter();
            let fields = decorators
                .filter_map(|decorator| validated(decorator.expression.as_call_expr()?, source));
            found
                .methods
                .insert(method.name.to_string(), fields.flatten().collect());
        }
        found.methods.retain(|_, fields| !fields.is_empty());
        found
    }

    pub(crate) fn contains(&self, field: &str) -> bool {
        let mut named = self.methods.values().flatten();
        self.annotated.contains(field) || named.any(|name| name == field || name == EVERY_FIELD)
    }
}

#[recursive::recursive]
fn converts(
    annotation: &Expr,
    source: &Source,
    index: Option<&Arc<dyn Index>>,
    budget: &mut usize,
) -> bool {
    let mut pending = vec![(annotation, source)];
    while let Some((part, source)) = pending.pop() {
        let Some(left) = budget.checked_sub(1) else {
            return false;
        };
        *budget = left;
        match part {
            Expr::BinOp(op) if op.op == Operator::BitOr => {
                pending.extend([(&*op.left, source), (&*op.right, source)]);
            }
            Expr::Subscript(sub) => {
                let items = slice_items(&sub.slice);
                let head = source.typing_name(&sub.value);
                let members = match head {
                    Some("Annotated") if items.iter().any(|item| runs_first(item, source)) => {
                        return true;
                    }
                    Some("Annotated") => items.get(..1).unwrap_or_default(),
                    Some("Optional" | "Union") => items,
                    Some(head) if QUALIFIERS.contains(&head) => items,
                    _ => &[],
                };
                pending.extend(members.iter().map(|member| (member, source)));
            }
            Expr::Name(_) | Expr::Attribute(_) => {
                pending.extend(alias(part, source, index));
            }
            Expr::StringLiteral(quoted) => {
                let text = crate::parse::text(quoted, &source.text);
                *budget = budget.saturating_sub(text.len());
                let parsed = (*budget > 0)
                    .then(|| crate::parse::expression(py_strip(&text)))
                    .flatten();
                if parsed.is_some_and(|part| converts(&part.syntax().body, source, index, budget)) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn alias<'e>(
    name: &Expr,
    source: &'e Source,
    index: Option<&'e Arc<dyn Index>>,
) -> Option<(&'e Expr, &'e Source)> {
    let name = qualname(name, None)?;
    if let Some(value) = source.type_alias(&name) {
        return Some((value, source));
    }
    let (source, value) = index?.type_alias(source, &name)?;
    Some((value, source))
}

fn pydantic_name(callee: &Expr, source: &Source) -> Option<String> {
    let name = qualname(callee, Some(&source.imports))?;
    let (_, member) = name
        .strip_prefix("pydantic.")
        .map(|_| name.rsplit_once('.'))??;
    Some(member.to_string())
}

fn runs_first(metadata: &Expr, source: &Source) -> bool {
    let callee = metadata.as_call_expr().map(|call| &*call.func);
    matches!(
        callee
            .and_then(|callee| pydantic_name(callee, source))
            .as_deref(),
        Some("BeforeValidator" | "PlainValidator" | "WrapValidator")
    )
}

fn validated(decorator: &ExprCall, source: &Source) -> Option<Vec<String>> {
    let name = pydantic_name(&decorator.func, source)?;
    let keyword = |name: &str| Some(&decorator.arguments.find_keyword(name)?.value);
    let first = match name.as_str() {
        "field_validator" | "model_validator" => keyword("mode").is_some_and(|mode| {
            mode.as_string_literal_expr()
                .is_none_or(|mode| mode.value.to_str() != "after")
        }),
        "validator" | "root_validator" => {
            let pre = keyword("pre");
            pre.is_some() && !is_const_false(pre)
        }
        _ => false,
    };
    if !first {
        return None;
    }
    if name.ends_with("model_validator") || name.starts_with("root") {
        return Some(vec![EVERY_FIELD.to_string()]);
    }
    let fields = decorator.arguments.args.iter();
    let named = fields.map(|field| match field {
        Expr::StringLiteral(field) => field.value.to_str(),
        _ => EVERY_FIELD,
    });
    Some(named.map(str::to_string).collect())
}
