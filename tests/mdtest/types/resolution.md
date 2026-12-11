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

### Every pair of bases

A class of the module deriving from real classes is known where Python can build it
(`type()` succeeds). `P{i}{j}` derives from the `i`th and `j`th of `int`, `bool`, `str`,
`object`, `Any`, `list`, `datetime.date`, `datetime.datetime` and `ipaddress.IPv4Network`;
`T` from three, `D` from a `P` and one more.

```python
import datetime, ipaddress
from typing import Any, TypedDict
class P00(int, int): ...
class P01(int, bool): ...
class P02(int, str): ...
class P03(int, object): ...
class P04(int, Any): ...
class P05(int, list): ...
class P06(int, datetime.date): ...
class P07(int, datetime.datetime): ...
class P08(int, ipaddress.IPv4Network): ...
class P10(bool, int): ...
class P11(bool, bool): ...
class P12(bool, str): ...
class P13(bool, object): ...
class P14(bool, Any): ...
class P15(bool, list): ...
class P16(bool, datetime.date): ...
class P17(bool, datetime.datetime): ...
class P18(bool, ipaddress.IPv4Network): ...
class P20(str, int): ...
class P21(str, bool): ...
class P22(str, str): ...
class P23(str, object): ...
class P24(str, Any): ...
class P25(str, list): ...
class P26(str, datetime.date): ...
class P27(str, datetime.datetime): ...
class P28(str, ipaddress.IPv4Network): ...
class P30(object, int): ...
class P31(object, bool): ...
class P32(object, str): ...
class P33(object, object): ...
class P34(object, Any): ...
class P35(object, list): ...
class P36(object, datetime.date): ...
class P37(object, datetime.datetime): ...
class P38(object, ipaddress.IPv4Network): ...
class P40(Any, int): ...
class P41(Any, bool): ...
class P42(Any, str): ...
class P43(Any, object): ...
class P44(Any, Any): ...
class P45(Any, list): ...
class P46(Any, datetime.date): ...
class P47(Any, datetime.datetime): ...
class P48(Any, ipaddress.IPv4Network): ...
class P50(list, int): ...
class P51(list, bool): ...
class P52(list, str): ...
class P53(list, object): ...
class P54(list, Any): ...
class P55(list, list): ...
class P56(list, datetime.date): ...
class P57(list, datetime.datetime): ...
class P58(list, ipaddress.IPv4Network): ...
class P60(datetime.date, int): ...
class P61(datetime.date, bool): ...
class P62(datetime.date, str): ...
class P63(datetime.date, object): ...
class P64(datetime.date, Any): ...
class P65(datetime.date, list): ...
class P66(datetime.date, datetime.date): ...
class P67(datetime.date, datetime.datetime): ...
class P68(datetime.date, ipaddress.IPv4Network): ...
class P70(datetime.datetime, int): ...
class P71(datetime.datetime, bool): ...
class P72(datetime.datetime, str): ...
class P73(datetime.datetime, object): ...
class P74(datetime.datetime, Any): ...
class P75(datetime.datetime, list): ...
class P76(datetime.datetime, datetime.date): ...
class P77(datetime.datetime, datetime.datetime): ...
class P78(datetime.datetime, ipaddress.IPv4Network): ...
class P80(ipaddress.IPv4Network, int): ...
class P81(ipaddress.IPv4Network, bool): ...
class P82(ipaddress.IPv4Network, str): ...
class P83(ipaddress.IPv4Network, object): ...
class P84(ipaddress.IPv4Network, Any): ...
class P85(ipaddress.IPv4Network, list): ...
class P86(ipaddress.IPv4Network, datetime.date): ...
class P87(ipaddress.IPv4Network, datetime.datetime): ...
class P88(ipaddress.IPv4Network, ipaddress.IPv4Network): ...
class T0(int, object, str): ...
class T1(object, int, Any): ...
class T2(bool, int, object): ...
class T3(datetime.datetime, datetime.date, object): ...
class T4(list, object, Any): ...
class D0(P00, str): ...
class D1(P63, datetime.datetime): ...
class D2(P74, int): ...
class D3(P50, Any): ...
class Row(TypedDict):
    p00: P00
    p01: P01
    p02: P02
    p03: P03
    p04: P04
    p05: P05
    p06: P06
    p07: P07
    p08: P08
    p10: P10
    p11: P11
    p12: P12
    p13: P13
    p14: P14
    p15: P15
    p16: P16
    p17: P17
    p18: P18
    p20: P20
    p21: P21
    p22: P22
    p23: P23
    p24: P24
    p25: P25
    p26: P26
    p27: P27
    p28: P28
    p30: P30
    p31: P31
    p32: P32
    p33: P33
    p34: P34
    p35: P35
    p36: P36
    p37: P37
    p38: P38
    p40: P40
    p41: P41
    p42: P42
    p43: P43
    p44: P44
    p45: P45
    p46: P46
    p47: P47
    p48: P48
    p50: P50
    p51: P51
    p52: P52
    p53: P53
    p54: P54
    p55: P55
    p56: P56
    p57: P57
    p58: P58
    p60: P60
    p61: P61
    p62: P62
    p63: P63
    p64: P64
    p65: P65
    p66: P66
    p67: P67
    p68: P68
    p70: P70
    p71: P71
    p72: P72
    p73: P73
    p74: P74
    p75: P75
    p76: P76
    p77: P77
    p78: P78
    p80: P80
    p81: P81
    p82: P82
    p83: P83
    p84: P84
    p85: P85
    p86: P86
    p87: P87
    p88: P88
    t0: T0
    t1: T1
    t2: T2
    t3: T3
    t4: T4
    d0: D0
    d1: D1
    d2: D2
    d3: D3
# rows: Row TypedDict
# rows:   p00: P00 -> ?
# rows:   p01: P01 -> ?
# rows:   p02: P02 -> ?
# rows:   p03: P03 -> __main__.P03
# rows:   p04: P04 -> __main__.P04
# rows:   p05: P05 -> ?
# rows:   p06: P06 -> ?
# rows:   p07: P07 -> ?
# rows:   p08: P08 -> __main__.P08
# rows:   p10: P10 -> ?
# rows:   p11: P11 -> ?
# rows:   p12: P12 -> ?
# rows:   p13: P13 -> ?
# rows:   p14: P14 -> ?
# rows:   p15: P15 -> ?
# rows:   p16: P16 -> ?
# rows:   p17: P17 -> ?
# rows:   p18: P18 -> ?
# rows:   p20: P20 -> ?
# rows:   p21: P21 -> ?
# rows:   p22: P22 -> ?
# rows:   p23: P23 -> __main__.P23
# rows:   p24: P24 -> __main__.P24
# rows:   p25: P25 -> ?
# rows:   p26: P26 -> ?
# rows:   p27: P27 -> ?
# rows:   p28: P28 -> __main__.P28
# rows:   p30: P30 -> ?
# rows:   p31: P31 -> ?
# rows:   p32: P32 -> ?
# rows:   p33: P33 -> ?
# rows:   p34: P34 -> ?
# rows:   p35: P35 -> ?
# rows:   p36: P36 -> ?
# rows:   p37: P37 -> ?
# rows:   p38: P38 -> ?
# rows:   p40: P40 -> __main__.P40
# rows:   p41: P41 -> ?
# rows:   p42: P42 -> __main__.P42
# rows:   p43: P43 -> __main__.P43
# rows:   p44: P44 -> ?
# rows:   p45: P45 -> __main__.P45
# rows:   p46: P46 -> __main__.P46
# rows:   p47: P47 -> __main__.P47
# rows:   p48: P48 -> __main__.P48
# rows:   p50: P50 -> ?
# rows:   p51: P51 -> ?
# rows:   p52: P52 -> ?
# rows:   p53: P53 -> __main__.P53
# rows:   p54: P54 -> __main__.P54
# rows:   p55: P55 -> ?
# rows:   p56: P56 -> ?
# rows:   p57: P57 -> ?
# rows:   p58: P58 -> __main__.P58
# rows:   p60: P60 -> ?
# rows:   p61: P61 -> ?
# rows:   p62: P62 -> ?
# rows:   p63: P63 -> __main__.P63
# rows:   p64: P64 -> __main__.P64
# rows:   p65: P65 -> ?
# rows:   p66: P66 -> ?
# rows:   p67: P67 -> ?
# rows:   p68: P68 -> __main__.P68
# rows:   p70: P70 -> ?
# rows:   p71: P71 -> ?
# rows:   p72: P72 -> ?
# rows:   p73: P73 -> __main__.P73
# rows:   p74: P74 -> __main__.P74
# rows:   p75: P75 -> ?
# rows:   p76: P76 -> __main__.P76
# rows:   p77: P77 -> ?
# rows:   p78: P78 -> __main__.P78
# rows:   p80: P80 -> __main__.P80
# rows:   p81: P81 -> ?
# rows:   p82: P82 -> __main__.P82
# rows:   p83: P83 -> __main__.P83
# rows:   p84: P84 -> __main__.P84
# rows:   p85: P85 -> __main__.P85
# rows:   p86: P86 -> __main__.P86
# rows:   p87: P87 -> __main__.P87
# rows:   p88: P88 -> ?
# rows:   t0: T0 -> ?
# rows:   t1: T1 -> ?
# rows:   t2: T2 -> ?
# rows:   t3: T3 -> __main__.T3
# rows:   t4: T4 -> ?
# rows:   d0: D0 -> ?
# rows:   d1: D1 -> __main__.D1
# rows:   d2: D2 -> ?
# rows:   d3: D3 -> ?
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
