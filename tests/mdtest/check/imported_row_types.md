# Imported row types

A row type imported from another checked module is checked like one defined in
the file. The module is read from its source, never imported.

```toml
[tool.sqlty]
dialect = "postgres"
```

`pkg/models.py`:

```python
from dataclasses import dataclass
from typing import NamedTuple, TypedDict

from pydantic import BaseModel

class User(TypedDict):
    id: str
    name: str

class UserRow(NamedTuple):
    id: int
    name: str

@dataclass
class UserData:
    id: int

class UserModel(BaseModel):
    id: int
    name: str
```

`pkg/__init__.py`:

```python
from .models import User as Person
```

## From imports, module imports, aliases and package re-exports

```python
import pkg
import pkg.models as m
from pkg import Person
from pkg.models import User, UserData, UserModel
from pkg.models import UserRow as Row
from sqlty import SQL

# error: [column-type-mismatch] "User.id is str but query column 'id' infers int"
a = SQL[User]("--sql\nSELECT 1::INTEGER AS id, 'x'::TEXT AS name")
# error: [column-type-mismatch] "m.User.id is str but query column 'id' infers int"
b = SQL[m.User]("--sql\nSELECT 1::INTEGER AS id, 'x'::TEXT AS name")
# error: [column-count-mismatch] "Row has 2 fields but query returns 1 columns"
c = SQL[Row]("--sql\nSELECT 1::INTEGER AS id")
# error: [column-count-mismatch] "UserData has 1 fields but query returns 2 columns"
d = SQL[UserData]("--sql\nSELECT 1::INTEGER AS id, 'x'::TEXT AS name")
# error: [column-type-mismatch] "UserModel.name is str but query column 'name' infers int"
e = SQL[UserModel]("--sql\nSELECT 1::INTEGER AS id, 2::INTEGER AS name")
ok = SQL[Row]("--sql\nSELECT 1::INTEGER AS id, 'x'::TEXT AS name")

# A package re-exports a type of its module:
# error: [column-type-mismatch] "Person.id is str but query column 'id' infers int"
f = SQL[Person]("--sql\nSELECT 1::INTEGER AS id, 'x'::TEXT AS name")
# error: [column-type-mismatch] "pkg.Person.id is str but query column 'id' infers int"
g = SQL[pkg.Person]("--sql\nSELECT 1::INTEGER AS id, 'x'::TEXT AS name")
```

## Unresolvable types stay silent

```python
from elsewhere import Row
from pkg.models import Missing
from sqlty import SQL

# error:
a = SQL[Row]("--sql\nSELECT 1::INTEGER AS id")
# error:
b = SQL[Missing]("--sql\nSELECT 1::INTEGER AS id")
```

## Subclasses of imported row types

A row type inherits the fields of a base imported from a checked module, as of
one defined in the file.

`pkg/bases.py`:

```python
from dataclasses import dataclass
from typing import TypedDict

from pydantic import BaseModel, Field

@dataclass
class HasId:
    id: int

class HasIdDict(TypedDict):
    id: int

class HasIdModel(BaseModel):
    id: int = Field(alias="user_id")
```

```python
from dataclasses import dataclass

from pkg.bases import HasId, HasIdDict, HasIdModel
from sqlty import SQL

@dataclass
class User(HasId):
    name: str

class UserDict(HasIdDict):
    name: str

class UserModel(HasIdModel):
    name: str

a = SQL[User]("--sql\nSELECT 1::INTEGER AS id, 'x'::TEXT AS name")
# error: [column-type-mismatch] "UserDict.id is int but query column 'id' infers str"
b = SQL[UserDict]("--sql\nSELECT 'x'::TEXT AS id, 'x'::TEXT AS name")
c = SQL[UserModel]("--sql\nSELECT 1::INTEGER AS user_id, 'x'::TEXT AS name")
# error: [typeddict-key-mismatch] "UserModel.user_id is required but missing from query"
d = SQL[UserModel]("--sql\nSELECT 1::INTEGER AS id, 'x'::TEXT AS name")
```

### Through a base defined in the file

The fields of the imported base reach a subclass of a subclass defined in the
file.

```python
from dataclasses import dataclass

from pkg.bases import HasId, HasIdModel
from sqlty import SQL

@dataclass
class Named(HasId):
    name: str

@dataclass
class User(Named):
    label: str

class NamedModel(HasIdModel):
    name: str

class UserModel(NamedModel):
    label: str

a = SQL[User]("--sql\nSELECT 1::INTEGER AS id, 'x'::TEXT AS name, 'x'::TEXT AS label")
b = SQL[UserModel]("--sql\nSELECT 1::INTEGER AS user_id, 'x'::TEXT AS name, 'x'::TEXT AS label")
# error: [column-type-mismatch] "UserModel.id is int but query column 'user_id' infers str"
c = SQL[UserModel]("--sql\nSELECT 'x'::TEXT AS user_id, 'x'::TEXT AS name, 'x'::TEXT AS label")
```
