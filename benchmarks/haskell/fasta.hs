{-# LANGUAGE BangPatterns #-}
-- Port of benchmarks/flux/fasta.flx: three DNA sequences in FASTA format,
-- 60 characters a line. ONE repeats the ALU string for 2n characters; TWO and
-- THREE pick 3n and 5n characters at random by the IUB and Homo sapiens
-- frequencies, from the generator seed = (seed * 3877 + 29573) mod 139968.
-- The seed is an Int where the Flux program's is a Float; every value it takes
-- is exact in a double, so r is the same. Each line is a strict ByteString
-- built from its characters, where the Flux program joins one-character
-- strings.
import qualified Data.ByteString.Char8 as B
import System.Environment
import System.IO

alu :: B.ByteString
alu = B.pack "GGCCGGGCGCGGTGGCTCACGCCTGTAATCCCAGCACTTTGGGAGGCCGAGGCGGGCGGATCACCTGAGGTCAGGAGTTCGAGACCAGCCTGGCCAACATGGTGAAACCCCGTCTCTACTAAAAATACAAAAATTAGCCGGGCGTGGTGGCGCGCGCCTGTAATCCCAGCTACTCGGGAGGCTGAGGCAGGAGAATCGCTTGAACCCGGGAGGCGGAGGTTGCAGTGAGCCGAGATCGCGCCACTGCACTCCAGCCTGGGCGACAGAGCGAGACTCCGTCTCAAAAA"

-- ALU twice, so a line that wraps past its end is one slice.
aluTwice :: B.ByteString
aluTwice = B.append alu alu

data Freq = Freq !Char !Double

iub :: [Freq]
iub =
  [ Freq 'a' 0.27, Freq 'c' 0.12, Freq 'g' 0.12, Freq 't' 0.27, Freq 'B' 0.02
  , Freq 'D' 0.02, Freq 'H' 0.02, Freq 'K' 0.02, Freq 'M' 0.02, Freq 'N' 0.02
  , Freq 'R' 0.02, Freq 'S' 0.02, Freq 'V' 0.02, Freq 'W' 0.02, Freq 'Y' 0.02
  ]

homoSapiens :: [Freq]
homoSapiens =
  [ Freq 'a' 0.3029549426680, Freq 'c' 0.1979883004921
  , Freq 'g' 0.1975473066391, Freq 't' 0.3015094502008
  ]

-- Each probability replaced by the running sum, added in order.
cumulative :: [Freq] -> Double -> [Freq]
cumulative (Freq c p : rest) !s = Freq c (s + p) : cumulative rest (s + p)
cumulative [] _ = []

-- The first character whose running sum is above r; the last if none is.
pick :: [Freq] -> Double -> Char
pick (Freq c p : rest) !r
  | r < p = c
  | null rest = c
  | otherwise = pick rest r
pick [] _ = '\0'

nextSeed :: Int -> Int
nextSeed seed = (seed * 3877 + 29573) `mod` 139968

-- The ALU repeat: line after line of 60, starting where the last one ended.
repeatAlu :: Int -> Int -> IO ()
repeatAlu !pos !left
  | left > 0 = do
      let k = if left < 60 then left else 60
      B.putStrLn (B.take k (B.drop pos aluTwice))
      repeatAlu ((pos + k) `rem` 287) (left - k)
  | otherwise = return ()

-- A random line of k characters, and the seed after it.
randomLine :: [Freq] -> Int -> Int -> (B.ByteString, Int)
randomLine fs seed0 k0 = go seed0 k0 []
  where
    go !seed !k acc
      | k == 0 = (B.pack (reverse acc), seed)
      | otherwise =
          let s = nextSeed seed
              !c = pick fs (fromIntegral s / 139968.0)
          in go s (k - 1) (c : acc)

randomLines :: [Freq] -> Int -> Int -> IO Int
randomLines fs !seed !left
  | left > 0 = do
      let k = if left < 60 then left else 60
          (line, s) = randomLine fs seed k
      B.putStrLn line
      randomLines fs s (left - k)
  | otherwise = return seed

main :: IO ()
main = do
  args <- getArgs
  let n = case args of
        [] -> 1000
        (arg : _) -> read arg
  hSetBuffering stdout (BlockBuffering Nothing)
  putStrLn ">ONE Homo sapiens alu"
  repeatAlu 0 (n * 2)
  putStrLn ">TWO IUB ambiguity codes"
  seed <- randomLines (cumulative iub 0.0) 42 (n * 3)
  putStrLn ">THREE Homo sapiens frequency"
  _ <- randomLines (cumulative homoSapiens 0.0) seed (n * 5)
  hFlush stdout
