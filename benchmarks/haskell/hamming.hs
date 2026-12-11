-- Port of benchmarks/flux/hamming.flx. The list is strict, as Flux's is: a
-- lazy one would be the textbook's infinite stream, a different program.
import System.Environment

data List = Nil | Cons !Int !List

merge :: List -> List -> List
merge xs@(Cons x xt) ys@(Cons y yt)
  | x <= y = Cons x (merge xt ys)
  | otherwise = Cons y (merge xs yt)
merge xs Nil = xs
merge Nil ys = ys

-- The elements of xs times p that stay within the limit.
scale :: List -> Int -> Int -> List
scale (Cons x xt) p limit
  | x <= limit `quot` p = Cons (x * p) (scale xt p limit)
scale _ _ _ = Nil

-- xs, and every product of an element with a power of p.
close :: List -> Int -> Int -> List
close Nil _ _ = Nil
close xs p limit = merge xs (close (scale xs p limit) p limit)

hamming :: Int -> List
hamming limit = close (close (close (Cons 1 Nil) 2 limit) 3 limit) 5 limit

sumMod :: List -> Int -> Int
sumMod (Cons x xt) acc = sumMod xt ((acc * 31 + x) `rem` 1000000007)
sumMod Nil acc = acc

run :: Int -> Int -> Int
run 0 acc = acc
run i acc =
  run (i - 1) ((acc + sumMod (hamming (100000000000000000 - i)) 0) `rem` 1000000007)

main :: IO ()
main = do
  args <- getArgs
  let n = case args of
        [] -> 100
        (arg : _) -> read arg
  print (run n 0)
