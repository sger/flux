import Aether.Read
import Std.Data.HashMap

/-!
Reads plans from standard input and compares this checker's answer with the one
`verify.rs` gave. Exits with 1 when they disagree on a plan.

    plan <name> <ok, or the errors> <views given away> <the plan>
    skip <name> <why it could not be written>
-/

open Aether

/-- How the two answers compare. -/
inductive Outcome where
  | bothAccept
  | bothReject
  /-- `verify.rs` reports the view given away, but doesn't stop the build. -/
  | knownView
  /-- `verify.rs` rejects how the plan is written, and it misuses no memory. -/
  | shapeRule
  | onlyModelRejects (err : Err)
  | onlyRustRejects

/-- Errors of `verify.rs` about how a plan is written, which this model accepts. -/
def shapeRules : List String :=
  ["InvalidAetherCallModes", "InvalidAetherCallGuards", "InvalidFieldMask",
    "InvalidDropSpecializedScrutinee", "InvalidDropSpecializedUse"]

def compare (rust : String) (views : Nat) (e : Expr) : Outcome :=
  match rust == "ok", error? .sound e with
  | true, none => .bothAccept
  | true, some err =>
    if 0 < views && (error? { viewConsumed := false } e).isNone then .knownView
    else .onlyModelRejects err
  | false, some _ => .bothReject
  | false, none =>
    if (rust.splitOn ",").all shapeRules.contains then .shapeRule else .onlyRustRejects

structure Tally where
  accept : Nat := 0
  reject : Nat := 0
  known : Nat := 0
  shape : Nat := 0
  modelOnly : Nat := 0
  rustOnly : Nat := 0
  unread : Nat := 0
  skipped : Std.HashMap String Nat := {}

def Tally.line (t : Tally) (line : String) : IO Tally := do
  match line.splitOn " " with
  | "skip" :: _ :: why =>
    return { t with skipped := t.skipped.alter (" ".intercalate why) fun n => some (n.getD 0 + 1) }
  | "plan" :: name :: rust :: views :: words =>
    match readPlan words with
    | .error msg =>
      IO.println s!"unread\t{name}\t{msg}"
      return { t with unread := t.unread + 1 }
    | .ok e =>
      match compare rust (views.toNat?.getD 0) e with
      | .bothAccept => return { t with accept := t.accept + 1 }
      | .bothReject => return { t with reject := t.reject + 1 }
      | .knownView => return { t with known := t.known + 1 }
      | .shapeRule => return { t with shape := t.shape + 1 }
      | .onlyModelRejects err =>
        IO.println s!"only the model rejects\t{name}\t{repr err}"
        return { t with modelOnly := t.modelOnly + 1 }
      | .onlyRustRejects =>
        IO.println s!"only verify.rs rejects\t{name}\t{rust}"
        return { t with rustOnly := t.rustOnly + 1 }
  | _ => return t

partial def loop (input : IO.FS.Stream) (t : Tally) : IO Tally := do
  let line ← input.getLine
  if line.isEmpty then return t
  loop input (← t.line line.trimAscii.toString)

def main : IO UInt32 := do
  let t ← loop (← IO.getStdin) {}
  IO.println s!"both accept: {t.accept}"
  IO.println s!"both reject: {t.reject}"
  IO.println s!"a view given away, which verify.rs only reports: {t.known}"
  IO.println s!"verify.rs rejects only how it is written: {t.shape}"
  IO.println s!"only the model rejects: {t.modelOnly}"
  IO.println s!"only verify.rs rejects: {t.rustOnly}"
  IO.println s!"could not be read: {t.unread}"
  for (why, n) in t.skipped.toList.mergeSort (·.2 ≥ ·.2) do
    IO.println s!"skipped, {why}: {n}"
  return if t.modelOnly + t.rustOnly + t.unread == 0 then 0 else 1
