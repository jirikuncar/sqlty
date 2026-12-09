# Resolving annotations

How a field's annotation resolves through the module's names: aliases, `NewType`s,
classes, strings, `Literal`s, generics and the standard library. Each case is read by a
`TypedDict`, which holds what the driver returns, and by a model, which validates it.

## Inconsistent bases

A class that Python cannot build (no consistent layout or order) is unknown.

```python
import typing, typing as t, datetime, uuid, ipaddress, pathlib, enum, http, collections
import asynchat, builtins
from typing import *
from typing import Any, Optional, Union, List, Literal, Annotated, NewType, TypedDict
from pydantic import BaseModel
class A(int, str): ...
class B(bool): ...
class C(object, int): ...
class D(datetime.date, datetime.datetime): ...
class E(datetime.datetime, datetime.date): ...
class F(E, uuid.UUID): ...
class G(ipaddress.IPv4Network, int): ...
class H(None): ...
class I(list[int]): ...
class J(Any, int): ...
class K(K): ...
class L(int, int): ...
class Row(TypedDict):
    a: A
    b: B
    c: C
    d: D
    e: E
    f: F
    g: G
    h: H
    i: I
    j: J
    k: K
    l: L
class Model(BaseModel):
    a: A
    b: B
    c: C
    d: D
    e: E
    f: F
    g: G
    h: H
    i: I
    j: J
    k: K
    l: L
# rows: Row TypedDict
# rows:   a: A -> ?
# rows:   b: B -> ?
# rows:   c: C -> ?
# rows:   d: D -> ?
# rows:   e: E -> __main__.E
# rows:   f: F -> ?
# rows:   g: G -> __main__.G
# rows:   h: H -> ?
# rows:   i: I -> ?
# rows:   j: J -> __main__.J
# rows:   k: K -> ?
# rows:   l: L -> ?
# rows: Model BaseModel
# rows:   a: A -> ? lax
# rows:   b: B -> ? lax
# rows:   c: C -> ? lax
# rows:   d: D -> ? lax
# rows:   e: E -> __main__.E lax
# rows:   f: F -> ? lax
# rows:   g: G -> __main__.G lax
# rows:   h: H -> ? lax
# rows:   i: I -> ? lax
# rows:   j: J -> __main__.J lax
# rows:   k: K -> ? lax
# rows:   l: L -> ? lax
```

## Cycles

```python
import typing, typing as t, datetime, uuid, ipaddress, pathlib, enum, http, collections
import asynchat, builtins
from typing import *
from typing import Any, Optional, Union, List, Literal, Annotated, NewType, TypedDict
from pydantic import BaseModel
A = B
B = A | int
U = NewType('U', 'V')
V = NewType('V', U | None)
W = NewType('W', 'W')
class X(Y): ...
class Y(X): ...
class Row(TypedDict):
    a: A
    b: B
    u: U
    v: V
    w: W
    x: X
    y: Y
class Model(BaseModel):
    a: A
    b: B
    u: U
    v: V
    w: W
    x: X
    y: Y
# rows: Row TypedDict
# rows:   a: A -> ?
# rows:   b: B -> ?
# rows:   u: U -> ?
# rows:   v: V -> ?
# rows:   w: W -> ?
# rows:   x: X -> ?
# rows:   y: Y -> ?
# rows: Model BaseModel
# rows:   a: A -> ? lax
# rows:   b: B -> ? lax
# rows:   u: U -> ? lax
# rows:   v: V -> ? lax
# rows:   w: W -> ? lax
# rows:   x: X -> ? lax
# rows:   y: Y -> ? lax
```

## Rebound names

A name bound twice, or bound under a condition, is unknown.

```python
import typing, typing as t, datetime, uuid, ipaddress, pathlib, enum, http, collections
import asynchat, builtins
from typing import *
from typing import Any, Optional, Union, List, Literal, Annotated, NewType, TypedDict
from pydantic import BaseModel
A = int
A = str
B = int
def B(): ...
C = int
if x:
    C = str
D = int
def f():
    D = str
E = int
for E in y: ...
F = int
import F
class Row(TypedDict):
    a: A
    b: B
    c: C
    d: D
    e: E
    f: F
class Model(BaseModel):
    a: A
    b: B
    c: C
    d: D
    e: E
    f: F
# rows: Row TypedDict
# rows:   a: A -> ?
# rows:   b: B -> ?
# rows:   c: C -> ?
# rows:   d: D -> int
# rows:   e: E -> ?
# rows:   f: F -> ?
# rows: Model BaseModel
# rows:   a: A -> ? lax
# rows:   b: B -> ? lax
# rows:   c: C -> ? lax
# rows:   d: D -> int lax
# rows:   e: E -> ? lax
# rows:   f: F -> ? lax
```

## String annotations

```python
import typing, typing as t, datetime, uuid, ipaddress, pathlib, enum, http, collections
import asynchat, builtins
from typing import *
from typing import Any, Optional, Union, List, Literal, Annotated, NewType, TypedDict
from pydantic import BaseModel
A = 'int | None'
B = ' list["A"] '
C = 'not valid('
D = '''
int'''
class Row(TypedDict):
    a: A
    b: B
    c: C
    d: D
class Model(BaseModel):
    a: A
    b: B
    c: C
    d: D
# rows: Row TypedDict
# rows:   a: A -> int | None
# rows:   b: B -> list[int | None]
# rows:   c: C -> ?
# rows:   d: D -> int
# rows: Model BaseModel
# rows:   a: A -> int | None lax
# rows:   b: B -> list[int | None] lax
# rows:   c: C -> ? lax
# rows:   d: D -> int lax
```

## Literals

```python
import typing, typing as t, datetime, uuid, ipaddress, pathlib, enum, http, collections
import asynchat, builtins
from typing import *
from typing import Any, Optional, Union, List, Literal, Annotated, NewType, TypedDict
from pydantic import BaseModel
A = Literal['a', 'a', 1, True, 0x10, 10**3]
B = Literal[()]
C = Literal[-1]
D = Literal['a' 'b', None]
E = Literal[1] | Literal[True] | Literal[1]
F = Literal[1_0, 10]
G = Literal[99999999999999999999999999, 'typing.x']
H = Literal[-0x10, -0]
class Row(TypedDict):
    a: A
    b: B
    c: C
    d: D
    e: E
    f: F
    g: G
    h: H
class Model(BaseModel):
    a: A
    b: B
    c: C
    d: D
    e: E
    f: F
    g: G
    h: H
# rows: Row TypedDict
# rows:   a: A -> ?
# rows:   b: B -> typing.Literal[()]
# rows:   c: C -> typing.Literal[-1]
# rows:   d: D -> ?
# rows:   e: E -> typing.Literal[1] | typing.Literal[True]
# rows:   f: F -> typing.Literal[10]
# rows:   g: G -> typing.Literal[99999999999999999999999999, 'typing.x']
# rows:   h: H -> typing.Literal[-16, 0]
# rows: Model BaseModel
# rows:   a: A -> ? lax
# rows:   b: B -> typing.Literal[()] lax
# rows:   c: C -> typing.Literal[-1] lax
# rows:   d: D -> ? lax
# rows:   e: E -> typing.Literal[1] | typing.Literal[True] lax
# rows:   f: F -> typing.Literal[10] lax
# rows:   g: G -> typing.Literal[99999999999999999999999999, 'typing.x'] lax
# rows:   h: H -> typing.Literal[-16, 0] lax
```

## Generics

```python
import typing, typing as t, datetime, uuid, ipaddress, pathlib, enum, http, collections
import asynchat, builtins
from typing import *
from typing import Any, Optional, Union, List, Literal, Annotated, NewType, TypedDict
from pydantic import BaseModel
A = tuple[()]
B = tuple[int, ...]
C = list[()]
D = dict[str, Unknown]
E = List[int]
F = typing.Dict[str, t.Any]
G = list[int][str]
H = Optional[int, str]
I = Union[int]
J = Union[int, int | None, None]
K = Annotated[int | None, 1]
L = t.Tuple[str, ...] | tuple[str, ...] | None
class Row(TypedDict):
    a: A
    b: B
    c: C
    d: D
    e: E
    f: F
    g: G
    h: H
    i: I
    j: J
    k: K
    l: L
class Model(BaseModel):
    a: A
    b: B
    c: C
    d: D
    e: E
    f: F
    g: G
    h: H
    i: I
    j: J
    k: K
    l: L
# rows: Row TypedDict
# rows:   a: A -> tuple[()]
# rows:   b: B -> tuple[int, ...]
# rows:   c: C -> list[()]
# rows:   d: D -> dict[str, typing.Any]
# rows:   e: E -> list[int]
# rows:   f: F -> dict[str, typing.Any]
# rows:   g: G -> ?
# rows:   h: H -> ?
# rows:   i: I -> int
# rows:   j: J -> int | None
# rows:   k: K -> int | None
# rows:   l: L -> tuple[str, ...] | None
# rows: Model BaseModel
# rows:   a: A -> tuple[()] lax
# rows:   b: B -> tuple[int, ...] lax
# rows:   c: C -> list[()] lax
# rows:   d: D -> dict[str, typing.Any] lax
# rows:   e: E -> list[int] lax
# rows:   f: F -> dict[str, typing.Any] lax
# rows:   g: G -> ? lax
# rows:   h: H -> ? lax
# rows:   i: I -> int lax
# rows:   j: J -> int | None lax
# rows:   k: K -> int | None lax
# rows:   l: L -> tuple[str, ...] | None lax
```

## Standard library

A standard-library class derives from the column types typeshed gives it.

```python
import typing, typing as t, datetime, uuid, ipaddress, pathlib, enum, http, collections
import builtins
from typing import *
from typing import Any, Optional, Union, List, Literal, Annotated, NewType, TypedDict
from pydantic import BaseModel
A = pathlib.Path
B = enum.StrEnum
C = http.HTTPStatus
D = collections.deque
E = collections.OrderedDict
F = builtins.ValueError
G = typing.Any
H = enum.Enum | Color
class Color(enum.Enum): ...
class Level(enum.IntEnum): ...
I = list[Level] | None
class Row(TypedDict):
    a: A
    b: B
    c: C
    d: D
    e: E
    f: F
    g: G
    h: H
    i: I
class Model(BaseModel):
    a: A
    b: B
    c: C
    d: D
    e: E
    f: F
    g: G
    h: H
    i: I
# rows: Row TypedDict
# rows:   a: A -> pathlib.Path
# rows:   b: B -> enum.StrEnum coerced=?
# rows:   c: C -> http.HTTPStatus coerced=?
# rows:   d: D -> collections.deque
# rows:   e: E -> collections.OrderedDict
# rows:   f: F -> ValueError
# rows:   g: G -> typing.Any
# rows:   h: H -> enum.Enum | __main__.Color coerced=?
# rows:   i: I -> list[__main__.Level] | None coerced=?
# rows: Model BaseModel
# rows:   a: A -> pathlib.Path lax
# rows:   b: B -> ? lax
# rows:   c: C -> ? lax
# rows:   d: D -> collections.deque lax
# rows:   e: E -> collections.OrderedDict lax
# rows:   f: F -> ValueError lax
# rows:   g: G -> typing.Any lax
# rows:   h: H -> ? lax
# rows:   i: I -> ? lax
```

### Python version

`python-version`, or the lower bound of `requires-python`, picks the standard library: a module or class is known from the version that adds it (`annotationlib`, 3.14; `warnings.deprecated`, 3.13) until the one that removes it (`aifc`, 3.13). Each pair of sections is the standard-library row of `r[hosts.python.versions]` on both sides of its version.

#### Python 3.13 lacks `annotationlib`

```toml
[tool.sqlty]
python-version = "3.13"
```

```python
import annotationlib
from typing import TypedDict
class Row(TypedDict):
    a: annotationlib.Format
# rows: Row TypedDict
# rows:   a: annotationlib.Format -> ?
```

#### Python 3.14 has it

```toml
[project]
requires-python = ">=3.14"
```

```python
import annotationlib
from typing import TypedDict
class Row(TypedDict):
    a: annotationlib.Format
# rows: Row TypedDict
# rows:   a: annotationlib.Format coerced=?
```

#### Python 3.12 has `aifc`

```toml
[tool.sqlty]
python-version = "3.12"
```

```python
import aifc
from typing import TypedDict
class Row(TypedDict):
    a: aifc.Aifc_read
# rows: Row TypedDict
# rows:   a: aifc.Aifc_read
```

#### Python 3.13 removed it

```toml
[tool.sqlty]
python-version = "3.13"
```

```python
import aifc
from typing import TypedDict
class Row(TypedDict):
    a: aifc.Aifc_read
# rows: Row TypedDict
# rows:   a: aifc.Aifc_read -> ?
```

#### Python 3.12 lacks `warnings.deprecated`

```toml
[tool.sqlty]
python-version = "3.12"
```

```python
import warnings
from typing import TypedDict
class Row(TypedDict):
    a: warnings.deprecated
# rows: Row TypedDict
# rows:   a: warnings.deprecated -> ?
```

#### Python 3.13 has it

```toml
[tool.sqlty]
python-version = "3.13"
```

```python
import warnings
from typing import TypedDict
class Row(TypedDict):
    a: warnings.deprecated
# rows: Row TypedDict
# rows:   a: warnings.deprecated
```

A guard that also names a platform still sets the version.

#### Python 3.13 lacks `ctypes.c_double_complex`

```toml
[tool.sqlty]
python-version = "3.13"
```

```python
import ctypes
from typing import TypedDict
class Row(TypedDict):
    a: ctypes.c_double_complex
# rows: Row TypedDict
# rows:   a: ctypes.c_double_complex -> ?
```

#### Python 3.14 has `ctypes.c_double_complex`

```toml
[tool.sqlty]
python-version = "3.14"
```

```python
import ctypes
from typing import TypedDict
class Row(TypedDict):
    a: ctypes.c_double_complex
# rows: Row TypedDict
# rows:   a: ctypes.c_double_complex
```

## Special forms

```python
import typing, typing as t, datetime, uuid, ipaddress, pathlib, enum, http, collections
import asynchat, builtins
from typing import *
from typing import Any, Optional, Union, List, Literal, Annotated, NewType, TypedDict
from pydantic import BaseModel
A = Never
B = NoReturn
C = Any
D = Tuple[int]
E = list[Never]
F = int | Never
class Row(TypedDict):
    a: A
    b: B
    c: C
    d: D
    e: E
    f: F
class Model(BaseModel):
    a: A
    b: B
    c: C
    d: D
    e: E
    f: F
# rows: Row TypedDict
# rows:   a: A -> typing.Never
# rows:   b: B -> typing.Never
# rows:   c: C -> typing.Any
# rows:   d: D -> tuple[int]
# rows:   e: E -> list[typing.Never]
# rows:   f: F -> int | typing.Never
# rows: Model BaseModel
# rows:   a: A -> typing.Never lax
# rows:   b: B -> typing.Never lax
# rows:   c: C -> typing.Any lax
# rows:   d: D -> tuple[int] lax
# rows:   e: E -> list[typing.Never] lax
# rows:   f: F -> int | typing.Never lax
```

## Star imports

`from typing import *` binds the names of `typing.__all__`, as importing each would.

```python
from typing import *
from typing_extensions import *
class Row(TypedDict):
    a: Tuple[int, str]
    b: Optional[List[int]]
    c: Annotated[Union[int, None], 1]
    d: NotRequired[Dict[str, Any]]
# rows: Row TypedDict
# rows:   a: Tuple[int, str] -> tuple[int, str]
# rows:   b: Optional[List[int]] -> list[int] | None
# rows:   c: Annotated[Union[int, None], 1] -> int | None
# rows:   d?: Dict[str, Any] -> dict[str, typing.Any]
```

A later import of the name from another module hides it, whether `typing` was imported
by name or by star; a later star import binds it again.

```python
from typing import List, TypedDict
from mylib import List
class Row(TypedDict):
    x: List[str]
# rows: Row TypedDict
# rows:   x: List[str] -> ?
```

```python
from typing import *
from mylib import List
class Row(TypedDict):
    x: List[str]
# rows: Row TypedDict
# rows:   x: List[str] -> ?
```

```python
from mylib import List
from typing import *
class Row(TypedDict):
    x: List[str]
# rows: Row TypedDict
# rows:   x: List[str] -> list[str]
```
