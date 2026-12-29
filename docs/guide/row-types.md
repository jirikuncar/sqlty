---
description: How to replace inferred tuple rows with a TypedDict, NamedTuple, dataclass, Pydantic model or Protocol, and have sqlty check it against the query columns.
---

# Row types

`sqlty rewrite` writes `SQL[tuple[...]]`. You can replace the tuple with a
named row type, and `sqlty check` validates it against the query columns.
Supported forms are `TypedDict`, `NamedTuple`, `@dataclass`, Pydantic
`BaseModel` and `Protocol`. `TypedDict` and `NamedTuple` work in their functional forms too:
`TypedDict("User", {"id": int})` and `NamedTuple("User", [("id", int)])`.

## Named rows

```python
from dataclasses import dataclass
from typing import NamedTuple, TypedDict

from pydantic import BaseModel
from sqlty import SQL

class UserDict(TypedDict):
    id: int
    name: str

class UserTuple(NamedTuple):
    id: int
    name: str

@dataclass
class User:
    id: int
    name: str

class UserModel(BaseModel):
    id: int
    name: str

a = SQL[UserDict]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
b = SQL[UserTuple]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
c = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
d = SQL[UserModel]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# error:
```

`# error:` lines sit above the line `sqlty check` reports on, warnings
included; a bare `# error:` means it reports nothing.

A row type defined later in the module can be named by a string, as a
forward reference: `SQL["User"](...)` is checked as `SQL[User](...)`.

!!! warning "Do not strip files with row types"
    `sqlty strip` turns `SQL[User](...)` back into a plain string, and the
    next `rewrite` writes `SQL[tuple[...]]`. Edit such files in place; see
    [Editing queries](writing-queries.md#editing-queries).

## Generated row classes

With `row-style`, `rewrite` and `check --fix` write the class for you, so fields are read by
name. `"namedtuple"`, `"typeddict"`, `"dataclass"` and `"pydantic"` pick its form;
`"tuple"`, the default, keeps `SQL[tuple[...]]`.

```toml
[tool.sqlty]
row-style = "namedtuple"
param-types = false
```

```python
from sqlty.drivers.psycopg import execute

GET_USER = "--sql\nSELECT id::INTEGER, name::TEXT FROM users WHERE id = %s"
user = execute(conn, GET_USER, (1,)).fetchone()
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file: from sqlty.drivers.psycopg import execute
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class GetUserRow(typing.NamedTuple):
# rewritten-file:     id: int
# rewritten-file:     name: str
# rewritten-file:
# rewritten-file:
# rewritten-file:
# rewritten-file: GET_USER = SQL[GetUserRow]("--sql\nSELECT id::INTEGER, name::TEXT FROM users WHERE id = %s")
# rewritten-file: user = execute(conn, GET_USER, (1,)).fetchone()
```

The class is named after the query's target and written after the imports, under a
`# sqlty: generated` line; `sqlty strip` removes it. Only a module-level query that rewrite
wraps gets one, and only when the `sqlty.drivers` helpers that build rows as the class
(psycopg and rustmy `execute`, asyncpg `fetch` and `fetchrow`) are its only uses: a query
also passed to `cursor.execute`, whose rows are tuples, keeps `SQL[tuple[...]]`. So does a
query with a column that is no field name, such as `count(*)` or a name used twice.

When the query changes, `check` reports the class's stale fields, and with `row-style` set,
`rewrite` and `check --fix` rewrite them, keeping the class's name and form. A class
without the marker, one two queries share, or one with more than fields is never rewritten.
A class row type passed to `cursor.execute` or asyncpg's `fetch`, generated or your own, is
reported by [`tuple-rows`](../reference/rules/tuple-rows.md).

!!! warning "Rows change at runtime"
    The helpers build each row as the class, so only `"namedtuple"` keeps `row[0]` and
    `id, name = row` working. A `TypedDict` row is a `dict`, so unpacking it gives its keys,
    and a dataclass or Pydantic row cannot be indexed or unpacked.

## What is checked

`TypedDict`, `@dataclass` and Pydantic `BaseModel` fields are matched to
columns by name, as psycopg's `dict_row`, `class_row` and `kwargs_row` pass
them, so the order of fields and columns does not matter. A column's name is
the one the database returns: MySQL and SQLite keep the case a column is
declared with in `SELECT *`, and SQLite also for a column named in the select
list, while PostgreSQL folds an unquoted name to lower case.

1. Field count
   ([`column-count-mismatch`](../reference/rules/column-count-mismatch.md),
   error), counting only required fields as the minimum.
2. Field types
   ([`column-type-mismatch`](../reference/rules/column-type-mismatch.md),
   error).
3. Columns without a field and required fields without a column
   ([`typeddict-key-mismatch`](../reference/rules/typeddict-key-mismatch.md),
   error).

A field with a default, and a `NotRequired` key, may be missing from the
query. A `ClassVar`, a dataclass's `KW_ONLY` marker and `field(init=False)`
fields, and a Pydantic model's private `_attributes` are not fields: the
constructor takes no argument for them. A row type that extends one defined
earlier in the module, or imported from a checked module, inherits its fields,
and a model its `extra` setting. A column without a field is an error: a TypedDict and a dataclass
reject it, and a Pydantic model drops it by default (`extra="ignore"`), so it is
fetched for nothing. Only a model with `extra="allow"` keeps it.

```python
from dataclasses import dataclass
from typing import TypedDict

from pydantic import BaseModel
from sqlty import SQL

class User(TypedDict):
    name: str
    id: int

@dataclass
class Account:
    id: int
    name: str
    email: str | None = None

class Profile(BaseModel):
    id: int

class Short(TypedDict):
    id: int

class Typed(TypedDict):
    id: str
    name: str

reordered = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
optional = SQL[Account]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# error: [typeddict-key-mismatch] "Profile has no field for query column 'name'"
dropped = SQL[Profile]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# error: [column-count-mismatch] "Short has 1 fields but query returns 2 columns"
c = SQL[Short]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# error: [column-type-mismatch] "Typed.id is str but query column 'id' infers int"
a = SQL[Typed]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
```

`NamedTuple` fields are matched by position, in this order:

1. Field count
   ([`column-count-mismatch`](../reference/rules/column-count-mismatch.md),
   error).
2. Field types
   ([`column-type-mismatch`](../reference/rules/column-type-mismatch.md),
   error).
3. Field names against column names or aliases
   ([`column-name-mismatch`](../reference/rules/column-name-mismatch.md),
   warning).

```python
from typing import NamedTuple
from sqlty import SQL

class User(NamedTuple):
    id: str
    name: str

class Account(NamedTuple):
    user_id: int
    name: str

class Short(NamedTuple):
    id: int

# error: [column-type-mismatch] "User.id is str but query column 'id' infers int"
a = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# error: [column-name-mismatch] "Account.user_id doesn't match query column 'id'"
b = SQL[Account]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
# error: [column-count-mismatch] "Short has 1 fields but query returns 2 columns"
c = SQL[Short]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
```

A field passes the type check when it can hold the column's values: `Any`, a
union containing `Any` or the column type, and `float` for an `int` column
are all accepted, but `bool` for an `int` column is not. A `NewType` is
accepted wherever its supertype is, unless [`types`](../reference/configuration.md#types)
ties it to a column, and a parametrised generic such as
`list[str]` or `dict[str, int]` for a column that infers `list` or `dict`
(element types are not compared). A JSON column infers `Any`, so any field
accepts it.

Annotations are read from source, one field at a time, and never evaluated, so
`from datetime import datetime` matches a `TIMESTAMP` column just like
`datetime.datetime` does. Aliases from the same module (`UserName = str`,
`type UserName = str`), string annotations and `from __future__ import annotations`
work too. A field whose annotation cannot be resolved, such as one imported from a
module outside the checked paths, is unknown and never reported; the other fields
are still checked:

```python
from datetime import datetime
from typing import NamedTuple
from uuid import UUID
from sqlty import SQL

class Event(NamedTuple):
    id: int
    created_at: datetime
    token: UUID

q = SQL[Event]("--sql\nSELECT id::INTEGER, created_at::TIMESTAMP, token::UUID FROM events")
# error:
```

### Row types from other modules

Row types usually live in a models module. `SQL[User](...)` with `User`
imported from another module of the checked paths is checked like a local
one: `from pkg.models import User [as U]`, `import pkg.models as m`
(`SQL[m.User]`), relative imports and `__init__.py` re-exports all resolve.
The module is read from its source, never imported. As in Python, a module in
a folder without `__init__.py` (other than the project directory or its `src`)
is importable by its bare name only from modules of that folder, so
`scripts/helpers.py` and `tools/helpers.py` each serve their own folder. A
folder without `__init__.py` below it is imported by its dotted path:
`scripts/lib/rows.py` is `lib.rows` for `scripts/run.py`.

```text
# pkg/models.py
class User(TypedDict):
    id: str

# app.py
from pkg.models import User
q = SQL[User]("--sql\nSELECT 1::INTEGER AS id")  # column-type-mismatch
```

Run `sqlty check` on a path that holds both files, such as the project root.

### Types from other modules

`sqlty check` also resolves a field annotated with a name imported from
another module of the checked paths, such as the shared `NewType` ID types of
an application. The module is read from its source and never imported: its
module-level `X = NewType("X", T)`, `X = Literal[...]`, `type X = ...`,
`X: TypeAlias = ...` and plain `X = <type expression>` are followed through
any number of further imports, aliases and `__init__.py` re-exports, and
import cycles are cut. `from pkg.ids import UserId [as U]`,
`import pkg.ids as ids` (`ids.UserId`) and relative imports all work.

```text
# pkg/ids.py
UserId = NewType("UserId", int)

# app.py
class User(TypedDict):
    id: UserId   # accepted for an int column, reported for a text column
```

A module is parsed only when a row type names something from it, and only once
per run. A name from a module outside the checked paths, or one that is not a
type definition, stays unknown and is never reported.

`check` never imports or runs the code it checks, not even the standard library or
pydantic. Standard-library classes come from the class graph of
[typeshed](https://github.com/python/typeshed), the stubs type checkers read, and
[Pydantic types](#pydantic-types) from a table, so a module with import-time side
effects is not triggered by `sqlty check`. From Python, pass a `HelperIndex`
filled with the modules (`index.add("pkg.ids", source)`) and the checked source with
its module name: `check_source(ParsedSource(source, "pkg.app"), Settings(helpers=index))`.

### Classes

A field annotated with a class of the checked paths that is not a row type takes
what its bases take, as a type checker sees it. `class Email(str)` is a `str`, but
a `str` is not an `Email`, so a `TEXT` column doesn't fit an `Email` field: the
driver returns a plain `str`.

```python
import enum
from typing import TypedDict
from sqlty import SQL

class Email(str):
    pass

class Color(enum.StrEnum):
    RED = "red"

class Contact(TypedDict):
    email: Email
    color: Color

# error: [column-type-mismatch] "Contact.email is Email but query column 'email' infers str"
# error: [column-type-mismatch] "Contact.color is Color but query column 'color' infers str"
q = SQL[Contact]("--sql\nSELECT 'a@b.co'::TEXT AS email, 'red'::TEXT AS color")
```

A Pydantic model validates an enum by value, so a field typed with a `str` enum the module
defines is compared as a `Literal` of its members' values
([`literal-mismatch`](../reference/rules/literal-mismatch.md)); other enum fields are not
compared.
A class with an unknown base, a decorator, a `metaclass=` or other keyword, type
parameters, or a `__get_pydantic_core_schema__` hook is unknown and never reported.

## Protocols

A `Protocol` row type says which attributes a row has, not how it is built.
Each attribute is matched to the column of its name, and the query may return
more columns than the protocol lists. At runtime the
[psycopg helpers](psycopg.md) build such rows with `namedtuple_row`, which
gives every column as an attribute; `class_row` cannot build a Protocol.

```python
from typing import Protocol

import psycopg
from sqlty import SQL
from sqlty.drivers.psycopg import execute

class Named(Protocol):
    id: int
    name: str

query = SQL[Named]("--sql\nSELECT 1::INTEGER AS id, 'ada'::TEXT AS name, now() AS seen")

with psycopg.connect("dbname=app") as conn:
    row = execute(conn, query).fetchone()  # Named | None
    if row is not None:
        print(row.id, row.name)  # 1 ada
# error:
```

`sqlty check` reports a missing attribute and a type mismatch:

```python
from typing import Protocol

from sqlty import SQL

class Named(Protocol):
    id: int
    name: str

# error: [typeddict-key-mismatch] "Named.name is required but missing from query"
bad = SQL[Named]("--sql\nSELECT 1::INTEGER AS id, 'x'::TEXT AS title")
# error: [column-type-mismatch] "Named.id is int but query column 'id' infers str"
wrong = SQL[Named]("--sql\nSELECT 'x'::TEXT AS id, 'ada'::TEXT AS name")
```

Only annotated attributes count; methods and properties are not read.

## Composite columns

A column of a PostgreSQL composite type (`CREATE TYPE point2 AS (x int, y int)`)
is typed as a `tuple` of its fields, `tuple[int | None, int | None]`: a composite
field can be NULL unless its type is a domain with `NOT NULL` or `CHECK (VALUE IS NOT NULL)`,
and nested composites and arrays of them are typed the same way. psycopg returns the column as text unless you register the type;
`register_composite` then builds the class you give it. When a field of your row
type, or an item of `SQL[tuple[...]]`, is annotated with a row type (`NamedTuple`,
dataclass, `TypedDict`, Pydantic model), or with `list[...]` of one for an array of
composites, `sqlty check` compares the composite's fields with it, as it compares
query columns with a row type. To read the fields as columns instead, select `(p).*`.

| Class | `register_composite(info, conn, ...)` |
|-------|----------------------------------------|
| `tuple` | `factory=lambda *values: tuple(values)` |
| `NamedTuple`, dataclass | `factory=Point` |
| `TypedDict`, Pydantic model | `make_object=lambda values, info: Point(**dict(zip(info.field_names, values)))` |

To pass a dataclass, `TypedDict` or model as a parameter, also give `make_sequence`. A class in
`SQL[R, P]` given for a composite parameter is compared with the composite's fields too, as is a
tuple or an instance of the class passed to `execute`.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TYPE point2 AS (x INTEGER, y INTEGER);
CREATE TABLE shapes (id INTEGER PRIMARY KEY, p point2);
```

```python
from typing import NamedTuple, TypedDict

import psycopg
from psycopg.types.composite import CompositeInfo, register_composite
from sqlty import SQL
from sqlty.drivers.psycopg import execute

class Point(NamedTuple):
    x: int | None
    y: int | None

class Shape(TypedDict):
    id: int
    p: Point | None

query = SQL[Shape]("--sql\nSELECT id, p FROM shapes")

with psycopg.connect("dbname=app") as conn:
    register_composite(CompositeInfo.fetch(conn, "point2"), conn, Point)
    shapes = execute(conn, query).fetchall()  # list[Shape], p a Point
```

A field type that does not match is reported with the composite's name:
`Shape.p.y is str but composite point2 field 'y' infers int`.

With [`row-style`](#generated-row-classes) set, `rewrite` and `check --fix` write a class
per composite type in that style, named after the type (`point2` gets `Point2`), and every
query of the file they change that reads the type as a `tuple` uses it, so psycopg needs
one `register_composite` call per type. A composite with a field that cannot be a field
name keeps its `tuple`. asyncpg returns a composite as a `Record`, not the class.

## Pydantic aliases and extra columns

A Pydantic model validates a row by alias, so a column is matched to a field by
its `Field(alias="id")` or `Field(validation_alias="id")` string (also inside
`Annotated`). With `populate_by_name=True` either the alias or the field name
fills the field. A column without a field is an error unless the model sets
`ConfigDict(extra="allow")` (or `class Config: extra = "allow"`). Aliases
and the config are read from the class source, so Pydantic need not be
installed; a config that cannot be read there, such as `model_config = SHARED`,
may allow extra columns and leaves them unreported. A model nested in a JSON column
reads the object's keys the same way.

```python
from pydantic import BaseModel, ConfigDict, Field
from sqlty import SQL

class User(BaseModel):
    model_config = ConfigDict(extra="forbid")
    user_id: int = Field(alias="id")

ok = SQL[User]("--sql\nSELECT id::INTEGER FROM users")
# error: [typeddict-key-mismatch] "User has no field for query column 'name'"
bad = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
```

`AliasChoices`, `AliasPath`, a non-literal alias and `alias_generator` make a
field's names unknown: it is not reported as missing, and columns without a field
are no longer reported.

## Pydantic lax mode

A Pydantic model or `pydantic.dataclasses.dataclass` converts values in its
default lax mode, so its fields also accept the columns Pydantic converts: a
`Decimal` or `float` column for `int`, an `int` or `float` column for
`Decimal`, an `int` column for `bool` and a `date` column for `datetime`.
Value-dependent conversions (a whole `Decimal`, 0 or 1 for `bool`) are
accepted because the schema cannot rule them out. Strict mode keeps reporting
them: `ConfigDict(strict=True)` (or `class Config: strict = True`),
`Field(strict=True)`, `Annotated[int, Strict()]` and the `StrictInt`,
`StrictFloat`, `StrictBool` and `StrictStr` types. TypedDict, NamedTuple and
dataclass rows are not converted.

```python
from pydantic import BaseModel, ConfigDict, Field
from sqlty import SQL

class Totals(BaseModel):
    total: int

class StrictTotals(BaseModel):
    model_config = ConfigDict(strict=True)
    total: int
    count: int = Field(strict=False)

# error: [nullable-mismatch] "Totals.total is int but query column 'total' can be NULL"
ok = SQL[Totals]("--sql\nSELECT sum(id::BIGINT) AS total FROM users")
# error: [column-type-mismatch] "StrictTotals.total is int but query column 'total' infers decimal.Decimal"
# error: [nullable-mismatch] "StrictTotals.count is int but query column 'count' can be NULL"
bad = SQL[StrictTotals]("--sql\nSELECT sum(id::BIGINT) AS total, sum(id::BIGINT) AS count FROM users")
```

A field a validator converts first (`BeforeValidator`, `PlainValidator`, `WrapValidator`, or
`@field_validator` and `@model_validator` with their `mode`) can take any column, so its type
and nullability are not checked:

```python
from typing import Annotated

from pydantic import BaseModel, BeforeValidator

from sqlty import SQL


class Clock(BaseModel):
    at: Annotated[str, BeforeValidator(str)]


# error:
q = SQL[Clock]("--sql\nSELECT now() AS at")
```

## Pydantic types

```python
from typing import TypedDict
from pydantic import AnyUrl, BaseModel, EmailStr, PositiveInt
from sqlty import SQL

class Profile(BaseModel):
    email: EmailStr
    homepage: AnyUrl
    visits: PositiveInt

class ProfileRow(TypedDict):
    email: EmailStr
    homepage: AnyUrl

# error: [column-type-mismatch] "Profile.visits is PositiveInt but query column 'visits' infers str"
model = SQL[Profile]("--sql\nSELECT 'a@b.co'::TEXT AS email, 'https://a.co'::TEXT AS homepage, 'x'::TEXT AS visits")
# error: [column-type-mismatch] "ProfileRow.homepage is AnyUrl but query column 'homepage' infers str"
row = SQL[ProfileRow]("--sql\nSELECT 'a@b.co'::TEXT AS email, 'https://a.co'::TEXT AS homepage")
```

`check` reads Pydantic's types from a table of its own, without importing
pydantic, so the result is the same whether pydantic is installed or
not. Each type has two readings:

- A Pydantic model or `pydantic.dataclasses.dataclass` validates its input, so a
  field takes the columns Pydantic validates into it: `AnyUrl` takes a `str`,
  `ByteSize` an `int` or a `str`, and lax mode adds its conversions.
- A `TypedDict`, `NamedTuple` or plain dataclass holds what the driver returns, so
  a field is the type a type checker sees: `EmailStr` is a `str`, and `AnyUrl` is a
  class no column holds.

| Types | Type checker | Model input |
|-------|--------------|-------------|
| `PositiveInt`, `NegativeInt`, `NonNegativeInt`, `NonPositiveInt`, `conint()` | `int` | `int` |
| `PositiveFloat`, `NegativeFloat`, `NonNegativeFloat`, `NonPositiveFloat`, `FiniteFloat`, `confloat()` | `float` | `float` |
| `condecimal()` | `Decimal` | `Decimal` |
| `AwareDatetime`, `NaiveDatetime`, `PastDatetime`, `FutureDatetime` | `datetime` | `datetime` |
| `PastDate`, `FutureDate`, `condate()` | `date` | `date` |
| `UUID1`, `UUID3` to `UUID8` | `UUID` | `UUID` |
| `EmailStr`, `constr()` | `str` | `str` |
| `conbytes()` | `bytes` | `bytes` |
| `Base64Str`, `Base64UrlStr` | `str` | `str` or `bytes` |
| `Base64Bytes`, `Base64UrlBytes` | `bytes` | `str` or `bytes` |
| `SecretStr`, `SecretBytes` | the class | `str` or `bytes` |
| `AnyUrl`, `HttpUrl`, the other URL types, and the `Dsn` types | the class | `str` |
| `NameEmail`, `PaymentCardNumber` | the class | `str` |
| `ByteSize` | the class, an `int` | `int` or `str` |
| `IPvAnyAddress`, `IPvAnyNetwork`, `IPvAnyInterface` | the `ipaddress` classes | those, the narrower ones, or `str` |
| `Json`, `Json[T]` | `T` | `str` or `bytes` |
| `JsonValue`, `conlist()` | JSON values, `list` | JSON values, `list` |

The `Strict*` types are read as their base type in strict mode. Other names, such
as `FilePath` and `conset()`, are unknown: `check` does not report their fields.

## Rows validated with Pydantic

A `TypedDict`, `NamedTuple` or dataclass row is checked against what the driver
returns, since a plain driver does not convert values. When your code validates the
row with Pydantic, such as `TypeAdapter(User).validate_python(row)`, the row gets
what Pydantic converts. Name it in [`coerce-row-types`](../reference/configuration.md#coerce-row-types)
to read it as a `BaseModel`: in [lax mode](#pydantic-lax-mode), and with
[Pydantic types](#pydantic-types) taking their model input.

```toml
[tool.sqlty]
schema = "schema.sql"
coerce-row-types = ["app.rows.User"]
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, tags TEXT[] NOT NULL, token TEXT NOT NULL);
```

`app/rows.py`:

```python
from dataclasses import dataclass
from typing import TypedDict
from pydantic import SecretStr

class User(TypedDict):
    id: int
    tags: tuple[str, ...]
    token: SecretStr

@dataclass
class Account:
    id: int
    tags: tuple[str, ...]
    token: SecretStr
```

```python
from sqlty import SQL
from app.rows import Account, User

users = SQL[User]("--sql\nSELECT id, tags, token FROM users")
# error: [column-type-mismatch] "Account.tags is tuple[str, ...] but query column 'tags' infers list[str]"
# error: [column-type-mismatch] "Account.token is SecretStr but query column 'token' infers str"
accounts = SQL[Account]("--sql\nSELECT id, tags, token FROM users")
```

`User` takes the `list` psycopg returns for `tags` and the `str` for `token`.
`Account` is not listed, so it stays strict. Each name is the module that defines the
row, then its class name; a row imported elsewhere is still named by its defining module.

## Defaults in `Annotated`

A field whose `Annotated` metadata holds `Field(default=...)` or
`Field(default_factory=...)` (Pydantic, or a dataclass `field(...)` with a
default) is optional for every row type, TypedDict included, as is common when
rows are validated by `TypeAdapter(Row)` after psycopg builds them. A bare
`Field()` or `Field(...)` stays required.

```python
from typing import Annotated, TypedDict
from pydantic import Field
from sqlty import SQL

class User(TypedDict):
    id: int
    tags: Annotated[list[str], Field(default_factory=list)]

# error:
query = SQL[User]("--sql\nSELECT id::INTEGER FROM users")
```

## TypedDict qualifiers

`ReadOnly`, `Required` and `NotRequired` are looked through before types are
compared. A `NotRequired` key may be missing from the query:

```python
from typing import NotRequired, ReadOnly, TypedDict
from sqlty import SQL

class User(TypedDict):
    id: ReadOnly[int]
    name: NotRequired[str]

ok = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
short = SQL[User]("--sql\nSELECT id::INTEGER FROM users")
# error:
```

## Closed TypedDicts

Open and closed TypedDicts ([PEP 728](https://peps.python.org/pep-0728/):
`closed=True`, `extra_items=Never`, or a subclass of either) are both matched
by key; `closed=True` states the intent, and `extra_items=T` (below) is what
admits extra columns. Undeclared columns and missing required keys are
[`typeddict-key-mismatch`](../reference/rules/typeddict-key-mismatch.md)
errors:

```python
from typing import NotRequired, TypedDict
from sqlty import SQL

class User(TypedDict, closed=True):
    id: int
    name: str
    email: NotRequired[str]

reordered = SQL[User]("--sql\nSELECT name::TEXT, id::INTEGER FROM users")
# error: [typeddict-key-mismatch] "User has no key for query column 'phone'"
extra = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT, phone::TEXT FROM users")
# error: [typeddict-key-mismatch] "User.name is required but missing from query"
missing = SQL[User]("--sql\nSELECT id::INTEGER, email::TEXT FROM users")
```

With `extra_items=T`, extra columns are allowed and must have type `T`:

```python
from typing import ReadOnly, TypedDict
from sqlty import SQL

class Metrics(TypedDict, extra_items=ReadOnly[int]):
    day: str

counts = SQL[Metrics]("--sql\nSELECT day::TEXT, views::INTEGER, clicks::INTEGER FROM stats")
# error: [column-type-mismatch] "Metrics.ratio is extra_items int but query column 'ratio' infers float"
ratio = SQL[Metrics]("--sql\nSELECT day::TEXT, ratio::FLOAT FROM stats")
```

## TypedDict inheritance

Subclasses must respect a base's openness (PEP 728). Violations are
[`typeddict-inheritance`](../reference/rules/typeddict-inheritance.md) errors
on the subclass:

- A closed base admits no new keys, no `extra_items` and no `closed=False`.
- A base with mutable `extra_items` must be kept exactly: no `closed=True`,
  `extra_items=Never`, `ReadOnly` or other type. New keys must be
  `NotRequired` and of that type.
- A base with `ReadOnly` `extra_items` may be narrowed or closed; new keys
  must be assignable to its type.
- Keys brought in by a sibling base count as new.

```python
from typing import NotRequired, TypedDict
from sqlty import SQL

class Base(TypedDict, closed=True):
    id: int

# error: [typeddict-inheritance] "User cannot add key 'name' to closed base Base"
class User(Base):
    name: str

class Counters(TypedDict, extra_items=int):
    id: int

class Page(Counters):
    views: NotRequired[int]

# error: [typeddict-inheritance] "Bad.clicks must be NotRequired: base Counters has extra_items int"
class Bad(Counters):
    clicks: int

a = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
b = SQL[Page]("--sql\nSELECT id::INTEGER, views::INTEGER FROM pages")
c = SQL[Bad]("--sql\nSELECT id::INTEGER, clicks::INTEGER FROM pages")
```

A rejected override keeps the base's openness, so the subclass's keys are
still matched against the query. Only bases spelled as bare names, defined in
the same file or imported from a checked module, are checked, and types are compared only when the
answer is certain (plain classes and unions of them, with `int` to `float`
to `complex` promotion).

## Aliases and generic row types

A row type named through a module-level alias (`type Row = ...`, `Row: TypeAlias = ...`,
`Row = tuple[...]` or `Row = OtherRow`) is checked as what it names, and a generic class
with its type arguments applied, so one class can serve several queries:

```python
from typing import TypedDict

from sqlty import SQL

class Page[T](TypedDict):
    total: int
    items: list[T]

type Pair = tuple[int, str]

ids = SQL[Page[int]]("--sql\nSELECT count(*) AS total, coalesce(array_agg(id), '{}')::INTEGER[] AS items FROM users")
# error: [column-type-mismatch] "Pair item 1 is str but query column 'id' infers int"
pair = SQL[Pair]("--sql\nSELECT id::INTEGER, id::INTEGER FROM users")
```

A generic alias (`type Rows[T] = list[T]`) is not resolved.

## The row type at runtime

`SQL[T](...)` records `T` on the instance.
[`row_form`](../reference/python-api.md#row_formquery-default) returns it:

```python
from sqlty import SQL, row_form

query = SQL[tuple[int, str]]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
row_form(query)  # tuple[int, str]
row_form("--sql\nSELECT 1::INTEGER", None)  # None
```

Only an instance built as `SQL[T](...)` carries `T`. A plain string,
`SQL("...")`, an annotation-only `q: SQL[T] = "..."` and the result of string
operations such as `query + " LIMIT 1"` do not: `row_form` raises
`TypeError` for them unless you pass a default. The
[psycopg helpers](psycopg.md) use `row_form` to pick a row factory.

## Nullable columns

A column that can be NULL infers `T | None` (see
[Nullability](schema-inference.md#nullability)). A field that is not optional is
[`nullable-mismatch`](../reference/rules/nullable-mismatch.md), an error by default. A field
annotated `T | None` is accepted for a column that cannot be NULL: only
[`redundant-optional`](../reference/rules/redundant-optional.md), off by default, reports
that.

## Literal columns

A column with known values (an enum, a `CHECK (col IN (...))`, a `CASE` over constants; see
[Literal values](schema-inference.md#literal-values)) infers a `typing.Literal`. A field
annotated `str` or `int` takes it. A field annotated with a `Literal` must list every value:
a missing one is [`literal-mismatch`](../reference/rules/literal-mismatch.md), an error by
default. Values the `Literal` lists that the column never takes are
[`redundant-literal`](../reference/rules/redundant-literal.md), off by default, because one
alias often serves several queries that each return some of its values.

## Limitations

- A row type imported from a module outside the checked paths is skipped
  silently.
- A column with neither a cast nor a schema type has an unknown type: the
  query is not wrapped by `rewrite` (`SQL[UNTYPED]` with
  [`untyped = "sentinel"`](untyped.md)), and `check` does not compare the
  column with the field type.
- Validation is static. Nothing checks rows at runtime; use Pydantic if you
  need that.

Example project:
[`examples/04_check_and_types/`](https://github.com/jirikuncar/sqlty/tree/main/examples/04_check_and_types).
