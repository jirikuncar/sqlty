# 0025. Python 3.12 and newer

Status: Accepted (recorded 2026-12-09)

## Context

`python-version` accepted 3.10 to 3.15 while the `sqlty` package installed only on 3.14 and
3.15, so code that `rewrite` wrapped in `SQL[T]` could not import `sqlty` on 3.10 to 3.13.
Reading sources at the configured version (`r[hosts.python.source.cpython]`) leaves 315
mdtest sections unparsed at 3.10 and 3.11, nearly all because their query helper is
written `def fetch[T](...)`.

## Decisions

- The package and `python-version` support CPython 3.12 to 3.15
  ([`r[core.platform.python]`](../spec/core.md), [`r[hosts.python.versions]`](../spec/hosts/python.md)).
- 3.12 is the floor because the typing sqlty documents and checks is written in it: type
  parameter lists and `type` statements (PEP 695) for helpers and row aliases, and f-strings
  that nest quotes (PEP 701). Below 3.12 every such example needs `TypeVar` and
  `TypeAlias` spellings, tested twice.
- 3.10 reached end of life on 2026-10-01 and 3.11 gets security fixes only, until 2027-10
  ([status of Python versions](https://devguide.python.org/versions/)).
- What only a newer Python offers is a row of the `r[hosts.python.versions]` table: type
  parameter defaults (3.13), t-strings and `SQLTemplate` (3.14), closed `TypedDict`s and
  `lazy import` (3.15).

## Consequences

`python-version = "3.10"` or `"3.11"` is a configuration error, and a `requires-python`
lower bound below 3.12 reads as 3.12. Projects on 3.10 or 3.11 stay on the last release
that read them. Raising the floor is a new ADR, when the oldest version leaves security
support.
