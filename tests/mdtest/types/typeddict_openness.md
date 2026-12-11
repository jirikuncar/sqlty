# TypedDict keys and openness

Qualifiers (`NotRequired`, `ReadOnly`) and PEP 728's `closed` and `extra_items`, with what
a subclass inherits. A `?` after a field marks a key that is not required.

## Qualifiers

`extra_items=ReadOnly[Never]` closes the type. A subclass inherits keys and openness;
`closed=False` cannot reopen a base with `extra_items`.

```python
from typing import Never, NotRequired, ReadOnly, TypedDict

class Row(TypedDict, closed=True):
    id: ReadOnly[int]
    note: NotRequired[ReadOnly[str]]

class Extra(TypedDict, extra_items=ReadOnly[int]):
    day: str

class Sealed(TypedDict, extra_items=ReadOnly[Never]):
    id: int

class Child(Row):
    note: ReadOnly[str]

class GrandChild(Child):
    pass

class ExtraChild(Extra):
    pass

class Reopened(Extra, closed=False):
    pass
# rows: Row TypedDict closed
# rows:   id: int
# rows:   note?: str
# rows: Extra TypedDict extra_items=ReadOnly[int]
# rows:   day: str
# rows: Sealed TypedDict closed
# rows:   id: int
# rows: Child TypedDict closed owner=Row bases=Row
# rows:   id: int
# rows:   note: str
# rows: GrandChild TypedDict closed owner=Row bases=Child
# rows:   id: int
# rows:   note: str
# rows: ExtraChild TypedDict extra_items=ReadOnly[int] owner=Extra bases=Extra
# rows:   day: str
# rows: Reopened TypedDict extra_items=ReadOnly[int] owner=Extra bases=Extra
# rows:   error: Reopened cannot set closed=False: base Extra has extra_items
# rows:   day: str
```

## Inheritance errors

A subclass that breaks its base's openness keeps the base's: `owner` names the class
that sets it.

```python
from typing import NotRequired, ReadOnly, TypedDict

class Closed(TypedDict, closed=True):
    id: int

class AddsKey(Closed):
    name: str

class Widens(Closed, extra_items=str):
    id: int

class Mutable(TypedDict, extra_items=int | None):
    id: int

class Seals(Mutable, closed=True):
    id: int

class Retypes(Mutable, extra_items=str):
    id: int

class RequiredKey(Mutable):
    views: int | None

class WrongKey(Mutable):
    views: NotRequired[str]

class Scores(TypedDict, extra_items=ReadOnly[int]):
    id: int

class Floats(Scores):
    score: float

class Narrows(Scores, extra_items=bool):
    id: int

class Loosens(Scores, extra_items=str):
    id: int
# rows: Closed TypedDict closed
# rows:   id: int
# rows: AddsKey TypedDict closed owner=Closed bases=Closed
# rows:   error: AddsKey cannot add key 'name' to closed base Closed
# rows:   id: int
# rows:   name: str
# rows: Widens TypedDict closed owner=Closed bases=Closed
# rows:   error: Widens cannot set extra_items=str: base Closed is closed
# rows:   id: int
# rows: Mutable TypedDict extra_items=int | None
# rows:   id: int
# rows: Seals TypedDict extra_items=int | None owner=Mutable bases=Mutable
# rows:   error: Seals cannot set closed=True: base Mutable has mutable extra_items int | None
# rows:   id: int
# rows: Retypes TypedDict extra_items=int | None owner=Mutable bases=Mutable
# rows:   error: Retypes cannot set extra_items=str: base Mutable has mutable extra_items int | None
# rows:   id: int
# rows: RequiredKey TypedDict extra_items=int | None owner=Mutable bases=Mutable
# rows:   error: RequiredKey.views must be NotRequired: base Mutable has extra_items int | None
# rows:   id: int
# rows:   views: int | None
# rows: WrongKey TypedDict extra_items=int | None owner=Mutable bases=Mutable
# rows:   error: WrongKey.views is str but base Mutable has extra_items int | None
# rows:   id: int
# rows:   views?: str
# rows: Scores TypedDict extra_items=ReadOnly[int]
# rows:   id: int
# rows: Floats TypedDict extra_items=ReadOnly[int] owner=Scores bases=Scores
# rows:   error: Floats.score is float but base Scores has read-only extra_items int
# rows:   id: int
# rows:   score: float
# rows: Narrows TypedDict extra_items=bool bases=Scores
# rows:   id: int
# rows: Loosens TypedDict extra_items=ReadOnly[int] owner=Scores bases=Scores
# rows:   error: Loosens cannot set extra_items=str: base Scores has read-only extra_items int
# rows:   id: int
```

## Extra items

```python
from typing import Annotated, Generic, NamedTuple, ReadOnly, TypedDict, TypeVar
T = TypeVar('T')
class A(TypedDict, extra_items=Unknown):
    a: int
class B(A, closed=True):
    b: int
class C(TypedDict, extra_items=int):
    a: int
class D(C, extra_items=int):
    b: int
# rows: A TypedDict extra_items=Unknown -> ?
# rows:   a: int
# rows: B TypedDict extra_items=Unknown -> ? owner=A bases=A
# rows:   error: B cannot set closed=True: base A has mutable extra_items Unknown
# rows:   error: B.b must be NotRequired: base A has extra_items Unknown
# rows:   a: int
# rows:   b: int
# rows: C TypedDict extra_items=int
# rows:   a: int
# rows: D TypedDict extra_items=int bases=C
# rows:   error: D.b must be NotRequired: base C has extra_items int
# rows:   a: int
# rows:   b: int
```

```python
from typing import ReadOnly, TypedDict
class A(TypedDict, extra_items=ReadOnly[int]):
    a: int
class B(A, extra_items=str):
    b: int
# rows: A TypedDict extra_items=ReadOnly[int]
# rows:   a: int
# rows: B TypedDict extra_items=ReadOnly[int] owner=A bases=A
# rows:   error: B cannot set extra_items=str: base A has read-only extra_items int
# rows:   a: int
# rows:   b: int
```

## Total and type parameters

```python
from typing import Generic, TypedDict, TypeVar
T = TypeVar('T')
class Partial(TypedDict, total=False):
    a: int
class Row[*Ts, **P](TypedDict):
    a: int
class G(TypedDict, Generic[T, 'U']):
    a: T
# rows: Partial TypedDict
# rows:   a?: int
# rows: Row TypedDict
# rows:   a: int
# rows: G TypedDict params=T
# rows:   a: T -> ?
```

## Class body targets

Only a plain name with an annotation is a field.

```python
from typing import TypedDict
class Row(TypedDict):
    a: int
    x.y: int
    x.z = 1
    p, q = 1, 2
# rows: Row TypedDict
# rows:   a: int
```

## Where the class is

```python
import typing
class Row(typing.TypedDict):
    a: typing.Pattern
# rows: Row TypedDict
# rows:   a: typing.Pattern
```

```python
from typing import TypedDict
try:
    class Row(TypedDict):
        a: int
except E:
    class Row(TypedDict):
        b: int
# rows: Row TypedDict
# rows:   b: int
```

```python
from typing import TypedDict
class Outer:
    class Row(TypedDict):
        a: int
# rows: Row TypedDict
# rows:   a: int
```

```python
from dataclasses import dataclass
@dataclass
class \
    Row:
    a: int
# rows: Row dataclass
# rows:   a: int
```

A class in a function body, or under `if`, `for`, `try`, `match` or `with` there:

```python
from typing import TypedDict
def f():
    x = 1
    if a:
        pass
    elif b:
        class C(TypedDict):
            c: int
    for i in x:
        try:
            class D(TypedDict):
                d: int
        except E:
            pass
    match x:
        case 1:
            class F(TypedDict):
                f: int
async def g():
    async with a as b, c:
        class W(TypedDict):
            w: int
# rows: W TypedDict
# rows:   w: int
# rows: C TypedDict
# rows:   c: int
# rows: D TypedDict
# rows:   d: int
# rows: F TypedDict
# rows:   f: int
```

## Extra items of type `Any`

A base whose `extra_items` is `Any` takes a new key of any type.

```python
from typing import Any, NotRequired, TypedDict

class Loose(TypedDict, extra_items=Any):
    id: int

class Labelled(Loose):
    label: NotRequired[str]
# rows: Loose TypedDict extra_items=typing.Any
# rows:   id: int
# rows: Labelled TypedDict extra_items=typing.Any owner=Loose bases=Loose
# rows:   id: int
# rows:   label?: str
```
