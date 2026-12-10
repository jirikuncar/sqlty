# Strip Import Removal

When `strip` removes the last wrapper that needs an import, it removes the import line too, and only a top-level one.

## SQL import is removed when no SQL wrappers remain

```python
from sqlty import SQL
q = SQL[tuple[int]]("--sql\nSELECT 1::INTEGER")
# stripped: q = "--sql\nSELECT 1::INTEGER"
```

## Datetime and UUID imports are removed when no such types remain

```python
import datetime
from sqlty import SQL
q = SQL[tuple[datetime.datetime]]("--sql\nSELECT created_at::TIMESTAMP FROM events")
# stripped: q = "--sql\nSELECT created_at::TIMESTAMP FROM events"
```

```python
import uuid
from sqlty import SQL
q = SQL[tuple[uuid.UUID]]("--sql\nSELECT user_id::UUID FROM users")
# stripped: q = "--sql\nSELECT user_id::UUID FROM users"
```

## A `datetime` class import is removed when only strings name the class

```python
from datetime import date
from datetime import datetime
from sqlty import SQL
q = SQL[tuple[date | None]]("--sql\nSELECT CAST(now() AS date)")
# stripped: from datetime import datetime
# stripped: q = "--sql\nSELECT CAST(now() AS date)"
```

## Indented import-like lines are kept

Only top-level imports are removed; docstring text is never modified.

```python
"""Usage:

    from sqlty import SQL
"""
from sqlty import SQL
q = SQL[tuple[int]]("--sql\nSELECT 1::INTEGER")
# stripped: """Usage:
# stripped:
# stripped:     from sqlty import SQL
# stripped: """
# stripped: q = "--sql\nSELECT 1::INTEGER"
```

## Import lines in strings are text

An unused import line is removed only where it is a statement: a docstring that
shows one keeps it.

```python
"""Example:
from sqlty import UNTYPED
import datetime
"""
from sqlty import SQL
q = SQL[tuple[int]]("--sql\nSELECT 1::INTEGER AS n")
# stripped: """Example:
# stripped: from sqlty import UNTYPED
# stripped: import datetime
# stripped: """
# stripped: q = "--sql\nSELECT 1::INTEGER AS n"
```

## A `NoParams` import from an older rewrite is removed

An older `rewrite` wrote `NoParams` for a query without parameters. Strip removes the import with the wrapper.

```python
from sqlty import SQL
from sqlty import NoParams

q = SQL[tuple[str], NoParams]("--sql\nSELECT name FROM users")
# stripped: q = "--sql\nSELECT name FROM users"
```
