import Aether.Syntax

/-!
# Running a program on a counted heap

A freed cell's location is never handed out again, so every use of freed
memory shows up as a `Fault` instead of reading whatever came next.
-/

namespace Aether

abbrev Loc := Nat

structure Cell where
  count : Nat
  tag : Tag
  fields : List Loc
  /-- On the unique path of a `dropSpec` the cell's references to its fields
  belong to the arm's binders, and only the block is left. -/
  shell : Bool := false
  deriving Repr, DecidableEq

/-- `none` is a freed cell. -/
abbrev Heap := List (Option Cell)

abbrev Env := Var → Option Loc

def Env.bind (env : Env) (x : Var) (l : Loc) : Env :=
  fun y => if y = x then some l else env y

def Env.bindAll (env : Env) : List Var → List Loc → Env
  | x :: xs, l :: ls => (env.bind x l).bindAll xs ls
  | _, _ => env

inductive Fault where
  | useAfterFree
  | doubleFree
  /-- A shell read or released as if it still had its fields. -/
  | shellUsed
  /-- `freeShell` of a cell that still owns its fields. -/
  | notAShell
  /-- A reuse wrote a different number of fields than the cell holds. -/
  | wrongSize
  | unbound
  /-- `release` ran out of steps. Its bound is meant to make this impossible. -/
  | outOfSteps
  deriving Repr, DecidableEq

def Heap.get (h : Heap) (l : Loc) : Except Fault Cell :=
  match h[l]? with
  | some (some c) => if c.shell then .error .shellUsed else .ok c
  | _ => .error .useAfterFree

def lookup (env : Env) (x : Var) : Except Fault Loc :=
  match env x with
  | some l => .ok l
  | none => .error .unbound

/-- Reads each of `xs`, which must be live. -/
def readAll (h : Heap) (env : Env) : List Var → Except Fault (List Loc)
  | [] => .ok []
  | x :: xs => do
    let l ← lookup env x
    let _ ← h.get l
    return l :: (← readAll h env xs)

/-- The fields of every cell. A release visits each at most once, since a cell is
freed at most once, whatever the counts say. -/
def Heap.fieldCount (h : Heap) : Nat :=
  h.foldl (fun n c => n + (c.map (·.fields.length)).getD 0) 0

/-- Gives up one reference to each location, freeing what reaches zero. -/
def releaseSteps : Nat → Heap → List Loc → Except Fault Heap
  | _, h, [] => .ok h
  | 0, _, _ :: _ => .error .outOfSteps
  | n + 1, h, l :: ls =>
    match h[l]? with
    | some (some c) =>
      if c.shell then .error .shellUsed
      else if c.count ≤ 1 then releaseSteps n (h.set l none) (c.fields ++ ls)
      else releaseSteps n (h.set l (some { c with count := c.count - 1 })) ls
    | _ => .error .doubleFree

def release (h : Heap) (ls : List Loc) : Except Fault Heap :=
  releaseSteps (ls.length + h.fieldCount) h ls

/-- `Reuse`, as native code lowers it: over a shell it only writes. Elsewhere
it tests the count, and a unique cell's old fields are released first, because
the reuse replaced a plain release. -/
def reuseCell (h : Heap) (l : Loc) (tag : Tag) (fields : List Loc) :
    Except Fault (Heap × Loc) := do
  match h[l]? with
  | some (some c) =>
    let new : Cell := { count := 1, tag, fields }
    if c.shell then
      if c.fields.length = fields.length then return (h.set l (some new), l)
      else .error .wrongSize
    else if c.count ≤ 1 then
      if c.fields.length = fields.length then
        let h ← release h c.fields
        return (h.set l (some new), l)
      else .error .wrongSize
    else
      return (h.set l (some { c with count := c.count - 1 }) ++ [some new], h.length)
  | _ => .error .useAfterFree

def run (h : Heap) (env : Env) : Expr → Except Fault (Heap × Loc)
  | .ret x => do
    let l ← lookup env x
    let _ ← h.get l
    return (h, l)
  | .con y tag xs body => do
    let ls ← readAll h env xs
    run (h ++ [some { count := 1, tag, fields := ls }]) (env.bind y h.length) body
  | .reuse y token tag xs body => do
    let ls ← readAll h env xs
    let (h, l) ← reuseCell h (← lookup env token) tag ls
    run h (env.bind y l) body
  | .matchOn x tag ys hit miss => do
    let c ← h.get (← lookup env x)
    if c.tag = tag ∧ c.fields.length = ys.length then
      run h (env.bindAll ys c.fields) hit
    else run h env miss
  | .dup x body => do
    let l ← lookup env x
    let c ← h.get l
    run (h.set l (some { c with count := c.count + 1 })) env body
  | .drop x body => do
    run (← release h [← lookup env x]) env body
  | .freeShell x body => do
    let l ← lookup env x
    match h[l]? with
    | some (some c) => if c.shell then run (h.set l none) env body else .error .notAShell
    | _ => .error .doubleFree
  | .dropSpec x unique shared => do
    let l ← lookup env x
    let c ← h.get l
    if c.count = 1 then run (h.set l (some { c with shell := true })) env unique
    else run h env shared

/-- Runs a whole program, then releases its result as a caller would. -/
def runMain (e : Expr) : Except Fault Heap := do
  let (h, l) ← run [] (fun _ => none) e
  release h [l]

def fault? (e : Expr) : Option Fault :=
  match runMain e with
  | .ok _ => none
  | .error f => some f

/-- Runs without a fault and leaves nothing on the heap. -/
def clean (e : Expr) : Bool :=
  match runMain e with
  | .ok h => h.all Option.isNone
  | .error _ => false

end Aether
