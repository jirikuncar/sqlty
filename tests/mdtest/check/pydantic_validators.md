# Pydantic validators are not read

`schema.sql`:

```sql
CREATE TABLE events (id INTEGER PRIMARY KEY, at TIMESTAMPTZ NOT NULL, ended TIMESTAMPTZ);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## A validator in `Annotated`

A field is checked by its declared type, whenever its validator runs.

```python
from datetime import datetime
from typing import Annotated
from pydantic import AfterValidator, BaseModel, BeforeValidator, PlainValidator, WrapValidator
from sqlty import SQL

class Text(BaseModel):
    a: Annotated[str, BeforeValidator(str)]
    b: Annotated[str, PlainValidator(str)]
    c: Annotated[str, WrapValidator(lambda v, h: h(str(v)))]
    d: Annotated[str, AfterValidator(str)]

class Declared(BaseModel):
    a: Annotated[datetime, BeforeValidator(str)]
    b: Annotated[datetime, BeforeValidator(str)]

# error: [column-type-mismatch] "Text.a is"
# error: [column-type-mismatch] "Text.b is"
# error: [column-type-mismatch] "Text.c is"
# error: [column-type-mismatch] "Text.d is"
t = SQL[Text]("--sql\nSELECT at AS a, at AS b, at AS c, at AS d FROM events")
# error: [nullable-mismatch] "Declared.b is"
d = SQL[Declared]("--sql\nSELECT at AS a, ended AS b FROM events")
```

## A validator method

```python
from pydantic import BaseModel, field_validator, model_validator
from sqlty import SQL

class Field(BaseModel):
    a: str

    @field_validator("a", mode="before")
    @classmethod
    def text(cls, value: object) -> str:
        return str(value)

class Model(BaseModel):
    a: str

    @model_validator(mode="before")
    @classmethod
    def text(cls, values: object) -> object:
        return values

# error: [column-type-mismatch] "Field.a is str but query column 'a' infers datetime.datetime"
f = SQL[Field]("--sql\nSELECT at AS a FROM events")
# error: [column-type-mismatch] "Model.a is str but query column 'a' infers datetime.datetime"
m = SQL[Model]("--sql\nSELECT at AS a FROM events")
```
