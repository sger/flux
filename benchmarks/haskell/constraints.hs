{-# LANGUAGE BangPatterns #-}
{-# OPTIONS_GHC -fno-full-laziness -fno-cse #-}
-- Port of benchmarks/flux/constraints.flx: nofib's five n-queens solvers (bt,
-- bm, bjbt, bjbt', fc) as the strict searches the Flux program runs, not
-- nofib's lazy passes over a search tree. Lists and data are strict, so each
-- node's table of conflicts is built whole, as in Flux.
import System.Environment

data List a = Nil | Cons !a !(List a)

-- Variable := value. A state lists the assignments, the latest first.
data Asg = Asg !Int !Int

data Conflict = Unknown | Known !(List Int)

data Res = Res !(List Int) !Int

-- Whether two queens don't attack each other.
rel :: Int -> Int -> Int -> Int -> Bool
rel i m j k = m /= k && abs (i - j) /= abs (m - k)

maxLevel :: List Asg -> Int
maxLevel (Cons (Asg v _) _) = v
maxLevel _ = 0

reverse' :: List Asg -> List Asg -> List Asg
reverse' Nil !acc = acc
reverse' (Cons x rest) !acc = reverse' rest (Cons x acc)

elem' :: Int -> List Int -> Bool
elem' _ Nil = False
elem' x (Cons y ys) = x == y || elem' x ys

append :: List Int -> List Int -> List Int
append Nil ys = ys
append (Cons x rest) ys = Cons x (append rest ys)

-- ys without the elements of xs.
without :: List Int -> List Int -> List Int
without Nil _ = Nil
without (Cons y rest) xs = if elem' y xs then without rest xs else Cons y (without rest xs)

-- Haskell's union, for lists without repeats.
union :: List Int -> List Int -> List Int
union xs ys = append xs (without ys xs)

isNil :: List a -> Bool
isNil Nil = True
isNil _ = False

isConflict :: Conflict -> Bool
isConflict (Known (Cons _ _)) = True
isConflict _ = False

isSolution :: Conflict -> Bool
isSolution (Known Nil) = True
isSolution _ = False

checkComplete :: List Asg -> Int -> Conflict
checkComplete s n = if maxLevel s == n then Known Nil else Unknown

-- The first earlier assignment, oldest first, that a conflicts with.
firstConflict :: Int -> Int -> List Asg -> List Int
firstConflict _ _ Nil = Nil
firstConflict i m (Cons (Asg j k) rest) =
  if rel i m j k then firstConflict i m rest else Cons i (Cons j Nil)

btLabel :: List Asg -> Int -> Conflict
btLabel Nil _ = Unknown
btLabel s@(Cons (Asg i m) rest) n = case firstConflict i m (reverse' rest Nil) of
  Nil -> checkComplete s n
  c -> Known c

-- Backtracking: the solutions below s, whose label is lab.
bt :: List Asg -> Int -> Conflict -> Int
bt s n lab =
  if maxLevel s == n then (if isSolution lab then 1 else 0) else btKids s n 1 0

btKids :: List Asg -> Int -> Int -> Int -> Int
btKids s n j !acc =
  if j > n then acc else btKids s n (j + 1) (acc + btChild (Cons (Asg (maxLevel s + 1) j) s) n)

btChild :: List Asg -> Int -> Int
btChild c n =
  let !lab = btLabel c n
   in if isConflict lab then 0 else bt c n lab

-- The table of conflicts: a row per variable, an entry per value.
unknowns :: Int -> List Conflict
unknowns k = if k == 0 then Nil else Cons Unknown (unknowns (k - 1))

emptyRows :: Int -> Int -> List (List Conflict)
emptyRows k n = if k == 0 then Nil else Cons (unknowns n) (emptyRows (k - 1) n)

emptyTable :: Int -> List (List Conflict)
emptyTable n = Cons Nil (emptyRows n n)

mark :: Conflict -> Int -> Int -> Int -> Int -> Conflict
mark Unknown v x var val = if rel v x var val then Unknown else Known (Cons v (Cons var Nil))
mark c _ _ _ _ = c

fillRow :: Int -> Int -> List Conflict -> Int -> Int -> List Conflict
fillRow _ _ Nil _ _ = Nil
fillRow v x (Cons c rest) var val = Cons (mark c v x var val) (fillRow v x rest var (val + 1))

fillRows :: Int -> Int -> List (List Conflict) -> Int -> List (List Conflict)
fillRows _ _ Nil _ = Nil
fillRows v x (Cons row rest) var = Cons (fillRow v x row var 1) (fillRows v x rest (var + 1))

-- The table for s's children: the rows after s's own, marked with what s's
-- latest assignment rules out.
fill :: List Asg -> List (List Conflict) -> List (List Conflict)
fill Nil rows = rows
fill (Cons (Asg v x) _) rows = fillRows v x rows (v + 1)

tail' :: List (List Conflict) -> List (List Conflict)
tail' (Cons _ rest) = rest
tail' _ = Nil

nth :: List Conflict -> Int -> Conflict
nth Nil _ = Unknown
nth (Cons c rest) i = if i == 0 then c else nth rest (i - 1)

-- bm's label: the table's entry for s's latest assignment, or whether s is
-- complete.
cached :: List Asg -> List (List Conflict) -> Int -> Conflict
cached Nil _ _ = Unknown
cached s@(Cons (Asg _ x) _) tbl n = case tbl of
  Cons row _ -> case nth row (x - 1) of
    Unknown -> checkComplete s n
    c -> c
  _ -> checkComplete s n

allConflicts :: List Conflict -> Bool
allConflicts Nil = True
allConflicts (Cons c rest) = isConflict c && allConflicts rest

collect :: List Conflict -> List Int
collect (Cons (Known cs) rest) = union cs (collect rest)
collect _ = Nil

-- fc's label: a conflict made of the first row of the table whose every
-- value is ruled out, or else bm's.
wiped :: List (List Conflict) -> Conflict -> Conflict
wiped Nil c = c
wiped (Cons row rest) c = if allConflicts row then Known (collect row) else wiped rest c

tabLabel :: List Asg -> List (List Conflict) -> Int -> Bool -> Conflict
tabLabel s tbl n fc = if fc then wiped tbl (cached s tbl n) else cached s tbl n

-- Backmarking, or with fc forward checking: the solutions below s.
tab :: List Asg -> List (List Conflict) -> Int -> Bool -> Conflict -> Int
tab s tbl n fc lab
  | maxLevel s == n = if isSolution lab then 1 else 0
  | otherwise = let !ctbl = fill s (tail' tbl) in tabKids s ctbl n fc 1 0

tabKids :: List Asg -> List (List Conflict) -> Int -> Bool -> Int -> Int -> Int
tabKids s ctbl n fc j !acc
  | j > n = acc
  | otherwise =
      tabKids s ctbl n fc (j + 1) (acc + tabChild (Cons (Asg (maxLevel s + 1) j) s) ctbl n fc)

tabChild :: List Asg -> List (List Conflict) -> Int -> Bool -> Int
tabChild c ctbl n fc =
  let !lab = tabLabel c ctbl n fc
   in if isConflict lab then 0 else tab c ctbl n fc lab

-- Backjumping: s's label after bj, and if the label is no conflict, the
-- solutions below s.
bj :: List Asg -> Int -> Res
bj s n = case btLabel s n of
  Known cs -> Res cs (if maxLevel s == n && isNil cs then 1 else 0)
  Unknown -> combine s n 1 Nil

-- nofib's combine over s's children: the first child whose conflict set
-- leaves its own variable out gives s its label; else the union of them all.
combine :: List Asg -> Int -> Int -> List Int -> Res
combine s n j !acc
  | j > n = Res acc 0
  | otherwise = combineWith s n j acc (bj (Cons (Asg (maxLevel s + 1) j) s) n)

combineWith :: List Asg -> Int -> Int -> List Int -> Res -> Res
combineWith s n j acc (Res cs count)
  | elem' (maxLevel s + 1) cs = combine s n (j + 1) (union cs acc)
  | isNil cs = Res Nil (count + bjRest s n (j + 1) 0)
  | otherwise = Res cs 0

-- The solutions below s's children from the j-th on, which the search
-- reaches once s is kept.
bjRest :: List Asg -> Int -> Int -> Int -> Int
bjRest s n j !acc =
  if j > n then acc else bjRest s n (j + 1) (acc + kept (bj (Cons (Asg (maxLevel s + 1) j) s) n))

kept :: Res -> Int
kept (Res cs count) = if isNil cs then count else 0

-- The root is never pruned, so the search reaches all its children whatever
-- its label. bj' keeps no children under a conflict, the root's included.
bjRoot :: Int -> Int -> Bool -> Int
bjRoot n j prime = if j > n then 0 else bjRootWith n j prime (bj (Cons (Asg 1 j) Nil) n)

bjRootWith :: Int -> Int -> Bool -> Res -> Int
bjRootWith n j prime (Res cs count)
  | elem' 1 cs = bjRoot n (j + 1) prime
  | isNil cs = count + bjRest Nil n (j + 1) 0
  | prime = 0
  | otherwise = bjRest Nil n (j + 1) 0

solveAll :: Int -> Int
solveAll n =
  let !t = emptyTable n
   in bt Nil n Unknown + tab Nil t n False Unknown + bjRoot n 1 False + bjRoot n 1 True
        + tab Nil t n True (Known Nil)

run :: Int -> Int -> Int
run 0 !acc = acc
run i !acc = run (i - 1) (acc + solveAll (6 + i `rem` 3))

main :: IO ()
main = do
  args <- getArgs
  let n = case args of
        [] -> 10
        (arg : _) -> read arg
  print (run n 0)
