/-!
# The reduced Aether language

One function body, so every program ends: a call is one step, and what the
callee does inside is not modelled. Each binder is named once on a path, as in
Core. A value is a counted heap cell, or one that needs no count, such as an
Int.
-/

namespace Aether

abbrev Var := Nat
abbrev Tag := Nat

inductive Expr where
  /-- Gives `x` to the caller. -/
  | ret (x : Var)
  /-- `let y = tag(xs)`. Takes a reference to each of `xs`. -/
  | con (y : Var) (tag : Tag) (xs : List Var) (body : Expr)
  /-- `let y = reuse token as tag(xs)`. Takes `token` and each of `xs`. -/
  | reuse (y token : Var) (tag : Tag) (xs : List Var) (body : Expr)
  /-- One arm of a `Case`: when `x` holds `tag` with as many fields as `ys`,
  binds them and runs `hit`, else runs `miss`. The binders are views: `x` still
  holds the only reference. -/
  | matchOn (x : Var) (tag : Tag) (ys : List Var) (hit miss : Expr)
  /-- `let y = x.i`: a view into `x`, as a pattern's binders are. -/
  | view (y x : Var) (body : Expr)
  /-- `y` needs no count. Copying or releasing it does nothing. -/
  | plain (y : Var) (body : Expr)
  /-- `let y = f(..)`. Takes a reference to each of `takes`, only reads each of
  `reads`, and gives back a value of its own. -/
  | call (y : Var) (takes reads : List Var) (body : Expr)
  /-- A choice the plan doesn't decide, such as a match on a number. -/
  | branch (left right : Expr)
  /-- Ends the program: an arm that can't run, or a panic. -/
  | stop
  | dup (x : Var) (body : Expr)
  | drop (x : Var) (body : Expr)
  /-- Frees the cell of `x` and none of its fields. -/
  | freeShell (x : Var) (body : Expr)
  /-- Runs `unique` when `x` has one reference, else `shared`. -/
  | dropSpec (x : Var) (unique shared : Expr)
  deriving Repr, DecidableEq

end Aether
