{-# LANGUAGE BangPatterns #-}
-- Port of benchmarks/flux/chameneos.flx, after the Benchmarks Game's
-- chameneos-redux. Creatures, each a thread, ask a mall thread for a meeting
-- by putting id * 4 + colour into one request MVar; the mall pairs two
-- requests and answers both creatures, on their own reply MVars, with the
-- complement of their two colours. After n meetings the mall answers every
-- request with -1, and each creature sends its count of meetings to the main
-- thread, which sums them. The program prints the complement table, then the
-- total meetings of a game of 3 creatures and of a game of 10, both 2n. On
-- GHC's non-threaded runtime all the threads share one core.
module Main (main) where

import Control.Concurrent
import Control.Monad
import Data.Array
import System.Environment

complement :: Int -> Int -> Int
complement a b = if a == b then a else 3 - a - b

name :: Int -> String
name 0 = "blue"
name 1 = "red"
name _ = "yellow"

-- `waiting` is the request waiting for a partner, or -1.
mall :: MVar Int -> Array Int (MVar Int) -> Int -> Int -> Int -> Int -> IO ()
mall req replies !left !stopped !creatures !waiting
  | stopped == creatures = return ()
  | otherwise = do
      r <- takeMVar req
      if left == 0
        then do
          putMVar (replies ! (r `quot` 4)) (-1)
          mall req replies left (stopped + 1) creatures waiting
        else
          if waiting < 0
            then mall req replies left stopped creatures r
            else do
              let !c = complement (waiting `rem` 4) (r `rem` 4)
              putMVar (replies ! (waiting `quot` 4)) c
              putMVar (replies ! (r `quot` 4)) c
              mall req replies (left - 1) stopped creatures (-1)

creature :: Int -> Int -> MVar Int -> MVar Int -> MVar Int -> Int -> IO ()
creature !ident !colour req reply done !met = do
  putMVar req $! ident * 4 + colour
  c <- takeMVar reply
  if c < 0
    then putMVar done met
    else creature ident c req reply done (met + 1)

collect :: MVar Int -> Int -> Int -> IO Int
collect done !k !acc
  | k == 0 = return acc
  | otherwise = do
      m <- takeMVar done
      collect done (k - 1) (acc + m)

game :: Int -> [Int] -> IO Int
game n colours = do
  let creatures = length colours
  req <- newEmptyMVar
  done <- newEmptyMVar
  rs <- replicateM creatures newEmptyMVar
  let replies = listArray (0, creatures - 1) rs
  _ <- forkIO (mall req replies n 0 creatures (-1))
  forM_ (zip [0 ..] colours) $ \(ident, c) ->
    forkIO (creature ident c req (replies ! ident) done 0)
  collect done creatures 0

main :: IO ()
main = do
  args <- getArgs
  let n = case args of
        [] -> 600
        (arg : _) -> read arg
  forM_ [0 .. 2] $ \a ->
    forM_ [0 .. 2] $ \b ->
      putStrLn (name a ++ " + " ++ name b ++ " -> " ++ name (complement a b))
  game n [0, 1, 2] >>= print
  game n [0, 1, 2, 1, 2, 0, 1, 2, 1, 0] >>= print
