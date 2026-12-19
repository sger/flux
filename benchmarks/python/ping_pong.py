#!/usr/bin/env python3
# Port of benchmarks/flux/ping_pong.flx: two asyncio tasks on one thread pass
# a number back and forth over two queues, n round trips. The pinger sends
# 1..n, the ponger answers each with one more, and the program prints how
# many the ponger answered and the sum of the answers. asyncio has no
# rendezvous queue, so the queues hold one item; since each side waits for
# the other's answer, that behaves the same. Where Flux closes the ping
# channel, the pinger puts None as an end marker. Loops stand in for the
# tail calls.

from __future__ import annotations

import asyncio
import sys


async def pinger(ping: asyncio.Queue, pong: asyncio.Queue, n: int) -> int:
    total = 0
    for i in range(1, n + 1):
        await ping.put(i)
        total += await pong.get()
    await ping.put(None)
    return total


async def ponger(ping: asyncio.Queue, pong: asyncio.Queue) -> int:
    count = 0
    while True:
        v = await ping.get()
        if v is None:
            return count
        await pong.put(v + 1)
        count += 1


async def game(n: int) -> tuple[int, int]:
    ping: asyncio.Queue = asyncio.Queue(maxsize=1)
    pong: asyncio.Queue = asyncio.Queue(maxsize=1)
    count, total = await asyncio.gather(ponger(ping, pong), pinger(ping, pong, n))
    return count, total


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 1000
    count, total = asyncio.run(game(n))
    print(count)
    print(total)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
