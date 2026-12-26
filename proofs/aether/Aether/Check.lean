import Aether.Syntax

/-!
# The checker

The counterpart of `src/aether/verify.rs`. It tracks, for each binder, how many
references the binder holds and which value it is a view into. The errors carry
the names of `AetherErrorKind` where one exists.

Four rules can be switched off, and `Examples.lean` shows what goes wrong without
each. The proof in `Sound.lean` needs all four. `verify.rs` only reports the
first, `viewConsumed`, and doesn't stop the build for it.
-/

namespace Aether

inductive Err where
  | unresolvedVar
  | rebound
  | doubleDrop
  | usedAfterRelease
  | reuseOfUnmatchedToken
  | freeShellOutsideUniquePath
  | shellNotDisposed
  /-- A view given away without a copy. Only a diagnostic in `verify.rs`. -/
  | viewConsumed
  /-- A view dropped without a copy. -/
  | viewDropped
  deriving Repr, DecidableEq

structure Rules where
  /-- A view may not be given away without a copy. -/
  viewConsumed : Bool := true
  /-- A view may not be dropped without a copy. -/
  viewDropped : Bool := true
  /-- A reuse ends the views into its token, as a drop does. -/
  reuseEndsViews : Bool := true
  /-- A unique path hands the fields to the binders of one arm only, when the
  same value was matched more than once. -/
  oneArmOwns : Bool := true

def Rules.sound : Rules := {}

structure State where
  bound : List Var := []
  /-- Needs no count. -/
  plain : Var → Bool := fun _ => false
  /-- References the binder holds itself. -/
  own : Var → Nat := fun _ => 0
  /-- The value a binder was read out of. -/
  parent : Var → Option Var := fun _ => none
  /-- The last arm that matched the binder. -/
  arm : Var → Option (Tag × List Var) := fun _ => none
  /-- On the binder's unique path, with its cell not yet disposed of. -/
  shell : Var → Bool := fun _ => false
  /-- Given away while it held nothing, which only a missing rule allows. -/
  gone : Var → Bool := fun _ => false
  /-- Still taken for readable once its holder is gone, for the same reason. -/
  loose : Var → Bool := fun _ => false

def update {α : Type} (f : Var → α) (x : Var) (a : α) : Var → α :=
  fun y => if y = x then a else f y

/-- Whether `x` holds a reference, or a value it is a view into does. `n`
bounds the walk up the parents, which has no cycle. -/
def State.readableIn (s : State) : Nat → Var → Bool
  | 0, x => decide (0 < s.own x)
  | n + 1, x =>
    decide (0 < s.own x) ||
      (!s.gone x && (s.loose x || match s.parent x with
        | some p => s.readableIn n p
        | none => false))

def State.readable (s : State) (x : Var) : Bool :=
  s.readableIn s.bound.length x

def State.read (s : State) (x : Var) : Except Err Unit :=
  if !s.bound.contains x then .error .unresolvedVar
  else if s.plain x || s.readable x then .ok ()
  else .error .usedAfterRelease

/-- Binds `x` with `own` references, as a view into `parent` if there is one. -/
def State.bind (s : State) (x : Var) (own : Nat) (parent : Option Var) : Except Err State :=
  if s.bound.contains x then .error .rebound
  else .ok { s with
    bound := x :: s.bound
    own := update s.own x own
    parent := update s.parent x parent }

/-- Gives away one of the references `x` holds. -/
def State.give (rules : Rules) (s : State) (x : Var) : Except Err State := do
  s.read x
  if s.plain x then return s
  else if 0 < s.own x then return { s with own := update s.own x (s.own x - 1) }
  else if rules.viewConsumed then .error .viewConsumed
  else return { s with gone := update s.gone x true }

def State.release (rules : Rules) (s : State) (x : Var) : Except Err State :=
  if !s.bound.contains x then .error .unresolvedVar
  else if s.plain x then .ok s
  else if 0 < s.own x then .ok { s with own := update s.own x (s.own x - 1) }
  else if !s.readable x then .error .doubleDrop
  else if rules.viewDropped then .error .viewDropped
  else .ok { s with gone := update s.gone x true }

/-- The unique path of `x`: its cell is a shell, and its arm's binders hold the
references the cell held. -/
def State.unique (rules : Rules) (s : State) (x : Var) : State :=
  let arm := match s.arm x with
    | some (_, ys) => ys
    | none => []
  let heirs := if rules.oneArmOwns then arm else s.bound.filter (s.parent · = some x)
  { s with
    own := fun y => if y = x then 0 else if y ∈ heirs then s.own y + 1 else s.own y
    parent := fun y => if y = x ∨ y ∈ heirs then none else s.parent y
    shell := update s.shell x true }

def checkFrom (rules : Rules) (s : State) : Expr → Except Err Unit
  | .ret x => do
    let s ← s.give rules x
    if s.bound.any s.shell then .error .shellNotDisposed
  | .stop => .ok ()
  | .branch left right => do
    checkFrom rules s left
    checkFrom rules s right
  | .plain y body => do
    let s ← s.bind y 0 none
    checkFrom rules { s with plain := update s.plain y true } body
  | .view y x body => do
    s.read x
    checkFrom rules (← s.bind y 0 (some x)) body
  | .call y takes reads body => do
    -- Every argument is read before the call takes any, as in `verify.rs`.
    reads.forM s.read
    takes.forM s.read
    let s ← takes.foldlM (State.give rules) s
    checkFrom rules (← s.bind y 1 none) body
  | .con y _ xs body => do
    let s ← xs.foldlM (State.give rules) s
    checkFrom rules (← s.bind y 1 none) body
  | .reuse y token tag xs body => do
    let s ← xs.foldlM (State.give rules) s
    let matched := match s.arm token with
      | some (t, ys) => decide (t = tag ∧ ys.length = xs.length)
      | none => false
    if !matched then .error .reuseOfUnmatchedToken
    else
      let s ← if s.shell token then pure { s with shell := update s.shell token false }
        else do
          let s ← s.release rules token
          pure (if rules.reuseEndsViews then s
            else { s with loose := fun v => s.loose v || decide (s.parent v = some token) })
      checkFrom rules (← s.bind y 1 none) body
  | .matchOn x tag ys hit miss => do
    s.read x
    let inner ← ys.foldlM (fun s y => s.bind y 0 (some x)) s
    checkFrom rules { inner with arm := update inner.arm x (some (tag, ys)) } hit
    checkFrom rules s miss
  | .dup x body => do
    s.read x
    checkFrom rules { s with own := update s.own x (s.own x + 1) } body
  | .drop x body => do
    checkFrom rules (← s.release rules x) body
  | .freeShell x body =>
    if s.shell x then checkFrom rules { s with shell := update s.shell x false } body
    else .error .freeShellOutsideUniquePath
  | .dropSpec x unique shared => do
    s.read x
    if s.own x = 0 then .error .viewConsumed
    checkFrom rules (s.unique rules x) unique
    checkFrom rules s shared

def error? (rules : Rules) (e : Expr) : Option Err :=
  match checkFrom rules {} e with
  | .ok _ => none
  | .error err => some err

def check (e : Expr) : Bool := (error? .sound e).isNone

end Aether
