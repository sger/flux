{-# LANGUAGE BangPatterns #-}
{-# OPTIONS_GHC -fno-full-laziness -fno-cse #-}
-- Port of benchmarks/flux/exp3_8.flx: 3^8 in strict Peano naturals, with
-- mul and pow looping on an accumulator as the Flux program does.
import System.Environment

data Nat = Z | S !Nat

add :: Nat -> Nat -> Nat
add Z y = y
add (S p) y = S (add p y)

-- x * y + acc
mul :: Nat -> Nat -> Nat -> Nat
mul _ Z !acc = acc
mul x (S p) !acc = mul x p (add x acc)

-- x ^ y * acc
pow :: Nat -> Nat -> Nat -> Nat
pow _ Z !acc = acc
pow x (S p) !acc = pow x p (mul x acc Z)

fromInt :: Int -> Nat
fromInt n = if n < 1 then Z else S (fromInt (n - 1))

toInt :: Nat -> Int -> Int
toInt Z !acc = acc
toInt (S p) !acc = toInt p (acc + 1)

run :: Int -> Int -> Int
run 0 !acc = acc
run i !acc =
  let n = pow (fromInt 3) (fromInt 8) (fromInt (1 + i `rem` 2))
   in run (i - 1) ((acc + toInt n 0) `rem` 1000000007)

main :: IO ()
main = do
  args <- getArgs
  let n = case args of
        [] -> 100
        (arg : _) -> read arg
  print (run n 0)
