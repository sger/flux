import Aether.Run
import Aether.Check

/-!
# Programs that run clean, and programs that fault

Each `example` is checked by the build. Tag 0 is a leaf, 1 a box, 2 a pair.
-/

namespace Aether.Examples

open Expr

/-- `let p = Pair(leaf, leaf)`, binding the leaves as 0 and 1 and `p` as 2. -/
def pair (body : Expr) : Expr := con 0 0 [] (con 1 0 [] (con 2 2 [0, 1] body))

/-- `case p of Pair(a, b)`, binding `a` as 3 and `b` as 4. The other arm can't
run; it returns `p`. -/
def open2 (body : Expr) : Expr := pair (matchOn 2 2 [3, 4] body (ret 2))

/-! ## Accepted, and clean -/

def copyThenDrop := open2 (dup 3 (drop 2 (ret 3)))

/-- Swaps a pair in place, or copies it when it is shared. -/
def swapBody : Expr :=
  dropSpec 2 (reuse 5 2 2 [4, 3] (ret 5)) (dup 3 (dup 4 (drop 2 (con 6 2 [4, 3] (ret 6)))))

def swapUnique := open2 swapBody

/-- Holds the pair twice, so the shared path runs. The second reference goes
into the result. -/
def swapShared := open2 (dup 2 (dropSpec 2 (freeShell 2 (drop 3 (ret 4)))
  (dup 3 (dup 4 (drop 2 (con 5 2 [4, 3] (con 6 2 [5, 2] (ret 6))))))))

def freeShellKeepsField := open2 (dropSpec 2 (freeShell 2 (drop 4 (ret 3)))
  (dup 3 (drop 2 (ret 3))))

/-- A reuse outside a `dropSpec`: the arm copies the fields it keeps. -/
def reuseAfterCopies := open2 (dup 3 (dup 4 (reuse 5 2 2 [4, 3] (ret 5))))

/-- The call takes a copy, and the caller keeps its own reference. -/
def copyGiven := con 0 0 [] (dup 0 (call 1 [0] [] (drop 0 (ret 1))))

/-- The call only reads the value, so the caller still releases it. -/
def lentToCall := con 0 0 [] (call 1 [] [0] (drop 0 (ret 1)))

/-- An Int in a box can be copied and released any number of times. -/
def plainField := plain 0 (con 1 1 [0] (drop 0 (drop 0 (dup 0 (ret 1)))))

/-- Two boxes hold one Int. The first is taken apart, and then the Int is too,
which must free nothing: the second box still reads it. -/
def plainTakenApart := plain 0 (con 1 1 [0] (con 2 1 [0] (matchOn 1 1 [3]
  (dropSpec 1 (freeShell 1 (dropSpec 3 (freeShell 3 (readSecond 4)) (drop 3 (readSecond 5))))
    (ret 2)) (ret 2))))
where readSecond (x : Var) := matchOn 2 1 [x] (dup x (drop 2 (ret x))) stop

def viewCopied := pair (view 3 2 (dup 3 (drop 2 (ret 3))))

def bothBranches := con 0 0 [] (branch (ret 0) (dup 0 (drop 0 (branch (ret 0) stop))))

/-- A function whose parameter, 2, is lent: a caller holds it in 1. -/
def lent (body : Expr) : Expr := con 0 0 [] (con 1 1 [0] (matchOn 1 1 [2] body stop))

def lentCopied := lent (dup 2 (call 3 [2] [] (drop 3 (ret 1))))

def good : List Expr :=
  [copyThenDrop, swapUnique, swapShared, freeShellKeepsField, reuseAfterCopies, copyGiven,
    lentToCall, plainField, plainTakenApart, viewCopied, lentCopied]

example : good.all clean = true := by decide
example : good.all check = true := by decide

/-- Only one side stops, so the other can leave its value behind. -/
example : check bothBranches = true ∧ fault? bothBranches = none := by decide

/-! ## Rejected, and faulty -/

def bad (e : Expr) (err : Err) (fault : Fault) : Prop :=
  error? .sound e = some err ∧ fault? e = some fault

instance (e err fault) : Decidable (bad e err fault) := by unfold bad; infer_instance

def droppedTwice := con 0 0 [] (con 1 0 [] (drop 0 (drop 0 (ret 1))))
example : bad droppedTwice .doubleDrop .doubleFree := by decide

def readAfterDrop := con 0 0 [] (drop 0 (ret 0))
example : bad readAfterDrop .usedAfterRelease .useAfterFree := by decide

def viewOutlivesOwner := open2 (drop 2 (ret 3))
example : bad viewOutlivesOwner .usedAfterRelease .useAfterFree := by decide

def shellFreedOnSharedPath :=
  open2 (dup 2 (dropSpec 2 (freeShell 2 (drop 4 (ret 3))) (freeShell 2 (ret 3))))
example : bad shellFreedOnSharedPath .freeShellOutsideUniquePath .notAShell := by decide

def reuseOfAnotherShape := open2 (reuse 5 2 1 [2] (ret 5))
example : error? .sound reuseOfAnotherShape = some .reuseOfUnmatchedToken := by decide
example : fault? reuseOfAnotherShape = some .wrongSize := by decide

def tokenReadOnUniquePath := open2 (dropSpec 2 (ret 2) (ret 2))
example : bad tokenReadOnUniquePath .usedAfterRelease .shellUsed := by decide

/-- A leak and not a fault, but `verify.rs` rejects it and so does the model. -/
def shellLeft := open2 (dropSpec 2 (drop 4 (ret 3)) (ret 2))
example : error? .sound shellLeft = some .shellNotDisposed := by decide
example : fault? shellLeft = none ∧ clean shellLeft = false := by decide

def readAfterGiven := con 0 0 [] (call 1 [0] [] (ret 0))
example : bad readAfterGiven .usedAfterRelease .useAfterFree := by decide

/-- One reference can't fill two positions that each take one. -/
def givenTwice := con 0 0 [] (call 1 [0, 0] [] (ret 1))
example : bad givenTwice .usedAfterRelease .doubleFree := by decide

def viewReadAfterDrop := pair (view 3 2 (drop 2 (ret 3)))
example : bad viewReadAfterDrop .usedAfterRelease .useAfterFree := by decide

/-- A fault on one side of a choice is enough, whichever side it is. -/
def oneBranchFaults := con 0 0 [] (branch (drop 0 (ret 0)) (ret 0))
example : bad oneBranchFaults .usedAfterRelease .useAfterFree := by decide

def lentDropped := lent (drop 2 (ret 1))
example : bad lentDropped .viewDropped .doubleFree := by decide

/-! ## What each switchable rule is for

Each program faults, the rule rejects it, and without the rule it is accepted. -/

def needs (weaker : Rules) (e : Expr) (err : Err) (fault : Fault) : Prop :=
  bad e err fault ∧ error? weaker e = none

instance (w e err fault) : Decidable (needs w e err fault) := by unfold needs; infer_instance

/-- `a` goes into a box with no copy, so the box and the pair both release it. -/
def viewGivenAway := open2 (con 5 1 [3] (drop 2 (ret 5)))
example : needs { viewConsumed := false } viewGivenAway .viewConsumed .doubleFree := by decide

/-- `a` is dropped while the pair still holds it. -/
def viewDropped := open2 (drop 3 (ret 2))
example : needs { viewDropped := false } viewDropped .viewDropped .doubleFree := by decide

/-- The reuse releases the pair's old fields, then `a` is read. -/
def viewReadAfterReuse := con 7 0 [] (con 8 0 [] (open2 (reuse 5 2 2 [7, 8]
  (dup 3 (drop 3 (ret 5))))))
example : needs { reuseEndsViews := false } viewReadAfterReuse .usedAfterRelease .useAfterFree := by
  decide

/-- The pair is matched twice, and both arms' names for its first field are
released on the unique path. -/
def twoArmsOneField := open2 (matchOn 2 2 [5, 6]
  (dropSpec 2 (freeShell 2 (drop 3 (drop 5 (ret 4)))) (ret 2)) (ret 2))
example : error? .sound twoArmsOneField = some .doubleDrop := by decide
example : needs { oneArmOwns := false } twoArmsOneField .doubleDrop .doubleFree := by decide

end Aether.Examples
