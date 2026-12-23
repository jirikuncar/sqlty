# SQLTy for Zed

Type-check the SQL in your Python code as you type: the diagnostics of `sqlty check`, each
on the span it is about, with a quick fix where `sqlty check --fix` has one and one that
ignores the rule on its line, completion of
table, column and function names, hover and SQL highlighting in strings marked `--sql`.

![Zed: adding email to a --sql query flags its row type and the quick fix adds str; making email nullable in schema.sql flags the query again and the fix adds | None; typing u. completes the columns of users](https://raw.githubusercontent.com/jirikuncar/sqlty/main/docs/assets/zed-demo.gif)

The extension runs `sqlty server` from `lsp.sqlty.binary.path`, the project's `PATH`, or
else the native executable it downloads from npm. The
[documentation](https://sqlty.kuncar.dev/recipes/zed/) covers the setup and settings.

## Development

```bash
cargo test
cargo build --release --target wasm32-wasip2
```

`scripts/demo.sh` re-records `docs/assets/zed-demo.gif` in Zed at `$ZED` on a virtual
display; it needs `sqlty` on `PATH`, Xvfb, xdotool, ffmpeg and gifsicle.
