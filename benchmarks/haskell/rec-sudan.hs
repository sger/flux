{-# OPTIONS_GHC -fno-full-laziness -fno-cse #-}
-- Port of benchmarks/flux/rec_sudan_direct.flx: sandmark's rec_seq_sudan.
-- Without full laziness and CSE, and with each turn's result forced, GHC
-- computes S(2, 2, 2) on each turn instead of once.
import System.Environment

sudan :: Int -> Int -> Int -> Int
sudan n x y
  | n == 0 = x + y
  | y == 0 = x
  | otherwise = let inner = sudan n x (y - 1) in sudan (n - 1) inner (inner + y)

repeatSudan :: Int -> Int -> Int
repeatSudan k lastValue =
  if k == 0
    then lastValue
    else let v = sudan 2 2 2 in v `seq` repeatSudan (k - 1) v

main = do
  args <- getArgs
  let n =
        case args of
          [] -> 10000000
          (arg : _) -> read arg
  print (repeatSudan n 0)
