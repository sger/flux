{-# LANGUAGE BangPatterns #-}
-- Port of benchmarks/flux/ping_pong.flx: two threads pass a number back and
-- forth over two rendezvous channels, n round trips. The pinger sends 1..n,
-- the ponger answers each with one more, and the program prints how many the
-- ponger answered and the sum of the answers. The channels are empty MVars,
-- and on GHC's non-threaded runtime both threads share one core. Closing the
-- ping channel becomes putting Nothing into it.
module Main (main) where

import Control.Concurrent
import System.Environment

pinger :: MVar (Maybe Int) -> MVar Int -> Int -> Int -> Int -> IO Int
pinger ping pong !i !n !acc
  | i > n = do
      putMVar ping Nothing
      return acc
  | otherwise = do
      putMVar ping (Just i)
      v <- takeMVar pong
      pinger ping pong (i + 1) n (acc + v)

ponger :: MVar (Maybe Int) -> MVar Int -> Int -> IO Int
ponger ping pong !count = do
  m <- takeMVar ping
  case m of
    Just v -> do
      putMVar pong $! v + 1
      ponger ping pong (count + 1)
    Nothing -> return count

main :: IO ()
main = do
  args <- getArgs
  let n = case args of
        [] -> 1000
        (arg : _) -> read arg
  ping <- newEmptyMVar
  pong <- newEmptyMVar
  left <- newEmptyMVar
  right <- newEmptyMVar
  _ <- forkIO (ponger ping pong 0 >>= (putMVar left $!))
  _ <- forkIO (pinger ping pong 1 n 0 >>= (putMVar right $!))
  count <- takeMVar left
  total <- takeMVar right
  print count
  print total
