{-# LANGUAGE BangPatterns #-}
{-# OPTIONS_GHC -fno-full-laziness -fno-cse #-}
-- Port of benchmarks/flux/lambda.flx: an environment interpreter for a small
-- lambda calculus multiplying Church numerals. Values and environments are
-- strict, as Flux's are.
import System.Environment

data List a = Nil | Cons !a !(List a)

data Term = Var !Int | Lam !Term | App !Term !Term | Lit !Int | Add !Term !Term

data Value = Num !Int | Clo !Term !(List Value)

nth :: List Value -> Int -> Value
nth Nil _ = Num 0
nth (Cons v rest) i = if i == 0 then v else nth rest (i - 1)

eval :: Term -> List Value -> Value
eval (Var i) env = nth env i
eval (Lam body) env = Clo body env
eval (App f a) env = let !fv = eval f env; !av = eval a env in apply fv av
eval (Lit n) _ = Num n
eval (Add a b) env = let !av = eval a env; !bv = eval b env in plus av bv

apply :: Value -> Value -> Value
apply (Clo body env) !v = eval body (Cons v env)
apply _ _ = Num (-1)

plus :: Value -> Value -> Value
plus (Num x) (Num y) = Num (x + y)
plus _ _ = Num (-1)

-- f applied n times to x, with f = Var 1 and x = Var 0.
churchBody :: Int -> Term
churchBody n = if n == 0 then Var 0 else App (Var 1) (churchBody (n - 1))

church :: Int -> Term
church n = Lam (Lam (churchBody n))

-- (\m n f. m (n f)) a b, applied to (\x. x + 1) and 0.
product' :: Int -> Int -> Term
product' a b =
  let mul = Lam (Lam (Lam (App (Var 2) (App (Var 1) (Var 0)))))
      succ' = Lam (Add (Var 0) (Lit 1))
   in App (App (App (App mul (church a)) (church b)) succ') (Lit 0)

result :: Value -> Int
result (Num n) = n
result _ = -1

run :: Int -> Int -> Int
run 0 !acc = acc
run i !acc =
  run (i - 1) ((acc + result (eval (product' (100 + i `rem` 7) 100) Nil)) `rem` 1000000007)

main :: IO ()
main = do
  args <- getArgs
  let n = case args of
        [] -> 10
        (arg : _) -> read arg
  print (run n 0)
