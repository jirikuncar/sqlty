"""SQLTy - Type-safe SQL queries for Python."""

import sys
from typing import TYPE_CHECKING, Any, Generic, NamedTuple, get_args, overload

if sys.version_info >= (3, 15):
    from typing import TypedDict, TypeForm
else:
    from typing_extensions import Sentinel as sentinel
    from typing_extensions import TypedDict, TypeForm
if sys.version_info >= (3, 13):
    from typing import TypeVar
else:
    from typing_extensions import TypeVar
if sys.version_info < (3, 14):
    Template = object
else:
    from string.templatelib import Template


def __getattr__(name: str) -> str:
    if name == "__version__":
        import importlib.metadata

        try:
            version = importlib.metadata.version(__name__)
        except importlib.metadata.PackageNotFoundError:
            version = "0.0.0"
        globals()["__version__"] = version
        return version
    raise AttributeError(f"module {__name__!r} has no attribute {name!r}")


__all__ = ["JSON", "SQL", "UNTYPED", "Bound", "NoParams", "SQLTemplate", "row_form"]

R_co = TypeVar("R_co", covariant=True)
P_contra = TypeVar("P_contra", contravariant=True, default=Any)


class SQL(str, Generic[R_co, P_contra]):  # noqa: UP046
    """A query whose rows are ``R`` and whose parameters are ``P``.

    ``P`` defaults to ``Any``, so ``SQL[R]`` takes any parameters. A query is typed like a
    function from ``P`` to ``R``: ``SQL[R1, P1]`` fits ``SQL[R2, P2]`` when ``R1`` fits ``R2``
    and ``P2`` fits ``P1``. Positional parameters are a ``tuple``, named ones a ``TypedDict``.

    Example:
        >>> query = SQL[tuple[str], tuple[int]]("--sql\\nSELECT name::TEXT FROM users WHERE id = %s")
        >>> query.bind((1,)).params
        (1,)
    """

    if TYPE_CHECKING:

        def __sqlty_row__(self) -> R_co: ...

    def bind(self, params: P_contra, /) -> "Bound[R_co]":
        """The query with ``params``, checked against ``P``: ``cursor.execute(*bound)`` runs it."""
        return Bound(self, params)


class _NoKeys(TypedDict, closed=True):
    pass


type NoParams = tuple[()] | _NoKeys
"""Parameters of a query without placeholders, ``SQL[R, NoParams]``: ``()`` or ``{}``."""


type JSON = dict[str, JSON] | list[JSON] | str | int | float | bool | None
"""A decoded JSON value: what a driver returns for a JSON column of unknown shape."""


class Bound(NamedTuple, Generic[R_co]):  # noqa: UP046
    """A query and its parameters, from ``SQL.bind``."""

    query: SQL[R_co]
    params: Any


class SQLTemplate[T]:
    """A t-string query, ``SQLTemplate[T](t"--sql\\n...")``, whose rows are ``T``.

    ``string.templatelib.Template`` cannot be subclassed, so the template is kept in
    ``template``: pass that to a driver that runs templates (psycopg >= 3.3), or the
    whole query to the ``sqlty.drivers.psycopg`` helpers. ``row_form`` reads ``T``.

    Example:
        >>> user_id = 1
        >>> query = SQLTemplate[tuple[int]](t"--sql\\nSELECT id::INTEGER FROM users WHERE id = {user_id}")
        >>> query.template.values
        (1,)
        >>> row_form(query)
        tuple[int]
    """

    __slots__ = ("__orig_class__", "template")

    def __init__(self, template: Template, /) -> None:
        self.template = template

    def __repr__(self) -> str:
        return f"{type(self).__name__}({self.template!r})"


UNTYPED = sentinel("UNTYPED")
"""Row type of a query sqlty could not infer: ``SQL[UNTYPED]``.

Unlike ``Any``, type checkers reject using an ``UNTYPED`` row as a concrete
type. ``sqlty rewrite --untyped sentinel`` emits it; ``sqlty check`` flags it
(``untyped-query``) until casts or a schema make the row type known.
"""


_MISSING: object = object()


@overload
def row_form[T](query: SQL[T] | SQLTemplate[T], /) -> TypeForm[T]: ...


@overload
def row_form[T, D](query: SQL[T] | SQLTemplate[T], default: D, /) -> TypeForm[T] | D: ...


def row_form(query: object, default: object = _MISSING, /) -> object:
    """Return the row type ``T`` a ``SQL[T](...)`` or ``SQLTemplate[T](...)`` was built with.

    The type is read from ``__orig_class__``, so it exists only for queries
    constructed as ``SQL[T](...)``. Plain strings, annotation-only
    ``q: SQL[T] = "..."`` and stripped sources carry no runtime type: these
    raise ``TypeError`` unless a ``default`` is given.

    Example:
        >>> row_form(SQL[tuple[int, str]]("--sql\\nSELECT 1, 'a'"))
        tuple[int, str]
        >>> row_form(SQL("--sql\\nSELECT 1"), None) is None
        True
    """
    orig = getattr(query, "__orig_class__", None)
    if orig is not None and (args := get_args(orig)):
        return args[0]
    if default is not _MISSING:
        return default
    raise TypeError(f"{type(query).__name__} has no runtime row type; construct it as SQL[T](...)")
