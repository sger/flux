# Formatter

> Source: `src/syntax/formatter.rs`

`flux fmt` fixes the indentation of a Flux file. It works on the text of the file, line by line, and
doesn't parse it.

```bash
cargo run -- fmt examples/guide/variables.flx
```

This rewrites the file. With `--check`, it leaves the file alone and fails if the file isn't
formatted:

```bash
cargo run -- fmt --check examples/guide/variables.flx
```

`cargo fmt` is a different tool, which formats the compiler's own Rust code.

## How it works

`format_source` handles one line at a time:

1. It counts the closing delimiters at the start of the line (`}`, `)`, `]` and `|]`) and reduces the
   indentation by that many levels.
2. It writes the line at the current level. A level is 4 spaces.
3. It counts the delimiters the line opens and closes, skipping strings and `//` comments, to find
   the level of the next line.

Block comments are copied as they are, except for spaces at the end of a line.

It also removes blank lines that come before a closing delimiter, and blank lines at the end of the
file.

## What it doesn't do

It doesn't break long lines, change the spacing around operators, sort imports or rewrite
expressions. Any of those would need a formatter that works on the AST, which records the source
position of each node.
