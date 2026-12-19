{-# LANGUAGE BangPatterns #-}
-- Port of benchmarks/flux/mandelbrot.flx: the Mandelbrot set on an n x n
-- grid, 50 iterations a point, packed eight pixels to a byte, printing a hash
-- of the bytes. The coordinates are converted to Double where the Flux program
-- carries a Float beside each Int, which gives the same values, and each
-- Float expression keeps the Flux program's order of operations.
import System.Environment

-- 1 if the point stays bounded for 50 iterations, else 0.
point :: Double -> Double -> Double -> Double -> Double -> Double -> Int -> Int
point !cr !ci !zr !zi !tr !ti !k
  | tr + ti > 4.0 = 0
  | k == 0 = 1
  | otherwise =
      let zi2 = 2.0 * zr * zi + ci
          zr2 = tr - ti + cr
      in point cr ci zr2 zi2 (zr2 * zr2) (zi2 * zi2) (k - 1)

hashMod :: Int
hashMod = 1000000007

-- Walks a row, shifting each pixel into `byte`; every eighth pixel, and the
-- last of the row, adds the byte to the hash.
row :: Double -> Int -> Double -> Int -> Int -> Int -> Int -> Int
row !fn' !n !ci = go
  where
    go !x !byte !bits !h
      | x == n =
          if bits == 0 then h else (h * 31 + byte * 2 ^ (8 - bits)) `rem` hashMod
      | otherwise =
          let cr = 2.0 * fromIntegral x / fn' - 1.5
              b = byte * 2 + point cr ci 0.0 0.0 0.0 0.0 50
          in if bits == 7
               then go (x + 1) 0 0 ((h * 31 + b) `rem` hashMod)
               else go (x + 1) b (bits + 1) h

rows :: Int -> Int
rows n = go 0 0
  where
    fn' = fromIntegral n
    go !y !h
      | y == n = h
      | otherwise =
          let ci = 2.0 * fromIntegral y / fn' - 1.0
          in go (y + 1) (row fn' n ci 0 0 0 h)

main :: IO ()
main = do
  args <- getArgs
  let n = case args of
        [] -> 200
        (arg : _) -> read arg
  print (rows n)
