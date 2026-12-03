<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/jirikuncar/sqlty/main/docs/assets/sqlty-wordmark-dark.svg">
    <img src="https://raw.githubusercontent.com/jirikuncar/sqlty/main/docs/assets/sqlty-wordmark-light.svg" alt="SQLTy" width="300">
  </picture>
</h1>

Type checker and linter for raw SQL in Python and `.sql` files: row types,
query rules and migration checks from your schema, no ORM or database needed.

```console
npx @sqlty/cli check
```

This package runs the native `sqlty` executable built for your platform. It reads
your project the way the `sqlty` Python package does, with the project's virtual
environment (`VIRTUAL_ENV`, Conda, or the nearest `.venv`).

Languages: [Python](https://sqlty.kuncar.dev/installation/python/), [TypeScript and JavaScript](https://sqlty.kuncar.dev/installation/typescript/),
[Go](https://sqlty.kuncar.dev/installation/go/) (preview).

Documentation: <https://sqlty.kuncar.dev/>
