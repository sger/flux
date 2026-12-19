#!/usr/bin/env python3
# Port of benchmarks/flux/chameneos.flx, after the Benchmarks Game's
# chameneos-redux: creatures, each an asyncio task on one thread, ask a mall
# task for a meeting; the mall pairs two requests, and both creatures take
# the complement of their two colours. After n meetings the mall turns every
# request away and each creature reports how many meetings it had. The
# program prints the complement table, then the total meetings of a game of
# 3 creatures and of a game of 10, both 2n. asyncio has no rendezvous queue,
# so the request queue holds one item where Flux's channel holds none; each
# creature waits for its reply before it asks again, so the pairing is the
# same. Loops stand in for the tail calls.

from __future__ import annotations

import asyncio
import sys

NAMES = ["blue", "red", "yellow"]


def complement(a: int, b: int) -> int:
    return a if a == b else 3 - a - b


# A request is id * 4 + colour, and an answer the new colour, or -1 once the
# n meetings are over. `waiting` is the request waiting for a partner, or -1.
async def mall(req: asyncio.Queue, replies: list[asyncio.Queue], n: int, creatures: int) -> int:
    left = n
    stopped = 0
    waiting = -1
    while stopped != creatures:
        r = await req.get()
        if left == 0:
            await replies[r // 4].put(-1)
            stopped += 1
        elif waiting < 0:
            waiting = r
        else:
            c = complement(waiting % 4, r % 4)
            await replies[waiting // 4].put(c)
            await replies[r // 4].put(c)
            left -= 1
            waiting = -1
    return 0


async def creature(cid: int, colour: int, req: asyncio.Queue, reply: asyncio.Queue, done: asyncio.Queue) -> int:
    met = 0
    while True:
        await req.put(cid * 4 + colour)
        c = await reply.get()
        if c < 0:
            await done.put(met)
            return 0
        colour = c
        met += 1


async def game(n: int, colours: list[int]) -> int:
    creatures = len(colours)
    req: asyncio.Queue = asyncio.Queue(maxsize=1)
    done: asyncio.Queue = asyncio.Queue(maxsize=creatures)
    replies = [asyncio.Queue(maxsize=1) for _ in range(creatures)]
    tasks = [asyncio.create_task(mall(req, replies, n, creatures))]
    for cid, c in enumerate(colours):
        tasks.append(asyncio.create_task(creature(cid, c, req, replies[cid], done)))
    total = 0
    for _ in range(creatures):
        total += await done.get()
    await asyncio.gather(*tasks)
    return total


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 600
    for a in range(3):
        for b in range(3):
            print(NAMES[a] + " + " + NAMES[b] + " -> " + NAMES[complement(a, b)])
    print(asyncio.run(game(n, [0, 1, 2])))
    print(asyncio.run(game(n, [0, 1, 2, 1, 2, 0, 1, 2, 1, 0])))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
