{-# LANGUAGE BangPatterns #-}
-- Port of benchmarks/flux/fannkuch_redux.flx: fannkuch-redux over every
-- permutation of 0..n-1, in the order the Flux program visits them, printing
-- the checksum and the most flips. The permutation and the counters are
-- mutable unboxed arrays updated in place; the flips work on a copy of the
-- permutation, as the Flux program's do. Reads and writes skip the bounds
-- check, as the other mutable-array ports here do.
import Control.Monad
import Control.Monad.ST
import Data.Array.Base (unsafeRead, unsafeWrite)
import Data.Array.ST
import System.Environment

type Arr s = STUArray s Int Int

-- Reverses xs[i..j], both ends included.
reverseRange :: Arr s -> Int -> Int -> ST s ()
reverseRange xs !i !j
  | i < j = do
      a <- unsafeRead xs i
      b <- unsafeRead xs j
      unsafeWrite xs i b
      unsafeWrite xs j a
      reverseRange xs (i + 1) (j - 1)
  | otherwise = return ()

flips :: Arr s -> Int -> ST s Int
flips perm !n = do
  k <- unsafeRead perm 0
  if k == 0 then return n else reverseRange perm 0 k >> flips perm (n + 1)

-- count[i] = i + 1 for 0 < i < r: the counters below r start again.
reset :: Arr s -> Int -> ST s ()
reset count !r
  | r == 1 = return ()
  | otherwise = unsafeWrite count (r - 1) r >> reset count (r - 1)

-- Moves perm[0] to position r, shifting perm[1..r] down by one.
rotate :: Arr s -> Int -> ST s ()
rotate perm !r = do
  first <- unsafeRead perm 0
  forM_ [0 .. r - 1] $ \i -> unsafeRead perm (i + 1) >>= unsafeWrite perm i
  unsafeWrite perm r first

-- Steps to the next permutation; gives the r it leaves, or n after the last.
advance :: Arr s -> Arr s -> Int -> Int -> ST s Int
advance perm count !r !n
  | r == n = return n
  | otherwise = do
      rotate perm r
      left <- subtract 1 <$> unsafeRead count r
      unsafeWrite count r left
      if left > 0 then return r else advance perm count (r + 1) n

fannkuch :: Int -> (Int, Int)
fannkuch n = runST $ do
  perm <- newListArray (0, n - 1) [0 .. n - 1] :: ST s (Arr s)
  count <- newListArray (0, n - 1) [0 .. n - 1] :: ST s (Arr s)
  copy <- newArray (0, n - 1) 0 :: ST s (Arr s)
  let run !r !odd' !checksum !most = do
        reset count r
        forM_ [0 .. n - 1] $ \i -> unsafeRead perm i >>= unsafeWrite copy i
        f <- flips copy 0
        let !s = if odd' then checksum - f else checksum + f
            !best = if f > most then f else most
        r2 <- advance perm count 1 n
        if r2 == n then return (s, best) else run r2 (not odd') s best
  run n False 0 0

main :: IO ()
main = do
  args <- getArgs
  let n = case args of
        [] -> 7
        (arg : _) -> read arg
  let (s, best) = fannkuch n
  print s
  print best
