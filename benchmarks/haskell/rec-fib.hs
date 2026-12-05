-- Port of benchmarks/flux/rec_fib_direct.flx: sandmark's rec_seq_fib.
import System.Environment

fib :: Int -> Int
fib n = if n < 2 then n else fib (n - 1) + fib (n - 2)

main = do
  args <- getArgs
  let n =
        case args of
          [] -> 40
          (arg : _) -> read arg
  print (fib n)
