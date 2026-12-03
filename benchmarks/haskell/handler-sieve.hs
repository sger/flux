-- Port of benchmarks/flux/handler_sieve_direct.flx: each number is tested
-- against the primes found so far, newest first, as the handlers test it.
import System.Environment

noDivisor :: Int -> [Int] -> Bool
noDivisor _ [] = True
noDivisor e (p : rest) = e `mod` p /= 0 && noDivisor e rest

primes :: Int -> Int -> Int -> [Int] -> Int
primes i n acc found
  | i >= n = acc
  | noDivisor i found = primes (i + 1) n (acc + i) (i : found)
  | otherwise = primes (i + 1) n acc found

main = do
  args <- getArgs
  let n =
        case args of
          [] -> 60000
          (arg : _) -> read arg
  print (primes 2 n 0 [])
