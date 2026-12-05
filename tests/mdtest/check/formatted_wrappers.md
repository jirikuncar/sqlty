# Formatter-Split Wrappers

Formatters split long wrappers over three lines. `check` reads them like
`rewrite` does: as wrapped, and checked as a whole. Diagnostics point at the
line with the wrapper.

## Wrapped constructors

A current type passes, a stale tuple type is reported on the line with the
wrapper, and so is a user type that mismatches.

```python
from typing import TypedDict

from sqlty import SQL


class User(TypedDict):
    id: str


current = SQL[tuple[int, str]](
    "--sql\nSELECT id::INTEGER, name::TEXT FROM users"
)

# error: [narrow-type] "SQL[tuple[int]] should be SQL[tuple[int, str]]"
stale = SQL[tuple[int]](
    "--sql\nSELECT id::INTEGER, name::TEXT FROM users"
)

# error: [column-type-mismatch] "User.id is str but query column 'id' infers int"
mismatch = SQL[User](
    "--sql\nSELECT id::INTEGER FROM users",
)
```
