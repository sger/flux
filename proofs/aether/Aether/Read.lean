import Aether.Check

/-!
# Reading the plans the compiler writes

`flux --dump-aether=plans` writes one line per function (`src/aether/export.rs`).
A plan is written front to back: a word for the step, its numbers with each list
after its length, then what follows. This parser is not part of any proof.
-/

namespace Aether

abbrev Reader := StateT (List String) (Except String)

def word : Reader String := do
  match ← get with
  | w :: ws => set ws; return w
  | [] => throw "the plan ends early"

def number : Reader Nat := do
  let w ← word
  match w.toNat? with
  | some n => return n
  | none => throw s!"expected a number, found {w}"

def numbers : Reader (List Nat) := do
  (List.range (← number)).mapM fun _ => number

partial def plan : Reader Expr := do
  match ← word with
  | "ret" => return .ret (← number)
  | "stop" => return .stop
  | "branch" => return .branch (← plan) (← plan)
  | "plain" => return .plain (← number) (← plan)
  | "view" => return .view (← number) (← number) (← plan)
  | "call" => return .call (← number) (← numbers) (← numbers) (← plan)
  | "con" => return .con (← number) (← number) (← numbers) (← plan)
  | "reuse" => return .reuse (← number) (← number) (← number) (← numbers) (← plan)
  | "match" => return .matchOn (← number) (← number) (← numbers) (← plan) (← plan)
  | "dup" => return .dup (← number) (← plan)
  | "drop" => return .drop (← number) (← plan)
  | "free_shell" => return .freeShell (← number) (← plan)
  | "drop_spec" => return .dropSpec (← number) (← plan) (← plan)
  | w => throw s!"unknown step {w}"

def readPlan (words : List String) : Except String Expr := do
  let (e, rest) ← plan.run words
  if rest.isEmpty then return e else throw "words left after the plan"

end Aether
