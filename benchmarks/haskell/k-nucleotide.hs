{-# LANGUAGE BangPatterns #-}
-- Port of benchmarks/flux/k_nucleotide.flx: builds n characters of DNA from
-- fasta's Homo sapiens frequencies and generator, from seed 42, in upper
-- case, then counts every substring of length k with a table per k, for
-- k = 1, 2, 3, 4, 6, 12 and 18. It prints the 1- and 2-mers by count, highest
-- first and then by name, and the counts of five fragments. The tables are
-- Data.Map.Strict keyed by ByteString slices of the sequence. The seed is an
-- Int where the Flux program's is a Float, which gives the same r. The
-- sequence is packed into one ByteString, where the Flux program joins
-- one-character strings by halves, and the 1- and 2-mers are sorted with
-- sortBy, where it inserts them one at a time into a sorted list.
import Data.List (sortBy)
import qualified Data.ByteString.Char8 as B
import qualified Data.Map.Strict as Map
import System.Environment

data Freq = Freq !Char !Double

-- fasta's Homo sapiens frequencies.
homoSapiens :: [Freq]
homoSapiens =
  [ Freq 'A' 0.3029549426680, Freq 'C' 0.1979883004921
  , Freq 'G' 0.1975473066391, Freq 'T' 0.3015094502008
  ]

-- Each probability replaced by the running sum, added in order, as fasta does.
cumulative :: [Freq] -> Double -> [Freq]
cumulative (Freq c p : rest) !s = Freq c (s + p) : cumulative rest (s + p)
cumulative [] _ = []

pick :: [Freq] -> Double -> Char
pick (Freq c p : rest) !r
  | r < p = c
  | null rest = c
  | otherwise = pick rest r
pick [] _ = '\0'

nextSeed :: Int -> Int
nextSeed seed = (seed * 3877 + 29573) `mod` 139968

sequenceOf :: [Freq] -> Int -> Int -> B.ByteString
sequenceOf fs seed0 n = fst (B.unfoldrN n step seed0)
  where
    step seed = let s = nextSeed seed in Just (pick fs (fromIntegral s / 139968.0), s)

frequencies :: B.ByteString -> Int -> Map.Map B.ByteString Int
frequencies sq k = go 0 Map.empty
  where
    lastPos = B.length sq - k
    go !i !table
      | i > lastPos = table
      | otherwise =
          let key = B.take k (B.drop i sq)
          in go (i + 1) (Map.insertWith (+) key 1 table)

-- Higher count first; on a tie, the name first in byte order.
sortedCounts :: B.ByteString -> Int -> IO ()
sortedCounts sq k = mapM_ printEntry (sortBy order (Map.toList (frequencies sq k)))
  where
    order (ka, ca) (kb, cb) = compare cb ca <> compare ka kb
    printEntry (key, c) = B.putStrLn (B.concat [key, B.pack " ", B.pack (show c)])

countOf :: B.ByteString -> String -> IO ()
countOf sq fragment = do
  let table = frequencies sq (length fragment)
      c = Map.findWithDefault 0 (B.pack fragment) table
  putStrLn (show c ++ " " ++ fragment)

main :: IO ()
main = do
  args <- getArgs
  let n = case args of
        [] -> 10000
        (arg : _) -> read arg
  let sq = sequenceOf (cumulative homoSapiens 0.0) 42 n
  sortedCounts sq 1
  sortedCounts sq 2
  countOf sq "GGT"
  countOf sq "GGTA"
  countOf sq "GGTATT"
  countOf sq "GGTATTTTAATT"
  countOf sq "GGTATTTTAATTTATAGT"
