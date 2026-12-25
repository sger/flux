# Walking the AST

Two traits walk the AST, so that a pass only has to say what it does with the nodes it cares about:

- `Visitor` (`src/ast/visit.rs`) reads the tree.
- `Folder` (`src/ast/fold.rs`) takes the tree and returns a new one.

## Reading: `Visitor`

`Visitor` has a `visit_*` method for each kind of node. By default, each one calls the matching
`walk_*` function, which visits the children. Override the methods you need, and call `walk_*` to go
on to the children:

```rust
use crate::ast::{Visitor, visit};
use crate::syntax::expression::Expression;

struct CountFunctions {
    count: usize,
}

impl<'ast> Visitor<'ast> for CountFunctions {
    fn visit_expr(&mut self, expr: &'ast Expression) {
        if let Expression::Function { .. } = expr {
            self.count += 1;
        }
        visit::walk_expr(self, expr);
    }
}
```

Run it with `visitor.visit_program(&program)`.

**If you don't call `walk_*`, the children aren't visited.** That is useful when a pass has to stop at
a node. `FunctionAnalyzer` in `src/ast/complexity.rs`, for example, doesn't go into nested functions,
because each function is measured on its own.

Where you put the call decides the order. Code before it runs before the children are visited, and
code after it runs once they are done. To keep track of depth or scope, change it before the call and
restore it after.

## Rewriting: `Folder`

`Folder` works the same way with `fold_*`. Each method takes a node by value and returns the node
that replaces it. The default rebuilds the node from its folded children.

## Examples to copy

| Pass | What it shows |
|---|---|
| `PatternValidator`, `src/syntax/pattern_validate.rs` | the simplest case: check one kind of node |
| `FunctionAnalyzer`, `src/ast/complexity.rs` | counting depth, and stopping at a node |
| `FreeVarCollector`, `src/ast/free_vars.rs` | keeping track of scopes |
| `TailPositionAnalyzer`, `src/ast/tail_position.rs` | passing information down to the children |
| `ConstantFolder`, `src/ast/constant_fold.rs` | a `Folder` that simplifies expressions |

## When the AST changes

The `walk_*` and `fold_*` functions have an arm for every variant and no catch-all, so a new variant
stops the build until both files say what to do with it. A new field doesn't always, because some
arms skip fields with `..`. Check the arm for the node you changed.
