{-# LANGUAGE BangPatterns #-}
-- Port of benchmarks/flux/spectral_norm.flx: ten rounds of the power method
-- on A^T A for the n x n matrix A(i, j) = 1 / ((i + j)(i + j + 1) / 2 + i + 1),
-- printing round(norm * 1e9). The vectors are unboxed arrays; the indices are
-- converted to Double where the Flux program carries a Float beside each Int,
-- which gives the same values. Every sum runs in index order, and the rounding
-- is half away from zero, as Flux's round is.
import Data.Array.Base (unsafeAt)
import Data.Array.Unboxed
import System.Environment

type Vec = UArray Int Double

a :: Double -> Double -> Double
a fi fj = 1.0 / ((fi + fj) * (fi + fj + 1.0) / 2.0 + fi + 1.0)

-- sum over j of A(i, j) * u[j]
row :: Vec -> Double -> Int -> Double
row u fi n = go 0 0.0
  where
    go !j !s
      | j == n = s
      | otherwise = go (j + 1) (s + a fi (fromIntegral j) * unsafeAt u j)

-- sum over j of A(j, i) * u[j]
col :: Vec -> Double -> Int -> Double
col u fi n = go 0 0.0
  where
    go !j !s
      | j == n = s
      | otherwise = go (j + 1) (s + a (fromIntegral j) fi * unsafeAt u j)

times :: Vec -> Int -> Vec
times u n = listArray (0, n - 1) [row u (fromIntegral i) n | i <- [0 .. n - 1]]

timesT :: Vec -> Int -> Vec
timesT u n = listArray (0, n - 1) [col u (fromIntegral i) n | i <- [0 .. n - 1]]

timesAtA :: Vec -> Int -> Vec
timesAtA u n = timesT (times u n) n

dot :: Vec -> Vec -> Int -> Double
dot u v n = go 0 0.0
  where
    go !i !s
      | i == n = s
      | otherwise = go (i + 1) (s + unsafeAt u i * unsafeAt v i)

-- Ten rounds of v = AtA u, u = AtA v; the norm is sqrt(u.v / v.v).
power :: Vec -> Int -> Int -> Double
power u rounds n
  | rounds == 1 = sqrt (dot u2 v n / dot v v n)
  | otherwise = power u2 (rounds - 1) n
  where
    v = timesAtA u n
    u2 = timesAtA v n

main :: IO ()
main = do
  args <- getArgs
  let n = case args of
        [] -> 100
        (arg : _) -> read arg
  let x = power (listArray (0, n - 1) (replicate n 1.0)) 10 n * 1.0e9
  -- x is positive, so adding a half and truncating rounds half away from zero.
  print (truncate (x + 0.5) :: Integer)
