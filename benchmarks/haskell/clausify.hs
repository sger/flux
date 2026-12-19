{-# LANGUAGE BangPatterns #-}
{-# OPTIONS_GHC -fno-full-laziness -fno-cse #-}
-- Port of benchmarks/flux/clausify.flx: a formula to clausal form, by
-- rewriting it in passes. Formulas and lists are strict, as Flux's are.
import System.Environment

data List a = Nil | Cons !a !(List a)

data Formula
  = Sym !Int
  | Not !Formula
  | Dis !Formula !Formula
  | Con !Formula !Formula
  | Imp !Formula !Formula
  | Eqv !Formula !Formula

-- The symbols on the left of <= and on its right, each sorted.
data Clause = Clause !(List Int) !(List Int)

-- Eliminate => and =.
elim :: Formula -> Formula
elim (Sym s) = Sym s
elim (Not p) = Not (elim p)
elim (Dis p q) = Dis (elim p) (elim q)
elim (Con p q) = Con (elim p) (elim q)
elim (Imp p q) = Dis (Not (elim p)) (elim q)
elim (Eqv p q) = Con (elim (Imp p q)) (elim (Imp q p))

-- Push negations down to the symbols.
negin :: Formula -> Formula
negin (Not (Dis p q)) = Con (negin (Not p)) (negin (Not q))
negin (Not (Con p q)) = Dis (negin (Not p)) (negin (Not q))
negin (Not (Not p)) = negin p
negin (Dis p q) = Dis (negin p) (negin q)
negin (Con p q) = Con (negin p) (negin q)
negin f = f

conjunct :: Formula -> Bool
conjunct (Con _ _) = True
conjunct _ = False

-- Push disjunctions below conjunctions.
disin :: Formula -> Formula
disin (Dis p (Con q r)) = Con (disin (Dis p q)) (disin (Dis p r))
disin (Dis (Con p q) r) = Con (disin (Dis p r)) (disin (Dis q r))
disin (Dis p q) = disinParts (disin p) (disin q)
disin (Con p q) = Con (disin p) (disin q)
disin f = f

disinParts :: Formula -> Formula -> Formula
disinParts !dp !dq = if conjunct dp || conjunct dq then disin (Dis dp dq) else Dis dp dq

-- The conjuncts, onto acc.
split :: Formula -> List Formula -> List Formula
split (Con p q) !acc = split p (split q acc)
split f !acc = Cons f acc

-- x into a sorted list, once.
insert :: Int -> List Int -> List Int
insert x Nil = Cons x Nil
insert x xs@(Cons y ys)
  | x < y = Cons x xs
  | x > y = Cons y (insert x ys)
  | otherwise = xs

clause :: Formula -> Clause -> Clause
clause (Dis p q) !c = clause p (clause q c)
clause (Sym s) (Clause pos neg) = Clause (insert s pos) neg
clause (Not (Sym s)) (Clause pos neg) = Clause pos (insert s neg)
clause _ c = c

member :: Int -> List Int -> Bool
member _ Nil = False
member x (Cons y ys) = x == y || member x ys

-- Whether a symbol is on both sides.
taut :: List Int -> List Int -> Bool
taut Nil _ = False
taut (Cons x xs) neg = member x neg || taut xs neg

compareLists :: List Int -> List Int -> Int
compareLists Nil Nil = 0
compareLists Nil _ = -1
compareLists (Cons _ _) Nil = 1
compareLists (Cons x xt) (Cons y yt)
  | x < y = -1
  | x > y = 1
  | otherwise = compareLists xt yt

compareClauses :: Clause -> Clause -> Int
compareClauses (Clause ap an) (Clause bp bn) = thenCompare (compareLists ap bp) an bn

thenCompare :: Int -> List Int -> List Int -> Int
thenCompare c xs ys = if c /= 0 then c else compareLists xs ys

-- c into a sorted list of clauses, once.
insertClause :: Clause -> List Clause -> List Clause
insertClause c Nil = Cons c Nil
insertClause c cs@(Cons d ds) = insertAt (compareClauses c d) c d ds cs

insertAt :: Int -> Clause -> Clause -> List Clause -> List Clause -> List Clause
insertAt o c d ds cs
  | o < 0 = Cons c cs
  | o > 0 = Cons d (insertClause c ds)
  | otherwise = cs

-- The clauses of the conjuncts that aren't tautologies, sorted, from the last
-- conjunct to the first.
unicl :: List Formula -> List Clause
unicl Nil = Nil
unicl (Cons f rest) = addClause (clause f (Clause Nil Nil)) (unicl rest)

addClause :: Clause -> List Clause -> List Clause
addClause c@(Clause pos neg) !x = if taut pos neg then x else insertClause c x

hashList :: List Int -> Int -> Int
hashList Nil !acc = acc
hashList (Cons x xt) !acc = hashList xt ((acc * 31 + x + 1) `rem` 1000000007)

hashClauses :: List Clause -> Int -> Int
hashClauses Nil !acc = acc
hashClauses (Cons (Clause pos neg) rest) !acc =
  hashClauses rest (hashList neg (hashList pos acc * 7 + 3))

formula :: Int -> Formula
formula s =
  let a = Sym s
      three = Eqv a (Eqv a a)
   in Eqv three (Eqv three three)

clausify :: Formula -> List Clause
clausify f = unicl (split (disin (negin (elim f))) Nil)

run :: Int -> Int -> Int
run 0 !acc = acc
run i !acc = run (i - 1) ((acc + hashClauses (clausify (formula (i `rem` 26))) 0) `rem` 1000000007)

main :: IO ()
main = do
  args <- getArgs
  let n = case args of
        [] -> 10
        (arg : _) -> read arg
  print (run n 0)
