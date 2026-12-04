-- Port of benchmarks/flux/rec_evenodd_direct.flx: sandmark's
-- rec_seq_evenodd. It prints the Bool as Flux does, in lower case.
import System.Environment

isEven :: Int -> Bool
isEven n = n == 0 || isOdd (n - 1)

isOdd :: Int -> Bool
isOdd n = n /= 0 && isEven (n - 1)

main = do
  args <- getArgs
  let n =
        case args of
          [] -> 500000000
          (arg : _) -> read arg
  putStrLn (if isEven n && not (isOdd n) then "true" else "false")
