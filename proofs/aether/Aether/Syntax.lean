/-!
# The reduced Aether language

One function body with no calls, so every program ends. Each binder is named
once, as in Core. Every value is a counted heap cell.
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
  | dup (x : Var) (body : Expr)
  | drop (x : Var) (body : Expr)
  /-- Frees the cell of `x` and none of its fields. -/
  | freeShell (x : Var) (body : Expr)
  /-- Runs `unique` when `x` has one reference, else `shared`. -/
  | dropSpec (x : Var) (unique shared : Expr)
  deriving Repr, DecidableEq

end Aether
