use std::sync::LazyLock;

use ruff_python_ast::name::Name;
use ruff_python_ast::Expr;

use crate::frozen::{Frozen, Table};
use crate::imports::{Import, TYPING_MODULES};

const TYPING_ALL: &str =
    "AbstractSet Annotated Any AnyStr AsyncContextManager AsyncGenerator AsyncIterable \
     AsyncIterator Awaitable BinaryIO ByteString Callable ChainMap ClassVar Collection \
     Concatenate Container ContextManager Coroutine Counter DefaultDict Deque Dict Final \
     ForwardRef FrozenSet Generator Generic Hashable IO ItemsView Iterable Iterator \
     KeysView List Literal LiteralString Mapping MappingView Match MutableMapping \
     MutableSequence MutableSet NamedTuple Never NewType NoDefault NoExtraItems NoReturn \
     NotRequired Optional OrderedDict ParamSpec ParamSpecArgs ParamSpecKwargs Pattern \
     Protocol ReadOnly Required Reversible Self Sequence Set Sized SupportsAbs \
     SupportsBytes SupportsComplex SupportsFloat SupportsIndex SupportsInt SupportsRound \
     TYPE_CHECKING Text TextIO Tuple Type TypeAlias TypeAliasType TypeForm TypeGuard \
     TypeIs TypeVar TypeVarTuple TypedDict Union Unpack ValuesView assert_never \
     assert_type cast clear_overloads dataclass_transform disjoint_base \
     evaluate_forward_ref final get_args get_origin get_overloads get_protocol_members \
     get_type_hints is_protocol is_typeddict no_type_check no_type_check_decorator \
     overload override reveal_type runtime_checkable";

static TYPING: LazyLock<Table> = LazyLock::new(|| {
    TYPING_ALL
        .split_whitespace()
        .map(|name| (Name::new_static(name), Name::new_static(name)))
        .collect()
});

/// Local names of `typing` and its members, to the originals, as the module's last import
/// of each name binds it: `from typing import *` binds each name of `typing.__all__`, and
/// an import from another module hides the name.
#[derive(Clone, Debug, Default)]
pub struct TypingAliases {
    names: Frozen<Option<Name>>,
    star: bool,
}

impl TypingAliases {
    /// The aliases the imports `entries`, in order, bind.
    pub fn of(entries: &[Import]) -> Self {
        let mut names: Vec<(Name, Option<Name>)> = Vec::with_capacity(entries.len());
        let mut star = false;
        for entry in entries {
            let typing = match &entry.module {
                Some(module) => TYPING_MODULES.contains(&module.as_str()),
                None => TYPING_MODULES.contains(&entry.original.as_str()),
            };
            match (typing, entry.original.as_str()) {
                (true, "*") if entry.module.is_some() => {
                    star = true;
                    names.retain(|(name, _)| TYPING.get(name).is_none());
                }
                (true, _) => {
                    names.push((entry.local.clone(), Some(entry.original.clone())));
                }
                (false, "*") => {}
                (false, _) => {
                    let bound = match entry.local.split_once('.') {
                        Some((root, _)) => Name::new(root),
                        None => entry.local.clone(),
                    };
                    names.push((bound, None));
                }
            }
        }
        Self {
            names: names.into_iter().collect(),
            star,
        }
    }

    /// The aliases of `(local, original)` pairs, a later pair winning.
    pub fn pairs(pairs: &[(Name, Name)]) -> Self {
        Self {
            names: pairs
                .iter()
                .map(|(local, original)| (local.clone(), Some(original.clone())))
                .collect(),
            star: false,
        }
    }

    /// Whether no name is an alias.
    pub fn is_empty(&self) -> bool {
        !self.star && self.names.is_empty()
    }

    /// The `typing` member or module `name` stands for.
    pub fn get(&self, name: &str) -> Option<&str> {
        match self.names.get(name) {
            Some(found) => found.as_deref(),
            None if self.star => TYPING.get(name).map(Name::as_str),
            None => None,
        }
    }

    /// The `typing` member `expr` names, if any.
    pub fn member<'e>(&'e self, expr: &'e Expr) -> Option<&'e str> {
        match expr {
            Expr::Name(name) => self.get(name.id.as_str()),
            Expr::Attribute(attr) => match attr.value.as_ref() {
                Expr::Name(base)
                    if self
                        .get(base.id.as_str())
                        .is_some_and(|module| TYPING_MODULES.contains(&module)) =>
                {
                    Some(attr.attr.as_str())
                }
                _ => None,
            },
            _ => None,
        }
    }
}
