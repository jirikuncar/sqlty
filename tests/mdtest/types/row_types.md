# Row types

`check` reads row types from source, never importing what a module names. `# rows:` holds
what it reads: each row type of the block, its fields and the type each resolves to.

## Kinds

Each kind of row type, with its fields in order.

```python
from dataclasses import dataclass
from typing import NamedTuple, TypedDict

from pydantic import BaseModel

class User(TypedDict):
    id: int
    name: str

class UserRow(NamedTuple):
    id: int
    name: str
    email: str

@dataclass
class Product:
    id: int
    name: str
    price: float

class UserModel(BaseModel):
    id: int
    name: str
    email: str
# rows: User TypedDict
# rows:   id: int
# rows:   name: str
# rows: UserRow NamedTuple
# rows:   id: int
# rows:   name: str
# rows:   email: str
# rows: Product dataclass
# rows:   id: int
# rows:   name: str
# rows:   price: float
# rows: UserModel BaseModel
# rows:   id: int lax
# rows:   name: str lax
# rows:   email: str lax
```

### Dataclass decorator calls

```python
from dataclasses import dataclass

@dataclass()
class Item:
    id: int

@dataclass(frozen=True)
class Frozen:
    id: int
# rows: Item dataclass
# rows:   id: int
# rows: Frozen dataclass
# rows:   id: int
```

### Dataclass decorators imported under another name

```python
import dataclasses as d
from dataclasses import dataclass as dc

@dc
class A:
    id: int

@dc(frozen=True)
class B:
    id: int

@d.dataclass
class C:
    id: int
# rows: A dataclass
# rows:   id: int
# rows: B dataclass
# rows:   id: int
# rows: C dataclass
# rows:   id: int
```

### Classes that are not row types

A plain class and a row type without fields hold no row type.

```python
from typing import TypedDict

class Foo:
    x: int
    y: str

class Empty(TypedDict):
    pass
# rows: None
```

## Standard-library types

`from datetime import datetime` is the class, not the module.

```python
import datetime
import uuid
from typing import TypedDict

class Event(TypedDict):
    id: int
    created_at: datetime.datetime
    event_date: datetime.date
    token_id: uuid.UUID
# rows: Event TypedDict
# rows:   id: int
# rows:   created_at: datetime.datetime
# rows:   event_date: datetime.date
# rows:   token_id: uuid.UUID
```

```python
from datetime import datetime
from typing import TypedDict

class Event(TypedDict):
    created_at: datetime
# rows: Event TypedDict
# rows:   created_at: datetime -> datetime.datetime
```

## Optional fields keep None

```python
from typing import TypedDict

class User(TypedDict):
    id: int | None
    name: str | None
    email: None | str
# rows: User TypedDict
# rows:   id: int | None
# rows:   name: str | None
# rows:   email: None | str
```

## Fields resolve one by one

An alias, a `type` statement and a class resolve; a name imported from a module `check`
does not read, or defined nowhere, is unknown and leaves the other fields known.

```python
from __future__ import annotations
from datetime import datetime
from typing import TypedDict
from myapp.ids import UserId
import not_installed.sub

UserName = str
type Born = datetime

class Row(TypedDict):
    id: UserId
    name: UserName | None
    created_at: datetime
    born: Born
    other: not_installed.sub.Thing
    missing: Undefined
# rows: Row TypedDict
# rows:   id: UserId -> ?
# rows:   name: UserName | None -> str | None
# rows:   created_at: datetime -> datetime.datetime
# rows:   born: Born -> datetime.datetime
# rows:   other: not_installed.sub.Thing -> ?
# rows:   missing: Undefined -> ?
```

### A name bound only in a function body

A function body is not read for names: `Id` is the module's.

```python
from typing import TypedDict
if c:
    def f():
        Id = str
Id = int
class R(TypedDict):
    a: Id
# rows: R TypedDict
# rows:   a: Id -> int
```

## Bases in another module

A class keeps the fields of a base that a module it imports from defines.

`remote.py`:

```python
from dataclasses import dataclass

@dataclass
class Remote:
    total: int
```

```python
from dataclasses import dataclass
from remote import Remote

@dataclass
class Derived(Remote):
    label: str
# rows: Derived dataclass
# rows:   total: int
# rows:   label: str
```

Two modules that import a name from each other give a base of that name no fields.

`a.py`:

```python
from dataclasses import dataclass
from b import Base

@dataclass
class Other(Base):
    count: int
```

`b.py`:

```python
from a import Base
```

```python
from dataclasses import dataclass
from a import Base

@dataclass
class Derived(Base):
    label: str
# rows: Derived dataclass
# rows:   label: str
```

## Typing generics

`typing`'s aliases of the builtin generics are the builtins, whatever the import;
another module's `List`, or a class of the module, is unknown.

```python
import not_installed
import typing as t
import typing
from typing import List, Dict, Set, FrozenSet, Tuple
from typing import List as L
import typing_extensions
from typing import TypedDict

class Row(TypedDict):
    a: t.List[str]
    b: typing.List[str]
    c: List[str]
    d: L[str]
    e: Dict[str, int]
    f: Set[int]
    g: FrozenSet[int]
    h: Tuple[int, str]
    i: typing_extensions.List[str]
# rows: Row TypedDict
# rows:   a: t.List[str] -> list[str]
# rows:   b: typing.List[str] -> list[str]
# rows:   c: List[str] -> list[str]
# rows:   d: L[str] -> list[str]
# rows:   e: Dict[str, int] -> dict[str, int]
# rows:   f: Set[int] -> set[int]
# rows:   g: FrozenSet[int] -> frozenset[int]
# rows:   h: Tuple[int, str] -> tuple[int, str]
# rows:   i: typing_extensions.List[str] -> list[str]
```

```python
from typing_extensions import List
from typing import TypedDict

class Row(TypedDict):
    x: List[str]
# rows: Row TypedDict
# rows:   x: List[str] -> list[str]
```

```python
from mylib import List
from typing import TypedDict

class Row(TypedDict):
    x: List[str]
# rows: Row TypedDict
# rows:   x: List[str] -> ?
```

```python
from typing import TypedDict
class List: ...

class Row(TypedDict):
    x: List[str]
# rows: Row TypedDict
# rows:   x: List[str] -> ?
```

## Field annotations

Tuples, `Any` however imported.

```python
import typing, typing as t
from typing import Any, Tuple, TypedDict

class Row(TypedDict):
    f0: tuple[int, str]
    f1: tuple[list[int], str]
    f2: Any
    f3: t.Any
    f4: typing.Tuple[int]
    f5: Tuple[int]
# rows: Row TypedDict
# rows:   f0: tuple[int, str]
# rows:   f1: tuple[list[int], str]
# rows:   f2: Any -> typing.Any
# rows:   f3: t.Any -> typing.Any
# rows:   f4: typing.Tuple[int] -> tuple[int]
# rows:   f5: Tuple[int] -> tuple[int]
```

### Nested format specs

CPython's tokenizer limits format specs to two levels within one f-string; an f-string
nested in a field starts its own count.

```python
from typing import Annotated, TypedDict

class Row(TypedDict):
    a: Annotated[int, f'{r:{(lambda:f'{f'{'':}':{''}}')}}']
# rows: Row TypedDict
# rows:   a: Annotated[int, f'''{r:{(lambda: f"""{f"{'':}":{''}}""")}}'''] -> int
```

## NewType

Only a `NewType` of a type expression, named as its variable, is one.

```python
from typing import NewType, TypedDict

A = NewType("A", int)
B = NewType("B", list[str] | None)
C = NewType("Other", int)
D = NewType("D", print("x") or int)
E = NewType("E", f())
F = NewType("F", int + str)

class Row(TypedDict):
    a: A
    b: B
    c: C
    d: D
    e: E
    f: F
# rows: Row TypedDict
# rows:   a: A -> __main__.A
# rows:   b: B -> __main__.B
# rows:   c: C -> ?
# rows:   d: D -> ?
# rows:   e: E -> ?
# rows:   f: F -> ?
```

## Functional forms

A functional `NamedTuple` with a field that is not a pair is skipped.

```python
from typing import NamedTuple
R = NamedTuple('R', [('a', int), 'b'])
# rows: None
```

```python
from typing import NamedTuple, TypedDict
X = TypedDict('X', {1: int})
N = NamedTuple('N', [('a', int, 1)])
P = NamedTuple('P', [('a', int), ('b', str)])
T = TypedDict('T', {'a': int, 'b': str}, total=False)
# rows: P NamedTuple
# rows:   a: int
# rows:   b: str
# rows: T TypedDict
# rows:   a?: int
# rows:   b?: str
```
