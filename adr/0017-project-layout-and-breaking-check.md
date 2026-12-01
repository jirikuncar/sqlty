# 0017. Project layout and the breaking check

Status: Accepted (recorded 2026-11-30 from code comments)

## Context

The same file must get the same module name, settings and schema whether it is read from the checkout, a temporary worktree or a saved snapshot. Filesystems differ in case sensitivity. The breaking check compares two versions of a project, so both sides must resolve alike.

## Decisions

- A schema file (migration) is routed through the overrides by its own path in the database it is given. A database's `include` does not route a migration. [rust/crates/sqlty-project/src/settings.rs:342](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-project/src/settings.rs#L342)
- `site-packages` is found by listing the prefix and matching `lib` case-insensitively, as the disk spells it, instead of probing both `Lib` and `lib`, because on case-insensitive filesystems (Windows, macOS) probing both would read the same directory twice. [rust/crates/sqlty-cli/src/native.rs:130](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-cli/src/native.rs#L130)
- The temporary git worktree used by the breaking check is checked out under a directory named like the repository, so that its files resolve to the same Python module names as in the real checkout. [rust/crates/sqlty-cli/src/breaking.rs:979](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-cli/src/breaking.rs#L979)
- A breaking-check snapshot keeps the checked files and not the directories they were read from, so functions modules are found only among the saved files. [rust/crates/sqlty-cli/src/breaking/snapshot.rs:397](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-cli/src/breaking/snapshot.rs#L397)
- In the editor the forward breaking check (buffer queries against the baseline schema) runs with every check. The backward check (baseline queries against the workspace schema) does not depend on buffers, so it runs once when the workspace loads and again when a saved schema or config changes. [rust/crates/sqlty-cli/src/server.rs:129](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-cli/src/server.rs#L129)

## Consequences

A change to path resolution is tested on a case-insensitive filesystem and inside the breaking-check worktree. Snapshot contents stay self-contained.
