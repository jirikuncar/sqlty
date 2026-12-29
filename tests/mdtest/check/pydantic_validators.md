# Fields a Pydantic validator converts

`schema.sql`:

```sql
CREATE TABLE events (id INTEGER PRIMARY KEY, at TIMESTAMPTZ NOT NULL, ended TIMESTAMPTZ);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
coerce-row-types = ["rows.Validated"]
```

## A validator in `Annotated`

A validator that runs before the field's type takes any column, NULL included; one that runs
after it does not.

```python
from typing import Annotated, Literal, Optional, Union
import pydantic
from pydantic import AfterValidator, BaseModel, BeforeValidator, PlainValidator, WrapValidator
from pydantic.functional_validators import BeforeValidator as Before
from sqlty import SQL

class Converted(BaseModel):
    a: Annotated[str, BeforeValidator(str)]
    b: Annotated[str, PlainValidator(str)]
    c: Annotated[str, WrapValidator(lambda v, h: h(str(v)))]
    d: Annotated[str, pydantic.Field(min_length=1), Before(str)] | None
    e: Optional[Annotated[str, pydantic.BeforeValidator(str)]]
    f: Union[Annotated[Annotated[str, BeforeValidator(str)], AfterValidator(str)], int]
    g: Annotated[Literal["x"], BeforeValidator(str)]
    h: "Annotated[str, BeforeValidator(str)]"
    i: "int | Annotated[str, BeforeValidator(str)]"

class After(BaseModel):
    a: Annotated[str, AfterValidator(str)]

class Other(BaseModel):
    a: Annotated[str, print()]
    b: "Annotated[str, AfterValidator(str)]"
    c: "str |"

c = SQL[Converted]("--sql\nSELECT at AS a, ended AS b, at AS c, at AS d, at AS e, at AS f, 'y' AS g, at AS h, at AS i FROM events")
# error: [column-type-mismatch] "After.a is Annotated[str, AfterValidator(str)] but query column 'a' infers datetime.datetime"
a = SQL[After]("--sql\nSELECT at AS a FROM events")
# error: [column-type-mismatch] "Other.a is"
# error: [column-type-mismatch] "Other.b is"
o = SQL[Other]("--sql\nSELECT at AS a, at AS b, at AS c FROM events")
```

The names are still checked:

```python
from typing import Annotated
from pydantic import BaseModel, BeforeValidator
from sqlty import SQL

class Named(BaseModel):
    a: Annotated[str, BeforeValidator(str)]

# error: [typeddict-key-mismatch] "Named.a is required but missing from query"
# error: [typeddict-key-mismatch] "Named has no field for query column 'at'"
q = SQL[Named]("--sql\nSELECT at FROM events")
```

## A validator in a type alias

`types.py`:

```python
from typing import Annotated
from pydantic import BeforeValidator

type Shared = Annotated[str, BeforeValidator(str)]
type Loop = Loop | None
```

```python
from typing import Annotated, TypeAlias
from pydantic import AfterValidator, BaseModel, BeforeValidator
from sqlty import SQL
import types
from types import Loop, Shared

type Text = Annotated[str, BeforeValidator(str)]
Old: TypeAlias = Annotated[str, BeforeValidator(str)]
Plain = Annotated[str, BeforeValidator(str)]
type Checked = Annotated[str, AfterValidator(str)]

class Aliased(BaseModel):
    a: Text
    b: Old | None
    c: Plain
    d: Shared
    e: types.Shared
    f: Loop

class After(BaseModel):
    a: Checked

q = SQL[Aliased]("--sql\nSELECT at AS a, at AS b, at AS c, at AS d, at AS e, at AS f FROM events")
# error: [column-type-mismatch] "After.a is Checked but query column 'a' infers datetime.datetime"
r = SQL[After]("--sql\nSELECT at AS a FROM events")
```

## A validator method

```python
from pydantic import BaseModel, field_validator, model_validator, root_validator, validator
from pydantic.dataclasses import dataclass
from sqlty import SQL

FIELDS = ("a",)

class Named(BaseModel):
    a: str
    b: str

    @field_validator("a", mode="before")
    @classmethod
    def convert(cls, value: object) -> str:
        return str(value)

class Child(Named):
    c: str

class Every(BaseModel):
    a: str

    @field_validator("*", mode="wrap")
    @classmethod
    def convert(cls, value, handler): ...

class Unpacked(BaseModel):
    a: str

    @field_validator(*FIELDS, mode="plain")
    @classmethod
    def convert(cls, value): ...

class Whole(BaseModel):
    a: str

    @model_validator(mode="before")
    @classmethod
    def convert(cls, value): ...

class First(BaseModel):
    a: str

    @validator("a", pre=True)
    def convert(cls, value): ...

class Root(BaseModel):
    a: str

    @root_validator(pre=True)
    def convert(cls, value): ...

@dataclass
class Data:
    a: str

    @field_validator("a", mode="before")
    @classmethod
    def convert(cls, value): ...

# error: [column-type-mismatch] "Named.b is str but query column 'b' infers datetime.datetime"
q1 = SQL[Named]("--sql\nSELECT at AS a, at AS b FROM events")
# error: [column-type-mismatch] "Child.b is str but query column 'b' infers datetime.datetime"
# error: [column-type-mismatch] "Child.c is str but query column 'c' infers datetime.datetime"
q2 = SQL[Child]("--sql\nSELECT at AS a, at AS b, at AS c FROM events")
q3 = SQL[Every]("--sql\nSELECT ended AS a FROM events")
q4 = SQL[Unpacked]("--sql\nSELECT at AS a FROM events")
q5 = SQL[Whole]("--sql\nSELECT at AS a FROM events")
q6 = SQL[First]("--sql\nSELECT at AS a FROM events")
q7 = SQL[Root]("--sql\nSELECT at AS a FROM events")
q8 = SQL[Data]("--sql\nSELECT at AS a FROM events")
```

A field or method the subclass declares again replaces the inherited one:

```python
from typing import Annotated
from pydantic import BaseModel, BeforeValidator, field_validator
from sqlty import SQL

class Base(BaseModel):
    a: Annotated[str, BeforeValidator(str)]
    b: str

    @field_validator("b", mode="before")
    @classmethod
    def convert(cls, value): ...

class Field(Base):
    a: str
    b: str

class Method(Base):
    @field_validator("b", mode="after")
    @classmethod
    def convert(cls, value): ...

class Other(BaseModel):
    a: str

class First(Base, Other): ...

class Last(Other, Base): ...

# error: [column-type-mismatch] "Field.a is str but query column 'a' infers datetime.datetime"
f = SQL[Field]("--sql\nSELECT at AS a, at AS b FROM events")
# error: [column-type-mismatch] "Method.b is str but query column 'b' infers datetime.datetime"
m = SQL[Method]("--sql\nSELECT at AS a, at AS b FROM events")
first = SQL[First]("--sql\nSELECT at AS a, at AS b FROM events")
# error: [column-type-mismatch]
last = SQL[Last]("--sql\nSELECT at AS a, at AS b FROM events")
```

One that runs after the type, or that is not Pydantic's, changes nothing:

```python
from pydantic import BaseModel, field_validator, model_validator, validator
from app import other
from sqlty import SQL

class After(BaseModel):
    a: str

    @field_validator("a", mode="after")
    @classmethod
    def one(cls, value): ...

    @field_validator("a")
    @classmethod
    def two(cls, value): ...

    @model_validator(mode="after")
    def three(self): ...

    @validator("a", pre=False)
    def four(cls, value): ...

    @other.field_validator("a", mode="before")
    def five(cls, value): ...

    @property
    def six(self): ...

# error: [column-type-mismatch] "After.a is str but query column 'a' infers datetime.datetime"
q = SQL[After]("--sql\nSELECT at AS a FROM events")
```

A base of another module passes its validators on:

`base.py`:

```python
from pydantic import BaseModel, field_validator

class Base(BaseModel):
    a: str

    @field_validator("*", mode="before")
    @classmethod
    def convert(cls, value): ...
```

```python
from base import Base
from sqlty import SQL

class Row(Base):
    b: str

q = SQL[Row]("--sql\nSELECT at AS a, at AS b FROM events")
```

## Only a row Pydantic validates is converted

`rows.py`:

```python
from typing import Annotated, TypedDict
from pydantic import BeforeValidator

class Validated(TypedDict):
    a: Annotated[str, BeforeValidator(str)]

class Raw(TypedDict):
    a: Annotated[str, BeforeValidator(str)]
```

```python
from rows import Raw, Validated
from sqlty import SQL

q = SQL[Validated]("--sql\nSELECT at AS a FROM events")
# error: [column-type-mismatch] "Raw.a is Annotated[str, BeforeValidator(str)] but query column 'a' infers datetime.datetime"
r = SQL[Raw]("--sql\nSELECT at AS a FROM events")
```

## JSON

The classes a JSON column fills are validated when the row is:

```python
from typing import Annotated, TypedDict
from pydantic import BaseModel, BeforeValidator
from sqlty import SQL

class Item(BaseModel):
    n: Annotated[str, BeforeValidator(str)]

class Keys(TypedDict):
    n: Annotated[str, BeforeValidator(str)]

class Row(BaseModel):
    item: Item
    keys: Keys
    raw: Annotated[int, BeforeValidator(len)]

class Raw(TypedDict):
    item: Item

q = SQL[Row]("--sql\nSELECT jsonb_build_object('n', 1) AS item, jsonb_build_object('n', 1) AS keys, jsonb_build_object('n', 1) AS raw")
# error: [json-shape-mismatch]
r = SQL[Raw]("--sql\nSELECT jsonb_build_object('n', 1) AS item")
```
