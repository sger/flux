{-# LANGUAGE BangPatterns #-}
{-# OPTIONS_GHC -fno-full-laziness -fno-cse #-}
-- Port of benchmarks/flux/boyer.flx: the Gabriel benchmark, rewriting a
-- theorem with lemmas kept in a table indexed by symbol. Terms and lists are
-- strict, as Flux's are.
import Data.Array
import System.Environment

data List a = Nil | Cons !a !(List a)

data Term = Var !Int | Fun !Int !(List Term)

data Lemma = Lemma !Term !Term

data Bind = Bind !Int !Term

data Unified = Fail | Matched !(List Bind)

l :: [a] -> List a
l = foldr Cons Nil

va, vb, vc, vd, vx, vy, vz, vu, vw :: Term
va = Var 0
vb = Var 1
vc = Var 2
vd = Var 3
vx = Var 4
vy = Var 5
vz = Var 6
vu = Var 7
vw = Var 8

kFalse, kFour, kNil, kOne, kTrue, kTwo, kZero :: Term
kFalse = Fun 20 Nil
kFour = Fun 21 Nil
kNil = Fun 33 Nil
kOne = Fun 38 Nil
kTrue = Fun 46 Nil
kTwo = Fun 47 Nil
kZero = Fun 48 Nil

f1 :: Int -> Term -> Term
f1 s a = Fun s (Cons a Nil)

f2 :: Int -> Term -> Term -> Term
f2 s a b = Fun s (Cons a (Cons b Nil))

add1, consp, even_, f, length_, listp, nilp, nlistp, not_, odd_, reverse_, sub1, zerop :: Term -> Term
add1 = f1 9
consp = f1 13
even_ = f1 17
f = f1 19
length_ = f1 28
listp = f1 31
nilp = f1 34
nlistp = f1 35
not_ = f1 36
odd_ = f1 37
reverse_ = f1 43
sub1 = f1 44
zerop = f1 49

and_, append, cons, difference, divides, equal, exp_, gcd_, greatereqp, greaterp, iff, implies,
  lesseqp, lessp, member, or_, plus, quotient, remainder, times :: Term -> Term -> Term
and_ = f2 10
append = f2 11
cons = f2 12
difference = f2 14
divides = f2 15
equal = f2 16
exp_ = f2 18
gcd_ = f2 22
greatereqp = f2 23
greaterp = f2 24
iff = f2 26
implies = f2 27
lesseqp = f2 29
lessp = f2 30
member = f2 32
or_ = f2 39
plus = f2 40
quotient = f2 41
remainder = f2 42
times = f2 45

if_ :: Term -> Term -> Term -> Term
if_ a b c = Fun 25 (Cons a (Cons b (Cons c Nil)))

lemmasOf :: Int -> List Lemma
lemmasOf 10 = l [Lemma (and_ vx vy) (if_ vx (if_ vy kTrue kFalse) kFalse)]
lemmasOf 11 = l [Lemma (append (append vx vy) vz) (append vx (append vy vz))]
lemmasOf 13 = l [Lemma (consp (cons vx vy)) kTrue]
lemmasOf 14 =
  l
    [ Lemma (difference vx vx) kZero,
      Lemma (difference (plus vx vy) vx) vy,
      Lemma (difference (plus vy vx) vx) vy,
      Lemma (difference (plus vx vy) (plus vx vz)) (difference vy vz),
      Lemma (difference (plus vy (plus vx vz)) vx) (plus vy vz),
      Lemma (difference (add1 (plus vy vz)) vz) (add1 vy),
      Lemma (difference (add1 (add1 vx)) kTwo) vx
    ]
lemmasOf 15 = l [Lemma (divides vx vy) (zerop (remainder vy vx))]
lemmasOf 16 =
  l
    [ Lemma (equal (plus vx vy) kZero) (and_ (zerop vx) (zerop vy)),
      Lemma (equal (plus vx vy) (plus vx vz)) (equal vy vz),
      Lemma (equal kZero (difference vx vy)) (not_ (lessp vy vx)),
      Lemma (equal vx (difference vx vy)) (or_ (equal vx kZero) (zerop vy)),
      Lemma (equal (times vx vy) kZero) (or_ (zerop vx) (zerop vy)),
      Lemma (equal (append vx vy) (append vx vz)) (equal vy vz),
      Lemma (equal vy (times vx vy)) (or_ (equal vy kZero) (equal vx kOne)),
      Lemma (equal vx (times vx vy)) (or_ (equal vx kZero) (equal vy kOne)),
      Lemma (equal (times vx vy) kOne) (and_ (equal vx kOne) (equal vy kOne)),
      Lemma
        (equal (difference vx vy) (difference vz vy))
        (if_ (lessp vx vy) (not_ (lessp vy vz)) (if_ (lessp vz vy) (not_ (lessp vy vx)) (equal vx vz))),
      Lemma (equal (lessp vx vy) vz) (if_ (lessp vx vy) (equal kTrue vz) (equal kFalse vz))
    ]
lemmasOf 17 = l [Lemma (even_ vx) (if_ (zerop vx) kTrue (odd_ (sub1 vx)))]
lemmasOf 18 =
  l
    [ Lemma (exp_ vx (plus vy vz)) (times (exp_ vx vy) (exp_ vx vz)),
      Lemma (exp_ vx (times vy vz)) (exp_ (exp_ vx vy) vz)
    ]
lemmasOf 21 = l [Lemma kFour (add1 (add1 kTwo))]
lemmasOf 22 =
  l
    [ Lemma (gcd_ vx vy) (gcd_ vy vx),
      Lemma (gcd_ (times vx vz) (times vy vz)) (times vz (gcd_ vx vy))
    ]
lemmasOf 23 = l [Lemma (greatereqp vx vy) (not_ (lessp vx vy))]
lemmasOf 24 = l [Lemma (greaterp vx vy) (lessp vy vx)]
lemmasOf 25 = l [Lemma (if_ (if_ vx vy vz) vu vw) (if_ vx (if_ vy vu vw) (if_ vz vu vw))]
lemmasOf 26 = l [Lemma (iff vx vy) (and_ (implies vx vy) (implies vy vx))]
lemmasOf 27 = l [Lemma (implies vx vy) (if_ vx (if_ vy kTrue kFalse) kTrue)]
lemmasOf 28 =
  l
    [ Lemma (length_ (reverse_ vx)) (length_ vx),
      Lemma (length_ (cons vx (cons vy (cons vz (cons vu vw))))) (plus kFour (length_ vw))
    ]
lemmasOf 29 = l [Lemma (lesseqp vx vy) (not_ (lessp vy vx))]
lemmasOf 30 =
  l
    [ Lemma (lessp (remainder vx vy) vy) (not_ (zerop vy)),
      Lemma (lessp (quotient vx vy) vx) (and_ (not_ (zerop vx)) (lessp kOne vy)),
      Lemma (lessp (plus vx vy) (plus vx vz)) (lessp vy vz),
      Lemma (lessp (times vx vz) (times vy vz)) (and_ (not_ (zerop vz)) (lessp vx vy)),
      Lemma (lessp vy (plus vx vy)) (not_ (zerop vx))
    ]
lemmasOf 31 = l [Lemma (listp vx) (or_ (nilp vx) (consp vx))]
lemmasOf 32 =
  l
    [ Lemma (member vx (append vy vz)) (or_ (member vx vy) (member vx vz)),
      Lemma (member vx (reverse_ vy)) (member vx vy)
    ]
lemmasOf 34 = l [Lemma (nilp vx) (equal vx kNil)]
lemmasOf 35 = l [Lemma (nlistp vx) (not_ (listp vx))]
lemmasOf 36 = l [Lemma (not_ vx) (if_ vx kFalse kTrue)]
lemmasOf 37 = l [Lemma (odd_ vx) (even_ (sub1 vx))]
lemmasOf 38 = l [Lemma kOne (add1 kZero)]
lemmasOf 39 = l [Lemma (or_ vx vy) (if_ vx kTrue (if_ vy kTrue kFalse))]
lemmasOf 40 =
  l
    [ Lemma (plus (plus vx vy) vz) (plus vx (plus vy vz)),
      Lemma (plus (remainder vx vy) (times vy (quotient vx vy))) vx,
      Lemma (plus vx (add1 vy)) (add1 (plus vx vy))
    ]
lemmasOf 41 =
  l
    [ Lemma (quotient (plus vx (plus vx vy)) kTwo) (plus vx (quotient vy kTwo)),
      Lemma (quotient (times vy vx) vy) (if_ (zerop vy) kZero vx)
    ]
lemmasOf 42 =
  l
    [ Lemma (remainder vx kOne) kZero,
      Lemma (remainder vx vx) kZero,
      Lemma (remainder (times vx vy) vx) kZero,
      Lemma (remainder (times vx vy) vy) kZero
    ]
lemmasOf 43 = l [Lemma (reverse_ (append vx vy)) (append (reverse_ vy) (reverse_ vx))]
lemmasOf 44 = l [Lemma (sub1 (add1 vx)) vx]
lemmasOf 45 =
  l
    [ Lemma (times vx (plus vy vz)) (plus (times vx vy) (times vx vz)),
      Lemma (times (times vx vy) vz) (times vx (times vy vz)),
      Lemma (times vx (difference vy vz)) (difference (times vy vx) (times vz vx)),
      Lemma (times vx (add1 vy)) (plus vx (times vx vy))
    ]
lemmasOf 47 = l [Lemma kTwo (add1 kOne)]
lemmasOf 49 = l [Lemma (zerop vx) (equal vx kZero)]
lemmasOf _ = Nil

type Table = Array Int (List Lemma)

buildTable :: Table
buildTable = listArray (0, 49) [let !ls = lemmasOf i in ls | i <- [0 .. 49]]

getOr :: Table -> Int -> List Lemma
getOr table i = if i >= 0 && i <= 49 then table ! i else Nil

termEq :: Term -> Term -> Bool
termEq (Var i) (Var j) = i == j
termEq (Fun g1 as1) (Fun g2 as2) = g1 == g2 && termsEq as1 as2
termEq _ _ = False

termsEq :: List Term -> List Term -> Bool
termsEq Nil Nil = True
termsEq (Cons x xt) (Cons y yt) = termEq x y && termsEq xt yt
termsEq _ _ = False

find :: Int -> List Bind -> Maybe Term
find _ Nil = Nothing
find v (Cons (Bind w t) rest) = if v == w then Just t else find v rest

-- Match term1 against the pattern term2, whose variables subst may bind.
unify1 :: Term -> Term -> List Bind -> Unified
unify1 term1 (Var v) subst = case find v subst of
  Just t -> if termEq term1 t then Matched subst else Fail
  Nothing -> Matched (Cons (Bind v term1) subst)
unify1 (Fun g1 as1) (Fun g2 as2) subst = if g1 == g2 then unifyList as1 as2 subst else Fail
unify1 _ _ _ = Fail

unifyList :: List Term -> List Term -> List Bind -> Unified
unifyList Nil Nil subst = Matched subst
unifyList (Cons t1 rest1) (Cons t2 rest2) subst = case unify1 t1 t2 subst of
  Matched s -> unifyList rest1 rest2 s
  Fail -> Fail
unifyList _ _ _ = Fail

applySubst :: List Bind -> Term -> Term
applySubst subst term@(Var v) = case find v subst of
  Just t -> t
  Nothing -> term
applySubst subst (Fun g args) = Fun g (applyList subst args)

applyList :: List Bind -> List Term -> List Term
applyList _ Nil = Nil
applyList subst (Cons t rest) = Cons (applySubst subst t) (applyList subst rest)

rewrite :: Term -> Table -> Term
rewrite term@(Var _) _ = term
rewrite (Fun g args) table = rewriteWith (Fun g (rewriteList args table)) (getOr table g) table

rewriteList :: List Term -> Table -> List Term
rewriteList Nil _ = Nil
rewriteList (Cons t rest) table = Cons (rewrite t table) (rewriteList rest table)

rewriteWith :: Term -> List Lemma -> Table -> Term
rewriteWith !term Nil _ = term
rewriteWith !term (Cons (Lemma lhs rhs) rest) table = case unify1 term lhs Nil of
  Matched s -> rewrite (applySubst s rhs) table
  Fail -> rewriteWith term rest table

elem' :: Term -> List Term -> Bool
elem' _ Nil = False
elem' x (Cons y ys) = termEq x y || elem' x ys

truep :: Term -> List Term -> Bool
truep (Fun 46 _) _ = True
truep x lst = elem' x lst

falsep :: Term -> List Term -> Bool
falsep (Fun 20 _) _ = True
falsep x lst = elem' x lst

tautologyp :: Term -> List Term -> List Term -> Bool
tautologyp x trueLst falseLst
  | truep x trueLst = True
  | falsep x falseLst = False
  | otherwise = case x of
      Fun 25 args -> tautIf args trueLst falseLst
      _ -> False

-- An if is a tautology when each branch is, under what its condition says.
tautIf :: List Term -> List Term -> List Term -> Bool
tautIf (Cons cond (Cons t (Cons e _))) trueLst falseLst
  | truep cond trueLst = tautologyp t trueLst falseLst
  | falsep cond falseLst = tautologyp e trueLst falseLst
  | otherwise =
      tautologyp t (Cons cond trueLst) falseLst && tautologyp e trueLst (Cons cond falseLst)
tautIf _ _ _ = False

subst0 :: List Bind
subst0 =
  l
    [ Bind 4 (f (plus (plus va vb) (plus vc kZero))),
      Bind 5 (f (times (times va vb) (plus vc vd))),
      Bind 6 (f (reverse_ (append (append va vb) kNil))),
      Bind 7 (equal (plus va vb) (difference vx vy)),
      Bind 8 (lessp (remainder va vb) (member va (length_ vb)))
    ]

theorem :: Term -> Term
theorem xxxx =
  implies (and_ (implies xxxx vy) (and_ (implies vy vz) (and_ (implies vz vu) (implies vu vw)))) (implies vx vw)

test0 :: Term -> Table -> Bool
test0 xxxx table = tautologyp (rewrite (applySubst subst0 (theorem xxxx)) table) Nil Nil
{-# NOINLINE test0 #-}

run :: Int -> Table -> Int -> Int
run 0 _ !acc = acc
run i table !acc = run (i - 1) table (if test0 vx table then acc + 1 else acc)

main :: IO ()
main = do
  args <- getArgs
  let n = case args of
        [] -> 10
        (arg : _) -> read arg
  print (run n buildTable 0)
