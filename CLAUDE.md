## Rules

- When a plan adds a variant to an enum, grep for `match` on that enum and list every file with an exhaustive match in that task's Files block.
- A plan task whose Files block edits a Cargo.toml dependency also lists Cargo.lock.
