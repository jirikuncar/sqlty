from __future__ import annotations

import time
from collections.abc import Callable


def best_of[T](run: Callable[[T], object], argument: T, runs: int = 3) -> float:
    best = float("inf")
    for _ in range(runs):
        start = time.process_time()
        run(argument)
        best = min(best, time.process_time() - start)
    return best
